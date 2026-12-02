// SPDX-License-Identifier: LGPL-2.1-or-later

//! Compiles a whole hybrid chain into one native function: the slot loop of
//! `fractal::iterate_from` (iteration ranges, run lengths, `add_c`, formula weights,
//! transforms, the escape test and the undo of an overflowing last step) around the `iter`
//! blocks of all slots, with the dIFS distance tracking. The state stays in one array: each
//! slot loads the entries it uses into SSA variables before its formula and stores the ones it
//! wrote after it, like the per-formula code (measured: whole-orbit variables gain at most a
//! few percent, as every float live across a helper call is saved around it). Each slot's
//! parameters and locals are SSA variables too, loaded from and stored back to the slot's
//! register file. Chains with `setcount` or interpolation keep the Rust loop.
//!
//! The results equal the Rust loop around the per-formula code bit for bit (the same
//! operations in the same order); `fractal::tests` compares them.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{AbiParam, InstBuilder, MemFlagsData, Value, types};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{Module, default_libcall_names};

use super::{Gen, NEXT, isa, scan_block};
use crate::formula::cpu::CpuFormula;
use crate::formula::lang::{STATE_AUX, STATE_COUNT, STATE_DIST, STATE_DR, STATE_ITER, STATE_ROLD, STATE_ROUT};

/// One slot of a chain with its loop settings (see `fractal::ProgramSlot`).
pub struct ChainSlot<'a> {
    pub formula: &'a CpuFormula,
    pub iterations: u32,
    pub transform: bool,
    pub start: u32,
    pub stop: u32,
    pub weight: f64,
    pub add_c: bool,
    pub check_bailout: bool,
}

/// A chain without `setcount` and interpolation.
pub struct ChainSpec<'a> {
    pub slots: Vec<ChainSlot<'a>>,
    pub repeat_from: usize,
    pub min_iterations: u32,
    /// dIFS chain: no escape test; after each iteration the distance `rout / a0` is kept where
    /// it is the smallest so far, with `a2²` as the trap.
    pub difs: bool,
}

/// Inputs of the control block: iteration limit, step cap, squared bailout, escape test on
/// (1) or off (0).
pub const CTL_LIMIT: usize = 0;
pub const CTL_CAP: usize = 1;
pub const CTL_BAIL2: usize = 2;
pub const CTL_CHECK: usize = 3;
/// Outputs: iterations done, smallest r² (dIFS: the trap of the smallest distance), escaped
/// (1) or not (0).
pub const CTL_N: usize = 4;
pub const CTL_TRAP: usize = 5;
pub const CTL_ESCAPED: usize = 6;
/// dIFS: the smallest distance (in: the start value, out: the result).
pub const CTL_DIFS_DE: usize = 7;
/// Scratch for the state before a formula (x, y, z, w, cx, cy, cz, cw, dr, r_old, dist): kept
/// in memory rather than live in registers across the formula's helper calls.
const CTL_PREV: usize = 8;
pub const CTL_LEN: usize = CTL_PREV + 11;

/// A compiled chain: `(state, slot register files, control)`. `state` holds `STATE_COUNT`
/// values (the start state in, the end state out; after an overflowing last step only
/// x, y, z, w, dr, r_old and dist are restored); the register files are those of the slots
/// (at least `iter_regs` each, parameters set); `control` has `CTL_LEN` entries.
pub type ChainFn = unsafe extern "C" fn(*mut f64, *const *mut f64, *mut f64);

/// Compiled chains by their settings and formulas (None: compilation failed).
static CACHE: LazyLock<Mutex<HashMap<String, Option<usize>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Compiles `spec`; None if the JIT is off, the host is not supported or a formula fails.
pub fn compile(spec: &ChainSpec) -> Option<ChainFn> {
    if super::disabled() || spec.slots.is_empty() {
        return None;
    }
    let mut key = format!("{}|{}|{}", spec.repeat_from, spec.min_iterations, spec.difs);
    for s in &spec.slots {
        let (ast, layout, regs) = s.formula.parts();
        key += &format!("#{}|{}|{}|{}|{:x}|{}|{}|{regs}|{layout:?}|{ast:?}", s.iterations, s.transform, s.start, s.stop, s.weight.to_bits(), s.add_c, s.check_bailout);
    }
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let addr = *cache.entry(key).or_insert_with(|| std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| build(spec))).ok().flatten());
    // SAFETY: the address is the entry of a finalized function with the `ChainFn` signature;
    // its code is never freed.
    addr.map(|a| unsafe { std::mem::transmute::<usize, ChainFn>(a) })
}

