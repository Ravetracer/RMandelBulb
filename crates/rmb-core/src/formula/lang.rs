// SPDX-License-Identifier: LGPL-2.1-or-later

//! The formula language: a small scalar language for fractal iterations.
//!
//! One formula source compiles to WGSL (GPU renderer) and to closures over `f64` registers
//! (CPU renderer, picking, tests), so both renderers always iterate the same math.
//!
//! ```text
//! formula "Amazing Box" {
//!     category "Boxes"
//!     de linear
//!     alias "Amazing Box"
//!     param scale "Scale" = 2.0 [-4, 4]
//!     param fold "Fold" = 1.0 [0, 3]
//!     init { let fold2 = fold * 2.0; }
//!     iter {
//!         x = abs(x + fold) - abs(x - fold) - x;
//!         if r2 < 1.0 { ... } else { ... }
//!         dr = dr * abs(scale) + 1.0;
//!     }
//! }
//! ```
//!
//! Values are scalars; comparisons and `&&`, `||`, `!` give booleans for `if` and `sel`.
//! State variables: `x y z w` (the point), `cx cy cz cw` (the constant: pixel position or the
//! Julia seed), `dr` (running derivative for the distance estimate), `i` (iteration index,
//! read only), `rout` (squared length after the last counted iteration, kept by the hybrid
//! loop), `rold` (`rout` before this iteration), `px py pz` (the point's original position,
//! read only) and `a0` … `a7` (scratch values kept over the iterations of one point, start at
//! 0; Mandelbulb3D formulas keep e.g. a varying scale there), `julia` (1 in Julia mode, else 0;
//! read only). `let` declares a mutable local. `init` runs once per render on the CPU: its
//! top-level `let`s become read-only constants of `iter` (e.g. a rotation matrix).
//! `setcount(slot, count)` (in `iter`) sets the iteration count of hybrid slot `slot` (1-based,
//! rounded; numbers outside the hybrid are ignored) for the rest of the point's orbit
//! (Mandelbulb3D's `_Cond*` formulas); the new count applies the next time the slot is entered.
//!
//! Helpers that the parser writes out into the scalar statements above (the compilers never
//! see them): functions (`fn name(a, v: vec3) = value` or `{ …; return value }`, expanded at
//! every call with their arguments copied into new locals), vectors of 2 to 4 numbers
//! (`vec3(…)`, the state vectors `xyz` …, parts `v.zyx`, element-wise arithmetic and
//! functions, `dot` `length` `normalize` `cross`; a vector variable is one local per part) and
//! `enum("A", "B")` parameters (`mode == "B"` compares with the option's number). Values used
//! more than once by the expansion go into new locals first (`Scope::pre`).

use std::fmt;

/// Names of the state registers, in register order.
pub const STATE_NAMES: [&str; 24] = [
    "x", "y", "z", "w", "cx", "cy", "cz", "cw", "dr", "i", "rout", "rold", "px", "py", "pz", "a0", "a1", "a2", "a3", "a4", "a5", "a6", "a7", "julia",
];
pub const STATE_COUNT: usize = STATE_NAMES.len();
/// Register index of the derivative.
pub const STATE_DR: usize = 8;
/// Register index of the iteration counter (read only).
pub const STATE_ITER: usize = 9;
pub const STATE_ROUT: usize = 10;
pub const STATE_ROLD: usize = 11;
/// First of the three original position registers (read only).
pub const STATE_PX: usize = 12;
/// First of the eight scratch registers.
pub const STATE_AUX: usize = 15;
/// Julia mode flag (read only).
pub const STATE_JULIA: usize = 23;

/// State registers formulas may not assign.
pub fn is_read_only(i: usize) -> bool {
    i == STATE_ITER || i == STATE_JULIA || (STATE_PX..STATE_PX + 3).contains(&i)
}

#[derive(Debug, Clone)]
pub struct LangError {
    pub line: usize,
    pub msg: String,
}

impl fmt::Display for LangError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.msg)
    }
}

impl std::error::Error for LangError {}

type Res<T> = Result<T, LangError>;

// ---------------------------------------------------------------- lexer

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    Str(String),
    Sym(&'static str),
    Eof,
}

const SYMBOLS: [&str; 29] = [
    "+=", "-=", "*=", "/=", "==", "!=", "<=", ">=", "&&", "||", "..", "+", "-", "*", "/", "%", "<", ">", "=", "!", "(", ")", "{", "}", "[",
    "]", ",", ".", ":",
];

fn lex(src: &str) -> Res<Vec<(Tok, usize)>> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut line = 1;
    while i < b.len() {
        let c = b[i];
        if c == b'\n' {
            line += 1;
            i += 1;
        } else if c.is_ascii_whitespace() {
            i += 1;
        } else if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if c == b';' {
            // Statement separators are optional; `;` is accepted and ignored.
            i += 1;
        } else if c.is_ascii_digit() || (c == b'.' && b.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let start = i;
            while i < b.len() && (b[i].is_ascii_digit() || (b[i] == b'.' && b.get(i + 1) != Some(&b'.'))) {
                i += 1;
            }
            if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
                i += 1;
                if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
                    i += 1;
                }
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
            }
            let s = &src[start..i];
            let v = s.parse::<f64>().map_err(|_| LangError { line, msg: format!("bad number '{s}'") })?;
            out.push((Tok::Num(v), line));
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            out.push((Tok::Ident(src[start..i].to_string()), line));
        } else if c == b'"' {
            let start = i + 1;
            i += 1;
            while i < b.len() && b[i] != b'"' {
                if b[i] == b'\n' {
                    line += 1;
                }
                i += 1;
            }
            if i >= b.len() {
                return Err(LangError { line, msg: "unterminated string".into() });
            }
            out.push((Tok::Str(src[start..i].to_string()), line));
            i += 1;
        } else {
            let sym = SYMBOLS.iter().find(|s| src[i..].starts_with(**s)).ok_or_else(|| LangError { line, msg: format!("unexpected character '{}'", c as char) })?;
            out.push((Tok::Sym(sym), line));
            i += sym.len();
        }
    }
    out.push((Tok::Eof, line));
    Ok(out)
}

