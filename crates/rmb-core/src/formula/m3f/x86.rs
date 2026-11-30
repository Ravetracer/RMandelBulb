// SPDX-License-Identifier: LGPL-2.1-or-later

//! Symbolic translation of Mandelbulb3D formula machine code (32-bit x86, x87 and SSE2) into
//! formula-language statements.
//!
//! Calling convention (Delphi `register`): `eax`, `edx`, `ecx` point to x, y, z, `[ebp+12]` to w
//! and `[ebp+8]` to the iteration record (pointer to its field C1); `[record+48]` is the
//! parameter pointer: options below it, constants from 0 up.
//!
//! The translation keeps the machine state in variables: the x87 stack slots are `f0`…`f7`
//! (by depth), xmm lanes `xNl`/`xNh`, integer registers that hold data `r_eax`…, stack memory
//! `m<offset>`. Pointers and plain integers are tracked statically. Record fields map to the
//! state registers (x, y, z, w or dr, cx…, rout, a0…). Conditional jumps become `if`/`else`
//! regions that end at the branch's immediate post-dominator. The condition of an FPU compare
//! is found by evaluating the flag-handling instructions (fnstsw, sahf, test, and, shr, …) for
//! each possible compare outcome (greater, less, equal, unordered) and seeing in which outcomes
//! the jump is taken. Loops are not supported yet.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;

use iced_x86::{
    Decoder, DecoderOptions, FlowControl, Formatter, Instruction, IntelFormatter, MemorySize,
    Mnemonic, OpKind, Register,
};

use super::{M3f, MemSlot, SlotKind};

type Res<T> = Result<T, String>;

/// Compare outcomes, in this order: greater, less, equal, unordered.
const OUTCOMES: usize = 4;

#[derive(Clone, Debug, PartialEq)]
enum Region {
    Rec,
    PVar,
    Stack,
}

/// Integer register / integer memory value.
#[derive(Clone, Debug, PartialEq)]
enum IV {
    Ptr(Region, i64),
    Int(i64),
    /// Data held in a variable (float-valued integer).
    Var(String),
    /// Depends on a compare: one value per outcome. The second field names the compare: 0 =
    /// the FPU compare (`fc_a` vs `fc_b`), n = sign test `sv<n>` vs 0.
    Out([i64; OUTCOMES], u32),
    /// Data in the high 16 bits (the variable holds it unshifted) and per-outcome values in
    /// the low 16 bits: `shl eax, 16` keeps an integer there while `fnstsw ax` uses ax.
    HiLo(String, [i64; OUTCOMES], u32),
    Undef,
}

const CF: u32 = 1;
const PF: u32 = 4;
const ZF: u32 = 0x40;
const SF: u32 = 0x80;
const OF: u32 = 0x800;

#[derive(Clone, Debug, PartialEq)]
enum Flags {
    None,
    /// Flags per compare outcome (compare named as in `IV::Out`).
    Out([u32; OUTCOMES], u32),
    /// `cmp a, b` on data.
    Cmp(String, String),
    /// Result of integer arithmetic on data: ZF/SF from the result, CF as a condition if known.
    Data(String, Option<String>),
}

#[derive(Clone, Debug, PartialEq)]
struct State {
    regs: [IV; 8],
    depth: usize,
    flags: Flags,
    /// Integer values pushed / stored on the machine stack.
    stack_int: BTreeMap<i64, IV>,
    /// Known constant bit patterns of xmm lanes (masks).
    xmm_known: [[Option<u64>; 2]; 8],
    /// FPU status word compare bits (C0, C2, C3) per compare outcome.
    fpu_status: [i64; OUTCOMES],
    /// Known value range of integer data registers (after `and` with a low-bit mask).
    ranges: [Option<Vec<i64>>; 8],
}

#[derive(Clone, Debug)]
enum S {
    Line(String),
    If(String, Vec<S>, Vec<S>),
    Loop(Vec<S>),
}

/// A loop being translated: its header, its single exit and the canonical state at its entry
/// (which every `continue` and `break` restores).
struct LoopCtx {
    header: usize,
    exits: Vec<usize>,
    entry: State,
    /// Integer stack slots written inside the loop that hold the same variable at every
    /// `break` so far (they stay known after the loop).
    exit_stack: Option<BTreeMap<i64, IV>>,
    /// x87 stack depth at each exit (all `break`s to one exit must agree).
    exit_depths: Vec<Option<usize>>,
}

/// Marker error: a loop needs more registers as variables; the loop is translated again.
const LOOP_RETRY: &str = "@loop-retry";

/// CFG node: an instruction address in a call context.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Node {
    ctx: Vec<u32>,
    addr: u32,
}

const EXIT: usize = 0;

struct Cfg {
    nodes: Vec<Node>,
    index: HashMap<Node, usize>,
    succ: Vec<Vec<usize>>,
    ipdom: Vec<usize>,
    /// Loop headers and their exit nodes (or why the loop cannot be structured).
    loops: HashMap<usize, Result<Vec<usize>, String>>,
}

pub(crate) struct Tx<'a> {
    m: &'a M3f,
    layout: &'a [MemSlot],
    ins: HashMap<u32, Instruction>,
    cfg: Cfg,
    /// Stack variables used (declared at the top).
    stack_vars: HashSet<String>,
    /// Derived constants (memory slots) used by the code.
    used_slots: BTreeMap<i64, String>,
    /// Sign tests created so far (`sv1`, `sv2`, …).
    views: u32,
    /// The double each sign test read (by test number).
    view_vars: HashMap<u32, String>,
    /// Destination doubles whose low half was copied from another double (integer moves):
    /// destination -> source.
    half_copies: HashMap<String, String>,
    /// Per loop header: registers and stack slots that change inside the loop.
    loop_vars: HashMap<usize, HashSet<i64>>,
    /// Stack variables that hold integers (never read as the bytes of a double).
    int_stack_vars: HashSet<String>,
}

fn fmt_ins(i: &Instruction) -> String {
    let mut f = IntelFormatter::new();
    let mut s = String::new();
    f.format(i, &mut s);
    format!("{:04x}: {s}", i.ip32())
}

fn reg_index(r: Register) -> Option<usize> {
    use Register::*;
    Some(match r {
        EAX | AX | AL | AH => 0,
        ECX | CX | CL | CH => 1,
        EDX | DX | DL | DH => 2,
        EBX | BX | BL | BH => 3,
        ESP | SP => 4,
        EBP | BP => 5,
        ESI | SI => 6,
        EDI | DI => 7,
        _ => return Option::None,
    })
}

/// Formulas whose unequal x87 depths after a branch come only from invalid option values
/// (checked with tools/m3f-check for all valid values).
const DEPTH_PAD_CHECKED: [&str; 1] = ["ABoxVSShapes"];

const REG_NAMES: [&str; 8] = ["eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi"];

fn lit(v: f64) -> String {
    if v.is_nan() {
        return "0.0".into();
    }
    let v = v.clamp(-1.0e300, 1.0e300);
    let s = crate::formula::wgsl::lit(v.abs());
    if v < 0.0 || (v == 0.0 && v.is_sign_negative()) {
        format!("(-{s})")
    } else {
        s
    }
}

impl<'a> Tx<'a> {
    fn decode_all(code: &[u8]) -> HashMap<u32, Instruction> {
        let mut out = HashMap::new();
        let mut dec = Decoder::with_ip(32, code, 0, DecoderOptions::NONE);
        // Decode linearly and also from every branch target (code may jump into the middle of padding).
        let mut todo = vec![0u32];
        let mut seen = HashSet::new();
        while let Some(a) = todo.pop() {
            if !seen.insert(a) || a as usize >= code.len() {
                continue;
            }
            let _ = dec.set_position(a as usize);
            dec.set_ip(a as u64);
            let mut addr = a;
            while (addr as usize) < code.len() {
                let i = dec.decode();
                if i.is_invalid() {
                    break;
                }
                out.insert(addr, i);
                if matches!(
                    i.flow_control(),
                    FlowControl::ConditionalBranch
                        | FlowControl::UnconditionalBranch
                        | FlowControl::Call
                ) {
                    todo.push(i.near_branch32());
                }
                if matches!(
                    i.flow_control(),
                    FlowControl::Return | FlowControl::UnconditionalBranch
                ) {
                    break;
                }
                addr = i.next_ip32();
                if seen.contains(&addr) {
                    break;
                }
                seen.insert(addr);
            }
        }
        out
    }

    fn build_cfg(ins: &HashMap<u32, Instruction>, code_len: usize) -> Res<Cfg> {
        let mut cfg = Cfg {
            nodes: vec![Node {
                ctx: vec![u32::MAX],
                addr: u32::MAX,
            }],
            index: HashMap::new(),
            succ: vec![Vec::new()],
            ipdom: Vec::new(),
            loops: HashMap::new(),
        };
        let start = Node {
            ctx: Vec::new(),
            addr: 0,
        };
        cfg.index.insert(start.clone(), 1);
        cfg.nodes.push(start);
        cfg.succ.push(Vec::new());
        let mut todo = vec![1usize];
        while let Some(n) = todo.pop() {
            let node = cfg.nodes[n].clone();
            let i = ins
                .get(&node.addr)
                .ok_or_else(|| format!("no instruction at {:04x}", node.addr))?;
            let mut next = Vec::new();
            let target_ok = |t: u32| -> Res<u32> {
                if (t as usize) < code_len {
                    Ok(t)
                } else {
                    Err(format!("jump outside the code: {}", fmt_ins(i)))
                }
            };
            match i.flow_control() {
                FlowControl::Next => next.push(Some(Node {
                    ctx: node.ctx.clone(),
                    addr: i.next_ip32(),
                })),
                FlowControl::UnconditionalBranch => {
                    if i.op0_kind() != OpKind::NearBranch32 {
                        return Err(format!("indirect jump: {}", fmt_ins(i)));
                    }
                    next.push(Some(Node {
                        ctx: node.ctx.clone(),
                        addr: target_ok(i.near_branch32())?,
                    }));
                }
                FlowControl::ConditionalBranch => {
                    next.push(Some(Node {
                        ctx: node.ctx.clone(),
                        addr: target_ok(i.near_branch32())?,
                    }));
                    next.push(Some(Node {
                        ctx: node.ctx.clone(),
                        addr: i.next_ip32(),
                    }));
                }
                FlowControl::Call => {
                    if i.op0_kind() != OpKind::NearBranch32 {
                        return Err(format!("indirect call (map function?): {}", fmt_ins(i)));
                    }
                    if node.ctx.len() >= 4 {
                        return Err("calls nested too deeply".into());
                    }
                    let mut ctx = node.ctx.clone();
                    ctx.push(i.next_ip32());
                    next.push(Some(Node {
                        ctx,
                        addr: target_ok(i.near_branch32())?,
                    }));
                }
                // Calls through the record's map function pointers: translated as map lookups.
                FlowControl::IndirectCall => next.push(Some(Node {
                    ctx: node.ctx.clone(),
                    addr: i.next_ip32(),
                })),
                FlowControl::Return => {
                    if let Some((&ret, rest)) = node.ctx.split_last() {
                        next.push(Some(Node {
                            ctx: rest.to_vec(),
                            addr: ret,
                        }));
                    } else {
                        next.push(None);
                    }
                }
                _ => return Err(format!("unsupported control flow: {}", fmt_ins(i))),
            }
            for nx in next {
                let id = match nx {
                    None => EXIT,
                    Some(nn) => match cfg.index.get(&nn) {
                        Some(&id) => id,
                        None => {
                            if cfg.nodes.len() > 20_000 {
                                return Err("code too large".into());
                            }
                            let id = cfg.nodes.len();
                            cfg.index.insert(nn.clone(), id);
                            cfg.nodes.push(nn);
                            cfg.succ.push(Vec::new());
                            todo.push(id);
                            id
                        }
                    },
                };
                cfg.succ[n].push(id);
            }
        }
        cfg.ipdom = post_dominators(&cfg.succ)?;
        cfg.loops = natural_loops(&cfg.succ);
        Ok(cfg)
    }
}

/// Natural loops: headers (targets of back edges) and their single exit node.
fn natural_loops(succ: &[Vec<usize>]) -> HashMap<usize, Result<Vec<usize>, String>> {
    let n = succ.len();
    // Back edges by depth-first search from the entry (node 1).
    let mut latches: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut state = vec![0u8; n]; // 0 new, 1 on stack, 2 done
    let mut stack = vec![(1usize, 0usize)];
    state[1] = 1;
    while let Some((v, k)) = stack.pop() {
        if k < succ[v].len() {
            stack.push((v, k + 1));
            let w = succ[v][k];
            match state[w] {
                0 => {
                    state[w] = 1;
                    stack.push((w, 0));
                }
                1 => latches.entry(w).or_default().push(v),
                _ => {}
            }
        } else {
            state[v] = 2;
        }
    }
    let mut pred = vec![Vec::new(); n];
    for (a, ss) in succ.iter().enumerate() {
        for &b in ss {
            pred[b].push(a);
        }
    }
    let mut out = HashMap::new();
    for (h, ls) in latches {
        let mut body: HashSet<usize> = HashSet::from([h]);
        let mut todo = ls.clone();
        while let Some(v) = todo.pop() {
            if body.insert(v) {
                todo.extend(pred[v].iter().copied());
            }
        }
        let mut exits: Vec<usize> = body
            .iter()
            .flat_map(|v| succ[*v].iter().copied())
            .filter(|w| !body.contains(w))
            .collect();
        exits.sort_unstable();
        exits.dedup();
        let r = if exits.is_empty() {
            Err("endless loop".to_string())
        } else {
            Ok(exits)
        };
        out.insert(h, r);
    }
    out
}

/// Immediate post-dominators (Cooper/Harvey/Kennedy on the reversed graph, root = EXIT).
fn post_dominators(succ: &[Vec<usize>]) -> Res<Vec<usize>> {
    let n = succ.len();
    let mut pred = vec![Vec::new(); n];
    for (a, ss) in succ.iter().enumerate() {
        for &b in ss {
            pred[b].push(a);
        }
    }
    // Reverse post order of the reversed graph from EXIT.
    let mut order = Vec::new();
    let mut seen = vec![false; n];
    let mut stack = vec![(EXIT, 0usize)];
    seen[EXIT] = true;
    while let Some((v, k)) = stack.pop() {
        if k < pred[v].len() {
            stack.push((v, k + 1));
            let w = pred[v][k];
            if !seen[w] {
                seen[w] = true;
                stack.push((w, 0));
            }
        } else {
            order.push(v);
        }
    }
    if seen.iter().skip(1).any(|s| !s) {
        return Err("code with an endless loop".into());
    }
    order.reverse();
    let mut rpo = vec![0usize; n];
    for (i, &v) in order.iter().enumerate() {
        rpo[v] = i;
    }
    let mut idom = vec![usize::MAX; n];
    idom[EXIT] = EXIT;
    let mut changed = true;
    while changed {
        changed = false;
        for &v in order.iter().skip(1) {
            // Predecessors in the reversed graph are the successors.
            let mut new = usize::MAX;
            for &s in &succ[v] {
                if idom[s] == usize::MAX {
                    continue;
                }
                new = if new == usize::MAX {
                    s
                } else {
                    let (mut a, mut b) = (s, new);
                    while a != b {
                        while rpo[a] > rpo[b] {
                            a = idom[a];
                        }
                        while rpo[b] > rpo[a] {
                            b = idom[b];
                        }
                    }
                    a
                };
            }
            if new != usize::MAX && idom[v] != new {
                idom[v] = new;
                changed = true;
            }
        }
    }
    Ok(idom)
}