/// Scratch entry of state register `k` (see `CTL_PREV`).
fn prev_slot(k: usize) -> usize {
    CTL_PREV
        + match k {
            0..8 => k,
            STATE_DR => 8,
            STATE_ROLD => 9,
            _ => 10,
        }
}

fn build(spec: &ChainSpec) -> Option<usize> {
    let mut module = JITModule::new(JITBuilder::with_isa(isa()?, default_libcall_names()));
    let frontend = module.target_config();
    let ptr = frontend.pointer_type();
    let mut ctx = module.make_context();
    let mut sig = module.make_signature();
    sig.params.extend([AbiParam::new(ptr), AbiParam::new(ptr), AbiParam::new(ptr)]);
    ctx.func.signature = sig.clone();
    let id = module.declare_anonymous_function(&sig).ok()?;
    let mut fctx = FunctionBuilderContext::new();
    let flags = MemFlagsData::trusted();
    let n_slots = spec.slots.len();
    {
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
        let sigs = super::helper_sigs(&mut b, &module);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let (state_p, slots_p, ctl_p) = (b.block_params(entry)[0], b.block_params(entry)[1], b.block_params(entry)[2]);
        let exit = b.create_block();

        // Registers each slot uses and writes.
        let scans: Vec<(Vec<bool>, Vec<bool>)> = spec
            .slots
            .iter()
            .map(|s| {
                let (ast, layout, regs) = s.formula.parts();
                let mut used = vec![false; regs];
                let mut written = vec![false; regs];
                scan_block(ast, layout, &mut used, &mut written);
                (used, written)
            })
            .collect();
        // State entries some formula uses (`i` is only written where it is read).
        let mut needed = [false; STATE_COUNT];
        for (used, _) in &scans {
            for (n, u) in needed.iter_mut().zip(used) {
                *n |= *u;
            }
        }
        // Per slot: a variable for each register its formula uses.
        let slot_vars: Vec<Vec<Option<Variable>>> = scans.iter().map(|(used, _)| used.iter().map(|&u| u.then(|| b.declare_var(types::F64))).collect()).collect();

        let int_var = |b: &mut FunctionBuilder, init: i64| {
            let v = b.declare_var(types::I32);
            let x = b.ins().iconst(types::I32, init);
            b.def_var(v, x);
            v
        };
        let (n, slot, count, steps, skipped) = (int_var(&mut b, 0), int_var(&mut b, 0), int_var(&mut b, 0), int_var(&mut b, 0), int_var(&mut b, 0));
        let escaped = int_var(&mut b, 0);
        // The smallest r² lives in the control block (no float live across the formulas).
        let max = b.ins().f64const(f64::MAX);
        b.ins().store(flags, max, ctl_p, (CTL_TRAP * 8) as i32);
        let ctl = |b: &mut FunctionBuilder, k: usize| b.ins().load(types::F64, flags, ctl_p, (k * 8) as i32);
        let limit_f = ctl(&mut b, CTL_LIMIT);
        let limit = b.ins().fcvt_to_uint_sat(types::I32, limit_f);
        let cap_f = ctl(&mut b, CTL_CAP);
        let cap = b.ins().fcvt_to_uint_sat(types::I32, cap_f);
        let check_f = ctl(&mut b, CTL_CHECK);
        let zero = b.ins().f64const(0.0);
        let check = b.ins().fcmp(FloatCC::NotEqual, check_f, zero);

        let head = b.create_block();
        b.ins().jump(head, &[]);

        let mut g = Gen { b, ptr, vars: Vec::new(), loops: Vec::new(), exit, sigs, layout: spec.slots[0].formula.parts().1, ok: true };
        let next_slot = |i: usize| {
            if i + 1 >= n_slots { spec.repeat_from } else { i + 1 }
        };
        // State entry `k` in memory.
        let get = |g: &mut Gen, k: usize| g.b.ins().load(types::F64, flags, state_p, (k * 8) as i32);
        let set = |g: &mut Gen, k: usize, x: Value| {
            g.b.ins().store(flags, x, state_p, (k * 8) as i32);
        };

        // Loop head: `while n < limit && steps < cap`, then dispatch on the slot.
        g.b.switch_to_block(head);
        let (nv, sv) = (g.b.use_var(n), g.b.use_var(steps));
        let more_n = g.b.ins().icmp(IntCC::UnsignedLessThan, nv, limit);
        let more_s = g.b.ins().icmp(IntCC::UnsignedLessThan, sv, cap);
        let more = g.b.ins().band(more_n, more_s);
        let go = g.b.create_block();
        g.b.ins().brif(more, go, &[], exit, &[]);
        g.b.switch_to_block(go);
        let sv = g.b.use_var(steps);
        let sv1 = g.b.ins().iadd_imm_s(sv, 1);
        g.b.def_var(steps, sv1);
        let slot_blocks: Vec<_> = (0..n_slots).map(|_| g.b.create_block()).collect();
        let cur = g.b.use_var(slot);
        for (i, &blk) in slot_blocks.iter().enumerate().take(n_slots - 1) {
            let is = g.b.ins().icmp_imm_s(IntCC::Equal, cur, i as i64);
            let other = g.b.create_block();
            g.b.ins().brif(is, blk, &[], other, &[]);
            g.b.switch_to_block(other);
        }
        g.b.ins().jump(slot_blocks[n_slots - 1], &[]);

        for (i, s) in spec.slots.iter().enumerate() {
            let (ast, layout, _) = s.formula.parts();
            let nxt = next_slot(i) as i64;
            g.b.switch_to_block(slot_blocks[i]);
            // Iteration range: outside it the slot is skipped (all of them in a row: done).
            if s.start > 0 || s.stop != u32::MAX {
                let nv = g.b.use_var(n);
                let below = g.b.ins().icmp_imm_s(IntCC::UnsignedLessThan, nv, s.start as i64);
                let above = if s.stop != u32::MAX { g.b.ins().icmp_imm_s(IntCC::UnsignedGreaterThan, nv, s.stop as i64) } else { g.b.ins().iconst(types::I8, 0) };
                let out = g.b.ins().bor(below, above);
                let (skip, run) = (g.b.create_block(), g.b.create_block());
                g.b.ins().brif(out, skip, &[], run, &[]);
                g.b.switch_to_block(skip);
                let z = g.b.ins().iconst(types::I32, 0);
                g.b.def_var(count, z);
                let ns = g.b.ins().iconst(types::I32, nxt);
                g.b.def_var(slot, ns);
                let k = g.b.use_var(skipped);
                let k1 = g.b.ins().iadd_imm_s(k, 1);
                g.b.def_var(skipped, k1);
                let all = g.b.ins().icmp_imm_s(IntCC::UnsignedGreaterThan, k1, n_slots as i64);
                g.b.ins().brif(all, exit, &[], head, &[]);
                g.b.switch_to_block(run);
            }
            let z = g.b.ins().iconst(types::I32, 0);
            g.b.def_var(skipped, z);

            // The state before the formula, as far as the steps after it need it: kept in the
            // scratch area (x, y, z, w and dr for the weight, cx..cw without add C, and x..w,
            // dr, r_old, dist to undo an overflowing last step).
            let keep_undo = !s.transform && s.check_bailout && !spec.difs;
            let keep_v = s.weight != 1.0 || keep_undo;
            let mut saved = Vec::new();
            if keep_v {
                saved.extend([0, 1, 2, 3, STATE_DR]);
            }
            if keep_undo {
                saved.extend([STATE_ROLD, STATE_DIST]);
            }
            if !s.add_c {
                saved.extend([4, 5, 6, 7]);
            }
            for &k in &saved {
                let x = get(&mut g, k);
                g.b.ins().store(flags, x, ctl_p, (prev_slot(k) * 8) as i32);
            }
            let rout = get(&mut g, STATE_ROUT);
            set(&mut g, STATE_ROLD, rout);
            if needed[STATE_ITER] {
                let nv = g.b.use_var(n);
                let nf = g.b.ins().fcvt_from_uint(types::F64, nv);
                set(&mut g, STATE_ITER, nf);
            }
            if !s.add_c {
                let z = g.b.ins().f64const(0.0);
                for k in 4..8 {
                    set(&mut g, k, z);
                }
            }

            // The formula; a `break` / `continue` outside its loops ends it (the code is not used).
            let post = g.b.create_block();
            g.b.append_block_param(post, types::I8);
            g.vars = slot_vars[i].clone();
            g.layout = layout;
            g.exit = post;
            let base = g.b.ins().load(ptr, flags, slots_p, (i * ptr.bytes() as usize) as i32);
            for (k, v) in slot_vars[i].iter().enumerate() {
                if let Some(v) = v {
                    let (at, off) = if k < STATE_COUNT { (state_p, k) } else { (base, k) };
                    let x = g.b.ins().load(types::F64, flags, at, (off * 8) as i32);
                    g.b.def_var(*v, x);
                }
            }
            if !g.block(ast) {
                let c = g.b.ins().iconst(types::I8, NEXT as i64);
                g.b.ins().jump(post, &[c.into()]);
            }
            g.b.switch_to_block(post);
            for (k, v) in slot_vars[i].iter().enumerate() {
                if let (Some(v), true) = (v, scans[i].1[k]) {
                    let x = g.b.use_var(*v);
                    let at = if k < STATE_COUNT { state_p } else { base };
                    g.b.ins().store(flags, x, at, (k * 8) as i32);
                }
            }
            let prev = |g: &mut Gen, k: usize| g.b.ins().load(types::F64, flags, ctl_p, (prev_slot(k) * 8) as i32);
            if !s.add_c {
                for k in 4..8 {
                    let p = prev(&mut g, k);
                    set(&mut g, k, p);
                }
            }
            if s.weight != 1.0 {
                // Blend with the point before the formula (Mandelbulber's formula weight).
                let w = g.b.ins().f64const(s.weight);
                for k in [0, 1, 2, 3, STATE_DR] {
                    let p = prev(&mut g, k);
                    let x = get(&mut g, k);
                    let d = g.b.ins().fsub(x, p);
                    let dw = g.b.ins().fmul(d, w);
                    let y = g.b.ins().fadd(p, dw);
                    set(&mut g, k, y);
                }
            }
            if !s.transform {
                let nv = g.b.use_var(n);
                let n1 = g.b.ins().iadd_imm_s(nv, 1);
                g.b.def_var(n, n1);
            }
            let c = g.b.use_var(count);
            let c1 = g.b.ins().iadd_imm_s(c, 1);
            let done = g.b.ins().icmp_imm_s(IntCC::UnsignedGreaterThanOrEqual, c1, s.iterations as i64);
            let z = g.b.ins().iconst(types::I32, 0);
            let c2 = g.b.ins().select(done, z, c1);
            g.b.def_var(count, c2);
            let here = g.b.ins().iconst(types::I32, i as i64);
            let there = g.b.ins().iconst(types::I32, nxt);
            let ns = g.b.ins().select(done, there, here);
            g.b.def_var(slot, ns);
            if s.transform {
                g.b.ins().jump(head, &[]);
                continue;
            }
            if spec.difs {
                // The distance after this iteration; the smallest one is kept (NaN never is).
                let rout = get(&mut g, STATE_ROUT);
                let scale = get(&mut g, STATE_AUX);
                let de = g.b.ins().fdiv(rout, scale);
                let best = g.b.ins().load(types::F64, flags, ctl_p, (CTL_DIFS_DE * 8) as i32);
                let closer = g.b.ins().fcmp(FloatCC::LessThan, de, best);
                let keep = g.b.create_block();
                g.b.ins().brif(closer, keep, &[], head, &[]);
                g.b.switch_to_block(keep);
                g.b.ins().store(flags, de, ctl_p, (CTL_DIFS_DE * 8) as i32);
                // Coloring: the value the shape left in Dfree1 (a2).
                let a2 = get(&mut g, STATE_AUX + 2);
                let t = g.b.ins().fmul(a2, a2);
                g.b.ins().store(flags, t, ctl_p, (CTL_TRAP * 8) as i32);
                g.b.ins().jump(head, &[]);
                continue;
            }
            let x: Vec<Value> = (0..4).map(|k| get(&mut g, k)).collect();
            let sq: Vec<Value> = x.iter().map(|&v| g.b.ins().fmul(v, v)).collect();
            let s01 = g.b.ins().fadd(sq[0], sq[1]);
            let s012 = g.b.ins().fadd(s01, sq[2]);
            let r2 = g.b.ins().fadd(s012, sq[3]);
            let t = g.b.ins().load(types::F64, flags, ctl_p, (CTL_TRAP * 8) as i32);
            let t2 = g.min(t, r2);
            g.b.ins().store(flags, t2, ctl_p, (CTL_TRAP * 8) as i32);
            set(&mut g, STATE_ROUT, r2);
            if !s.check_bailout {
                g.b.ins().jump(head, &[]);
                continue;
            }
            // NaN counts as escaped: `inside` is false for NaN.
            let bail2 = g.b.ins().load(types::F64, flags, ctl_p, (CTL_BAIL2 * 8) as i32);
            let inside = g.b.ins().fcmp(FloatCC::LessThanOrEqual, r2, bail2);
            let outside = g.b.ins().icmp_imm_s(IntCC::Equal, inside, 0);
            let mut esc = g.b.ins().band(check, outside);
            if spec.min_iterations > 0 {
                let nv = g.b.use_var(n);
                let enough = g.b.ins().icmp_imm_s(IntCC::UnsignedGreaterThanOrEqual, nv, spec.min_iterations as i64);
                esc = g.b.ins().band(esc, enough);
            }
            let escape = g.b.create_block();
            g.b.ins().brif(esc, escape, &[], head, &[]);
            g.b.switch_to_block(escape);
            let one = g.b.ins().iconst(types::I32, 1);
            g.b.def_var(escaped, one);
            // Overflow in the last step: the estimate uses the state before it.
            let a = g.b.ins().fabs(r2);
            let inf = g.b.ins().f64const(f64::INFINITY);
            let finite = g.b.ins().fcmp(FloatCC::LessThan, a, inf);
            for k in [0, 1, 2, 3, STATE_DR, STATE_ROLD, STATE_DIST] {
                let p = prev(&mut g, k);
                let cur = get(&mut g, k);
                let v = g.b.ins().select(finite, cur, p);
                set(&mut g, k, v);
            }
            g.b.ins().jump(exit, &[]);
        }

        // Exit: the results.
        g.b.switch_to_block(exit);
        let nv = g.b.use_var(n);
        let nf = g.b.ins().fcvt_from_uint(types::F64, nv);
        g.b.ins().store(flags, nf, ctl_p, (CTL_N * 8) as i32);
        let e = g.b.use_var(escaped);
        let ef = g.b.ins().fcvt_from_uint(types::F64, e);
        g.b.ins().store(flags, ef, ctl_p, (CTL_ESCAPED * 8) as i32);
        g.b.ins().return_(&[]);
        let ok = g.ok;
        let mut b = g.b;
        b.seal_all_blocks();
        b.finalize(frontend);
        if !ok {
            return None;
        }
    }
    module.define_function(id, &mut ctx).ok()?;
    module.clear_context(&mut ctx);
    module.finalize_definitions().ok()?;
    Some(module.get_finalized_function(id) as usize)
}