// ---------------------------------------------------------------- AST

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VarRef {
    /// State register (`STATE_NAMES`).
    State(usize),
    /// Parameter or `init` constant of the formula (parameters first).
    Param(usize),
    /// Local variable.
    Local(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    And,
    Or,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Func {
    Abs,
    Sqrt,
    InvSqrt,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Atan2,
    Exp,
    Log,
    Pow,
    Floor,
    Ceil,
    Fract,
    Round,
    Min,
    Max,
    Clamp,
    Sign,
    Sinh,
    Cosh,
    Tanh,
    Mix,
    Step,
    Smoothstep,
    Sqr,
    /// Rounds to 32-bit float precision (Mandelbulb3D's Single options).
    Single,
    Select,
    /// `mapxy(n, u, v, ch)`: channel `ch` of Mandelbulb3D map `n` at `u`, `v` (0..1, tiled).
    MapXY,
    /// `mapsph(n, x, y, z, ch)`: channel `ch` of map `n` in the direction (`x`, `y`, `z`).
    MapSphere,
}

impl Func {
    fn from_name(s: &str) -> Option<(Func, usize)> {
        use Func::*;
        Some(match s {
            "abs" => (Abs, 1),
            "sqrt" => (Sqrt, 1),
            "rsqrt" => (InvSqrt, 1),
            "sin" => (Sin, 1),
            "cos" => (Cos, 1),
            "tan" => (Tan, 1),
            "asin" => (Asin, 1),
            "acos" => (Acos, 1),
            "atan" => (Atan, 1),
            "atan2" => (Atan2, 2),
            "exp" => (Exp, 1),
            "log" => (Log, 1),
            "pow" => (Pow, 2),
            "floor" => (Floor, 1),
            "ceil" => (Ceil, 1),
            "fract" => (Fract, 1),
            "round" => (Round, 1),
            "min" => (Min, 2),
            "max" => (Max, 2),
            "clamp" => (Clamp, 3),
            "sign" => (Sign, 1),
            "sinh" => (Sinh, 1),
            "cosh" => (Cosh, 1),
            "tanh" => (Tanh, 1),
            "mix" => (Mix, 3),
            "step" => (Step, 2),
            "smoothstep" => (Smoothstep, 3),
            "sqr" => (Sqr, 1),
            "single" => (Single, 1),
            "sel" => (Select, 3),
            "mapxy" => (MapXY, 4),
            "mapsph" => (MapSphere, 5),
            _ => return None,
        })
    }
}

#[derive(Clone, Debug)]
pub enum Expr {
    Num(f64),
    Var(VarRef),
    Neg(Box<Expr>),
    Not(Box<Expr>),
    Bin(BinOp, Box<Expr>, Box<Expr>),
    Call(Func, Vec<Expr>),
}

#[derive(Clone, Debug)]
pub enum Stmt {
    /// Declares (and initializes) a local; `Param` targets in `init` define constants.
    Let(VarRef, Expr),
    Assign(VarRef, Expr),
    If(Expr, Vec<Stmt>, Vec<Stmt>),
    /// `for v in a..b`: counter local, start, end (exclusive), body.
    For(usize, i64, i64, Vec<Stmt>),
    /// `loop { … }`: repeats until `break` (capped at `LOOP_CAP` rounds).
    Loop(Vec<Stmt>),
    Break,
    Continue,
    /// `setcount(slot, count)`: sets the iteration count of hybrid slot `slot` (1-based).
    SetCount(Expr, Expr),
}

/// Slots `setcount` can address (the hybrid's slot limit, `scene::MAX_SLOTS`).
pub const COUNT_SLOTS: usize = crate::scene::MAX_SLOTS;

/// Rounds a `loop` runs at most (a formula must never hang the GPU).
pub const LOOP_CAP: u32 = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum DeKind {
    /// `0.5 * r * ln(r) / dr`: power formulas (bulbs, quaternions).
    #[default]
    Log,
    /// `r / |dr|`: folding / IFS formulas (boxes, sponges).
    Linear,
    /// Numerical gradient of the escape potential (no derivative needed).
    Numeric,
    /// Distance-estimated IFS (Mandelbulb3D's dIFS): shapes write their distance into `rout`,
    /// transforms scale `a0`; the estimate is the smallest `rout / a0` over the iterations.
    Difs,
    /// `max(|x|, |y|, |z|) / |dr|`: box-like folds (Mandelbulber's max axis estimate).
    MaxAxis,
    /// The formula computes the estimate itself into `dist` (the register `a7`); its value
    /// after the last iteration is the distance, escaped or not (Kleinian groups, any shape).
    Custom,
}

/// Register the `dist` name of custom estimates stands for (`a7`).
pub const STATE_DIST: usize = STATE_AUX + 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ParamKind {
    #[default]
    Float,
    Int,
    Bool,
    /// Degrees in the UI and in the value.
    Angle,
    /// One of named options (`ParamDef::options`); the value is the option's number from 0.
    Enum,
}

/// Another name of a formula. `params` maps the other program's option order to parameter
/// identifiers (`_` skips an option); empty means "same order".
#[derive(Clone, Debug)]
pub struct Alias {
    pub name: String,
    pub params: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct ParamDef {
    pub ident: String,
    pub label: String,
    pub default: f64,
    pub min: f64,
    pub max: f64,
    pub kind: ParamKind,
    /// The option names of an `enum` parameter.
    pub options: Vec<String>,
}

/// A parsed and resolved formula.
#[derive(Clone, Debug)]
pub struct FormulaDef {
    pub name: String,
    pub category: String,
    pub description: String,
    pub de: DeKind,
    /// Other names (e.g. MB3D formula names) that map to this formula on import.
    pub aliases: Vec<Alias>,
    /// Default iteration count of a hybrid slot with this formula.
    pub iterations: u32,
    /// The formula only transforms the point (no `+ c`): skipped for the escape test and not
    /// counted as an iteration (as in Mandelbulb3D).
    pub transform: bool,
    /// Multiplier of the distance estimate when this formula is in the hybrid.
    pub de_scale: f64,
    pub params: Vec<ParamDef>,
    /// Names of the `init` constants (indices after the parameters).
    pub derived: Vec<String>,
    pub init: Vec<Stmt>,
    pub init_locals: usize,
    pub iter: Vec<Stmt>,
    /// Local names of `iter`, by index (for readable WGSL).
    pub locals: Vec<String>,
    /// `iter` sets iteration counts of hybrid slots (`setcount`).
    pub sets_counts: bool,
    /// Bailout radius the formula needs (`bailout`; Mandelbulb3D's RStop), set when the
    /// formula is chosen.
    pub bailout: Option<f64>,
    /// Julia constant that shows the formula's typical shape (`julia x y z`); choosing the
    /// formula as the only one turns Julia mode on with it.
    pub julia: Option<[f64; 3]>,
    /// Iteration count the formula needs alone (`maxiter`), set when it is chosen.
    pub max_iterations: Option<u32>,
    /// Camera position that frames the default shape (`view x y z`), looking at `target`
    /// (`target x y z`, default the origin).
    pub view: Option<[f64; 3]>,
    pub target: Option<[f64; 3]>,
}

impl FormulaDef {
    pub fn param_count(&self) -> usize {
        self.params.len()
    }

    /// Parameters plus `init` constants.
    pub fn constant_count(&self) -> usize {
        self.params.len() + self.derived.len()
    }

    pub fn default_values(&self) -> Vec<f64> {
        self.params.iter().map(|p| p.default).collect()
    }
}

// ---------------------------------------------------------------- parser

/// A function of the formula (`fn name(a, v: vec3) { …; return value }` or `fn name(a) =
/// value`), expanded at every call: the backends only ever see scalar statements.
#[derive(Clone, Debug)]
struct FnDef {
    name: String,
    /// Parameter names and sizes (0: number, 2–4: vector).
    params: Vec<(String, usize)>,
    /// Token position of the body (`{` or the expression after `=`).
    body: usize,
    expr_form: bool,
}

/// Vector functions of the language (besides the element-wise use of the scalar ones).
const VECTOR_FUNCS: [&str; 7] = ["vec2", "vec3", "vec4", "dot", "length", "cross", "normalize"];

/// Calls nested deeper than this are taken as recursion.
const MAX_CALL_DEPTH: usize = 32;

struct Parser {
    toks: Vec<(Tok, usize)>,
    pos: usize,
    /// Functions of the formula being parsed.
    funcs: Vec<FnDef>,
    /// Functions being expanded (recursion check).
    calls: Vec<String>,
}

/// What a name stands for.
#[derive(Clone, Debug)]
enum Bound {
    Scalar(VarRef),
    /// Vector: its components.
    Vector(Vec<VarRef>),
}

/// A parsed value: a number or condition, or a vector (2 to 4 numbers).
enum Val {
    S(Expr),
    V(Vec<Expr>),
}

/// Name resolution scope while parsing a block.
struct Scope<'a> {
    params: &'a [ParamDef],
    derived: Vec<String>,
    /// Stack of block scopes: name and what it stands for.
    frames: Vec<Vec<(String, Bound)>>,
    local_names: Vec<String>,
    /// In `init`: top-level `let`s define constants.
    init: bool,
    /// Nesting depth of loops (`break` / `continue` are allowed inside).
    loops: usize,
    /// Statements that must run before the statement being parsed (function bodies, values
    /// used more than once by vector operations).
    pre: Vec<Stmt>,
    /// First frame name lookup sees (a function body sees only its own frames).
    base: usize,
    /// In a function body: the state variables are not visible.
    in_fn: bool,
}

/// State registers as vectors.
const STATE_VECTORS: [(&str, usize, usize); 5] = [("xyz", 0, 3), ("xyzw", 0, 4), ("cxyz", 4, 3), ("cxyzw", 4, 4), ("pxyz", STATE_PX, 3)];

const COMPONENTS: [&str; 4] = ["x", "y", "z", "w"];

impl<'a> Scope<'a> {
    fn new(params: &'a [ParamDef], derived: Vec<String>, init: bool) -> Self {
        Scope { params, derived, frames: vec![Vec::new()], local_names: Vec::new(), init, loops: 0, pre: Vec::new(), base: 0, in_fn: false }
    }

    fn resolve(&self, name: &str) -> Option<Bound> {
        for f in self.frames[self.base..].iter().rev() {
            if let Some((_, b)) = f.iter().rev().find(|(n, _)| n == name) {
                return Some(b.clone());
            }
        }
        let np = self.params.len();
        if let Some(i) = self.derived.iter().position(|n| n == name) {
            return Some(Bound::Scalar(VarRef::Param(np + i)));
        }
        // Vector constants of `init` (components named `v.x`, `v.y`, …).
        let comps: Vec<VarRef> =
            COMPONENTS.iter().map_while(|c| self.derived.iter().rposition(|n| *n == format!("{name}.{c}")).map(|i| VarRef::Param(np + i))).collect();
        if comps.len() >= 2 {
            return Some(Bound::Vector(comps));
        }
        if let Some(i) = self.params.iter().position(|p| p.ident == name) {
            return Some(Bound::Scalar(VarRef::Param(i)));
        }
        if self.init || self.in_fn {
            return None;
        }
        if let Some(i) = STATE_NAMES.iter().position(|n| *n == name) {
            return Some(Bound::Scalar(VarRef::State(i)));
        }
        if let Some((_, first, n)) = STATE_VECTORS.iter().find(|(v, ..)| *v == name) {
            return Some(Bound::Vector((*first..first + n).map(VarRef::State).collect()));
        }
        // The estimate of `de custom` formulas.
        (name == "dist").then_some(Bound::Scalar(VarRef::State(STATE_DIST)))
    }

    fn local(&mut self, name: &str) -> VarRef {
        self.local_names.push(name.to_string());
        VarRef::Local(self.local_names.len() - 1)
    }

    fn declare(&mut self, name: &str) -> VarRef {
        if self.init && self.frames.len() == 1 {
            self.derived.push(name.to_string());
            return VarRef::Param(self.params.len() + self.derived.len() - 1);
        }
        let v = self.local(name);
        self.frames.last_mut().expect("scope frame").push((name.to_string(), Bound::Scalar(v)));
        v
    }

    fn declare_vector(&mut self, name: &str, n: usize) -> Vec<VarRef> {
        if self.init && self.frames.len() == 1 {
            return COMPONENTS[..n]
                .iter()
                .map(|c| {
                    self.derived.push(format!("{name}.{c}"));
                    VarRef::Param(self.params.len() + self.derived.len() - 1)
                })
                .collect();
        }
        let comps: Vec<VarRef> = COMPONENTS[..n].iter().map(|c| self.local(&format!("{name}_{c}"))).collect();
        self.frames.last_mut().expect("scope frame").push((name.to_string(), Bound::Vector(comps.clone())));
        comps
    }

    /// `e` as an expression that may be used several times: a number or variable as it is,
    /// anything else through a new local computed before the statement.
    fn share(&mut self, e: Expr) -> Expr {
        if matches!(e, Expr::Num(_) | Expr::Var(_)) {
            return e;
        }
        let t = self.local("t");
        self.pre.push(Stmt::Let(t, e));
        Expr::Var(t)
    }
}

/// True if `e` reads `v`.
fn reads(e: &Expr, v: VarRef) -> bool {
    match e {
        Expr::Num(_) => false,
        Expr::Var(r) => *r == v,
        Expr::Neg(a) | Expr::Not(a) => reads(a, v),
        Expr::Bin(_, a, b) => reads(a, v) || reads(b, v),
        Expr::Call(_, args) => args.iter().any(|a| reads(a, v)),
    }
}

/// The components a swizzle like `xy` or `zyx` picks out of a vector of `n` (at most 4).
fn swizzle(sw: &str, n: usize) -> Option<Vec<usize>> {
    let picks: Vec<usize> = sw.chars().map(|c| COMPONENTS.iter().position(|k| k.starts_with(c)).filter(|&i| i < n)).collect::<Option<_>>()?;
    (1..=4).contains(&picks.len()).then_some(picks)
}

impl Parser {
    fn new(toks: Vec<(Tok, usize)>) -> Parser {
        Parser { toks, pos: 0, funcs: Vec::new(), calls: Vec::new() }
    }

    fn peek(&self) -> &Tok {
        &self.toks[self.pos].0
    }

    fn peek_ident(&self, word: &str) -> bool {
        matches!(self.peek(), Tok::Ident(s) if s == word)
    }

    fn line(&self) -> usize {
        self.toks[self.pos].1
    }

    fn err<T>(&self, msg: impl Into<String>) -> Res<T> {
        Err(LangError { line: self.line(), msg: msg.into() })
    }

    fn next(&mut self) -> Tok {
        let t = self.toks[self.pos].0.clone();
        if self.pos + 1 < self.toks.len() {
            self.pos += 1;
        }
        t
    }

    fn eat(&mut self, sym: &str) -> bool {
        if matches!(self.peek(), Tok::Sym(s) if *s == sym) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, sym: &str) -> Res<()> {
        if self.eat(sym) { Ok(()) } else { self.err(format!("expected '{sym}', found {:?}", self.peek())) }
    }

    fn ident(&mut self) -> Res<String> {
        match self.next() {
            Tok::Ident(s) => Ok(s),
            t => self.err(format!("expected a name, found {t:?}")),
        }
    }

    fn string(&mut self) -> Res<String> {
        match self.next() {
            Tok::Str(s) => Ok(s),
            t => self.err(format!("expected a string, found {t:?}")),
        }
    }

    fn number(&mut self) -> Res<f64> {
        let neg = self.eat("-");
        match self.next() {
            Tok::Num(v) => Ok(if neg { -v } else { v }),
            Tok::Ident(s) if s == "pi" => Ok(if neg { -std::f64::consts::PI } else { std::f64::consts::PI }),
            t => self.err(format!("expected a number, found {t:?}")),
        }
    }

    /// A type after `:`: `float` (0) or `vec2` … `vec4`.
    fn type_size(&mut self) -> Res<usize> {
        match self.ident()?.as_str() {
            "float" => Ok(0),
            "vec2" => Ok(2),
            "vec3" => Ok(3),
            "vec4" => Ok(4),
            t => self.err(format!("unknown type '{t}' (float, vec2, vec3, vec4)")),
        }
    }

    fn formula(&mut self) -> Res<FormulaDef> {
        let kw = self.ident()?;
        if kw != "formula" {
            return self.err(format!("expected 'formula', found '{kw}'"));
        }
        let name = self.string()?;
        self.expect("{")?;
        self.funcs.clear();
        let mut f = FormulaDef {
            name,
            category: "Other".into(),
            description: String::new(),
            de: DeKind::Log,
            aliases: Vec::new(),
            iterations: 1,
            transform: false,
            de_scale: 1.0,
            params: Vec::new(),
            derived: Vec::new(),
            init: Vec::new(),
            init_locals: 0,
            iter: Vec::new(),
            locals: Vec::new(),
            sets_counts: false,
            bailout: None,
            julia: None,
            max_iterations: None,
            view: None,
            target: None,
        };
        let mut has_iter = false;
        while !self.eat("}") {
            let key = self.ident()?;
            match key.as_str() {
                "category" => f.category = self.string()?,
                "description" => f.description = self.string()?,
                "alias" => {
                    let name = self.string()?;
                    let mut params = Vec::new();
                    if self.eat("(") {
                        loop {
                            params.push(self.ident()?);
                            if self.eat(")") {
                                break;
                            }
                            self.expect(",")?;
                        }
                    }
                    f.aliases.push(Alias { name, params });
                }
                "transform" => f.transform = true,
                "iterations" => f.iterations = self.number()? as u32,
                "descale" => f.de_scale = self.number()?,
                "bailout" => f.bailout = Some(self.number()?),
                "julia" => f.julia = Some([self.number()?, self.number()?, self.number()?]),
                "view" => f.view = Some([self.number()?, self.number()?, self.number()?]),
                "target" => f.target = Some([self.number()?, self.number()?, self.number()?]),
                "maxiter" => f.max_iterations = Some(self.number()?.max(1.0) as u32),
                "de" => {
                    f.de = match self.ident()?.as_str() {
                        "log" => DeKind::Log,
                        "linear" => DeKind::Linear,
                        "numeric" => DeKind::Numeric,
                        "difs" => DeKind::Difs,
                        "maxaxis" => DeKind::MaxAxis,
                        "custom" => DeKind::Custom,
                        o => return self.err(format!("unknown DE kind '{o}'")),
                    }
                }
                "param" => {
                    let ident = self.ident()?;
                    let label = self.string()?;
                    self.expect("=")?;
                    let default = self.number()?;
                    let (mut min, mut max) = (default.min(0.0), default.max(1.0) * 2.0);
                    if self.eat("[") {
                        min = self.number()?;
                        self.expect(",")?;
                        max = self.number()?;
                        self.expect("]")?;
                    }
                    let kind = match self.peek() {
                        Tok::Ident(k) if k == "int" => ParamKind::Int,
                        Tok::Ident(k) if k == "bool" => ParamKind::Bool,
                        Tok::Ident(k) if k == "angle" => ParamKind::Angle,
                        Tok::Ident(k) if k == "enum" => ParamKind::Enum,
                        _ => ParamKind::Float,
                    };
                    if kind != ParamKind::Float {
                        self.pos += 1;
                    }
                    let mut options = Vec::new();
                    if kind == ParamKind::Enum {
                        self.expect("(")?;
                        loop {
                            options.push(self.string()?);
                            if self.eat(")") {
                                break;
                            }
                            self.expect(",")?;
                        }
                        (min, max) = (0.0, (options.len() - 1) as f64);
                        if default.fract() != 0.0 || !(min..=max).contains(&default) {
                            return self.err(format!("the default of '{ident}' must be the number of an option (0 to {max})"));
                        }
                    }
                    if kind == ParamKind::Bool {
                        (min, max) = (0.0, 1.0);
                    }
                    if kind == ParamKind::Angle && min == default.min(0.0) && max == default.max(1.0) * 2.0 {
                        (min, max) = (-180.0, 180.0);
                    }
                    if f.params.iter().any(|p| p.ident == ident) || STATE_NAMES.contains(&ident.as_str()) {
                        return self.err(format!("parameter '{ident}' is defined twice or shadows a state variable"));
                    }
                    f.params.push(ParamDef { ident, label, default, min, max, kind, options });
                }
                "fn" => self.function(&f)?,
                "init" => {
                    let mut sc = Scope::new(&f.params, Vec::new(), true);
                    self.expect("{")?;
                    f.init = self.block_body(&mut sc)?;
                    f.derived = sc.derived;
                    f.init_locals = sc.local_names.len();
                }
                "iter" => {
                    let mut sc = Scope::new(&f.params, f.derived.clone(), false);
                    self.expect("{")?;
                    f.iter = self.block_body(&mut sc)?;
                    f.locals = sc.local_names;
                    f.sets_counts = sets_counts(&f.iter);
                    has_iter = true;
                }
                o => return self.err(format!("unknown formula item '{o}'")),
            }
        }
        if !has_iter {
            return self.err(format!("formula '{}' has no iter block", f.name));
        }
        for a in &f.aliases {
            if let Some(bad) = a.params.iter().find(|p| *p != "_" && !f.params.iter().any(|q| q.ident == **p)) {
                return self.err(format!("alias '{}' maps to unknown parameter '{bad}'", a.name));
            }
        }
        Ok(f)
    }

    /// `fn name(a, v: vec3) { …; return value }` or `fn name(a) = value` (after `fn`): checks
    /// the body once with stand-in arguments and skips it.
    fn function(&mut self, f: &FormulaDef) -> Res<()> {
        let name = self.ident()?;
        if Func::from_name(&name).is_some() || VECTOR_FUNCS.contains(&name.as_str()) || self.funcs.iter().any(|g| g.name == name) {
            return self.err(format!("function '{name}' is defined twice or is a built-in function"));
        }
        self.expect("(")?;
        let mut params: Vec<(String, usize)> = Vec::new();
        if !self.eat(")") {
            loop {
                let p = self.ident()?;
                let n = if self.eat(":") { self.type_size()? } else { 0 };
                if params.iter().any(|(q, _)| *q == p) {
                    return self.err(format!("parameter '{p}' of '{name}' is defined twice"));
                }
                params.push((p, n));
                if self.eat(")") {
                    break;
                }
                self.expect(",")?;
            }
        }
        let expr_form = self.eat("=");
        if !expr_form && *self.peek() != Tok::Sym("{") {
            return self.err(format!("expected '{{' or '=' after the parameters of '{name}'"));
        }
        let args = params.iter().map(|(_, n)| if *n == 0 { Val::S(Expr::Num(0.0)) } else { Val::V(vec![Expr::Num(0.0); *n]) }).collect();
        self.funcs.push(FnDef { name, params, body: self.pos, expr_form });
        let mut sc = Scope::new(&f.params, f.derived.clone(), false);
        let (_, end) = self.call(&mut sc, self.funcs.len() - 1, args)?;
        self.pos = end;
        Ok(())
    }

    /// Expands function `k` with `args`: binds them to new locals, adds the body's statements
    /// to `sc.pre` and returns the value with the token position after the body.
    fn call(&mut self, sc: &mut Scope, k: usize, args: Vec<Val>) -> Res<(Val, usize)> {
        let fd = self.funcs[k].clone();
        if self.calls.contains(&fd.name) || self.calls.len() >= MAX_CALL_DEPTH {
            return self.err(format!("function '{}' calls itself", fd.name));
        }
        if args.len() != fd.params.len() {
            return self.err(format!("'{}' takes {} arguments, got {}", fd.name, fd.params.len(), args.len()));
        }
        let saved = (self.pos, sc.base, sc.in_fn, sc.loops);
        self.calls.push(fd.name.clone());
        sc.frames.push(Vec::new());
        sc.base = sc.frames.len() - 1;
        sc.in_fn = true;
        sc.loops = 0;
        let mut bad = None;
        for (i, (a, (pn, n))) in args.into_iter().zip(&fd.params).enumerate() {
            match (a, *n) {
                (Val::S(e), 0) if !is_bool(&e) => {
                    let v = sc.declare(pn);
                    sc.pre.push(Stmt::Let(v, e));
                }
                (Val::V(es), n) if es.len() == n => {
                    let vs = sc.declare_vector(pn, n);
                    sc.pre.extend(vs.into_iter().zip(es).map(|(v, e)| Stmt::Let(v, e)));
                }
                _ => bad = bad.or(Some(i)),
            }
        }
        let result = match bad {
            Some(i) => self.err(format!("argument {} of '{}' has the wrong type", i + 1, fd.name)),
            None => {
                self.pos = fd.body;
                self.function_body(sc, fd.expr_form)
            }
        };
        let end = self.pos;
        self.pos = saved.0;
        sc.frames.pop();
        (sc.base, sc.in_fn, sc.loops) = (saved.1, saved.2, saved.3);
        self.calls.pop();
        Ok((result?, end))
    }

    fn function_body(&mut self, sc: &mut Scope, expr_form: bool) -> Res<Val> {
        if expr_form {
            return self.val(sc);
        }
        self.expect("{")?;
        loop {
            if self.peek_ident("return") {
                self.pos += 1;
                let v = self.val(sc)?;
                if matches!(&v, Val::S(e) if is_bool(e)) {
                    return self.err("a function returns a number or a vector, not a condition");
                }
                self.expect("}")?;
                return Ok(v);
            }
            if matches!(self.peek(), Tok::Sym("}") | Tok::Eof) {
                return self.err("a function ends with 'return value'");
            }
            let s = self.stmt(sc)?;
            sc.pre.extend(s);
        }
    }

    /// Statements up to the closing `}` (already past the opening one).
    fn block_body(&mut self, sc: &mut Scope) -> Res<Vec<Stmt>> {
        let outer = std::mem::take(&mut sc.pre);
        let mut out = Vec::new();
        let res = loop {
            if self.eat("}") {
                break Ok(());
            }
            if *self.peek() == Tok::Eof {
                break self.err("missing '}'");
            }
            match self.stmt(sc) {
                Ok(s) => {
                    out.append(&mut sc.pre);
                    out.extend(s);
                }
                Err(e) => break Err(e),
            }
        };
        sc.pre = outer;
        res.map(|_| out)
    }

    fn nested_block(&mut self, sc: &mut Scope) -> Res<Vec<Stmt>> {
        self.expect("{")?;
        sc.frames.push(Vec::new());
        let b = self.block_body(sc);
        sc.frames.pop();
        b
    }

    /// One statement; values it needs first go to `sc.pre`.
    fn stmt(&mut self, sc: &mut Scope) -> Res<Vec<Stmt>> {
        let name = self.ident()?;
        match name.as_str() {
            "let" => {
                let n = self.ident()?;
                self.expect("=")?;
                match self.val(sc)? {
                    Val::S(e) => {
                        self.check_float(&e)?;
                        let v = sc.declare(&n);
                        Ok(vec![Stmt::Let(v, e)])
                    }
                    Val::V(es) => {
                        let vs = sc.declare_vector(&n, es.len());
                        Ok(vs.into_iter().zip(es).map(|(v, e)| Stmt::Let(v, e)).collect())
                    }
                }
            }
            "if" => Ok(vec![self.if_stmt(sc)?]),
            "for" => {
                let n = self.ident()?;
                if self.ident()? != "in" {
                    return self.err("expected 'in'");
                }
                let a = self.number()? as i64;
                self.expect("..")?;
                let b = self.number()? as i64;
                self.expect("{")?;
                sc.frames.push(Vec::new());
                let VarRef::Local(idx) = sc.declare(&n) else { return self.err("loop counter must be local") };
                sc.loops += 1;
                let body = self.block_body(sc);
                sc.loops -= 1;
                sc.frames.pop();
                Ok(vec![Stmt::For(idx, a, b, body?)])
            }
            "loop" => {
                sc.loops += 1;
                let body = self.nested_block(sc);
                sc.loops -= 1;
                Ok(vec![Stmt::Loop(body?)])
            }
            "setcount" if *self.peek() == Tok::Sym("(") => {
                if sc.init || sc.in_fn {
                    return self.err("'setcount' only works in 'iter'");
                }
                self.expect("(")?;
                let slot = self.expr(sc)?;
                self.check_float(&slot)?;
                self.expect(",")?;
                let count = self.expr(sc)?;
                self.check_float(&count)?;
                self.expect(")")?;
                Ok(vec![Stmt::SetCount(slot, count)])
            }
            "break" | "continue" => {
                if sc.loops == 0 {
                    return self.err(format!("'{name}' outside a loop"));
                }
                Ok(vec![if name == "break" { Stmt::Break } else { Stmt::Continue }])
            }
            "return" => self.err("'return' only as the last statement of a function"),
            _ => self.assign(sc, &name),
        }
    }

    /// `name = value` (also `+=` … and `name.xy = …` for vector parts).
    fn assign(&mut self, sc: &mut Scope, name: &str) -> Res<Vec<Stmt>> {
        let bound = sc.resolve(name).ok_or_else(|| LangError { line: self.line(), msg: format!("unknown variable '{name}'") })?;
        let mut targets = match bound {
            Bound::Scalar(v) => vec![v],
            Bound::Vector(vs) => vs,
        };
        let whole_vector = targets.len() > 1;
        if self.eat(".") {
            let sw = self.ident()?;
            if !whole_vector {
                return self.err(format!("'{name}' is a number, not a vector"));
            }
            let picks = swizzle(&sw, targets.len()).ok_or_else(|| LangError { line: self.line(), msg: format!("'{name}' has no part '{sw}'") })?;
            if (1..picks.len()).any(|i| picks[..i].contains(&picks[i])) {
                return self.err(format!("'{name}.{sw}' names a part twice"));
            }
            targets = picks.into_iter().map(|i| targets[i]).collect();
        }
        for t in &targets {
            match t {
                VarRef::Param(_) => return self.err(format!("'{name}' is a parameter and read only")),
                VarRef::State(s) if is_read_only(*s) => return self.err(format!("'{name}' is read only")),
                _ => {}
            }
        }
        let op = match self.next() {
            Tok::Sym("=") => None,
            Tok::Sym("+=") => Some(BinOp::Add),
            Tok::Sym("-=") => Some(BinOp::Sub),
            Tok::Sym("*=") => Some(BinOp::Mul),
            Tok::Sym("/=") => Some(BinOp::Div),
            t => return self.err(format!("expected an assignment after '{name}', found {t:?}")),
        };
        let mut rhs = match self.val(sc)? {
            Val::S(e) => {
                self.check_float(&e)?;
                if targets.len() == 1 {
                    vec![e]
                } else {
                    let e = sc.share(e);
                    vec![e; targets.len()]
                }
            }
            Val::V(es) if es.len() == targets.len() => es,
            Val::V(es) => return self.err(format!("a vector of {} assigned to {} values", es.len(), targets.len())),
        };
        if let Some(op) = op {
            rhs = rhs.into_iter().zip(&targets).map(|(e, t)| Expr::Bin(op, Box::new(Expr::Var(*t)), Box::new(e))).collect();
        }
        // Parts written before a later part reads them: compute all parts first.
        let clash = (1..targets.len()).any(|k| targets[..k].iter().any(|t| reads(&rhs[k], *t)));
        if !clash {
            return Ok(targets.into_iter().zip(rhs).map(|(t, e)| Stmt::Assign(t, e)).collect());
        }
        let temps: Vec<VarRef> = rhs.iter().map(|_| sc.local("t")).collect();
        let mut out: Vec<Stmt> = temps.iter().zip(rhs).map(|(t, e)| Stmt::Let(*t, e)).collect();
        out.extend(targets.into_iter().zip(temps).map(|(t, v)| Stmt::Assign(t, Expr::Var(v))));
        Ok(out)
    }

    fn if_stmt(&mut self, sc: &mut Scope) -> Res<Stmt> {
        let c = self.expr(sc)?;
        if !is_bool(&c) {
            return self.err("'if' needs a condition (comparison)");
        }
        let then = self.nested_block(sc)?;
        let mut els = Vec::new();
        if self.peek_ident("else") {
            self.pos += 1;
            if self.peek_ident("if") {
                self.pos += 1;
                els.push(self.if_stmt(sc)?);
            } else {
                els = self.nested_block(sc)?;
            }
        }
        Ok(Stmt::If(c, then, els))
    }

    fn check_float(&self, e: &Expr) -> Res<()> {
        if is_bool(e) { self.err("expected a number, found a condition") } else { Ok(()) }
    }

    /// A number or condition (no vector).
    fn expr(&mut self, sc: &mut Scope) -> Res<Expr> {
        match self.val(sc)? {
            Val::S(e) => Ok(e),
            Val::V(_) => self.err("expected a number, found a vector"),
        }
    }

    fn val(&mut self, sc: &mut Scope) -> Res<Val> {
        self.binary(sc, 0)
    }

    fn binary(&mut self, sc: &mut Scope, min_prec: u8) -> Res<Val> {
        let mut lhs = self.unary(sc)?;
        loop {
            let (op, prec) = match self.peek() {
                Tok::Sym("||") => (BinOp::Or, 1),
                Tok::Sym("&&") => (BinOp::And, 2),
                Tok::Sym("<") => (BinOp::Lt, 3),
                Tok::Sym("<=") => (BinOp::Le, 3),
                Tok::Sym(">") => (BinOp::Gt, 3),
                Tok::Sym(">=") => (BinOp::Ge, 3),
                Tok::Sym("==") => (BinOp::Eq, 3),
                Tok::Sym("!=") => (BinOp::Ne, 3),
                Tok::Sym("+") => (BinOp::Add, 4),
                Tok::Sym("-") => (BinOp::Sub, 4),
                Tok::Sym("*") => (BinOp::Mul, 5),
                Tok::Sym("/") => (BinOp::Div, 5),
                Tok::Sym("%") => (BinOp::Rem, 5),
                _ => break,
            };
            if prec < min_prec {
                break;
            }
            self.pos += 1;
            // An option of an enum parameter by name: `mode == "Box"`.
            if let (BinOp::Eq | BinOp::Ne, Tok::Str(s), Val::S(Expr::Var(VarRef::Param(k)))) = (op, self.peek().clone(), &lhs)
                && let Some(p) = sc.params.get(*k).filter(|p| !p.options.is_empty())
            {
                let Some(i) = p.options.iter().position(|o| *o == s) else {
                    return self.err(format!("'{}' has no option \"{s}\" ({})", p.ident, p.options.join(", ")));
                };
                self.pos += 1;
                let Val::S(l) = lhs else { unreachable!() };
                lhs = Val::S(Expr::Bin(op, Box::new(l), Box::new(Expr::Num(i as f64))));
                continue;
            }
            let rhs = self.binary(sc, prec + 1)?;
            lhs = self.combine(sc, op, lhs, rhs)?;
        }
        Ok(lhs)
    }

    /// `a op b` for numbers, conditions and vectors (element by element; a number goes with
    /// every element).
    fn combine(&self, sc: &mut Scope, op: BinOp, a: Val, b: Val) -> Res<Val> {
        let logic = matches!(op, BinOp::And | BinOp::Or);
        match (a, b) {
            (Val::S(a), Val::S(b)) => {
                if logic != is_bool(&a) || logic != is_bool(&b) {
                    return self.err(if logic { "'&&' and '||' need conditions on both sides" } else { "arithmetic or comparison on a condition" });
                }
                Ok(Val::S(Expr::Bin(op, Box::new(a), Box::new(b))))
            }
            (a, b) => {
                if !matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem) {
                    return self.err("comparisons and '&&', '||' work on numbers, not vectors (compare parts like v.x)");
                }
                let parts = |v: Val, sc: &mut Scope| -> Res<(Option<Vec<Expr>>, Option<Expr>)> {
                    match v {
                        Val::V(es) => Ok((Some(es), None)),
                        Val::S(e) if is_bool(&e) => self.err("arithmetic on a condition"),
                        Val::S(e) => Ok((None, Some(sc.share(e)))),
                    }
                };
                let (av, as_) = parts(a, sc)?;
                let (bv, bs) = parts(b, sc)?;
                let n = av.as_ref().or(bv.as_ref()).map_or(0, |v| v.len());
                if av.as_ref().is_some_and(|v| v.len() != n) || bv.as_ref().is_some_and(|v| v.len() != n) {
                    return self.err("vectors of different sizes");
                }
                let pick = |v: &Option<Vec<Expr>>, s: &Option<Expr>, i: usize| v.as_ref().map_or_else(|| s.clone().expect("scalar"), |v| v[i].clone());
                Ok(Val::V((0..n).map(|i| Expr::Bin(op, Box::new(pick(&av, &as_, i)), Box::new(pick(&bv, &bs, i)))).collect()))
            }
        }
    }

    fn unary(&mut self, sc: &mut Scope) -> Res<Val> {
        if self.eat("-") {
            let neg = |e: Expr| match e {
                Expr::Num(v) => Expr::Num(-v),
                e => Expr::Neg(Box::new(e)),
            };
            return match self.unary(sc)? {
                Val::S(e) => {
                    self.check_float(&e)?;
                    Ok(Val::S(neg(e)))
                }
                Val::V(es) => Ok(Val::V(es.into_iter().map(neg).collect())),
            };
        }
        if self.eat("!") {
            let e = self.expr_unary(sc)?;
            if !is_bool(&e) {
                return self.err("'!' needs a condition");
            }
            return Ok(Val::S(Expr::Not(Box::new(e))));
        }
        if self.eat("+") {
            return self.unary(sc);
        }
        let mut v = self.primary(sc)?;
        // Parts of a vector: `v.x`, `v.xy`, `v.zyx`, …
        while self.eat(".") {
            let sw = self.ident()?;
            let Val::V(es) = v else { return self.err(format!("'.{sw}' needs a vector")) };
            let picks = swizzle(&sw, es.len()).ok_or_else(|| LangError { line: self.line(), msg: format!("a vector of {} has no part '{sw}'", es.len()) })?;
            let es: Vec<Expr> = if (1..picks.len()).any(|i| picks[..i].contains(&picks[i])) { es.into_iter().map(|e| sc.share(e)).collect() } else { es };
            let mut parts: Vec<Expr> = picks.into_iter().map(|i| es[i].clone()).collect();
            v = if parts.len() == 1 { Val::S(parts.remove(0)) } else { Val::V(parts) };
        }
        Ok(v)
    }

    fn expr_unary(&mut self, sc: &mut Scope) -> Res<Expr> {
        match self.unary(sc)? {
            Val::S(e) => Ok(e),
            Val::V(_) => self.err("expected a number, found a vector"),
        }
    }

    /// Arguments of a call (after the `(`).
    fn args(&mut self, sc: &mut Scope) -> Res<Vec<Val>> {
        let mut args = Vec::new();
        if !self.eat(")") {
            loop {
                args.push(self.val(sc)?);
                if self.eat(")") {
                    break;
                }
                self.expect(",")?;
            }
        }
        Ok(args)
    }

    fn primary(&mut self, sc: &mut Scope) -> Res<Val> {
        match self.next() {
            Tok::Num(v) => Ok(Val::S(Expr::Num(v))),
            Tok::Sym("(") => {
                let v = self.val(sc)?;
                self.expect(")")?;
                Ok(v)
            }
            Tok::Ident(n) => {
                if self.eat("(") {
                    let args = self.args(sc)?;
                    if let Some(k) = self.funcs.iter().position(|f| f.name == n) {
                        return Ok(self.call(sc, k, args)?.0);
                    }
                    if VECTOR_FUNCS.contains(&n.as_str()) {
                        return self.vector_call(sc, &n, args);
                    }
                    return self.builtin_call(sc, &n, args);
                }
                match n.as_str() {
                    "pi" => Ok(Val::S(Expr::Num(std::f64::consts::PI))),
                    "tau" => Ok(Val::S(Expr::Num(std::f64::consts::TAU))),
                    _ => match sc.resolve(&n) {
                        Some(Bound::Scalar(v)) => Ok(Val::S(Expr::Var(v))),
                        Some(Bound::Vector(vs)) => Ok(Val::V(vs.into_iter().map(Expr::Var).collect())),
                        None => self.err(format!("unknown variable '{n}'")),
                    },
                }
            }
            t => self.err(format!("unexpected {t:?}")),
        }
    }

    /// A built-in scalar function; with vector arguments it works element by element.
    fn builtin_call(&mut self, sc: &mut Scope, n: &str, args: Vec<Val>) -> Res<Val> {
        let (func, arity) = Func::from_name(n).ok_or_else(|| LangError { line: self.line(), msg: format!("unknown function '{n}'") })?;
        if args.len() != arity {
            return self.err(format!("'{n}' takes {arity} arguments, got {}", args.len()));
        }
        let size = args.iter().find_map(|a| if let Val::V(es) = a { Some(es.len()) } else { None });
        let Some(size) = size else {
            let args: Vec<Expr> = args.into_iter().map(|a| if let Val::S(e) = a { e } else { unreachable!() }).collect();
            for (k, a) in args.iter().enumerate() {
                let want_bool = func == Func::Select && k == 0;
                if is_bool(a) != want_bool {
                    return self.err(format!("argument {} of '{n}' has the wrong type", k + 1));
                }
            }
            return Ok(Val::S(Expr::Call(func, args)));
        };
        if matches!(func, Func::MapXY | Func::MapSphere) {
            return self.err(format!("'{n}' takes numbers, not vectors"));
        }
        let mut cols: Vec<Result<Vec<Expr>, Expr>> = Vec::new();
        for (k, a) in args.into_iter().enumerate() {
            let want_bool = func == Func::Select && k == 0;
            match a {
                Val::V(es) if es.len() == size && !want_bool => cols.push(Ok(es)),
                Val::V(_) if want_bool => return self.err(format!("argument 1 of '{n}' must be a condition")),
                Val::V(_) => return self.err("vectors of different sizes"),
                Val::S(e) if is_bool(&e) != want_bool => return self.err(format!("argument {} of '{n}' has the wrong type", k + 1)),
                Val::S(e) => cols.push(Err(sc.share(e))),
            }
        }
        Ok(Val::V((0..size).map(|i| Expr::Call(func, cols.iter().map(|c| c.as_ref().map_or_else(|s| s.clone(), |v| v[i].clone())).collect())).collect()))
    }

    /// `vec2`/`vec3`/`vec4` (numbers and vectors joined), `dot`, `length`, `cross`, `normalize`.
    fn vector_call(&mut self, sc: &mut Scope, n: &str, args: Vec<Val>) -> Res<Val> {
        let number = |v: &Val| matches!(v, Val::S(e) if !is_bool(e));
        if args.iter().any(|a| matches!(a, Val::S(e) if is_bool(e))) {
            return self.err(format!("'{n}' takes numbers or vectors, not conditions"));
        }
        let shared = |v: Val, sc: &mut Scope| -> Vec<Expr> {
            match v {
                Val::S(e) => vec![sc.share(e)],
                Val::V(es) => es.into_iter().map(|e| sc.share(e)).collect(),
            }
        };
        let sum = |terms: Vec<Expr>| terms.into_iter().reduce(|a, b| Expr::Bin(BinOp::Add, Box::new(a), Box::new(b))).expect("terms");
        let mul = |a: Expr, b: Expr| Expr::Bin(BinOp::Mul, Box::new(a), Box::new(b));
        match n {
            "vec2" | "vec3" | "vec4" => {
                let size = (n.as_bytes()[3] - b'0') as usize;
                let es: Vec<Expr> = args
                    .into_iter()
                    .flat_map(|a| match a {
                        Val::S(e) => vec![e],
                        Val::V(es) => es,
                    })
                    .collect();
                match es.len() {
                    1 => {
                        let e = sc.share(es.into_iter().next().expect("one"));
                        Ok(Val::V(vec![e; size]))
                    }
                    k if k == size => Ok(Val::V(es)),
                    k => self.err(format!("'{n}' needs {size} numbers (or one), got {k}")),
                }
            }
            "dot" => {
                let [a, b]: [Val; 2] = args.try_into().map_err(|_| LangError { line: self.line(), msg: "'dot' takes 2 arguments".into() })?;
                match (a, b) {
                    (Val::S(a), Val::S(b)) => Ok(Val::S(mul(a, b))),
                    (Val::V(a), Val::V(b)) if a.len() == b.len() => Ok(Val::S(sum(a.into_iter().zip(b).map(|(x, y)| mul(x, y)).collect()))),
                    _ => self.err("'dot' needs two vectors of the same size"),
                }
            }
            "length" | "normalize" => {
                let [a]: [Val; 1] = args.try_into().map_err(|_| LangError { line: self.line(), msg: format!("'{n}' takes 1 argument") })?;
                if number(&a) {
                    let Val::S(e) = a else { unreachable!() };
                    return Ok(Val::S(Expr::Call(if n == "length" { Func::Abs } else { Func::Sign }, vec![e])));
                }
                let es = shared(a, sc);
                let len2 = sum(es.iter().map(|e| mul(e.clone(), e.clone())).collect());
                if n == "length" {
                    return Ok(Val::S(Expr::Call(Func::Sqrt, vec![len2])));
                }
                let inv = sc.share(Expr::Call(Func::InvSqrt, vec![len2]));
                Ok(Val::V(es.into_iter().map(|e| mul(e, inv.clone())).collect()))
            }
            "cross" => {
                let [a, b]: [Val; 2] = args.try_into().map_err(|_| LangError { line: self.line(), msg: "'cross' takes 2 arguments".into() })?;
                if !matches!((&a, &b), (Val::V(x), Val::V(y)) if x.len() == 3 && y.len() == 3) {
                    return self.err("'cross' needs two vec3");
                }
                let (a, b) = (shared(a, sc), shared(b, sc));
                let c = |i: usize, j: usize| Expr::Bin(BinOp::Sub, Box::new(mul(a[i].clone(), b[j].clone())), Box::new(mul(a[j].clone(), b[i].clone())));
                Ok(Val::V(vec![c(1, 2), c(2, 0), c(0, 1)]))
            }
            _ => self.err(format!("unknown function '{n}'")),
        }
    }
}

/// True if the statements read or write state register `idx`.
pub fn uses_state(stmts: &[Stmt], idx: usize) -> bool {
    fn ex(e: &Expr, idx: usize) -> bool {
        match e {
            Expr::Var(VarRef::State(i)) => *i == idx,
            Expr::Neg(a) | Expr::Not(a) => ex(a, idx),
            Expr::Bin(_, a, b) => ex(a, idx) || ex(b, idx),
            Expr::Call(_, args) => args.iter().any(|a| ex(a, idx)),
            _ => false,
        }
    }
    stmts.iter().any(|s| match s {
        Stmt::Let(v, e) | Stmt::Assign(v, e) => *v == VarRef::State(idx) || ex(e, idx),
        Stmt::If(c, t, e) => ex(c, idx) || uses_state(t, idx) || uses_state(e, idx),
        Stmt::For(_, _, _, b) | Stmt::Loop(b) => uses_state(b, idx),
        Stmt::Break | Stmt::Continue => false,
        Stmt::SetCount(a, b) => ex(a, idx) || ex(b, idx),
    })
}

/// True if the statements contain `setcount`.
pub fn sets_counts(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::SetCount(..) => true,
        Stmt::If(_, t, e) => sets_counts(t) || sets_counts(e),
        Stmt::For(_, _, _, b) | Stmt::Loop(b) => sets_counts(b),
        _ => false,
    })
}