/// Translates the code of `m` into the `iter` block (and an `init` block for derived values).
pub(crate) fn translate(m: &M3f, layout: &[MemSlot]) -> Res<String> {
    if m.code.is_empty() {
        return Err("no code".into());
    }
    let ins = Tx::decode_all(&m.code);
    let cfg = Tx::build_cfg(&ins, m.code.len())?;
    let mut tx = Tx {
        m,
        layout,
        ins,
        cfg,
        stack_vars: HashSet::new(),
        used_slots: BTreeMap::new(),
        views: 0,
        view_vars: HashMap::new(),
        half_copies: HashMap::new(),
        loop_vars: HashMap::new(),
        int_stack_vars: HashSet::new(),
    };
    let mut st = State {
        regs: [
            IV::Ptr(Region::Rec, -32),
            IV::Ptr(Region::Rec, -16),
            IV::Ptr(Region::Rec, -24),
            IV::Undef,
            IV::Ptr(Region::Stack, 0),
            IV::Undef,
            IV::Undef,
            IV::Undef,
        ],
        depth: 0,
        flags: Flags::None,
        stack_int: BTreeMap::new(),
        xmm_known: [[None; 2]; 8],
        fpu_status: [0; OUTCOMES],
        ranges: Default::default(),
    };
    if m.de_option >= 20 {
        // dIFS convention: esi = record + 88, edi = parameters, no arguments.
        st.regs = [
            IV::Undef,
            IV::Undef,
            IV::Undef,
            IV::Undef,
            IV::Ptr(Region::Stack, 0),
            IV::Undef,
            IV::Ptr(Region::Rec, 88),
            IV::Ptr(Region::PVar, 0),
        ];
        st.stack_int.clear();
        st.stack_int.insert(0, IV::Int(0x7fff_0000));
    }
    // Stack at entry: return address at 0, PIteration3D at +4, w pointer at +8.
    st.stack_int.insert(4, IV::Ptr(Region::Rec, 0));
    st.stack_int.insert(8, IV::Ptr(Region::Rec, -8));
    st.stack_int.insert(0, IV::Int(0x7fff_0000));
    let mut path = Vec::new();
    let (body, _) = tx.region(1, EXIT, &mut st, &mut path, &mut Vec::new(), false)?;

    let mut out = String::new();
    if !tx.used_slots.is_empty() {
        out.push_str("    init {\n");
        let mut seen = HashSet::new();
        for off in tx.used_slots.keys() {
            for l in layout
                .iter()
                .find(|s| s.offset == *off)
                .map(|s| s.prelude.as_slice())
                .unwrap_or(&[])
            {
                if seen.insert(l.clone()) {
                    let _ = writeln!(out, "        {l}");
                }
            }
        }
        for (off, name) in &tx.used_slots {
            let s = layout.iter().find(|s| s.offset == *off);
            let expr = s
                .and_then(|s| s.expr.clone())
                .unwrap_or_else(|| "0.0".into());
            // Single slots hold the value rounded to 32 bits.
            let expr = if s.is_some_and(|s| s.kind == SlotKind::F32) {
                format!("single({expr})")
            } else {
                expr
            };
            let _ = writeln!(out, "        let {name} = {expr}");
        }
        out.push_str("    }\n");
    }
    out.push_str("    iter {\n");
    let mut decl: Vec<String> = (0..8).map(|k| format!("f{k}")).collect();
    decl.extend(["fc_a", "fc_b", "ft", "cfl"].iter().map(|s| s.to_string()));
    decl.extend(REG_NAMES.iter().map(|r| format!("r_{r}")));
    for k in 0..8 {
        decl.push(format!("x{k}l"));
        decl.push(format!("x{k}h"));
    }
    let mut sv: Vec<&String> = tx.stack_vars.iter().collect();
    sv.sort();
    decl.extend(sv.into_iter().cloned());
    let text = render(&body, 2);
    for d in decl {
        // Declare only what the body uses.
        if text.contains(&d) {
            let _ = writeln!(out, "        let {d} = 0.0");
        }
    }
    out.push_str(&text);
    out.push_str("    }\n");
    Ok(out)
}

fn render(stmts: &[S], indent: usize) -> String {
    let mut s = String::new();
    let pad = "    ".repeat(indent);
    for st in stmts {
        match st {
            S::Line(l) => {
                let _ = writeln!(s, "{pad}{l}");
            }
            S::Loop(b) => {
                let _ = writeln!(s, "{pad}loop {{");
                s.push_str(&render(b, indent + 1));
                let _ = writeln!(s, "{pad}}}");
            }
            S::If(c, t, e) => {
                let _ = writeln!(s, "{pad}if {c} {{");
                s.push_str(&render(t, indent + 1));
                if !e.is_empty() {
                    let _ = writeln!(s, "{pad}}} else {{");
                    s.push_str(&render(e, indent + 1));
                }
                let _ = writeln!(s, "{pad}}}");
            }
        }
    }
    s
}

/// Value of a memory read.
enum Mem {
    /// A float variable or expression.
    F(String),
    /// Integer value.
    I(IV),
    /// 128 bits for xmm loads: lane expressions and known bit patterns.
    X([String; 2], [Option<u64>; 2]),
}

impl Tx<'_> {
    /// Translates from `node` until `stop`. Returns the statements and whether the region
    /// ended in a return, `break` or `continue` (then `st` is meaningless).
    fn region(
        &mut self,
        mut node: usize,
        stop: usize,
        st: &mut State,
        path: &mut Vec<usize>,
        loops: &mut Vec<LoopCtx>,
        mut body_start: bool,
    ) -> Res<(Vec<S>, bool)> {
        let mut out = Vec::new();
        let mut steps = 0;
        loop {
            if let Some(lp) = loops.last() {
                let exit = lp.exits.iter().position(|e| *e == node);
                if exit.is_some() || (node == lp.header && !body_start) {
                    self.loop_fixup(lp.header, &lp.entry, st, &mut out, exit.is_some())?;
                    if let Some(k) = exit {
                        let lp = loops.last_mut().ok_or("loop")?;
                        match lp.exit_depths[k] {
                            None => lp.exit_depths[k] = Some(st.depth),
                            Some(d) if d != st.depth => {
                                return Err(format!(
                                    "x87 stack depth differs at a loop exit ({d} / {})",
                                    st.depth
                                ));
                            }
                            _ => {}
                        }
                    }
                    let lp = loops.last().ok_or("loop")?;
                    if exit.is_some() {
                        // Integer stack slots created in the loop: canonical variables, kept
                        // after the loop if every exit has them.
                        let mut kept = BTreeMap::new();
                        for (off, v) in &st.stack_int {
                            if lp.entry.stack_int.contains_key(off) {
                                continue;
                            }
                            let name = stack_name(*off);
                            match v {
                                IV::Int(k) => {
                                    out.push(S::Line(format!("{name} = {}", lit(*k as f64))))
                                }
                                IV::Var(x) if *x != name => {
                                    out.push(S::Line(format!("{name} = {x}")))
                                }
                                IV::Var(_) => {}
                                _ => continue,
                            }
                            self.stack_vars.insert(name.clone());
                            kept.insert(*off, IV::Var(name));
                        }
                        let lp = loops.last_mut().ok_or("loop")?;
                        lp.exit_stack = Some(match lp.exit_stack.take() {
                            None => kept,
                            Some(prev) => prev
                                .into_iter()
                                .filter(|(k, v)| kept.get(k) == Some(v))
                                .collect(),
                        });
                    }
                    let lp = loops.last().ok_or("loop")?;
                    if let Some(k) = exit {
                        if lp.exits.len() > 1 {
                            out.push(S::Line(format!("lx{} = {}", lp.header, lit(k as f64))));
                            self.stack_vars.insert(format!("lx{}", lp.header));
                        }
                        out.push(S::Line("break".into()));
                    } else {
                        out.push(S::Line("continue".into()));
                    }
                    return Ok((out, true));
                }
            }
            if node == stop && !body_start {
                return Ok((out, false));
            }
            if node == EXIT {
                return Ok((out, true));
            }
            steps += 1;
            if steps > 50_000 || (path.contains(&node) && !body_start) {
                return Err("unstructured loop".into());
            }
            // Entering a loop.
            if !body_start && let Some(exits) = self.cfg.loops.get(&node).cloned() {
                let exits = exits?;
                let saved = (st.clone(), out.len());
                let mut tries = 0;
                let mut exit_depths: Vec<Option<usize>> = Vec::new();
                loop {
                    tries += 1;
                    let entry = self.loop_entry(node, st, &mut out);
                    loops.push(LoopCtx {
                        header: node,
                        exits: exits.clone(),
                        entry: entry.clone(),
                        exit_stack: None,
                        exit_depths: vec![None; exits.len()],
                    });
                    let mut body_st = entry.clone();
                    let r = self.region(node, usize::MAX, &mut body_st, path, loops, true);
                    let lp = loops.pop();
                    match r {
                        Ok((body, _)) => {
                            out.push(S::Loop(body));
                            *st = entry;
                            if let Some(l) = lp {
                                if let Some(kept) = l.exit_stack {
                                    st.stack_int.extend(kept);
                                }
                                exit_depths = l.exit_depths;
                            }
                            break;
                        }
                        Err(e) if e == LOOP_RETRY && tries < 16 => {
                            *st = saved.0.clone();
                            out.truncate(saved.1);
                        }
                        Err(e) => return Err(e),
                    }
                }
                if exits.len() == 1 {
                    if let Some(Some(d)) = exit_depths.first() {
                        st.depth = *d;
                    }
                    node = exits[0];
                    continue;
                }
                // Several exits: continue on each one up to where they meet.
                let join = self.cfg.ipdom[node];
                let header = node;
                let (stmts, term) =
                    self.exit_chain(header, &exits, &exit_depths, 0, join, st, path, loops)?;
                out.extend(stmts);
                if term {
                    return Ok((out, true));
                }
                node = join;
                continue;
            }
            body_start = false;
            let addr = self.cfg.nodes[node].addr;
            let i = *self.ins.get(&addr).ok_or("missing instruction")?;
            let succ = self.cfg.succ[node].clone();
            match i.flow_control() {
                FlowControl::ConditionalBranch => {
                    let taken = self.jcc_outcome(&i, st)?;
                    let join = self.cfg.ipdom[node];
                    match taken {
                        Cond::Always => node = succ[0],
                        Cond::Never => node = succ[1],
                        Cond::Expr(c) => {
                            path.push(node);
                            let mut st_t = st.clone();
                            let mut st_f = st.clone();
                            let (mut arm_t, term_t) =
                                self.region(succ[0], join, &mut st_t, path, loops, false)?;
                            let (mut arm_f, term_f) =
                                self.region(succ[1], join, &mut st_f, path, loops, false)?;
                            path.pop();
                            match (term_t, term_f) {
                                (true, true) => {
                                    out.push(S::If(c, arm_t, arm_f));
                                    return Ok((out, true));
                                }
                                (true, false) => *st = st_f,
                                (false, true) => *st = st_t,
                                (false, false) => {
                                    *st = self.merge(&st_t, &st_f, &mut arm_t, &mut arm_f)?
                                }
                            }
                            out.push(S::If(c, arm_t, arm_f));
                            node = join;
                        }
                    }
                    continue;
                }
                FlowControl::Call => {
                    let esp = self.esp(st)? - 4;
                    st.stack_int.insert(esp, IV::Int(i.next_ip32() as i64));
                    st.regs[4] = IV::Ptr(Region::Stack, esp);
                }
                FlowControl::Return => {
                    let esp = self.esp(st)?;
                    let extra = if i.op_count() > 0 {
                        i.immediate16() as i64
                    } else {
                        0
                    };
                    st.regs[4] = IV::Ptr(Region::Stack, esp + 4 + extra);
                }
                FlowControl::UnconditionalBranch => {}
                _ => self
                    .exec(&i, st, &mut out)
                    .map_err(|e| format!("{e} at {}", fmt_ins(&i)))?,
            }
            node = succ.first().copied().unwrap_or(EXIT);
        }
    }

    /// The code after a loop with several exits: `if lx == 0 { exit 0 } else if …`, each up to
    /// `join`. On return `st` is the merged state after the join.
    #[allow(clippy::too_many_arguments)]
    fn exit_chain(
        &mut self,
        header: usize,
        exits: &[usize],
        depths: &[Option<usize>],
        k: usize,
        join: usize,
        st: &mut State,
        path: &mut Vec<usize>,
        loops: &mut Vec<LoopCtx>,
    ) -> Res<(Vec<S>, bool)> {
        let entry = st.clone();
        let mut sa = entry.clone();
        if let Some(Some(d)) = depths.get(k) {
            sa.depth = *d;
        }
        let (mut a, ta) = self.region(exits[k], join, &mut sa, path, loops, false)?;
        if k + 1 == exits.len() {
            *st = sa;
            return Ok((a, ta));
        }
        let mut sb = entry;
        let (mut b, tb) =
            self.exit_chain(header, exits, depths, k + 1, join, &mut sb, path, loops)?;
        let cond = format!("lx{header} == {}", lit(k as f64));
        let term = match (ta, tb) {
            (true, true) => true,
            (true, false) => {
                *st = sb;
                false
            }
            (false, true) => {
                *st = sa;
                false
            }
            (false, false) => {
                *st = self.merge(&sa, &sb, &mut a, &mut b)?;
                false
            }
        };
        Ok((vec![S::If(cond, a, b)], term))
    }

    /// Key of a register (0..8) or stack slot (offset + 1000) in `loop_vars`.
    fn loop_key_reg(r: usize) -> i64 {
        r as i64
    }

    fn loop_key_stack(off: i64) -> i64 {
        off + 100_000
    }

    /// The canonical state at a loop entry: values that change inside the loop live in
    /// variables (`r_<reg>`, `m<offset>`); flags and xmm constants are forgotten.
    fn loop_entry(&mut self, header: usize, st: &State, out: &mut Vec<S>) -> State {
        let vars = self.loop_vars.get(&header).cloned().unwrap_or_default();
        let mut e = st.clone();
        #[allow(clippy::needless_range_loop)]
        for r in 0..8 {
            if !vars.contains(&Self::loop_key_reg(r)) {
                continue;
            }
            let name = format!("r_{}", REG_NAMES[r]);
            match &st.regs[r] {
                IV::Int(k) => out.push(S::Line(format!("{name} = {}", lit(*k as f64)))),
                IV::Var(v) if *v != name => out.push(S::Line(format!("{name} = {v}"))),
                _ => {}
            }
            e.regs[r] = IV::Var(name);
            e.ranges[r] = None;
        }
        for (off, v) in st.stack_int.clone() {
            if !vars.contains(&Self::loop_key_stack(off)) {
                continue;
            }
            let name = self.stack_var(&stack_name(off));
            match &v {
                IV::Int(k) => out.push(S::Line(format!("{name} = {}", lit(*k as f64)))),
                IV::Var(x) if *x != name => out.push(S::Line(format!("{name} = {x}"))),
                _ => {}
            }
            e.stack_int.insert(off, IV::Var(name));
        }
        for r in e.regs.iter_mut() {
            if matches!(r, IV::Out(..)) {
                *r = IV::Undef;
            }
        }
        e.flags = Flags::None;
        e.xmm_known = [[None; 2]; 8];
        e
    }

    /// Brings the state at a `break` / `continue` back to the loop's entry state.
    fn loop_fixup(
        &mut self,
        header: usize,
        entry: &State,
        st: &State,
        out: &mut Vec<S>,
        is_break: bool,
    ) -> Res<()> {
        // Only `continue` must restore the depth; exits keep what they leave on the stack.
        if !is_break && entry.depth != st.depth {
            return Err(format!(
                "x87 stack depth changes in a loop ({} / {})",
                entry.depth, st.depth
            ));
        }
        let mut need = Vec::new();
        #[allow(clippy::needless_range_loop)]
        for r in 0..8 {
            if entry.regs[r] == st.regs[r] || matches!(entry.regs[r], IV::Undef) {
                continue;
            }
            match (&entry.regs[r], &st.regs[r]) {
                (IV::Var(name), IV::Int(k)) => {
                    out.push(S::Line(format!("{name} = {}", lit(*k as f64))))
                }
                (IV::Var(name), IV::Var(v)) => out.push(S::Line(format!("{name} = {v}"))),
                (IV::Int(_) | IV::Var(_), IV::Int(_) | IV::Var(_) | IV::Undef) => {
                    need.push(Self::loop_key_reg(r))
                }
                (IV::Ptr(..), _) | (_, IV::Ptr(..)) if r != 0 => {
                    return Err(format!("pointer {} changes in a loop", REG_NAMES[r]));
                }
                _ => {}
            }
        }
        for (off, v) in &entry.stack_int {
            let cur = st.stack_int.get(off);
            if cur == Some(v) {
                continue;
            }
            match (v, cur) {
                (IV::Var(name), Some(IV::Int(k))) => {
                    out.push(S::Line(format!("{name} = {}", lit(*k as f64))))
                }
                (IV::Var(name), Some(IV::Var(x))) => out.push(S::Line(format!("{name} = {x}"))),
                (IV::Int(_) | IV::Var(_), _) => need.push(Self::loop_key_stack(*off)),
                _ => {}
            }
        }
        if !need.is_empty() {
            let set = self.loop_vars.entry(header).or_default();
            let before = set.len();
            set.extend(need);
            if set.len() > before {
                return Err(LOOP_RETRY.into());
            }
            return Err("loop state cannot be made consistent".into());
        }
        Ok(())
    }

    fn merge(
        &mut self,
        a: &State,
        b: &State,
        arm_a: &mut Vec<S>,
        arm_b: &mut Vec<S>,
    ) -> Res<State> {
        // Different x87 depths: the shallower path (typically an invalid option value) gets
        // zeros where the other path left values. Paths that leave values on top of a
        // non-empty stack are only accepted for formulas checked against the machine code for
        // every valid option (the shallower path is then the one for invalid mode numbers).
        let (mut a, mut b) = (a.clone(), b.clone());
        let (da, db) = (a.depth, b.depth);
        if da != db && da.min(db) != 0 && !DEPTH_PAD_CHECKED.contains(&self.m.name.as_str()) {
            return Err(format!(
                "x87 stack depth differs after a branch ({da} / {db})"
            ));
        }
        for (s, arm, other) in [(&mut a, &mut *arm_a, db), (&mut b, &mut *arm_b, da)] {
            while s.depth < other && s.depth < 8 {
                arm.push(S::Line(format!("f{} = 0.0", s.depth)));
                s.depth += 1;
            }
        }
        let (a, b) = (&a, &b);
        let mut m = a.clone();
        #[allow(clippy::needless_range_loop)]
        for r in 0..8 {
            if a.regs[r] == b.regs[r] {
                continue;
            }
            let name = format!("r_{}", REG_NAMES[r]);
            let to_expr = |v: &IV| -> Option<String> {
                match v {
                    IV::Int(k) => Some(lit(*k as f64)),
                    IV::Var(s) => Some(s.clone()),
                    IV::Undef => Some("0.0".into()),
                    // A value per compare outcome becomes data: a selection on the compare.
                    IV::Out(o, src) => {
                        let (a, b) = if *src == 0 {
                            ("fc_a".to_string(), "fc_b".to_string())
                        } else {
                            (format!("sv{src}"), "0.0".to_string())
                        };
                        Some(format!(
                            "sel({a} < {b}, {}, sel({a} == {b}, {}, {}))",
                            lit(o[1] as f64),
                            lit(o[2] as f64),
                            lit(o[0] as f64)
                        ))
                    }
                    _ => None,
                }
            };
            match (to_expr(&a.regs[r]), to_expr(&b.regs[r])) {
                (Some(ea), Some(eb)) => {
                    if ea != name {
                        arm_a.push(S::Line(format!("{name} = {ea}")));
                    }
                    if eb != name {
                        arm_b.push(S::Line(format!("{name} = {eb}")));
                    }
                    m.regs[r] = IV::Var(name);
                }
                _ => {
                    if r == 0 {
                        // eax often holds a status word copy; an unusable value is fine if unused.
                        m.regs[r] = IV::Undef;
                    } else {
                        return Err(format!("register {} differs after a branch", REG_NAMES[r]));
                    }
                }
            }
        }
        let keys: HashSet<i64> = a
            .stack_int
            .keys()
            .chain(b.stack_int.keys())
            .copied()
            .collect();
        for k in keys {
            let (va, vb) = (a.stack_int.get(&k), b.stack_int.get(&k));
            if va == vb {
                continue;
            }
            // An integer kept in stack memory (e.g. a counter) with different values in the two
            // arms becomes a variable, like a register.
            let data = |v: Option<&IV>| match v {
                Some(IV::Int(x)) => Some(lit(*x as f64)),
                Some(IV::Var(s)) => Some(s.clone()),
                _ => None,
            };
            match (data(va), data(vb)) {
                (Some(ea), Some(eb)) => {
                    let name = self.stack_var(&stack_name(k));
                    self.int_stack_vars.insert(name.clone());
                    if ea != name {
                        arm_a.push(S::Line(format!("{name} = {ea}")));
                    }
                    if eb != name {
                        arm_b.push(S::Line(format!("{name} = {eb}")));
                    }
                    m.stack_int.insert(k, IV::Var(name));
                }
                _ => {
                    m.stack_int.remove(&k);
                }
            }
        }
        for x in 0..8 {
            for l in 0..2 {
                if a.xmm_known[x][l] != b.xmm_known[x][l] {
                    m.xmm_known[x][l] = None;
                }
            }
        }
        if a.flags != b.flags {
            m.flags = Flags::None;
        }
        for r in 0..8 {
            // A plain integer is a set of one value.
            let set = |s: &State| match &s.regs[r] {
                IV::Int(k) => Some(vec![*k]),
                _ => s.ranges[r].clone(),
            };
            let (ra, rb) = (set(a), set(b));
            if a.regs[r] != b.regs[r] || a.ranges[r] != b.ranges[r] {
                m.ranges[r] = match (&ra, &rb) {
                    // A register set to different known values in the two arms (merged into a
                    // variable): it can hold either.
                    (Some(x), Some(y)) => {
                        let mut u: Vec<i64> = x.iter().chain(y.iter()).copied().collect();
                        u.sort_unstable();
                        u.dedup();
                        (u.len() <= 16).then_some(u)
                    }
                    _ => None,
                };
            }
        }
        Ok(m)
    }

    fn esp(&self, st: &State) -> Res<i64> {
        match &st.regs[4] {
            IV::Ptr(Region::Stack, o) => Ok(*o),
            _ => Err("esp is not a known stack pointer".into()),
        }
    }

    fn st(&self, st: &State, i: usize) -> Res<String> {
        if i >= st.depth {
            return Err(format!(
                "x87 stack underflow (st({i}) with depth {})",
                st.depth
            ));
        }
        Ok(format!("f{}", st.depth - 1 - i))
    }

    fn push(&self, st: &mut State, val: String, out: &mut Vec<S>) -> Res<()> {
        if st.depth >= 8 {
            return Err("x87 stack overflow".into());
        }
        st.depth += 1;
        out.push(S::Line(format!("f{} = {val}", st.depth - 1)));
        Ok(())
    }

    fn pop(&self, st: &mut State) -> Res<()> {
        if st.depth == 0 {
            return Err("x87 stack underflow".into());
        }
        st.depth -= 1;
        Ok(())
    }

    /// Address of memory operand `ins`: region and byte offset.
    /// Base register, index register and scale of a memory operand. With scale 1 the roles
    /// are swapped when only the index register holds a pointer (`[eax+esi-78h]`).
    fn mem_regs(ins: &Instruction, st: &State) -> (Register, Register, i64) {
        let (b, i, sc) = (
            ins.memory_base(),
            ins.memory_index(),
            ins.memory_index_scale() as i64,
        );
        if sc == 1
            && let (Some(bi), Some(ii)) = (reg_index(b), reg_index(i))
            && !matches!(st.regs[bi], IV::Ptr(..))
            && matches!(st.regs[ii], IV::Ptr(..))
        {
            return (i, b, 1);
        }
        (b, i, sc)
    }

    fn address(&self, ins: &Instruction, st: &State) -> Res<(Region, i64)> {
        let disp = ins.memory_displacement32() as i32 as i64;
        let (base, index, scale) = Self::mem_regs(ins, st);
        if base == Register::None {
            return Err("absolute memory address".into());
        }
        let bi = reg_index(base).ok_or("unsupported base register")?;
        let (reg, mut off) = match &st.regs[bi] {
            IV::Ptr(r, o) => (r.clone(), *o),
            other => {
                return Err(format!(
                    "memory access through {} which is not a pointer ({other:?})",
                    REG_NAMES[bi]
                ));
            }
        };
        if index != Register::None {
            let ii = reg_index(index).ok_or("unsupported index register")?;
            match &st.regs[ii] {
                IV::Int(k) => off += k * scale,
                _ => return Err("memory index depends on data (table lookup)".into()),
            }
        }
        off += disp;
        Ok((reg, off))
    }

    fn rec_field(&self, off: i64, write: bool) -> Res<&'static str> {
        if write && matches!(off, 0 | 8 | 16) {
            return Err("formula writes the start position C".into());
        }
        super::record_field(off, self.m.is_4d())
            .ok_or_else(|| format!("unsupported iteration record field at offset {off}"))
    }

    /// Reads memory of `size` bytes as `kind` ("f" float, "i" integer, "x" 128-bit).
    fn read(
        &mut self,
        ins: &Instruction,
        st: &mut State,
        size: MemorySize,
        out: &mut Vec<S>,
    ) -> Res<Mem> {
        // Table read with a small data index (e.g. an option masked with `and eax, 3`): a
        // selection over the possible entries.
        let (mbase, mindex, mscale) = Self::mem_regs(ins, st);
        if mindex != Register::None
            && let Some(ii) = reg_index(mindex)
            && let (IV::Var(idx), Some(values)) = (st.regs[ii].clone(), st.ranges[ii].clone())
        {
            let bi = reg_index(mbase).ok_or("base register")?;
            let IV::Ptr(region, base) = st.regs[bi].clone() else {
                return Err("table base is not a pointer".into());
            };
            let disp = ins.memory_displacement32() as i32 as i64;
            // Per value of the index: the lanes read there (one for a float, two for 128 bits).
            let mut vals: Vec<(i64, Vec<String>)> = Vec::new();
            let mut wide = false;
            for k in &values {
                match self.read_at(region.clone(), base + disp + k * mscale, size, st, out)? {
                    Mem::F(s) => vals.push((*k, vec![s])),
                    Mem::X([a, b], [None, None]) => {
                        wide = true;
                        vals.push((*k, vec![a, b]));
                    }
                    _ => return Err("table read of integers".into()),
                }
            }
            let lanes = if wide { 2 } else { 1 };
            let mut chain: Vec<String> = vals
                .pop()
                .map(|v| v.1)
                .unwrap_or_else(|| vec!["0.0".into(); lanes]);
            for (k, v) in vals.into_iter().rev() {
                if v.len() != lanes {
                    return Err("table read of mixed sizes".into());
                }
                chain = (0..lanes)
                    .map(|l| format!("sel({idx} == {}, {}, {})", lit(k as f64), v[l], chain[l]))
                    .collect();
            }
            return Ok(if wide {
                Mem::X([chain[0].clone(), chain[1].clone()], [None, None])
            } else {
                Mem::F(chain.remove(0))
            });
        }
        let (region, off) = self.address(ins, st)?;
        self.read_at(region, off, size, st, out)
    }

    fn read_at(
        &mut self,
        region: Region,
        off: i64,
        size: MemorySize,
        st: &mut State,
        out: &mut Vec<S>,
    ) -> Res<Mem> {
        // Integer reads of the bytes of a double: the code tests or copies its sign bit.
        if let Some(n) = int_bytes(size)
            && let Some((var, pos, f32_slot)) = self.double_at(&region, off, n, st)
        {
            return Ok(Mem::I(self.sign_view(st, var, pos, n, f32_slot, out)));
        }
        match region {
            Region::Rec => match (off, size) {
                (48, MemorySize::UInt32 | MemorySize::Int32 | MemorySize::DwordOffset) => {
                    Ok(Mem::I(IV::Ptr(Region::PVar, 0)))
                }
                // RStopD (dIFS: the surface threshold) is not kept per point: reads give 0.
                (-40, MemorySize::Float64) => Ok(Mem::F("0.0".into())),
                (64, s) if int_bytes(s).is_some() => Ok(Mem::I(IV::Var("i".into()))),
                (208, s) if int_bytes(s).is_some() => Ok(Mem::I(IV::Var("a1".into()))),
                // DoJulia: 1 in Julia mode.
                (152, s) if int_bytes(s).is_some() => Ok(Mem::I(IV::Var("julia".into()))),
                (_, MemorySize::Float64 | MemorySize::UInt64 | MemorySize::Int64) => {
                    Ok(Mem::F(self.rec_field(off, false)?.into()))
                }
                (
                    _,
                    MemorySize::Packed128_Float64
                    | MemorySize::UInt128
                    | MemorySize::Packed128_UInt64
                    | MemorySize::Packed128_Float32
                    | MemorySize::Packed128_Int32
                    | MemorySize::Packed128_UInt32,
                ) => Ok(Mem::X(
                    [
                        self.rec_field(off, false)?.into(),
                        self.rec_field(off + 8, false)?.into(),
                    ],
                    [None, None],
                )),
                _ => Err(format!(
                    "unsupported read of record offset {off} ({size:?})"
                )),
            },
            Region::Stack => {
                let name = stack_name(off);
                match size {
                    s if int_bytes(s).is_some() => Ok(Mem::I(
                        st.stack_int
                            .get(&off)
                            .cloned()
                            .unwrap_or(IV::Var(self.stack_var(&name))),
                    )),
                    MemorySize::Packed128_Float64
                    | MemorySize::UInt128
                    | MemorySize::Packed128_UInt64 => {
                        let hi = stack_name(off + 8);
                        Ok(Mem::X(
                            [self.stack_var(&name), self.stack_var(&hi)],
                            [None, None],
                        ))
                    }
                    _ => Ok(Mem::F(self.stack_var(&name))),
                }
            }
            Region::PVar => {
                if off < 0 {
                    let slot = self.layout.iter().find(|s| s.offset == off).cloned();
                    let Some(slot) = slot else {
                        return Err(format!(
                            "read of parameter memory at {off} matches no option"
                        ));
                    };
                    if slot.expr.is_none() {
                        return Err(format!(
                            "parameter memory at {off} holds an unsupported value"
                        ));
                    }
                    let name = format!("k{}", -off);
                    self.used_slots.insert(off, name.clone());
                    match (slot.kind, size) {
                        (SlotKind::I32, s) if int_bytes(s).is_some() => Ok(Mem::I(IV::Var(name))),
                        (SlotKind::I32, _) => Err("integer parameter read as float".into()),
                        (SlotKind::F64, MemorySize::Packed128_Float64 | MemorySize::UInt128) => {
                            let next = self
                                .layout
                                .iter()
                                .find(|s| s.offset == off + 8 && s.kind == SlotKind::F64)
                                .cloned();
                            let Some(n2) = next else {
                                return Err("128-bit parameter read".into());
                            };
                            let name2 = format!("k{}", -(off + 8));
                            let _ = n2;
                            self.used_slots.insert(off + 8, name2.clone());
                            Ok(Mem::X([name, name2], [None, None]))
                        }
                        (_, s) if is_int32(s) => Err("float parameter read as integer".into()),
                        _ => Ok(Mem::F(name)),
                    }
                } else {
                    let c = &self.m.constants;
                    let get = |o: i64, n: usize| -> Option<Vec<u8>> {
                        let o = usize::try_from(o).ok()?;
                        Some((0..n).map(|k| c.get(o + k).copied().unwrap_or(0)).collect())
                    };
                    let b = get(off, 16).ok_or("negative constant offset")?;
                    let u64at =
                        |k: usize| u64::from_le_bytes(b[k..k + 8].try_into().unwrap_or([0; 8]));
                    match size {
                        MemorySize::Float64 => Ok(Mem::F(lit(f64::from_bits(u64at(0))))),
                        MemorySize::Float32 => {
                            Ok(Mem::F(lit(
                                f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64
                            )))
                        }
                        MemorySize::Float80 => Err("80-bit constant".into()),
                        s if is_int32(s) => {
                            Ok(Mem::I(IV::Int(
                                i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as i64,
                            )))
                        }
                        MemorySize::Int16 | MemorySize::UInt16 => {
                            Ok(Mem::I(IV::Int(i16::from_le_bytes([b[0], b[1]]) as i64)))
                        }
                        MemorySize::Int64 | MemorySize::UInt64 => {
                            Ok(Mem::F(lit(u64at(0) as i64 as f64)))
                        }
                        _ => {
                            let (l, h) = (u64at(0), u64at(8));
                            Ok(Mem::X(
                                [lit(f64::from_bits(l)), lit(f64::from_bits(h))],
                                [Some(l), Some(h)],
                            ))
                        }
                    }
                }
            }
        }
    }

    /// The double variable that holds byte `off` (for `n`-byte integer reads), with the byte
    /// position inside it; the bool tells a 32-bit float parameter.
    fn double_at(
        &mut self,
        region: &Region,
        off: i64,
        n: usize,
        st: &State,
    ) -> Option<(String, i64, bool)> {
        match region {
            Region::Rec => {
                if matches!(off, 48..=55 | 64..=79 | 152..=159 | 208..=215) {
                    return None;
                }
                let base = off.div_euclid(8) * 8;
                if off + n as i64 > base + 8 {
                    return None;
                }
                super::record_field(base, self.m.is_4d())
                    .map(|f| (f.to_string(), off - base, false))
            }
            Region::Stack => {
                if st.stack_int.contains_key(&off) {
                    return None;
                }
                (0..8).find_map(|k| {
                    let name = stack_name(off - k);
                    (self.stack_vars.contains(&name)
                        && !self.int_stack_vars.contains(&name)
                        && k + n as i64 <= 8)
                        .then_some((name, k, false))
                })
            }
            Region::PVar if off < 0 => {
                let slot = self.layout.iter().find(|s| {
                    s.offset <= off && off < s.offset + if s.kind == SlotKind::F64 { 8 } else { 4 }
                })?;
                if slot.kind == SlotKind::I32 || slot.expr.is_none() {
                    return None;
                }
                let name = format!("k{}", -slot.offset);
                self.used_slots.insert(slot.offset, name.clone());
                Some((name, off - slot.offset, slot.kind == SlotKind::F32))
            }
            _ => None,
        }
    }

    /// Bits of a double per compare outcome of `v` against 0 (greater, less, equal, NaN),
    /// standing in for the unknown magnitude.
    fn view_bits(f32_slot: bool) -> [u64; OUTCOMES] {
        if f32_slot {
            [
                1.0f32.to_bits() as u64,
                (-1.0f32).to_bits() as u64,
                0,
                f32::NAN.to_bits() as u64,
            ]
        } else {
            [1.0f64.to_bits(), (-1.0f64).to_bits(), 0, f64::NAN.to_bits()]
        }
    }

    /// An integer view of `n` bytes at `pos` of the double `var`: its value depends on the sign
    /// of `var` (snapshot `sv<n>`, compared with 0).
    fn sign_view(
        &mut self,
        _st: &mut State,
        var: String,
        pos: i64,
        n: usize,
        f32_slot: bool,
        out: &mut Vec<S>,
    ) -> IV {
        self.views += 1;
        let id = self.views;
        let name = format!("sv{id}");
        self.stack_vars.insert(name.clone());
        self.view_vars.insert(id, var.clone());
        out.push(S::Line(format!("{name} = {var}")));
        let mask: u64 = if n >= 8 {
            u64::MAX
        } else {
            (1u64 << (8 * n)) - 1
        };
        IV::Out(
            Self::view_bits(f32_slot).map(|b| ((b >> (8 * pos)) & mask) as i64),
            id,
        )
    }

    /// Writes integer bytes into the double `var`: only sign changes are possible. `v` holds
    /// the new bytes per outcome of a sign test (of `var` itself or of another value).
    fn write_sign(
        &mut self,
        _st: &State,
        var: &str,
        pos: i64,
        n: usize,
        v: &IV,
        out: &mut Vec<S>,
    ) -> Res<()> {
        let (vals, src) = match v {
            IV::Out(o, c) if *c > 0 => (*o, *c),
            IV::Int(k) => ([*k; OUTCOMES], 0),
            _ => return Err("integer write into a double".into()),
        };
        // Bytes of another double: a copy done with integer moves (low half, then high half).
        if let Some(from) = self.view_vars.get(&src).cloned()
            && from != var
            && n == 4
        {
            if pos == 0 {
                self.half_copies.insert(var.to_string(), from);
                return Ok(());
            }
            if pos == 4 && self.half_copies.remove(var).as_deref() == Some(from.as_str()) {
                out.push(S::Line(format!("{var} = {from}")));
                return Ok(());
            }
            return Err("partial copy of a double".into());
        }
        // The written bytes keep the magnitude bits of a value with the sign of the outcome
        // (the views stand in with +-1.0): compare with those bits.
        let bits = Self::view_bits(false);
        let mask: u64 = if n >= 8 {
            u64::MAX
        } else {
            (1u64 << (8 * n)) - 1
        };
        const SIGN: u64 = 1 << 63;
        let mut signs = [false; 2];
        for k in 0..2 {
            let new = (bits[k] & !(mask << (8 * pos))) | (((vals[k] as u64) & mask) << (8 * pos));
            if new & !SIGN != bits[k] & !SIGN {
                return Err("integer write changes more than the sign of a double".into());
            }
            signs[k] = new & SIGN != 0;
        }
        let test = format!("sv{src} < 0.0");
        let line = match (signs[0], signs[1]) {
            (false, false) => format!("{var} = abs({var})"),
            (true, true) => format!("{var} = -abs({var})"),
            // The sign of the tested value.
            (false, true) => format!("{var} = sel({test}, -abs({var}), abs({var}))"),
            (true, false) => format!("{var} = sel({test}, abs({var}), -abs({var}))"),
        };
        out.push(S::Line(line));
        Ok(())
    }

    /// `and`/`or`/`xor` of `b` into the bytes at `pos` of the double `var`: the mask may only
    /// touch the sign bit.
    fn sign_rmw(
        &mut self,
        mn: Mnemonic,
        var: &str,
        pos: i64,
        n: usize,
        b: &IV,
        out: &mut Vec<S>,
    ) -> Res<()> {
        let (vals, src) = match b {
            IV::Out(o, c) => (*o, *c),
            IV::Int(k) => ([*k; OUTCOMES], 0),
            _ => return Err(format!("{mn:?} into a double with unknown data")),
        };
        let mask: u64 = if n >= 8 {
            u64::MAX
        } else {
            (1u64 << (8 * n)) - 1
        };
        // Position of the sign bit inside the operand (if it covers byte 7).
        if pos + n as i64 != 8 {
            return Err(format!("{mn:?} on low bytes of a double"));
        }
        let sign_bit: u64 = 1 << (8 * n - 1);
        let mut has = [false; 2];
        for k in 0..2 {
            let v = (vals[k] as u64) & mask;
            let rest = v & !sign_bit;
            let ok = match mn {
                Mnemonic::And => rest == mask & !sign_bit,
                _ => rest == 0,
            };
            if !ok {
                return Err(format!(
                    "{mn:?} into a double with a mask beyond the sign bit"
                ));
            }
            has[k] = v & sign_bit != 0;
        }
        let test = if src > 0 {
            format!("sv{src} < 0.0")
        } else {
            String::new()
        };
        // New value for "mask has the sign bit" (t) and "has not" (f).
        let (t, f) = match mn {
            Mnemonic::Xor => (format!("-{var}"), var.to_string()),
            Mnemonic::Or => (format!("-abs({var})"), var.to_string()),
            _ => (var.to_string(), format!("abs({var})")),
        };
        let e = match (has[0], has[1]) {
            (true, true) => t,
            (false, false) => f,
            _ if src == 0 => return Err("sign mask without a test".into()),
            (false, true) => format!("sel({test}, {t}, {f})"),
            (true, false) => format!("sel({test}, {f}, {t})"),
        };
        if e != var {
            out.push(S::Line(format!("{var} = {e}")));
        }
        Ok(())
    }

    /// `call [record+352]` (`PMapFunc`, spherical map lookup) or `call [record+356]`
    /// (`PMapFunc2`, direct x/y lookup): `eax` points to the input vector, `edx` holds the map
    /// number, `ecx` points to the three result doubles (channels blue, green, red).
    fn map_call(&mut self, ins: &Instruction, st: &mut State, out: &mut Vec<S>) -> Res<()> {
        if ins.op_kind(0) != OpKind::Memory {
            return Err("call to an unknown function".into());
        }
        let sphere = match self.address(ins, st)? {
            (Region::Rec, 352) => true,
            (Region::Rec, 356) => false,
            (r, o) => return Err(format!("call through {r:?}{o:+}")),
        };
        let IV::Ptr(in_region, in_off) = st.regs[0].clone() else {
            return Err("map lookup input is not a pointer".into());
        };
        let IV::Ptr(out_region, out_off) = st.regs[1].clone() else {
            return Err("map lookup result is not a pointer".into());
        };
        let n = self.iv_expr(&st.regs[2].clone())?;
        let mut args = Vec::new();
        for k in 0..if sphere { 3 } else { 2 } {
            match self.read_at(
                in_region.clone(),
                in_off + 8 * k,
                MemorySize::Float64,
                st,
                out,
            )? {
                Mem::F(e) => args.push(e),
                _ => return Err("map lookup input".into()),
            }
        }
        // Inputs first into temporaries: the result may overwrite them.
        let (func, a) = if sphere {
            ("mapsph", args.join(", "))
        } else {
            ("mapxy", args.join(", "))
        };
        let tmp: Vec<String> = (0..3).map(|c| format!("mp{c}")).collect();
        for (c, t) in tmp.iter().enumerate() {
            self.stack_vars.insert(t.clone());
            out.push(S::Line(format!(
                "{t} = {func}({n}, {a}, {})",
                lit(c as f64)
            )));
        }
        self.write_f_at(out_region, out_off, st, &tmp, out)?;
        // The function may change eax, ecx and edx (register convention).
        for r in [0, 1, 2] {
            st.regs[r] = IV::Undef;
            st.ranges[r] = None;
        }
        st.flags = Flags::None;
        Ok(())
    }

    /// `and`/`or`/`xor`/`test` of two small non-negative integer values (low 8 bits) as
    /// arithmetic on their bits; returns the variable with the result.
    fn bitwise_data(&mut self, mn: Mnemonic, ea: &str, eb: &str, out: &mut Vec<S>) -> String {
        for v in ["bwa", "bwb", "bwr", "bwx", "bwy"] {
            self.stack_vars.insert(v.to_string());
        }
        out.push(S::Line(format!("bwa = {ea}")));
        out.push(S::Line(format!("bwb = {eb}")));
        out.push(S::Line("bwr = 0.0".into()));
        for bit in 0..8 {
            out.push(S::Line("bwx = bwa - 2.0 * floor(bwa * 0.5)".into()));
            out.push(S::Line("bwy = bwb - 2.0 * floor(bwb * 0.5)".into()));
            let f = match mn {
                Mnemonic::Xor => "abs(bwx - bwy)",
                Mnemonic::Or => "max(bwx, bwy)",
                _ => "bwx * bwy",
            };
            out.push(S::Line(format!(
                "bwr = bwr + {f} * {}",
                lit((1u32 << bit) as f64)
            )));
            out.push(S::Line("bwa = floor(bwa * 0.5)".into()));
            out.push(S::Line("bwb = floor(bwb * 0.5)".into()));
        }
        "bwr".to_string()
    }

    fn stack_var(&mut self, name: &str) -> String {
        self.stack_vars.insert(name.to_string());
        name.to_string()
    }

    /// Writes a float (or 128-bit lanes) to memory.
    fn write_f(
        &mut self,
        ins: &Instruction,
        st: &mut State,
        lanes: &[String],
        out: &mut Vec<S>,
    ) -> Res<()> {
        // Table write with a data index of known values: one conditional write per value.
        let (mbase, mindex, scale) = Self::mem_regs(ins, st);
        if mindex != Register::None
            && let Some(ii) = reg_index(mindex)
            && let (IV::Var(idx), Some(values)) = (st.regs[ii].clone(), st.ranges[ii].clone())
        {
            let bi = reg_index(mbase).ok_or("base register")?;
            let IV::Ptr(region, base) = st.regs[bi].clone() else {
                return Err("table base is not a pointer".into());
            };
            let disp = ins.memory_displacement32() as i32 as i64;
            // Values first into temporaries: a lane may refer to a slot being written.
            let tmp: Vec<String> = lanes
                .iter()
                .enumerate()
                .map(|(k, _)| format!("tw{k}"))
                .collect();
            for (t, v) in tmp.iter().zip(lanes) {
                self.stack_vars.insert(t.clone());
                out.push(S::Line(format!("{t} = {v}")));
            }
            let mut chain: Vec<S> = Vec::new();
            for k in values.iter().rev() {
                let mut arm = Vec::new();
                self.write_f_at(region.clone(), base + disp + k * scale, st, &tmp, &mut arm)?;
                let cond = format!("{idx} == {}", lit(*k as f64));
                chain = vec![S::If(cond, arm, chain)];
            }
            out.extend(chain);
            return Ok(());
        }
        let (region, off) = self.address(ins, st)?;
        self.write_f_at(region, off, st, lanes, out)
    }

    fn write_f_at(
        &mut self,
        region: Region,
        off: i64,
        st: &mut State,
        lanes: &[String],
        out: &mut Vec<S>,
    ) -> Res<()> {
        for (k, v) in lanes.iter().enumerate() {
            let o = off + 8 * k as i64;
            match region {
                Region::Rec => {
                    let f = self.rec_field(o, true)?;
                    out.push(S::Line(format!("{f} = {v}")));
                }
                Region::Stack => {
                    let n = self.stack_var(&stack_name(o));
                    st.stack_int.remove(&o);
                    out.push(S::Line(format!("{n} = {v}")));
                }
                Region::PVar => return Err("write to parameter memory".into()),
            }
        }
        Ok(())
    }

    fn write_i(&mut self, ins: &Instruction, st: &mut State, v: IV, out: &mut Vec<S>) -> Res<()> {
        let (region, off) = self.address(ins, st)?;
        let n = match ins.op_kind(1) {
            OpKind::Register => match ins.op_register(1) {
                Register::AL
                | Register::AH
                | Register::BL
                | Register::BH
                | Register::CL
                | Register::CH
                | Register::DL
                | Register::DH => 1,
                Register::AX | Register::BX | Register::CX | Register::DX => 2,
                _ => 4,
            },
            _ => int_bytes(ins.memory_size()).unwrap_or(4),
        };
        if let Some((var, pos, f32_slot)) = self.double_at(&region, off, n, st) {
            if f32_slot {
                return Err("write to a parameter".into());
            }
            return self.write_sign(st, &var, pos, n, &v, out);
        }
        match region {
            Region::Stack => {
                st.stack_int.insert(off, v);
                Ok(())
            }
            Region::Rec if off == 208 || off == 64 => {
                if off == 64 {
                    return Err("formula writes the iteration counter".into());
                }
                let e = self.iv_expr(&v)?;
                out.push(S::Line(format!("a1 = {e}")));
                Ok(())
            }
            _ => Err(format!("integer write to {region:?}{off:+}")),
        }
    }

    fn iv_expr(&self, v: &IV) -> Res<String> {
        match v {
            IV::Int(k) => Ok(lit(*k as f64)),
            IV::Var(s) => Ok(s.clone()),
            _ => Err(format!("integer value {v:?} used as data")),
        }
    }

    /// Integer operand value (register, immediate or memory).
    fn ival(&mut self, ins: &Instruction, op: u32, st: &mut State, out: &mut Vec<S>) -> Res<IV> {
        match ins.op_kind(op) {
            OpKind::Register => {
                let r = ins.op_register(op);
                let idx = reg_index(r).ok_or_else(|| format!("unsupported register {r:?}"))?;
                let v = st.regs[idx].clone();
                Ok(match (r, v) {
                    (Register::AH | Register::BH | Register::CH | Register::DH, IV::Out(o, c)) => {
                        IV::Out(o.map(|x| (x >> 8) & 0xff), c)
                    }
                    (Register::AL | Register::BL | Register::CL | Register::DL, IV::Out(o, c)) => {
                        IV::Out(o.map(|x| x & 0xff), c)
                    }
                    (Register::AX | Register::BX | Register::CX | Register::DX, IV::Out(o, c)) => {
                        IV::Out(o.map(|x| x & 0xffff), c)
                    }
                    (
                        Register::AH | Register::BH | Register::CH | Register::DH,
                        IV::HiLo(_, o, c),
                    ) => IV::Out(o.map(|x| (x >> 8) & 0xff), c),
                    (
                        Register::AL | Register::BL | Register::CL | Register::DL,
                        IV::HiLo(_, o, c),
                    ) => IV::Out(o.map(|x| x & 0xff), c),
                    (
                        Register::AX | Register::BX | Register::CX | Register::DX,
                        IV::HiLo(_, o, c),
                    ) => IV::Out(o.map(|x| x & 0xffff), c),
                    (Register::AH | Register::BH | Register::CH | Register::DH, IV::Int(k)) => {
                        IV::Int((k >> 8) & 0xff)
                    }
                    (Register::AL | Register::BL | Register::CL | Register::DL, IV::Int(k)) => {
                        IV::Int(k & 0xff)
                    }
                    (_, v) => v,
                })
            }
            OpKind::Immediate8
            | OpKind::Immediate8to32
            | OpKind::Immediate32
            | OpKind::Immediate16
            | OpKind::Immediate8to16 => Ok(IV::Int(ins.immediate(op) as i64 as i32 as i64)),
            OpKind::Memory => match self.read(ins, st, ins.memory_size(), out)? {
                Mem::I(v) => Ok(v),
                _ => Err("float memory used as integer".into()),
            },
            k => Err(format!("unsupported operand kind {k:?}")),
        }
    }

    fn set_reg(&self, st: &mut State, r: Register, v: IV) -> Res<()> {
        let idx = reg_index(r).ok_or_else(|| format!("unsupported register {r:?}"))?;
        st.ranges[idx] = None;
        let full = matches!(
            r,
            Register::EAX
                | Register::ECX
                | Register::EDX
                | Register::EBX
                | Register::ESP
                | Register::EBP
                | Register::ESI
                | Register::EDI
        );
        if full {
            st.regs[idx] = v;
            return Ok(());
        }
        // Partial register writes: only on per-outcome / constant values.
        let old = st.regs[idx].clone();
        let combine = |o: i64, n: i64| -> i64 {
            match r {
                Register::AH | Register::BH | Register::CH | Register::DH => {
                    (o & !0xff00) | ((n & 0xff) << 8)
                }
                Register::AL | Register::BL | Register::CL | Register::DL => {
                    (o & !0xff) | (n & 0xff)
                }
                _ => (o & !0xffff) | (n & 0xffff),
            }
        };
        st.regs[idx] = match (old, v) {
            (IV::HiLo(v, o, _), IV::Out(n, c)) => {
                IV::HiLo(v, std::array::from_fn(|k| combine(o[k], n[k]) & 0xffff), c)
            }
            (IV::HiLo(v, o, c), IV::Int(n)) => IV::HiLo(v, o.map(|x| combine(x, n) & 0xffff), c),
            (IV::Out(o, c1), IV::Out(n, c2)) if c1 == c2 => {
                IV::Out(std::array::from_fn(|k| combine(o[k], n[k])), c1)
            }
            (IV::Out(o, c), IV::Int(n)) => IV::Out(o.map(|x| combine(x, n)), c),
            (IV::Int(o), IV::Out(n, c)) => IV::Out(n.map(|x| combine(o, x)), c),
            (IV::Int(o), IV::Int(n)) => IV::Int(combine(o, n)),
            // The other bits held a pointer or data: they are meaningless next to a status
            // word or a byte constant, so they read as 0.
            (_, IV::Out(n, c)) => IV::Out(n.map(|x| combine(0, x)), c),
            (_, IV::Int(n)) => IV::Int(combine(0, n)),
            // Small integer data loaded into a byte register (an integer option).
            (_, IV::Var(s)) => IV::Var(s),
            _ => IV::Undef,
        };
        Ok(())
    }

    /// Integer ALU on static / per-outcome values; sets the flags.
    fn alu(&mut self, ins: &Instruction, st: &mut State, out: &mut Vec<S>) -> Res<()> {
        let mn = ins.mnemonic();
        let bits: u32 = match ins.op_kind(0) {
            OpKind::Register => match ins.op_register(0) {
                Register::AL
                | Register::AH
                | Register::BL
                | Register::BH
                | Register::CL
                | Register::CH
                | Register::DL
                | Register::DH => 8,
                Register::AX
                | Register::BX
                | Register::CX
                | Register::DX
                | Register::SI
                | Register::DI
                | Register::SP
                | Register::BP => 16,
                _ => 32,
            },
            _ => match ins.memory_size() {
                MemorySize::UInt8 | MemorySize::Int8 => 8,
                MemorySize::UInt16 | MemorySize::Int16 => 16,
                _ => 32,
            },
        };
        // `shl r, 16` of data keeps it in the high half; `shr r, 16` brings it back.
        if ins.op_kind(0) == OpKind::Register
            && ins.op_count() > 1
            && matches!(ins.op_kind(1), OpKind::Immediate8)
            && ins.immediate(1) == 16
            && bits == 32
        {
            let idx = reg_index(ins.op_register(0)).ok_or("register")?;
            match (mn, st.regs[idx].clone()) {
                (Mnemonic::Shl, IV::Var(v)) => {
                    st.regs[idx] = IV::HiLo(v, [0; OUTCOMES], 0);
                    st.flags = Flags::None;
                    return Ok(());
                }
                (Mnemonic::Shr, IV::HiLo(v, _, _)) => {
                    let name = format!("r_{}", REG_NAMES[idx]);
                    if v != name {
                        out.push(S::Line(format!("{name} = {v}")));
                    }
                    st.regs[idx] = IV::Var(name.clone());
                    st.ranges[idx] = None;
                    st.flags = Flags::Data(name, None);
                    return Ok(());
                }
                _ => {}
            }
        }
        // Bit operations directly on the sign byte / high dword of a double in memory.
        if matches!(mn, Mnemonic::And | Mnemonic::Or | Mnemonic::Xor)
            && ins.op_kind(0) == OpKind::Memory
            && ins.op_kind(1) != OpKind::Memory
        {
            let (region, off) = self.address(ins, st)?;
            let n = match bits {
                8 => 1,
                16 => 2,
                _ => 4,
            };
            if let Some((var, pos, f32_slot)) = self.double_at(&region, off, n, st) {
                if f32_slot {
                    return Err("bit operation on a parameter".into());
                }
                let b = self.ival(ins, 1, st, out)?;
                return self.sign_rmw(mn, &var, pos, n, &b, out);
            }
        }
        let a = self.ival(ins, 0, st, out)?;
        let b = if matches!(
            mn,
            Mnemonic::Inc | Mnemonic::Dec | Mnemonic::Neg | Mnemonic::Not
        ) {
            IV::Int(match mn {
                Mnemonic::Inc | Mnemonic::Dec => 1,
                _ => 0,
            })
        } else if ins.op_count() > 1 {
            self.ival(ins, 1, st, out)?
        } else {
            IV::Int(1)
        };
        if mn == Mnemonic::Xor
            && ins.op_kind(0) == OpKind::Register
            && ins.op_kind(1) == OpKind::Register
            && ins.op_register(0) == ins.op_register(1)
        {
            self.set_reg(st, ins.op_register(0), IV::Int(0))?;
            st.flags = Flags::Out([ZF | PF; OUTCOMES], 0);
            return Ok(());
        }
        // Pointer arithmetic.
        if let IV::Ptr(r, o) = &a {
            let k = match &b {
                IV::Int(k) => *k,
                _ => return Err("pointer arithmetic with data".into()),
            };
            let nv = match mn {
                Mnemonic::Add => IV::Ptr(r.clone(), o + k),
                Mnemonic::Sub => IV::Ptr(r.clone(), o - k),
                Mnemonic::Inc => IV::Ptr(r.clone(), o + 1),
                Mnemonic::Dec => IV::Ptr(r.clone(), o - 1),
                // Stack alignment (`and esp, -16`): offsets are relative, the mask applies to them.
                Mnemonic::And if *r == Region::Stack => IV::Ptr(r.clone(), o & k),
                Mnemonic::Cmp | Mnemonic::Test => return Err("compare on a pointer".into()),
                _ => return Err(format!("{mn:?} on a pointer")),
            };
            if ins.op_kind(0) == OpKind::Register {
                self.set_reg(st, ins.op_register(0), nv)?;
            }
            st.flags = Flags::None;
            return Ok(());
        }
        // Data (variables): only compare/test produce conditions; add/sub/inc/dec compute.
        let is_data = |v: &IV| matches!(v, IV::Var(_));
        if is_data(&a) || is_data(&b) {
            let ea = self.iv_expr(&a)?;
            let eb = self.iv_expr(&b)?;
            match mn {
                Mnemonic::Cmp => st.flags = Flags::Cmp(ea, eb),
                Mnemonic::Test if ea == eb => st.flags = Flags::Cmp(ea, "0.0".into()),
                Mnemonic::Test
                | Mnemonic::And
                | Mnemonic::Shr
                | Mnemonic::Sar
                | Mnemonic::Shl
                | Mnemonic::Neg
                | Mnemonic::Not
                | Mnemonic::Or
                | Mnemonic::Xor => {
                    // Bit operations on integer data, as floor arithmetic on the (float) value.
                    let (k, two_data) = match &b {
                        IV::Int(k) => (*k, false),
                        _ if matches!(
                            mn,
                            Mnemonic::And | Mnemonic::Or | Mnemonic::Xor | Mnemonic::Test
                        ) =>
                        {
                            (0, true)
                        }
                        _ => return Err(format!("{mn:?} with two data operands")),
                    };
                    let v = &ea;
                    let res = match mn {
                        // Two integer variables (small non-negative values such as counters and
                        // option bits): bit by bit over the low 8 bits.
                        _ if two_data => self.bitwise_data(mn, &ea, &eb, out),
                        Mnemonic::Neg => format!("-{v}"),
                        Mnemonic::Not => format!("-{v} - 1.0"),
                        Mnemonic::Shr | Mnemonic::Sar => {
                            format!("floor({v} / {})", lit((1u64 << (k & 31)) as f64))
                        }
                        Mnemonic::Shl => format!("{v} * {}", lit((1u64 << (k & 31)) as f64)),
                        Mnemonic::And | Mnemonic::Test if k > 0 && (k & (k + 1)) == 0 => {
                            let m1 = lit((k + 1) as f64);
                            format!("({v} - {m1} * floor({v} / {m1}))")
                        }
                        Mnemonic::And | Mnemonic::Test if k > 0 && (k & (k - 1)) == 0 => {
                            let (p, p2) = (lit(k as f64), lit((2 * k) as f64));
                            format!("((floor({v} / {p}) - 2.0 * floor({v} / {p2})) * {p})")
                        }
                        Mnemonic::Or | Mnemonic::Xor if k == 0 => v.clone(),
                        _ => return Err(format!("{mn:?} {k:#x} on data")),
                    };
                    let never = "0.0 > 1.0".to_string();
                    let cf = match mn {
                        Mnemonic::Shr | Mnemonic::Sar if (k & 31) > 0 => {
                            let (lo, hi) = (
                                lit((1u64 << ((k & 31) - 1)) as f64),
                                lit((1u64 << (k & 31)) as f64),
                            );
                            Some(format!("floor({v} / {lo}) - 2.0 * floor({v} / {hi}) > 0.5"))
                        }
                        Mnemonic::Neg => Some(format!("{v} != 0.0")),
                        Mnemonic::Shl | Mnemonic::Not => None,
                        _ => Some(never.clone()),
                    };
                    // The carry depends on the old value: capture it before the register changes.
                    let cf = match cf {
                        Some(c) if c != never => {
                            out.push(S::Line(format!("cfl = sel({c}, 1.0, 0.0)")));
                            Some("cfl > 0.5".to_string())
                        }
                        c => c,
                    };
                    if mn == Mnemonic::Test {
                        st.flags = Flags::Data(res, cf);
                    } else {
                        if ins.op_kind(0) == OpKind::Memory {
                            // Integer in stack memory.
                            let (region, off) = self.address(ins, st)?;
                            if region != Region::Stack {
                                return Err(format!("{mn:?} on data in memory"));
                            }
                            let n = self.stack_var(&stack_name(off));
                            self.int_stack_vars.insert(n.clone());
                            out.push(S::Line(format!("{n} = {res}")));
                            st.stack_int.insert(off, IV::Var(n.clone()));
                            st.flags = Flags::Data(n, cf);
                            return Ok(());
                        }
                        let idx = reg_index(ins.op_register(0)).ok_or("register")?;
                        let name = format!("r_{}", REG_NAMES[idx]);
                        out.push(S::Line(format!("{name} = {res}")));
                        st.regs[idx] = IV::Var(name.clone());
                        st.ranges[idx] = match (&st.ranges[idx], mn) {
                            (Some(vs), Mnemonic::And) => Some(set_map(vs, |v| v & k)),
                            (Some(vs), Mnemonic::Shl) => Some(set_map(vs, |v| v << (k & 31))),
                            (Some(vs), Mnemonic::Shr | Mnemonic::Sar) => {
                                Some(set_map(vs, |v| v >> (k & 31)))
                            }
                            (Some(vs), Mnemonic::Neg) => Some(set_map(vs, |v| -v)),
                            (None, Mnemonic::And) if k > 0 && (k & (k + 1)) == 0 && k < 16 => {
                                Some((0..=k).collect())
                            }
                            _ => None,
                        };
                        st.flags = Flags::Data(name, cf);
                    }
                }
                Mnemonic::Add | Mnemonic::Sub | Mnemonic::Inc | Mnemonic::Dec => {
                    let op = if matches!(mn, Mnemonic::Add | Mnemonic::Inc) {
                        "+"
                    } else {
                        "-"
                    };
                    let res = format!("{ea} {op} {eb}");
                    // Carry: borrow of a subtraction (values are small non-negative integers).
                    let cf = (mn == Mnemonic::Sub).then(|| {
                        out.push(S::Line(format!("cfl = sel({ea} < {eb}, 1.0, 0.0)")));
                        "cfl > 0.5".to_string()
                    });
                    match ins.op_kind(0) {
                        OpKind::Register => {
                            let idx = reg_index(ins.op_register(0)).ok_or("register")?;
                            let name = format!("r_{}", REG_NAMES[idx]);
                            out.push(S::Line(format!("{name} = {res}")));
                            st.regs[idx] = IV::Var(name.clone());
                            // Range of the second operand (a register with a known value set).
                            let rb = (ins.op_count() > 1 && ins.op_kind(1) == OpKind::Register)
                                .then(|| reg_index(ins.op_register(1)))
                                .flatten()
                                .and_then(|r| st.ranges[r].clone());
                            st.ranges[idx] = match (&st.ranges[idx], &b, &a, rb) {
                                (Some(vs), IV::Int(k), _, _) => Some(set_map(vs, |v| {
                                    if matches!(mn, Mnemonic::Add | Mnemonic::Inc) {
                                        v + k
                                    } else {
                                        v - k
                                    }
                                })),
                                // Constant plus or minus a value set.
                                (_, _, IV::Int(k), Some(vs))
                                    if matches!(mn, Mnemonic::Add | Mnemonic::Sub) =>
                                {
                                    Some(set_map(&vs, |v| {
                                        if mn == Mnemonic::Add { k + v } else { k - v }
                                    }))
                                }
                                _ => None,
                            };
                            st.flags = Flags::Data(name, cf.clone());
                        }
                        OpKind::Memory => {
                            let (region, off) = self.address(ins, st)?;
                            if region == Region::Rec && off == 208 {
                                out.push(S::Line(format!("a1 = {res}")));
                                st.flags = Flags::Data("a1".into(), cf.clone());
                            } else if region == Region::Stack {
                                let n = self.stack_var(&stack_name(off));
                                self.int_stack_vars.insert(n.clone());
                                out.push(S::Line(format!("{n} = {res}")));
                                st.stack_int.insert(off, IV::Var(n.clone()));
                                st.flags = Flags::Data(n, cf.clone());
                            } else {
                                return Err("integer arithmetic on memory".into());
                            }
                        }
                        _ => return Err("operand".into()),
                    }
                }
                _ => return Err(format!("{mn:?} on data")),
            }
            return Ok(());
        }
        // Static and per-outcome values: compute concretely per outcome.
        let src_of = |v: &IV| {
            if let IV::Out(_, c) = v {
                Some(*c)
            } else {
                None
            }
        };
        let src = match (src_of(&a), src_of(&b)) {
            (Some(x), Some(y)) if x != y => {
                return Err(format!("{mn:?} combines two different compares"));
            }
            (Some(x), _) | (_, Some(x)) => x,
            _ => 0,
        };
        let av = match &a {
            IV::Int(k) => [*k; OUTCOMES],
            IV::Out(o, _) => *o,
            _ => [0; OUTCOMES],
        };
        let bv = match &b {
            IV::Int(k) => [*k; OUTCOMES],
            IV::Out(o, _) => *o,
            _ => return Err(format!("{mn:?} with an unknown operand")),
        };
        if matches!(a, IV::Undef) && !matches!(mn, Mnemonic::Xor) {
            return Err(format!("{mn:?} on an unknown value"));
        }
        let mask: i64 = if bits == 32 {
            0xffff_ffff
        } else {
            (1 << bits) - 1
        };
        let sign: i64 = 1 << (bits - 1);
        let mut res = [0i64; OUTCOMES];
        let mut fl = [0u32; OUTCOMES];
        let xor_self = mn == Mnemonic::Xor
            && ins.op_kind(0) == OpKind::Register
            && ins.op_kind(1) == OpKind::Register
            && ins.op_register(0) == ins.op_register(1);
        for k in 0..OUTCOMES {
            let (x, y) = (av[k] & mask, bv[k] & mask);
            let (r, cf, of) = match mn {
                Mnemonic::Add => {
                    let r = x + y;
                    (r, r > mask, false)
                }
                Mnemonic::Sub | Mnemonic::Cmp => {
                    (x - y, x < y, ((x ^ y) & (x ^ (x - y)) & sign) != 0)
                }
                Mnemonic::And | Mnemonic::Test => (x & y, false, false),
                Mnemonic::Or => (x | y, false, false),
                Mnemonic::Xor => (if xor_self { 0 } else { x ^ y }, false, false),
                Mnemonic::Shr => {
                    let n = (y & 31) as u32;
                    (
                        if n == 0 { x } else { x >> n },
                        n > 0 && (x >> (n - 1)) & 1 == 1,
                        false,
                    )
                }
                Mnemonic::Shl => {
                    let n = (y & 31) as u32;
                    (x << n, n > 0 && (x << (n - 1)) & sign != 0, false)
                }
                Mnemonic::Sar => {
                    let n = (y & 31) as u32;
                    let sx = if x & sign != 0 { x - (mask + 1) } else { x };
                    (sx >> n, n > 0 && (sx >> (n - 1)) & 1 == 1, false)
                }
                Mnemonic::Inc => (x + 1, false, false),
                Mnemonic::Dec => (x - 1, false, false),
                Mnemonic::Neg => (-x, x != 0, false),
                Mnemonic::Not => (!x, false, false),
                _ => return Err(format!("unsupported integer instruction {mn:?}")),
            };
            let rm = r & mask;
            let mut f = 0;
            if rm == 0 {
                f |= ZF;
            }
            if rm & sign != 0 {
                f |= SF;
            }
            if cf {
                f |= CF;
            }
            if of {
                f |= OF;
            }
            if (rm & 0xff).count_ones().is_multiple_of(2) {
                f |= PF;
            }
            res[k] = rm;
            fl[k] = f;
        }
        if mn != Mnemonic::Not {
            st.flags = Flags::Out(fl, src);
        }
        if !matches!(mn, Mnemonic::Cmp | Mnemonic::Test) {
            let v = if res.iter().all(|r| *r == res[0]) {
                IV::Int(res[0])
            } else {
                IV::Out(res, src)
            };
            match ins.op_kind(0) {
                OpKind::Register => self.set_reg(st, ins.op_register(0), v)?,
                OpKind::Memory => self.write_i(ins, st, v, out)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn jcc_outcome(&self, ins: &Instruction, st: &State) -> Res<Cond> {
        let mn = ins.mnemonic();
        let test = |f: u32| -> bool {
            let (cf, zf, sf, of, pf) = (
                f & CF != 0,
                f & ZF != 0,
                f & SF != 0,
                f & OF != 0,
                f & PF != 0,
            );
            match mn {
                Mnemonic::Jo => of,
                Mnemonic::Jno => !of,
                Mnemonic::Jb => cf,
                Mnemonic::Jae => !cf,
                Mnemonic::Je => zf,
                Mnemonic::Jne => !zf,
                Mnemonic::Jbe => cf || zf,
                Mnemonic::Ja => !cf && !zf,
                Mnemonic::Js => sf,
                Mnemonic::Jns => !sf,
                Mnemonic::Jp => pf,
                Mnemonic::Jnp => !pf,
                Mnemonic::Jl => sf != of,
                Mnemonic::Jge => sf == of,
                Mnemonic::Jle => zf || sf != of,
                Mnemonic::Jg => !zf && sf == of,
                _ => false,
            }
        };
        match &st.flags {
            Flags::Out(f, src) => {
                let (a, b) = if *src == 0 {
                    ("fc_a".to_string(), "fc_b".to_string())
                } else {
                    (format!("sv{src}"), "0.0".to_string())
                };
                let t: Vec<bool> = f.iter().map(|x| test(*x)).collect();
                // Ordered outcomes decide; unordered (NaN) follows "greater" for the condition.
                Ok(match (t[0], t[1], t[2]) {
                    (true, true, true) => Cond::Always,
                    (false, false, false) => Cond::Never,
                    (true, false, false) => Cond::Expr(format!("{a} > {b}")),
                    (false, true, false) => Cond::Expr(format!("{a} < {b}")),
                    (false, false, true) => Cond::Expr(format!("{a} == {b}")),
                    (true, true, false) => Cond::Expr(format!("{a} != {b}")),
                    (true, false, true) => Cond::Expr(format!("{a} >= {b}")),
                    (false, true, true) => Cond::Expr(format!("{a} <= {b}")),
                })
            }
            Flags::Cmp(a, b) => {
                let c = match mn {
                    Mnemonic::Je => "==",
                    Mnemonic::Jne => "!=",
                    Mnemonic::Jb | Mnemonic::Jl | Mnemonic::Js => "<",
                    Mnemonic::Jae | Mnemonic::Jge | Mnemonic::Jns => ">=",
                    Mnemonic::Jbe | Mnemonic::Jle => "<=",
                    Mnemonic::Ja | Mnemonic::Jg => ">",
                    _ => return Err(format!("{mn:?} after an integer compare")),
                };
                Ok(Cond::Expr(format!("{a} {c} {b}")))
            }
            Flags::Data(res, cf) => {
                let carry = || {
                    cf.clone().ok_or_else(|| {
                        format!("carry of an integer operation on data: {}", fmt_ins(ins))
                    })
                };
                Ok(Cond::Expr(match mn {
                    Mnemonic::Je => format!("{res} == 0.0"),
                    Mnemonic::Jne => format!("{res} != 0.0"),
                    Mnemonic::Js | Mnemonic::Jl => format!("{res} < 0.0"),
                    Mnemonic::Jns | Mnemonic::Jge => format!("{res} >= 0.0"),
                    Mnemonic::Jle => format!("{res} <= 0.0"),
                    Mnemonic::Jg => format!("{res} > 0.0"),
                    Mnemonic::Jb => carry()?,
                    Mnemonic::Jae => format!("!({})", carry()?),
                    Mnemonic::Jbe => format!("{} || {res} == 0.0", carry()?),
                    Mnemonic::Ja => format!("!({}) && {res} != 0.0", carry()?),
                    _ => return Err(format!("{mn:?} after an integer operation on data")),
                }))
            }
            Flags::None => Err(format!(
                "conditional jump without known flags: {}",
                fmt_ins(ins)
            )),
        }
    }

    /// Sets the flags of an FPU compare `a` vs `b` (also stores the operands for the condition).
    fn fcompare(&self, st: &mut State, a: String, b: String, eflags: bool, out: &mut Vec<S>) {
        out.push(S::Line(format!("fc_a = {a}")));
        out.push(S::Line(format!("fc_b = {b}")));

        if eflags {
            // fcomi: ZF PF CF
            st.flags = Flags::Out([0, CF, ZF, ZF | PF | CF], 0);
        } else {
            // Status word bits in ax after fnstsw: C0 = 0x100, C2 = 0x400, C3 = 0x4000.
            st.fpu_status = [0, 0x100, 0x4000, 0x4500];
        }
    }

    fn fval(
        &mut self,
        ins: &Instruction,
        op: u32,
        st: &mut State,
        out: &mut Vec<S>,
    ) -> Res<String> {
        match ins.op_kind(op) {
            OpKind::Register => {
                let r = ins.op_register(op);
                let i = (r as u32).wrapping_sub(Register::ST0 as u32) as usize;
                if i > 7 {
                    return Err(format!("unexpected register {r:?}"));
                }
                self.st(st, i)
            }
            OpKind::Memory => {
                let size = ins.memory_size();
                match self.read(ins, st, size, out)? {
                    Mem::F(s) => Ok(s),
                    Mem::I(v) => self.iv_expr(&v),
                    Mem::X(l, _) => Ok(l[0].clone()),
                }
            }
            k => Err(format!("unsupported x87 operand {k:?}")),
        }
    }

    fn st_index(r: Register) -> Option<usize> {
        let i = (r as u32).wrapping_sub(Register::ST0 as u32) as usize;
        (i < 8).then_some(i)
    }

    fn xmm_index(r: Register) -> Option<usize> {
        let i = (r as u32).wrapping_sub(Register::XMM0 as u32) as usize;
        (i < 8).then_some(i)
    }

    /// Lane expressions of an xmm/m128/m64 source operand.
    fn xsrc(
        &mut self,
        ins: &Instruction,
        op: u32,
        st: &mut State,
        out: &mut Vec<S>,
    ) -> Res<([String; 2], [Option<u64>; 2])> {
        match ins.op_kind(op) {
            OpKind::Register => {
                let x = Self::xmm_index(ins.op_register(op)).ok_or("expected an xmm register")?;
                Ok(([format!("x{x}l"), format!("x{x}h")], st.xmm_known[x]))
            }
            OpKind::Memory => match self.read(ins, st, ins.memory_size(), out)? {
                Mem::X(l, k) => Ok((l, k)),
                Mem::F(s) => Ok(([s, "0.0".into()], [None, None])),
                Mem::I(_) => Err("integer memory as xmm operand".into()),
            },
            k => Err(format!("unsupported SSE operand {k:?}")),
        }
    }

    fn exec(&mut self, ins: &Instruction, st: &mut State, out: &mut Vec<S>) -> Res<()> {
        use Mnemonic::*;
        let mn = ins.mnemonic();
        match mn {
            Nop | Fnop | Wait | Ffree | Ffreep | Fninit | Fnclex | Fldcw | Fnstcw | Emms | Cld => {
                Ok(())
            }
            Call => self.map_call(ins, st, out),
            // ---------------------------------------------------------------- integer
            Push => {
                let v = self.ival(ins, 0, st, out).unwrap_or(IV::Undef);
                let esp = self.esp(st)? - 4;
                st.stack_int.insert(esp, v);
                st.regs[4] = IV::Ptr(Region::Stack, esp);
                Ok(())
            }
            Pop => {
                let esp = self.esp(st)?;
                let v = st.stack_int.get(&esp).cloned().unwrap_or(IV::Undef);
                st.regs[4] = IV::Ptr(Region::Stack, esp + 4);
                match ins.op_kind(0) {
                    OpKind::Register => self.set_reg(st, ins.op_register(0), v),
                    _ => self.write_i(ins, st, v, out),
                }
            }
            Pushad => {
                let esp = self.esp(st)?;
                for (k, r) in [0usize, 1, 2, 3, 4, 5, 6, 7].iter().enumerate() {
                    st.stack_int
                        .insert(esp - 4 * (k as i64 + 1), st.regs[*r].clone());
                }
                st.regs[4] = IV::Ptr(Region::Stack, esp - 32);
                Ok(())
            }
            Popad => {
                let esp = self.esp(st)?;
                for (k, r) in [7usize, 6, 5, 4, 3, 2, 1, 0].iter().enumerate() {
                    if *r != 4 {
                        st.regs[*r] = st
                            .stack_int
                            .get(&(esp + 4 * k as i64))
                            .cloned()
                            .unwrap_or(IV::Undef);
                    }
                }
                st.regs[4] = IV::Ptr(Region::Stack, esp + 32);
                Ok(())
            }
            Mov => {
                if ins.op_kind(0) == OpKind::Register {
                    let v = self.ival(ins, 1, st, out)?;
                    let v = match v {
                        // Copy data into the destination register's own variable.
                        IV::Var(s)
                            if !s.starts_with("r_")
                                || reg_index(ins.op_register(0))
                                    .is_some_and(|i| s != format!("r_{}", REG_NAMES[i])) =>
                        {
                            let idx = reg_index(ins.op_register(0)).ok_or("register")?;
                            let name = format!("r_{}", REG_NAMES[idx]);
                            out.push(S::Line(format!("{name} = {s}")));
                            IV::Var(name)
                        }
                        v => v,
                    };
                    // Known value sets travel with register copies.
                    let src_range = if ins.op_kind(1) == OpKind::Register {
                        reg_index(ins.op_register(1)).and_then(|i| st.ranges[i].clone())
                    } else {
                        None
                    };
                    self.set_reg(st, ins.op_register(0), v)?;
                    if let Some(d) = reg_index(ins.op_register(0)) {
                        st.ranges[d] = src_range;
                    }
                    Ok(())
                } else {
                    let v = self.ival(ins, 1, st, out)?;
                    self.write_i(ins, st, v, out)
                }
            }
            Movzx | Movsx => {
                let v = self.ival(ins, 1, st, out)?;
                self.set_reg(st, ins.op_register(0), v)
            }
            Lea => {
                let (r, o) = self.address(ins, st)?;
                self.set_reg(st, ins.op_register(0), IV::Ptr(r, o))
            }
            Xchg => {
                let a = self.ival(ins, 0, st, out)?;
                let b = self.ival(ins, 1, st, out)?;
                if ins.op_kind(0) == OpKind::Register && ins.op_kind(1) == OpKind::Register {
                    self.set_reg(st, ins.op_register(0), b)?;
                    self.set_reg(st, ins.op_register(1), a)
                } else {
                    Err("xchg with memory".into())
                }
            }
            Add | Sub | And | Or | Xor | Cmp | Test | Shr | Shl | Sar | Inc | Dec | Neg | Not => {
                self.alu(ins, st, out)
            }
            Div if ins.op_kind(0) == OpKind::Register || ins.op_kind(0) == OpKind::Memory => {
                // Unsigned edx:eax / src with edx = 0: quotient to eax, remainder to edx.
                if st.regs[2] != IV::Int(0) {
                    return Err("div with a non-zero edx".into());
                }
                let a = self.iv_expr(&st.regs[0].clone())?;
                let d = self.ival(ins, 0, st, out)?;
                let d = self.iv_expr(&d)?;
                out.push(S::Line(format!("cfl = floor({a} / {d})")));
                out.push(S::Line(format!("r_edx = {a} - {d} * cfl")));
                out.push(S::Line("r_eax = cfl".into()));
                st.regs[0] = IV::Var("r_eax".into());
                st.regs[2] = IV::Var("r_edx".into());
                st.ranges[0] = None;
                st.ranges[2] = None;
                st.flags = Flags::None;
                Ok(())
            }
            Rcl if ins.op_kind(0) == OpKind::Register
                && ins.op_count() > 1
                && ins.immediate(1) == 1 =>
            {
                // Rotate left through carry by one: r * 2 + CF (data values are small).
                let idx = reg_index(ins.op_register(0)).ok_or("register")?;
                let v = self.iv_expr(&st.regs[idx])?;
                let cf = match &st.flags {
                    Flags::Data(_, Some(c)) => c.clone(),
                    Flags::Out(f, _) if f.iter().all(|x| x & CF == f[0] & CF) => {
                        if f[0] & CF != 0 {
                            "0.0 < 1.0".into()
                        } else {
                            "0.0 > 1.0".into()
                        }
                    }
                    _ => return Err("rcl without a known carry".into()),
                };
                let name = format!("r_{}", REG_NAMES[idx]);
                out.push(S::Line(format!("{name} = {v} * 2.0 + sel({cf}, 1.0, 0.0)")));
                st.regs[idx] = IV::Var(name.clone());
                st.ranges[idx] = None;
                st.flags = Flags::Data(name, None);
                Ok(())
            }
            Sahf => {
                let ax = st.regs[0].clone();
                let (o, c) = match ax {
                    IV::Out(o, c) | IV::HiLo(_, o, c) => (o, c),
                    _ => return Err("sahf without a status word in ah".into()),
                };
                // AH bits 7, 6, 4, 2, 0 -> SF ZF AF PF CF.
                st.flags = Flags::Out(
                    o.map(|v| {
                        let ah = ((v >> 8) & 0xff) as u32;
                        (if ah & 0x80 != 0 { SF } else { 0 })
                            | (if ah & 0x40 != 0 { ZF } else { 0 })
                            | (if ah & 4 != 0 { PF } else { 0 })
                            | (if ah & 1 != 0 { CF } else { 0 })
                    }),
                    c,
                );
                Ok(())
            }
            Fnstsw | Fstsw => {
                // Status word: compare bits plus TOP.
                let top = ((8 - st.depth as i64) & 7) << 11;
                let v = IV::Out(st.fpu_status.map(|c| c | top), 0);
                if ins.op_kind(0) == OpKind::Register {
                    self.set_reg(st, Register::AX, v)
                } else {
                    self.write_i(ins, st, v, out)
                }
            }
            // ---------------------------------------------------------------- x87 loads/stores
            Fld => {
                let v = self.fval(ins, 0, st, out)?;
                self.push(st, v, out)
            }
            Fild => {
                let v = match self.read(ins, st, ins.memory_size(), out)? {
                    Mem::I(v) => self.iv_expr(&v)?,
                    Mem::F(s) => s,
                    Mem::X(..) => return Err("fild of 128 bits".into()),
                };
                self.push(st, v, out)
            }
            Fld1 => self.push(st, "1.0".into(), out),
            Fldz => self.push(st, "0.0".into(), out),
            Fldpi => self.push(st, lit(std::f64::consts::PI), out),
            Fldl2e => self.push(st, lit(std::f64::consts::LOG2_E), out),
            Fldln2 => self.push(st, lit(std::f64::consts::LN_2), out),
            Fldlg2 => self.push(st, lit(std::f64::consts::LOG10_2), out),
            Fldl2t => self.push(st, lit(std::f64::consts::LOG2_10), out),
            Fst | Fstp => {
                // `fstp st(0)` on an empty stack (a pop too many in some formulas) does nothing
                // on the x87 either.
                if st.depth == 0
                    && ins.op_kind(0) == OpKind::Register
                    && Self::st_index(ins.op_register(0)) == Some(0)
                {
                    return Ok(());
                }
                let v = self.st(st, 0)?;
                match ins.op_kind(0) {
                    OpKind::Register => {
                        let i = Self::st_index(ins.op_register(0)).ok_or("register")?;
                        let d = self.st(st, i)?;
                        if d != v {
                            out.push(S::Line(format!("{d} = {v}")));
                        }
                    }
                    _ => {
                        self.write_f(ins, st, &[v], out)?;
                    }
                }
                if mn == Fstp {
                    self.pop(st)?;
                }
                Ok(())
            }
            Fist | Fistp | Fisttp => {
                let v = self.st(st, 0)?;
                let e = if mn == Fisttp {
                    format!("sel({v} < 0.0, -floor(-{v}), floor({v}))")
                } else {
                    format!("round({v})")
                };
                let (region, off) = self.address(ins, st)?;
                if region != Region::Stack {
                    return Err("fist to non-stack memory".into());
                }
                let n = self.stack_var(&stack_name(off));
                self.int_stack_vars.insert(n.clone());
                out.push(S::Line(format!("{n} = {e}")));
                st.stack_int.insert(off, IV::Var(n));
                if mn != Fist {
                    self.pop(st)?;
                }
                Ok(())
            }
            Fxch => {
                // iced lists both operands (st(0), st(i)); use the one that is not st(0).
                let i = (0..ins.op_count())
                    .filter_map(|k| Self::st_index(ins.op_register(k)))
                    .find(|&k| k != 0)
                    .unwrap_or(1);
                let a = self.st(st, 0)?;
                let b = self.st(st, i)?;
                if a != b {
                    out.push(S::Line(format!("ft = {a}")));
                    out.push(S::Line(format!("{a} = {b}")));
                    out.push(S::Line(format!("{b} = ft")));
                }
                Ok(())
            }
            Fincstp => self.pop(st),
            Fdecstp => {
                if st.depth >= 8 {
                    return Err("x87 stack overflow".into());
                }
                st.depth += 1;
                Ok(())
            }
            // ---------------------------------------------------------------- x87 arithmetic
            Fadd | Faddp | Fsub | Fsubp | Fsubr | Fsubrp | Fmul | Fmulp | Fdiv | Fdivp | Fdivr
            | Fdivrp | Fiadd | Fisub | Fisubr | Fimul | Fidiv | Fidivr => {
                let (op, rev) = match mn {
                    Fadd | Faddp | Fiadd => ("+", false),
                    Fsub | Fsubp | Fisub => ("-", false),
                    Fsubr | Fsubrp | Fisubr => ("-", true),
                    Fmul | Fmulp | Fimul => ("*", false),
                    Fdiv | Fdivp | Fidiv => ("/", false),
                    _ => ("/", true),
                };
                let pop = matches!(mn, Faddp | Fsubp | Fsubrp | Fmulp | Fdivp | Fdivrp);
                let (dst, src) = if ins.op_count() == 2 {
                    (
                        Self::st_index(ins.op_register(0)).ok_or("dst")?,
                        self.fval(ins, 1, st, out)?,
                    )
                } else if ins.op_count() == 1 && ins.op_kind(0) == OpKind::Memory {
                    (0, self.fval(ins, 0, st, out)?)
                } else {
                    (1, self.st(st, 0)?)
                };
                let d = self.st(st, dst)?;
                let e = if rev {
                    format!("{src} {op} {d}")
                } else {
                    format!("{d} {op} {src}")
                };
                out.push(S::Line(format!("{d} = {e}")));
                if pop {
                    self.pop(st)?;
                }
                Ok(())
            }
            Fchs | Fabs | Fsqrt | Fsin | Fcos | Frndint | F2xm1 => {
                let a = self.st(st, 0)?;
                let e = match mn {
                    Fchs => format!("-{a}"),
                    Fabs => format!("abs({a})"),
                    Fsqrt => format!("sqrt({a})"),
                    Fsin => format!("sin({a})"),
                    Fcos => format!("cos({a})"),
                    Frndint => format!("round({a})"),
                    _ => format!("pow(2.0, {a}) - 1.0"),
                };
                out.push(S::Line(format!("{a} = {e}")));
                Ok(())
            }
            Fsincos => {
                let a = self.st(st, 0)?;
                self.push(st, format!("cos({a})"), out)?;
                out.push(S::Line(format!("{a} = sin({a})")));
                Ok(())
            }
            Fptan => {
                let a = self.st(st, 0)?;
                out.push(S::Line(format!("{a} = tan({a})")));
                self.push(st, "1.0".into(), out)
            }
            Fpatan => {
                let (x, y) = (self.st(st, 0)?, self.st(st, 1)?);
                out.push(S::Line(format!("{y} = atan2({y}, {x})")));
                self.pop(st)
            }
            Fyl2x => {
                let (x, y) = (self.st(st, 0)?, self.st(st, 1)?);
                out.push(S::Line(format!(
                    "{y} = {y} * log({x}) * {}",
                    lit(std::f64::consts::LOG2_E)
                )));
                self.pop(st)
            }
            Fyl2xp1 => {
                let (x, y) = (self.st(st, 0)?, self.st(st, 1)?);
                out.push(S::Line(format!(
                    "{y} = {y} * log({x} + 1.0) * {}",
                    lit(std::f64::consts::LOG2_E)
                )));
                self.pop(st)
            }
            Fscale => {
                let (a, b) = (self.st(st, 0)?, self.st(st, 1)?);
                out.push(S::Line(format!(
                    "{a} = {a} * pow(2.0, sel({b} < 0.0, -floor(-{b}), floor({b})))"
                )));
                Ok(())
            }
            Fprem | Fprem1 => {
                let (a, b) = (self.st(st, 0)?, self.st(st, 1)?);
                let e = if mn == Fprem {
                    format!("{a} % {b}")
                } else {
                    format!("{a} - {b} * round({a} / {b})")
                };
                out.push(S::Line(format!("{a} = {e}")));
                // The reduction is complete: C2 = 0.
                st.fpu_status = [0; OUTCOMES];
                Ok(())
            }
            Fxtract => Err("fxtract".into()),
            // ---------------------------------------------------------------- x87 compares
            Fcom | Fcomp | Fcompp | Fucom | Fucomp | Fucompp | Ficom | Ficomp => {
                let a = self.st(st, 0)?;
                let b = if ins.op_count() == 0 {
                    self.st(st, 1)?
                } else if ins.op_count() == 2 {
                    self.fval(ins, 1, st, out)?
                } else {
                    self.fval(ins, 0, st, out)?
                };
                self.fcompare(st, a, b, false, out);
                match mn {
                    Fcomp | Fucomp | Ficomp => self.pop(st)?,
                    Fcompp | Fucompp => {
                        self.pop(st)?;
                        self.pop(st)?;
                    }
                    _ => {}
                }
                Ok(())
            }
            Fcomi | Fcomip | Fucomi | Fucomip => {
                let a = self.st(st, 0)?;
                let b = self.fval(ins, 1, st, out)?;
                self.fcompare(st, a, b, true, out);
                if matches!(mn, Fcomip | Fucomip) {
                    self.pop(st)?;
                }
                Ok(())
            }
            Ftst => {
                let a = self.st(st, 0)?;
                self.fcompare(st, a, "0.0".into(), false, out);
                Ok(())
            }
            Fxam => Err("fxam".into()),
            // ---------------------------------------------------------------- SSE2
            Movsd | Movlpd | Movhpd | Movupd | Movapd | Movaps | Movups | Movq | Movddup
            | Movlps | Movhps => self.sse_move(ins, st, out),
            Addsd | Subsd | Mulsd | Divsd | Minsd | Maxsd | Sqrtsd | Addpd | Subpd | Mulpd
            | Divpd | Minpd | Maxpd | Sqrtpd => self.sse_arith(ins, st, out),
            Andpd | Andps | Andnpd | Andnps | Orpd | Orps | Xorpd | Xorps => {
                self.sse_logic(ins, st, out)
            }
            Unpcklpd | Unpckhpd | Shufpd | Haddpd | Pshufd => self.sse_shuffle(ins, st, out),
            Comisd | Ucomisd => {
                let x = Self::xmm_index(ins.op_register(0)).ok_or("xmm")?;
                let (b, _) = self.xsrc(ins, 1, st, out)?;
                self.fcompare(st, format!("x{x}l"), b[0].clone(), true, out);
                Ok(())
            }
            // Two doubles to two int32 (round to nearest even, the default MXCSR mode) and back.
            // The integers stay in the two lanes as whole numbers; only cvtdq2pd reads them.
            Cvtpd2dq | Cvtdq2pd => {
                let x = Self::xmm_index(ins.op_register(0)).ok_or("xmm")?;
                let (src, _) = self.xsrc(ins, 1, st, out)?;
                let lane = |v: &str| {
                    if mn == Cvtdq2pd {
                        v.to_string()
                    } else {
                        let r = format!("floor({v} + 0.5)");
                        format!("sel(fract({v}) == 0.5 && fract({r} * 0.5) != 0.0, {r} - 1.0, {r})")
                    }
                };
                out.push(S::Line(format!("ft = {}", lane(&src[1]))));
                out.push(S::Line(format!("x{x}l = {}", lane(&src[0]))));
                out.push(S::Line(format!("x{x}h = ft")));
                st.xmm_known[x] = [None, None];
                Ok(())
            }
            Cvtsi2sd => {
                let x = Self::xmm_index(ins.op_register(0)).ok_or("xmm")?;
                let v = self.ival(ins, 1, st, out)?;
                let e = self.iv_expr(&v)?;
                out.push(S::Line(format!("x{x}l = {e}")));
                st.xmm_known[x][0] = None;
                Ok(())
            }
            _ => Err(format!("unsupported instruction {mn:?}")),
        }
    }

    fn sse_move(&mut self, ins: &Instruction, st: &mut State, out: &mut Vec<S>) -> Res<()> {
        use Mnemonic::*;
        let mn = ins.mnemonic();
        let lanes_of = |mn: Mnemonic, ms: MemorySize| -> usize {
            match mn {
                Movsd | Movlpd | Movhpd | Movq | Movlps | Movhps => 1,
                Movddup => 1,
                _ => {
                    if ms == MemorySize::Float64 || ms == MemorySize::UInt64 {
                        1
                    } else {
                        2
                    }
                }
            }
        };
        match (ins.op_kind(0), ins.op_kind(1)) {
            (OpKind::Register, _) => {
                let x = Self::xmm_index(ins.op_register(0)).ok_or("expected xmm destination")?;
                let (src, known) = self.xsrc(ins, 1, st, out)?;
                let from_mem = ins.op_kind(1) == OpKind::Memory;
                let (l, h) = (format!("x{x}l"), format!("x{x}h"));
                let set = |name: &str, v: &str, out: &mut Vec<S>| {
                    if name != v {
                        out.push(S::Line(format!("{name} = {v}")));
                    }
                };
                match mn {
                    Movhpd | Movhps => {
                        set(&h, &src[0], out);
                        st.xmm_known[x][1] = known[0];
                    }
                    Movlpd | Movlps => {
                        set(&l, &src[0], out);
                        st.xmm_known[x][0] = known[0];
                    }
                    Movddup => {
                        let tmp = src[0].clone();
                        set(&l, &tmp, out);
                        set(&h, &tmp, out);
                        st.xmm_known[x] = [known[0], known[0]];
                    }
                    Movsd | Movq => {
                        set(&l, &src[0], out);
                        st.xmm_known[x][0] = known[0];
                        if from_mem {
                            set(&h, "0.0", out);
                            st.xmm_known[x][1] = Some(0);
                        }
                    }
                    _ => {
                        if lanes_of(mn, ins.memory_size()) == 2 || !from_mem {
                            // Copy through temporaries in case of overlap.
                            if src[0] == h {
                                out.push(S::Line(format!("ft = {}", src[0])));
                                set(&h, &src[1], out);
                                set(&l, "ft", out);
                            } else {
                                set(&l, &src[0], out);
                                set(&h, &src[1], out);
                            }
                            st.xmm_known[x] = known;
                        } else {
                            set(&l, &src[0], out);
                            st.xmm_known[x][0] = known[0];
                        }
                    }
                }
                Ok(())
            }
            (OpKind::Memory, OpKind::Register) => {
                let x = Self::xmm_index(ins.op_register(1)).ok_or("expected xmm source")?;
                let lanes = match mn {
                    Movhpd | Movhps => vec![format!("x{x}h")],
                    Movsd | Movlpd | Movq | Movlps => vec![format!("x{x}l")],
                    _ => vec![format!("x{x}l"), format!("x{x}h")],
                };
                self.write_f(ins, st, &lanes, out)
            }
            _ => Err("unsupported SSE move".into()),
        }
    }

    fn sse_arith(&mut self, ins: &Instruction, st: &mut State, out: &mut Vec<S>) -> Res<()> {
        use Mnemonic::*;
        let mn = ins.mnemonic();
        let x = Self::xmm_index(ins.op_register(0)).ok_or("expected xmm destination")?;
        let (src, _) = self.xsrc(ins, 1, st, out)?;
        let packed = matches!(mn, Addpd | Subpd | Mulpd | Divpd | Minpd | Maxpd | Sqrtpd);
        let lanes = if packed { 2 } else { 1 };
        // Compute into temporaries first (source and destination may be the same register).
        let mut res = Vec::new();
        #[allow(clippy::needless_range_loop)]
        for k in 0..lanes {
            let d = if k == 0 {
                format!("x{x}l")
            } else {
                format!("x{x}h")
            };
            let s = &src[k];
            let e = match mn {
                Addsd | Addpd => format!("{d} + {s}"),
                Subsd | Subpd => format!("{d} - {s}"),
                Mulsd | Mulpd => format!("{d} * {s}"),
                Divsd | Divpd => format!("{d} / {s}"),
                Minsd | Minpd => format!("sel({d} < {s}, {d}, {s})"),
                Maxsd | Maxpd => format!("sel({d} > {s}, {d}, {s})"),
                _ => format!("sqrt({s})"),
            };
            res.push((d, e));
        }
        if res.len() == 2 {
            out.push(S::Line(format!("ft = {}", res[1].1)));
            out.push(S::Line(format!("{} = {}", res[0].0, res[0].1)));
            out.push(S::Line(format!("{} = ft", res[1].0)));
        } else {
            out.push(S::Line(format!("{} = {}", res[0].0, res[0].1)));
        }
        for v in st.xmm_known[x].iter_mut().take(lanes) {
            *v = None;
        }
        Ok(())
    }

    fn sse_logic(&mut self, ins: &Instruction, st: &mut State, out: &mut Vec<S>) -> Res<()> {
        use Mnemonic::*;
        let mn = ins.mnemonic();
        let x = Self::xmm_index(ins.op_register(0)).ok_or("expected xmm destination")?;
        let same = ins.op_kind(1) == OpKind::Register && ins.op_register(1) == ins.op_register(0);
        if same && matches!(mn, Xorpd | Xorps | Andnpd | Andnps) {
            out.push(S::Line(format!("x{x}l = 0.0")));
            out.push(S::Line(format!("x{x}h = 0.0")));
            st.xmm_known[x] = [Some(0), Some(0)];
            return Ok(());
        }
        let (_, known) = self.xsrc(ins, 1, st, out)?;
        const ABS: u64 = 0x7fff_ffff_ffff_ffff;
        const SIGN: u64 = 0x8000_0000_0000_0000;
        for (k, kn) in known.iter().enumerate() {
            let d = if k == 0 {
                format!("x{x}l")
            } else {
                format!("x{x}h")
            };
            let line = match (mn, *kn) {
                (Andpd | Andps, Some(ABS)) => format!("{d} = abs({d})"),
                (Andpd | Andps, Some(u64::MAX)) => continue,
                (Andpd | Andps, Some(0)) => format!("{d} = 0.0"),
                (Xorpd | Xorps, Some(SIGN)) => format!("{d} = -{d}"),
                (Xorpd | Xorps | Orpd | Orps, Some(0)) => continue,
                (Orpd | Orps, Some(SIGN)) => format!("{d} = -abs({d})"),
                (Andnpd | Andnps, Some(SIGN)) if st.xmm_known[x][k].is_none() => {
                    return Err("andnpd with a variable mask".into());
                }
                _ => return Err(format!("{mn:?} with an unknown mask")),
            };
            out.push(S::Line(line));
            st.xmm_known[x][k] = None;
        }
        Ok(())
    }

    fn sse_shuffle(&mut self, ins: &Instruction, st: &mut State, out: &mut Vec<S>) -> Res<()> {
        use Mnemonic::*;
        let mn = ins.mnemonic();
        let x = Self::xmm_index(ins.op_register(0)).ok_or("expected xmm destination")?;
        let (src, known) = self.xsrc(ins, 1, st, out)?;
        let (l, h) = (format!("x{x}l"), format!("x{x}h"));
        let (nl, nh, kl, kh) = match mn {
            Unpcklpd => (l.clone(), src[0].clone(), st.xmm_known[x][0], known[0]),
            Unpckhpd => (h.clone(), src[1].clone(), st.xmm_known[x][1], known[1]),
            Haddpd => (
                format!("{l} + {h}"),
                format!("{} + {}", src[0], src[1]),
                None,
                None,
            ),
            Shufpd => {
                let imm = ins.immediate(2);
                let a = if imm & 1 == 0 { l.clone() } else { h.clone() };
                let b = if imm & 2 == 0 {
                    src[0].clone()
                } else {
                    src[1].clone()
                };
                (a, b, None, None)
            }
            _ => {
                // pshufd on doubles: dword selectors in pairs.
                let imm = ins.immediate(2);
                let lane = |sel: u64| -> Res<String> {
                    match sel {
                        0b0100 => Ok(src[0].clone()),
                        0b1110 => Ok(src[1].clone()),
                        _ => Err("pshufd that splits doubles".into()),
                    }
                };
                (lane(imm & 0xf)?, lane((imm >> 4) & 0xf)?, None, None)
            }
        };
        out.push(S::Line(format!("ft = {nh}")));
        if nl != l {
            out.push(S::Line(format!("{l} = {nl}")));
        }
        out.push(S::Line(format!("{h} = ft")));
        st.xmm_known[x] = [kl, kh];
        Ok(())
    }
}

enum Cond {
    Always,
    Never,
    Expr(String),
}

/// Variable name of the stack slot at `off` (relative to the stack pointer at entry):
/// `m<n>` below it, `p<n>` above (arguments).
fn stack_name(off: i64) -> String {
    if off <= 0 {
        format!("m{}", -off)
    } else {
        format!("p{off}")
    }
}

/// Applies `f` to every value of a set (sorted, without duplicates).
fn set_map(vs: &[i64], f: impl Fn(i64) -> i64) -> Vec<i64> {
    let mut out: Vec<i64> = vs.iter().map(|v| f(*v)).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Bytes of an integer memory access.
fn int_bytes(s: MemorySize) -> Option<usize> {
    match s {
        MemorySize::UInt8 | MemorySize::Int8 => Some(1),
        MemorySize::UInt16 | MemorySize::Int16 => Some(2),
        MemorySize::UInt32 | MemorySize::Int32 | MemorySize::DwordOffset => Some(4),
        _ => None,
    }
}

fn is_int32(s: MemorySize) -> bool {
    matches!(
        s,
        MemorySize::Int32 | MemorySize::UInt32 | MemorySize::DwordOffset
    )
}