/// The map number arguments of all map lookups (`mapxy`, `mapsph`) in `stmts`.
pub fn map_number_args(stmts: &[Stmt]) -> Vec<Expr> {
    fn ex(e: &Expr, out: &mut Vec<Expr>) {
        match e {
            Expr::Call(f, args) => {
                if matches!(f, Func::MapXY | Func::MapSphere) {
                    out.push(args[0].clone());
                }
                args.iter().for_each(|a| ex(a, out));
            }
            Expr::Neg(a) | Expr::Not(a) => ex(a, out),
            Expr::Bin(_, a, b) => {
                ex(a, out);
                ex(b, out);
            }
            _ => {}
        }
    }
    fn st(stmts: &[Stmt], out: &mut Vec<Expr>) {
        for s in stmts {
            match s {
                Stmt::Let(_, e) | Stmt::Assign(_, e) => ex(e, out),
                Stmt::If(c, t, e) => {
                    ex(c, out);
                    st(t, out);
                    st(e, out);
                }
                Stmt::For(_, _, _, b) | Stmt::Loop(b) => st(b, out),
                Stmt::Break | Stmt::Continue => {}
                Stmt::SetCount(a, b) => {
                    ex(a, out);
                    ex(b, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    st(stmts, &mut out);
    out
}

pub fn is_bool(e: &Expr) -> bool {
    match e {
        Expr::Not(_) => true,
        Expr::Bin(op, ..) => matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne | BinOp::And | BinOp::Or),
        _ => false,
    }
}

/// Parses a formula library source (any number of `formula` blocks).
pub fn parse_library(src: &str) -> Result<Vec<FormulaDef>, LangError> {
    Ok(parse_library_texts(src)?.into_iter().map(|(d, _)| d).collect())
}

/// [`parse_library`] with the source text of each formula (its lines from `formula` to the
/// closing brace, with the comment lines right above it).
pub fn parse_library_texts(src: &str) -> Result<Vec<(FormulaDef, String)>, LangError> {
    let mut p = Parser::new(lex(src)?);
    let lines: Vec<&str> = src.lines().collect();
    let mut out = Vec::new();
    while *p.peek() != Tok::Eof {
        let first = p.line();
        let def = p.formula()?;
        let last = p.toks[p.pos.saturating_sub(1)].1;
        // Comment lines directly above belong to the formula.
        let mut start = first.saturating_sub(1);
        while start > 0 && lines.get(start - 1).is_some_and(|l| l.trim_start().starts_with("//")) {
            start -= 1;
        }
        let text = lines.get(start..last.min(lines.len())).map(|l| l.join("\n")).unwrap_or_default();
        out.push((def, text + "\n"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_formula() {
        let src = r#"
            formula "T" {
                de linear
                param s "Scale" = 2 [-3, 3]
                init { let s2 = s * s; }
                iter {
                    let r2 = x*x + y*y + z*z;
                    if r2 < 1.0 && s2 > 0.0 { x *= s; } else if r2 > 2.0 { y = -y; } else { z = sel(x > 0.0, 1.0, 2.0); }
                    for k in 0..3 { x += k; }
                    dr = dr * abs(s) + 1.0;
                }
            }"#;
        let lib = parse_library(src).unwrap();
        assert_eq!(lib.len(), 1);
        assert_eq!(lib[0].derived, vec!["s2".to_string()]);
        assert_eq!(lib[0].locals, vec!["r2".to_string(), "k".to_string()]);
        assert_eq!(lib[0].de, DeKind::Linear);
    }

    #[test]
    fn loops_break_and_continue() {
        let src = r#"
            formula "L" {
                iter {
                    let k = 0.0
                    loop {
                        k += 1.0
                        if k < 3.0 { continue }
                        x += k
                        if k >= 5.0 { break }
                    }
                }
            }"#;
        let def = &parse_library(src).unwrap()[0];
        let cpu = crate::formula::cpu::CpuFormula::compile(def);
        let mut regs = vec![0.0; cpu.iter_regs];
        let _ = cpu.iter(&mut regs);
        // x = 3 + 4 + 5
        assert_eq!(regs[0], 12.0);
        assert!(parse_library(r#"formula "B" { iter { break } }"#).is_err());
    }

    /// Functions, vectors and enum parameters expand to the same scalar code as their
    /// hand-written form: bit-identical results through the closures and the native code.
    #[test]
    fn functions_vectors_and_enums_match_hand_written_code() {
        let sugar = r#"
            formula "Sugar" {
                param s "Scale" = 2 [-3, 3]
                param mode "Mode" = 1 enum("Fold", "Box", "Sphere")
                fn fold(v: vec3, f) {
                    let a = abs(v + f) - abs(v - f) - v
                    return a
                }
                fn sq(a) = a * a
                init { let axis = normalize(vec3(1.0, 2.0, s)); }
                iter {
                    let p = xyz
                    if mode == "Box" { p = fold(p, 1.0) } else if mode != "Fold" { p = p * sq(s) }
                    p.xy = p.yx
                    p += cross(axis, p) * 0.1
                    xyz = p * s + cxyz
                    w = length(p.zy) + max(p, vec3(0.5)).z
                    dr = dr * abs(s) + 1.0
                }
            }"#;
        let plain = r#"
            formula "Plain" {
                param s "Scale" = 2 [-3, 3]
                param mode "Mode" = 1 [0, 2] int
                init {
                    let il = rsqrt(1.0 * 1.0 + 2.0 * 2.0 + s * s)
                    let ax = 1.0 * il
                    let ay = 2.0 * il
                    let az = s * il
                }
                iter {
                    let qx = x
                    let qy = y
                    let qz = z
                    if mode == 1 {
                        let f = 1.0
                        let ox = abs(qx + f) - abs(qx - f) - qx
                        let oy = abs(qy + f) - abs(qy - f) - qy
                        let oz = abs(qz + f) - abs(qz - f) - qz
                        qx = ox
                        qy = oy
                        qz = oz
                    } else if mode != 0 {
                        let t = s * s
                        qx = qx * t
                        qy = qy * t
                        qz = qz * t
                    }
                    let t0 = qy
                    qy = qx
                    qx = t0
                    let kx = qx + (ay * qz - az * qy) * 0.1
                    let ky = qy + (az * qx - ax * qz) * 0.1
                    let kz = qz + (ax * qy - ay * qx) * 0.1
                    qx = kx
                    qy = ky
                    qz = kz
                    x = qx * s + cx
                    y = qy * s + cy
                    z = qz * s + cz
                    w = sqrt(qz * qz + qy * qy) + max(qz, 0.5)
                    dr = dr * abs(s) + 1.0
                }
            }"#;
        let a = &parse_library(sugar).unwrap()[0];
        let b = &parse_library(plain).unwrap()[0];
        assert_eq!(a.params[1].kind, ParamKind::Enum);
        assert_eq!(a.params[1].options, ["Fold", "Box", "Sphere"]);
        assert_eq!(a.derived, ["axis.x", "axis.y", "axis.z"]);
        let (ca, cb) = (crate::formula::cpu::CpuFormula::compile(a), crate::formula::cpu::CpuFormula::compile(b));
        let mut seed = 7u64;
        let mut rnd = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 11) as f64 / (1u64 << 53) as f64 * 4.0 - 2.0
        };
        for mode in [0.0, 1.0, 2.0] {
            let (ka, kb) = (ca.constants(&[1.7, mode]), cb.constants(&[1.7, mode]));
            for _ in 0..50 {
                let state: Vec<f64> = (0..STATE_COUNT).map(|_| rnd()).collect();
                let run = |c: &crate::formula::cpu::CpuFormula, k: &[f64], native: bool| {
                    let mut r = vec![0.0; c.iter_regs];
                    r[..STATE_COUNT].copy_from_slice(&state);
                    r[STATE_COUNT..STATE_COUNT + k.len()].copy_from_slice(k);
                    if native { c.iter(&mut r) } else { c.iter_closure(&mut r) };
                    r[..STATE_COUNT].iter().map(|v| v.to_bits()).collect::<Vec<_>>()
                };
                let want = run(&cb, &kb, false);
                assert_eq!(run(&ca, &ka, false), want, "closures, mode {mode}");
                assert_eq!(run(&ca, &ka, true), want, "native, mode {mode}");
            }
        }
    }

    /// The examples of the manual's formula chapter parse.
    #[test]
    fn manual_examples_parse() {
        let src = r#"
            formula "Manual" {
                de linear
                param scale "Scale" = 2
                param fold "Fold" = 1
                param shape "Shape" = 1 enum("Cube", "Ball", "Star")
                fn boxfold(v: vec3, f) = clamp(v, vec3(-f), vec3(f)) * 2.0 - v
                fn ballfold(v: vec3) {
                    let r2 = dot(v, v)
                    let k = sel(r2 < 0.25, 4.0, sel(r2 < 1.0, 1.0 / r2, 1.0))
                    return vec4(v * k, k)
                }
                iter {
                    if shape == "Ball" { x = x }
                    let q = ballfold(boxfold(xyz, fold))
                    xyz = q.xyz * scale + cxyz
                    dr = dr * q.w * abs(scale) + 1.0
                }
            }"#;
        let def = parse_library(src).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(def[0].params[2].options.len(), 3);
    }

    #[test]
    fn rejects_errors() {
        for src in [
            r#"formula "A" { iter { q = 1.0; } }"#,
            r#"formula "A" { param s "S" = 1 iter { s = 1.0; } }"#,
            r#"formula "A" { iter { if x { } } }"#,
            r#"formula "A" { iter { x = sin(1.0, 2.0); } }"#,
            r#"formula "A" { iter { x = (x < 1.0) + 1.0; } }"#,
            // Functions: recursion, argument types, state access, misplaced return.
            r#"formula "A" { fn f(a) = f(a) iter { x = f(x) } }"#,
            r#"formula "A" { fn f(v: vec3) = v.x iter { x = f(x) } }"#,
            r#"formula "A" { fn f(a) = a + x iter { x = f(x) } }"#,
            r#"formula "A" { fn f(a) { if a > 0.0 { return a } return 0.0 } iter { x = f(x) } }"#,
            r#"formula "A" { fn abs(a) = a iter { x = abs(x) } }"#,
            // Vectors: sizes, comparisons, parts.
            r#"formula "A" { iter { let v = vec3(x, y) } }"#,
            r#"formula "A" { iter { xyz = vec2(x, y) } }"#,
            r#"formula "A" { iter { if xyz < 1.0 { x = 0.0 } } }"#,
            r#"formula "A" { iter { x = xyz.w } }"#,
            r#"formula "A" { iter { let v = xyz; v.xx = vec2(1.0, 2.0) } }"#,
            r#"formula "A" { iter { x = x.x } }"#,
            // Enums: unknown option, default out of range.
            r#"formula "A" { param m "M" = 0 enum("A", "B") iter { if m == "C" { x = 0.0 } } }"#,
            r#"formula "A" { param m "M" = 2 enum("A", "B") iter { x = m } }"#,
        ] {
            assert!(parse_library(src).is_err(), "{src}");
        }
    }
}
