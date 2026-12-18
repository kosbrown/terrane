//! Shared WGSL sources as `&'static str` (plan 2.10): the word hash, cell arithmetic on two u32
//! words and the common bindings, plus the Rust side of the binding layout and a hash self-test
//! shader built from `ops::hash::TEST_VECTORS`.
//!
//! Owner: GP0. The kernel crate uses these constants without any wgpu dependency:
//! `gx.program("basic.noise", &[wgsl::COMMON, wgsl::CELL, wgsl::HASH, NOISE], "main")`.
//!
//! The tests parse and validate every text with naga (the WGSL front end wgpu uses) and run the
//! hash and cell functions in a small interpreter of naga's IR against the Rust reference, so
//! the WGSL hash and the Rust hash share one table of test vectors.

use crate::ops::hash::{HashVector, TEST_VECTORS, cell_words, u64_words};
use bytemuck::{Pod, Zeroable};
use std::fmt::Write as _;
use std::sync::LazyLock;

/// The world-cell hash (`terrane_hash`, `terrane_hash_words`, `terrane_mix`, `terrane_fmix`,
/// `terrane_hash_word`, `terrane_to_unit`, `terrane_to_signed`).
pub const HASH: &str = include_str!("wgsl/hash.wgsl");
/// Cell arithmetic on `vec2<u32>(low, high)` (`cell_add`, `cell_sub`, `cell_shr`, `cell_shl`,
/// `cell_lt`, `cell_mul_u32`, `cell_mul_wide`, `cell_low_bits`, ...).
pub const CELL: &str = include_str!("wgsl/cell.wgsl");
/// The strip uniform at binding 0 and helpers (`terrane_in_strip`, `terrane_pixel`,
/// `terrane_index`).
pub const COMMON: &str = include_str!("wgsl/common.wgsl");
/// All shared pieces in the order a kernel joins them.
pub const SHARED: [&str; 3] = [COMMON, CELL, HASH];

/// Binding of the strip uniform ([`StripUniform`]).
pub const BIND_STRIP: u32 = 0;
/// Binding of the kernel's own uniform bytes.
pub const BIND_UNIFORMS: u32 = 1;
/// Binding of `binds[0]`; `binds[i]` is at `BIND_FIRST_BUFFER + i`.
pub const BIND_FIRST_BUFFER: u32 = 2;
/// Workgroup size in x and y.
pub const WORKGROUP: u32 = 8;
/// Strip height on software adapters and before a calibration exists.
pub const DEFAULT_STRIP_ROWS: u32 = 64;

/// The Rust layout of `TerraneStrip` (16 bytes, std140-compatible).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct StripUniform {
    pub grid: [u32; 2],
    pub row0: u32,
    pub rows: u32,
}

impl StripUniform {
    /// Workgroups to dispatch for this strip: `ceil(grid.x / 8) x ceil(rows / 8) x 1`.
    pub fn workgroups(&self) -> [u32; 3] {
        [
            self.grid[0].div_ceil(WORKGROUP),
            self.rows.div_ceil(WORKGROUP),
            1,
        ]
    }
}

/// Cut a grid into row strips of at most `rows_per_strip` rows (at least 1), in order. An empty
/// grid gives no strips.
pub fn strips(grid: [u32; 2], rows_per_strip: u32) -> Vec<StripUniform> {
    let step = rows_per_strip.max(1);
    if grid[0] == 0 || grid[1] == 0 {
        return Vec::new();
    }
    (0..grid[1])
        .step_by(step as usize)
        .map(|row0| StripUniform {
            grid,
            row0,
            rows: step.min(grid[1] - row0),
        })
        .collect()
}

/// Entry point of [`hash_selftest_source`].
pub const HASH_SELFTEST_ENTRY: &str = "terrane_hash_selftest";

static HASH_SELFTEST: LazyLock<String> = LazyLock::new(|| build_hash_selftest(TEST_VECTORS));

/// A complete compute shader (common bindings + hash + entry) that writes
/// `terrane_hash(..)` of every entry of `ops::hash::TEST_VECTORS` to `binds[0]`
/// (`array<u32>`, one word per vector). Dispatch it with `grid = [TEST_VECTORS.len(), 1]` and
/// check the read-back words with [`check_hash_selftest`]. Used by the GPU runtime tests and the
/// self-test on the user's adapter.
pub fn hash_selftest_source() -> &'static str {
    HASH_SELFTEST.as_str()
}

fn build_hash_selftest(vectors: &[HashVector]) -> String {
    let n = vectors.len().max(1);
    let mut s = String::new();
    s.push_str(COMMON);
    s.push('\n');
    s.push_str(HASH);
    let _ = writeln!(
        s,
        "\n// Generated from ops::hash::TEST_VECTORS: seed lo, seed hi, salt, ix lo, ix hi, iy lo, iy hi, round."
    );
    let _ = write!(
        s,
        "var<private> terrane_tv: array<u32, {}> = array<u32, {}>(",
        n * 8,
        n * 8
    );
    let mut first = true;
    for v in vectors {
        let [s0, s1] = u64_words(v.seed);
        let [x0, x1] = cell_words(v.ix);
        let [y0, y1] = cell_words(v.iy);
        for w in [s0, s1, v.salt, x0, x1, y0, y1, v.round] {
            if !first {
                s.push_str(", ");
            }
            first = false;
            let _ = write!(s, "0x{w:08x}u");
        }
    }
    if vectors.is_empty() {
        s.push_str(&["0u"; 8].join(", "));
    }
    s.push_str(");\n");
    let _ = write!(
        s,
        "@group(0) @binding({BIND_FIRST_BUFFER}) var<storage, read_write> terrane_tv_out: array<u32>;\n\
         @compute @workgroup_size({WORKGROUP}, {WORKGROUP}, 1)\n\
         fn {HASH_SELFTEST_ENTRY}(@builtin(global_invocation_id) gid: vec3<u32>) {{\n\
         \x20   if (!terrane_in_strip(gid)) {{ return; }}\n\
         \x20   let i = terrane_pixel(gid).x;\n\
         \x20   if (i >= {len}u) {{ return; }}\n\
         \x20   let b = i * 8u;\n\
         \x20   terrane_tv_out[i] = terrane_hash_words(terrane_tv[b], terrane_tv[b + 1u], terrane_tv[b + 2u], terrane_tv[b + 3u],\n\
         \x20       terrane_tv[b + 4u], terrane_tv[b + 5u], terrane_tv[b + 6u], terrane_tv[b + 7u]);\n\
         }}\n",
        len = vectors.len()
    );
    s
}

/// Check the words the self-test shader wrote against the table. `Err` names the first
/// mismatch.
pub fn check_hash_selftest(out: &[u32]) -> Result<(), String> {
    if out.len() < TEST_VECTORS.len() {
        return Err(format!(
            "hash self-test: {} words read back, {} expected",
            out.len(),
            TEST_VECTORS.len()
        ));
    }
    for (i, (v, got)) in TEST_VECTORS.iter().zip(out).enumerate() {
        if v.expected != *got {
            return Err(format!(
                "hash self-test: vector {i} gave {got:#010x}, expected {:#010x}",
                v.expected
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod interp {
    //! A small interpreter of naga IR for the integer and float subset the shared WGSL uses
    //! (scalars, vectors, local variables, if, loop, calls, casts, min/max/clamp/abs/floor).
    //! Test-only: it proves the WGSL text computes the same integers as the Rust code.

    use naga::{
        BinaryOperator as B, Block, Expression, Function, Handle, Literal, MathFunction, Module,
        ScalarKind, Statement, TypeInner, UnaryOperator as U,
    };

    #[derive(Clone, Debug, PartialEq)]
    pub enum Val {
        U32(u32),
        I32(i32),
        F32(f32),
        Bool(bool),
        Vec(Vec<Val>),
        Ptr(Handle<naga::LocalVariable>, Option<u32>),
    }

    impl Val {
        pub fn v2(a: [u32; 2]) -> Val {
            Val::Vec(vec![Val::U32(a[0]), Val::U32(a[1])])
        }
        pub fn as_u32(&self) -> Result<u32, String> {
            match self {
                Val::U32(v) => Ok(*v),
                o => Err(format!("not a u32: {o:?}")),
            }
        }
        pub fn as_v2(&self) -> Result<[u32; 2], String> {
            match self {
                Val::Vec(v) if v.len() == 2 => Ok([v[0].as_u32()?, v[1].as_u32()?]),
                o => Err(format!("not a vec2<u32>: {o:?}")),
            }
        }
        pub fn as_bool(&self) -> Result<bool, String> {
            match self {
                Val::Bool(b) => Ok(*b),
                o => Err(format!("not a bool: {o:?}")),
            }
        }
        pub fn as_f32(&self) -> Result<f32, String> {
            match self {
                Val::F32(v) => Ok(*v),
                o => Err(format!("not an f32: {o:?}")),
            }
        }
    }

    enum Flow {
        Next,
        Break,
        Continue,
        Return(Option<Val>),
    }

    struct Frame<'m> {
        func: &'m Function,
        args: Vec<Val>,
        cache: Vec<Option<Val>>,
        locals: Vec<Val>,
    }

    pub struct Interp {
        pub module: Module,
    }

    /// Parse and validate WGSL with naga.
    pub fn compile(src: &str) -> Result<Module, String> {
        let module = naga::front::wgsl::parse_str(src).map_err(|e| e.emit_to_string(src))?;
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::default(),
        )
        .validate(&module)
        .map_err(|e| format!("{e:?}"))?;
        Ok(module)
    }

    impl Interp {
        pub fn new(src: &str) -> Result<Self, String> {
            Ok(Self {
                module: compile(src)?,
            })
        }

        /// Call a function by name.
        pub fn call(&self, name: &str, args: Vec<Val>) -> Result<Val, String> {
            let (h, _) = self
                .module
                .functions
                .iter()
                .find(|(_, f)| f.name.as_deref() == Some(name))
                .ok_or_else(|| format!("no function `{name}`"))?;
            self.call_fn(h, args)?
                .ok_or_else(|| format!("`{name}` returned nothing"))
        }

        fn call_fn(&self, h: Handle<Function>, args: Vec<Val>) -> Result<Option<Val>, String> {
            let func = &self.module.functions[h];
            if args.len() != func.arguments.len() {
                return Err("argument count".into());
            }
            let mut fr = Frame {
                func,
                args,
                cache: vec![None; func.expressions.len()],
                locals: Vec::new(),
            };
            for (_, lv) in func.local_variables.iter() {
                let v = match lv.init {
                    Some(e) => self.eval(&mut fr, e)?,
                    None => self.zero(lv.ty)?,
                };
                fr.locals.push(v);
            }
            match self.exec_block(&mut fr, &func.body)? {
                Flow::Return(v) => Ok(v),
                _ => Ok(None),
            }
        }

        fn exec_block(&self, fr: &mut Frame, b: &Block) -> Result<Flow, String> {
            for st in b.iter() {
                match self.exec(fr, st)? {
                    Flow::Next => {}
                    f => return Ok(f),
                }
            }
            Ok(Flow::Next)
        }

        fn exec(&self, fr: &mut Frame, st: &Statement) -> Result<Flow, String> {
            match st {
                Statement::Emit(range) => {
                    for h in range.clone() {
                        fr.cache[h.index()] = None;
                        let v = self.compute(fr, h)?;
                        fr.cache[h.index()] = Some(v);
                    }
                    Ok(Flow::Next)
                }
                Statement::Block(b) => self.exec_block(fr, b),
                Statement::If {
                    condition,
                    accept,
                    reject,
                } => {
                    if self.eval(fr, *condition)?.as_bool()? {
                        self.exec_block(fr, accept)
                    } else {
                        self.exec_block(fr, reject)
                    }
                }
                Statement::Loop {
                    body,
                    continuing,
                    break_if,
                } => {
                    for _ in 0..1_000_000 {
                        match self.exec_block(fr, body)? {
                            Flow::Break => return Ok(Flow::Next),
                            Flow::Return(v) => return Ok(Flow::Return(v)),
                            Flow::Next | Flow::Continue => {}
                        }
                        match self.exec_block(fr, continuing)? {
                            Flow::Return(v) => return Ok(Flow::Return(v)),
                            Flow::Break => return Ok(Flow::Next),
                            _ => {}
                        }
                        if let Some(c) = break_if
                            && self.eval(fr, *c)?.as_bool()?
                        {
                            return Ok(Flow::Next);
                        }
                    }
                    Err("loop limit".into())
                }
                Statement::Break => Ok(Flow::Break),
                Statement::Continue => Ok(Flow::Continue),
                Statement::Return { value } => Ok(Flow::Return(match value {
                    Some(v) => Some(self.eval(fr, *v)?),
                    None => None,
                })),
                Statement::Store { pointer, value } => {
                    let v = self.eval(fr, *value)?;
                    match self.eval(fr, *pointer)? {
                        Val::Ptr(lv, None) => fr.locals[lv.index()] = v,
                        Val::Ptr(lv, Some(i)) => match &mut fr.locals[lv.index()] {
                            Val::Vec(c) => c[i as usize] = v,
                            _ => return Err("component store on a scalar".into()),
                        },
                        o => return Err(format!("store through {o:?}")),
                    }
                    Ok(Flow::Next)
                }
                Statement::Call {
                    function,
                    arguments,
                    result,
                } => {
                    let args = arguments
                        .iter()
                        .map(|a| self.eval(fr, *a))
                        .collect::<Result<Vec<_>, _>>()?;
                    let r = self.call_fn(*function, args)?;
                    if let Some(res) = result {
                        fr.cache[res.index()] = r;
                    }
                    Ok(Flow::Next)
                }
                o => Err(format!("statement not supported: {o:?}")),
            }
        }

        fn eval(&self, fr: &mut Frame, h: Handle<Expression>) -> Result<Val, String> {
            if let Some(v) = &fr.cache[h.index()] {
                return Ok(v.clone());
            }
            let v = self.compute(fr, h)?;
            fr.cache[h.index()] = Some(v.clone());
            Ok(v)
        }

        fn compute(&self, fr: &mut Frame, h: Handle<Expression>) -> Result<Val, String> {
            let e = &fr.func.expressions[h];
            Ok(match e {
                Expression::Literal(l) => lit(l),
                Expression::Constant(c) => self.eval_global(self.module.constants[*c].init)?,
                Expression::ZeroValue(ty) => self.zero(*ty)?,
                Expression::Compose { components, .. } => {
                    let mut out = Vec::new();
                    for c in components {
                        match self.eval(fr, *c)? {
                            Val::Vec(v) => out.extend(v),
                            s => out.push(s),
                        }
                    }
                    Val::Vec(out)
                }
                Expression::AccessIndex { base, index } => access(self.eval(fr, *base)?, *index)?,
                Expression::Access { base, index } => {
                    let i = match self.eval(fr, *index)? {
                        Val::U32(i) => i,
                        Val::I32(i) => u32::try_from(i).map_err(|_| "negative index")?,
                        o => return Err(format!("index {o:?}")),
                    };
                    access(self.eval(fr, *base)?, i)?
                }
                Expression::Splat { size, value } => {
                    Val::Vec(vec![self.eval(fr, *value)?; *size as usize])
                }
                Expression::Swizzle {
                    size,
                    vector,
                    pattern,
                } => {
                    let v = self.eval(fr, *vector)?;
                    let Val::Vec(c) = v else {
                        return Err("swizzle of a scalar".into());
                    };
                    Val::Vec(
                        pattern[..*size as usize]
                            .iter()
                            .map(|p| c[*p as usize].clone())
                            .collect(),
                    )
                }
                Expression::FunctionArgument(i) => fr.args[*i as usize].clone(),
                Expression::LocalVariable(lv) => Val::Ptr(*lv, None),
                Expression::Load { pointer } => match self.eval(fr, *pointer)? {
                    Val::Ptr(lv, None) => fr.locals[lv.index()].clone(),
                    Val::Ptr(lv, Some(i)) => access(fr.locals[lv.index()].clone(), i)?,
                    o => return Err(format!("load through {o:?}")),
                },
                Expression::Unary { op, expr } => unary(*op, self.eval(fr, *expr)?)?,
                Expression::Binary { op, left, right } => {
                    let a = self.eval(fr, *left)?;
                    let b = self.eval(fr, *right)?;
                    binary(*op, a, b)?
                }
                Expression::Select {
                    condition,
                    accept,
                    reject,
                } => {
                    let c = self.eval(fr, *condition)?;
                    let a = self.eval(fr, *accept)?;
                    let r = self.eval(fr, *reject)?;
                    select(c, a, r)?
                }
                Expression::As {
                    expr,
                    kind,
                    convert,
                } => map1(self.eval(fr, *expr)?, &|v| {
                    cast(v, *kind, convert.is_some())
                })?,
                Expression::Math {
                    fun,
                    arg,
                    arg1,
                    arg2,
                    ..
                } => {
                    let a = self.eval(fr, *arg)?;
                    let b = match arg1 {
                        Some(x) => Some(self.eval(fr, *x)?),
                        None => None,
                    };
                    let c = match arg2 {
                        Some(x) => Some(self.eval(fr, *x)?),
                        None => None,
                    };
                    math(*fun, a, b, c)?
                }
                Expression::CallResult(_) => {
                    return Err("call result read before the call".into());
                }
                o => return Err(format!("expression not supported: {o:?}")),
            })
        }

        fn eval_global(&self, h: Handle<Expression>) -> Result<Val, String> {
            Ok(match &self.module.global_expressions[h] {
                Expression::Literal(l) => lit(l),
                Expression::Constant(c) => self.eval_global(self.module.constants[*c].init)?,
                Expression::ZeroValue(ty) => self.zero(*ty)?,
                Expression::Compose { components, .. } => {
                    let mut out = Vec::new();
                    for c in components {
                        match self.eval_global(*c)? {
                            Val::Vec(v) => out.extend(v),
                            s => out.push(s),
                        }
                    }
                    Val::Vec(out)
                }
                Expression::Splat { size, value } => {
                    Val::Vec(vec![self.eval_global(*value)?; *size as usize])
                }
                o => return Err(format!("global expression not supported: {o:?}")),
            })
        }

        fn zero(&self, ty: Handle<naga::Type>) -> Result<Val, String> {
            Ok(match &self.module.types[ty].inner {
                TypeInner::Scalar(s) => zero_scalar(s.kind),
                TypeInner::Vector { size, scalar } => {
                    Val::Vec(vec![zero_scalar(scalar.kind); *size as usize])
                }
                o => return Err(format!("zero of {o:?}")),
            })
        }
    }

    fn zero_scalar(k: ScalarKind) -> Val {
        match k {
            ScalarKind::Uint => Val::U32(0),
            ScalarKind::Sint => Val::I32(0),
            ScalarKind::Float => Val::F32(0.0),
            _ => Val::Bool(false),
        }
    }

    fn lit(l: &Literal) -> Val {
        match *l {
            Literal::U32(v) => Val::U32(v),
            Literal::I32(v) => Val::I32(v),
            Literal::F32(v) => Val::F32(v),
            Literal::Bool(v) => Val::Bool(v),
            Literal::AbstractInt(v) => Val::I32(v as i32),
            Literal::AbstractFloat(v) => Val::F32(v as f32),
            Literal::U64(v) => Val::U32(v as u32),
            Literal::I64(v) => Val::I32(v as i32),
            Literal::F64(v) => Val::F32(v as f32),
            _ => Val::F32(f32::NAN),
        }
    }

    fn access(v: Val, i: u32) -> Result<Val, String> {
        match v {
            Val::Vec(c) => c
                .get(i as usize)
                .cloned()
                .ok_or_else(|| "index out of range".to_string()),
            Val::Ptr(lv, None) => Ok(Val::Ptr(lv, Some(i))),
            o => Err(format!("access into {o:?}")),
        }
    }

    fn map1(v: Val, f: &dyn Fn(Val) -> Result<Val, String>) -> Result<Val, String> {
        match v {
            Val::Vec(c) => Ok(Val::Vec(
                c.into_iter().map(f).collect::<Result<Vec<_>, _>>()?,
            )),
            s => f(s),
        }
    }

    fn map2(a: Val, b: Val, f: &dyn Fn(Val, Val) -> Result<Val, String>) -> Result<Val, String> {
        match (a, b) {
            (Val::Vec(x), Val::Vec(y)) if x.len() == y.len() => Ok(Val::Vec(
                x.into_iter()
                    .zip(y)
                    .map(|(p, q)| f(p, q))
                    .collect::<Result<Vec<_>, _>>()?,
            )),
            (Val::Vec(x), s) => Ok(Val::Vec(
                x.into_iter()
                    .map(|p| f(p, s.clone()))
                    .collect::<Result<Vec<_>, _>>()?,
            )),
            (s, Val::Vec(y)) => Ok(Val::Vec(
                y.into_iter()
                    .map(|q| f(s.clone(), q))
                    .collect::<Result<Vec<_>, _>>()?,
            )),
            (p, q) => f(p, q),
        }
    }

    fn unary(op: U, v: Val) -> Result<Val, String> {
        map1(v, &|v| {
            Ok(match (op, v) {
                (U::Negate, Val::I32(a)) => Val::I32(a.wrapping_neg()),
                (U::Negate, Val::F32(a)) => Val::F32(-a),
                (U::LogicalNot, Val::Bool(a)) => Val::Bool(!a),
                (U::BitwiseNot, Val::U32(a)) => Val::U32(!a),
                (U::BitwiseNot, Val::I32(a)) => Val::I32(!a),
                (op, v) => return Err(format!("unary {op:?} on {v:?}")),
            })
        })
    }

    fn binary(op: B, a: Val, b: Val) -> Result<Val, String> {
        // Comparison and logic ops on vectors are component-wise too.
        map2(a, b, &|a, b| bin_scalar(op, a, b))
    }

    fn bin_scalar(op: B, a: Val, b: Val) -> Result<Val, String> {
        use Val::*;
        Ok(match (a, b) {
            (U32(x), U32(y)) => match op {
                B::Add => U32(x.wrapping_add(y)),
                B::Subtract => U32(x.wrapping_sub(y)),
                B::Multiply => U32(x.wrapping_mul(y)),
                B::Divide => U32(x.checked_div(y).unwrap_or(x)),
                B::Modulo => U32(if y == 0 { 0 } else { x % y }),
                B::And => U32(x & y),
                B::InclusiveOr => U32(x | y),
                B::ExclusiveOr => U32(x ^ y),
                B::ShiftLeft => U32(x.wrapping_shl(y)),
                B::ShiftRight => U32(x.wrapping_shr(y)),
                B::Equal => Bool(x == y),
                B::NotEqual => Bool(x != y),
                B::Less => Bool(x < y),
                B::LessEqual => Bool(x <= y),
                B::Greater => Bool(x > y),
                B::GreaterEqual => Bool(x >= y),
                o => return Err(format!("u32 {o:?}")),
            },
            (I32(x), U32(y)) => match op {
                B::ShiftLeft => I32(x.wrapping_shl(y)),
                B::ShiftRight => I32(x.wrapping_shr(y)),
                o => return Err(format!("i32/u32 {o:?}")),
            },
            (I32(x), I32(y)) => match op {
                B::Add => I32(x.wrapping_add(y)),
                B::Subtract => I32(x.wrapping_sub(y)),
                B::Multiply => I32(x.wrapping_mul(y)),
                B::Divide => I32(if y == 0 { x } else { x.wrapping_div(y) }),
                B::Modulo => I32(if y == 0 { 0 } else { x.wrapping_rem(y) }),
                B::And => I32(x & y),
                B::InclusiveOr => I32(x | y),
                B::ExclusiveOr => I32(x ^ y),
                B::Equal => Bool(x == y),
                B::NotEqual => Bool(x != y),
                B::Less => Bool(x < y),
                B::LessEqual => Bool(x <= y),
                B::Greater => Bool(x > y),
                B::GreaterEqual => Bool(x >= y),
                o => return Err(format!("i32 {o:?}")),
            },
            (F32(x), F32(y)) => match op {
                B::Add => F32(x + y),
                B::Subtract => F32(x - y),
                B::Multiply => F32(x * y),
                B::Divide => F32(x / y),
                B::Modulo => F32(x % y),
                B::Equal => Bool(x == y),
                B::NotEqual => Bool(x != y),
                B::Less => Bool(x < y),
                B::LessEqual => Bool(x <= y),
                B::Greater => Bool(x > y),
                B::GreaterEqual => Bool(x >= y),
                o => return Err(format!("f32 {o:?}")),
            },
            (Bool(x), Bool(y)) => match op {
                B::Equal => Bool(x == y),
                B::NotEqual => Bool(x != y),
                B::LogicalAnd | B::And => Bool(x && y),
                B::LogicalOr | B::InclusiveOr => Bool(x || y),
                o => return Err(format!("bool {o:?}")),
            },
            (a, b) => return Err(format!("binary {op:?} on {a:?}, {b:?}")),
        })
    }

    fn select(c: Val, a: Val, r: Val) -> Result<Val, String> {
        match (c, a, r) {
            (Val::Bool(c), a, r) => Ok(if c { a } else { r }),
            (Val::Vec(c), Val::Vec(a), Val::Vec(r)) => Ok(Val::Vec(
                c.into_iter()
                    .zip(a.into_iter().zip(r))
                    .map(|(c, (a, r))| select(c, a, r))
                    .collect::<Result<Vec<_>, _>>()?,
            )),
            o => Err(format!("select {o:?}")),
        }
    }

    fn cast(v: Val, kind: ScalarKind, convert: bool) -> Result<Val, String> {
        use Val::*;
        Ok(match (kind, convert, v) {
            (ScalarKind::Uint, _, U32(x)) => U32(x),
            (ScalarKind::Uint, _, I32(x)) => U32(x as u32),
            (ScalarKind::Uint, true, F32(x)) => U32(x as u32),
            (ScalarKind::Uint, false, F32(x)) => U32(x.to_bits()),
            (ScalarKind::Uint, true, Bool(b)) => U32(u32::from(b)),
            (ScalarKind::Sint, _, I32(x)) => I32(x),
            (ScalarKind::Sint, _, U32(x)) => I32(x as i32),
            (ScalarKind::Sint, true, F32(x)) => I32(x as i32),
            (ScalarKind::Sint, false, F32(x)) => I32(x.to_bits() as i32),
            (ScalarKind::Sint, true, Bool(b)) => I32(i32::from(b)),
            (ScalarKind::Float, true, U32(x)) => F32(x as f32),
            (ScalarKind::Float, true, I32(x)) => F32(x as f32),
            (ScalarKind::Float, false, U32(x)) => F32(f32::from_bits(x)),
            (ScalarKind::Float, false, I32(x)) => F32(f32::from_bits(x as u32)),
            (ScalarKind::Float, _, F32(x)) => F32(x),
            (ScalarKind::Float, true, Bool(b)) => F32(if b { 1.0 } else { 0.0 }),
            (ScalarKind::Bool, _, U32(x)) => Bool(x != 0),
            (ScalarKind::Bool, _, I32(x)) => Bool(x != 0),
            (ScalarKind::Bool, _, F32(x)) => Bool(x != 0.0),
            (ScalarKind::Bool, _, Bool(b)) => Bool(b),
            (k, c, v) => return Err(format!("cast {v:?} to {k:?} (convert {c})")),
        })
    }

    fn math(f: MathFunction, a: Val, b: Option<Val>, c: Option<Val>) -> Result<Val, String> {
        use Val::*;
        let one = |v: Val| -> Result<Val, String> {
            Ok(match (f, v) {
                (MathFunction::Abs, I32(x)) => I32(x.wrapping_abs()),
                (MathFunction::Abs, U32(x)) => U32(x),
                (MathFunction::Abs, F32(x)) => F32(x.abs()),
                (MathFunction::Floor, F32(x)) => F32(x.floor()),
                (MathFunction::Sqrt, F32(x)) => F32(x.sqrt()),
                (f, v) => return Err(format!("math {f:?} on {v:?}")),
            })
        };
        let two = |x: Val, y: Val| -> Result<Val, String> {
            Ok(match (f, x, y) {
                (MathFunction::Min, U32(x), U32(y)) => U32(x.min(y)),
                (MathFunction::Min, I32(x), I32(y)) => I32(x.min(y)),
                (MathFunction::Min, F32(x), F32(y)) => F32(x.min(y)),
                (MathFunction::Max, U32(x), U32(y)) => U32(x.max(y)),
                (MathFunction::Max, I32(x), I32(y)) => I32(x.max(y)),
                (MathFunction::Max, F32(x), F32(y)) => F32(x.max(y)),
                (f, x, y) => return Err(format!("math {f:?} on {x:?}, {y:?}")),
            })
        };
        match (f, b, c) {
            (MathFunction::Clamp, Some(lo), Some(hi)) => {
                let m = map2(a, lo, &|x, y| bin_max(x, y))?;
                map2(m, hi, &|x, y| bin_min(x, y))
            }
            (_, Some(b), None) => map2(a, b, &two),
            (_, None, None) => map1(a, &one),
            _ => Err(format!("math {f:?} arity")),
        }
    }

    fn bin_max(x: Val, y: Val) -> Result<Val, String> {
        math(MathFunction::Max, x, Some(y), None)
    }
    fn bin_min(x: Val, y: Val) -> Result<Val, String> {
        math(MathFunction::Min, x, Some(y), None)
    }
}

#[cfg(test)]
mod tests {
    use super::interp::{Interp, Val, compile};
    use super::*;
    use crate::ops::hash::{fmix, hash, hash_word, mix, to_signed, to_unit};
    use proptest::prelude::*;
    use std::sync::LazyLock;

    static LIB: LazyLock<Interp> = LazyLock::new(|| {
        let src = format!("{COMMON}\n{CELL}\n{HASH}");
        match Interp::new(&src) {
            Ok(i) => i,
            Err(e) => panic!("shared WGSL does not compile: {e}"),
        }
    });

    fn u(v: u32) -> Val {
        Val::U32(v)
    }
    fn c(v: i64) -> Val {
        Val::v2(cell_words(v))
    }
    fn to_i64(w: [u32; 2]) -> i64 {
        ((u64::from(w[1]) << 32) | u64::from(w[0])) as i64
    }
    fn cell_fn(name: &str, args: Vec<Val>) -> i64 {
        to_i64(LIB.call(name, args).and_then(|v| v.as_v2()).expect(name))
    }

    #[test]
    fn every_piece_compiles_alone_and_together() {
        compile(HASH).expect("hash");
        compile(CELL).expect("cell");
        compile(COMMON).expect("common");
        compile(&SHARED.join("\n")).expect("shared");
    }

    #[test]
    fn selftest_shader_compiles_and_embeds_the_table() {
        let src = hash_selftest_source();
        let m = compile(src).expect("selftest shader");
        assert!(m.entry_points.iter().any(|e| e.name == HASH_SELFTEST_ENTRY));
        let v = TEST_VECTORS[TEST_VECTORS.len() - 1];
        let [x0, _] = cell_words(v.ix);
        assert!(src.contains(&format!("0x{x0:08x}u")));
        // the empty-table form is still valid WGSL
        compile(&build_hash_selftest(&[])).expect("empty table");
    }

    #[test]
    fn wgsl_hash_reproduces_the_shared_test_vectors() {
        for (i, v) in TEST_VECTORS.iter().enumerate() {
            let got = LIB
                .call(
                    "terrane_hash",
                    vec![
                        Val::v2(u64_words(v.seed)),
                        u(v.salt),
                        c(v.ix),
                        c(v.iy),
                        u(v.round),
                    ],
                )
                .and_then(|x| x.as_u32())
                .expect("call");
            assert_eq!(got, v.expected, "vector {i}");
            assert_eq!(hash(v.seed, v.salt, v.ix, v.iy, v.round), v.expected);
        }
        let all: Vec<u32> = TEST_VECTORS.iter().map(|v| v.expected).collect();
        assert!(check_hash_selftest(&all).is_ok());
    }

    #[test]
    fn wgsl_mix_fmix_word_and_unit_match_rust() {
        for &(h, k) in &[
            (0u32, 0u32),
            (1, 2),
            (0xffff_ffff, 0x1234_5678),
            (0x9e37_79b9, 7),
        ] {
            assert_eq!(LIB.call("terrane_mix", vec![u(h), u(k)]), Ok(u(mix(h, k))));
            assert_eq!(LIB.call("terrane_fmix", vec![u(k)]), Ok(u(fmix(k))));
            assert_eq!(
                LIB.call("terrane_hash_word", vec![u(h)]),
                Ok(u(hash_word(h)))
            );
            let f = LIB
                .call("terrane_to_unit", vec![u(h)])
                .and_then(|v| v.as_f32());
            assert_eq!(f.map(f32::to_bits), Ok(to_unit(h).to_bits()));
            let s = LIB
                .call("terrane_to_signed", vec![u(h)])
                .and_then(|v| v.as_f32());
            assert_eq!(s.map(f32::to_bits), Ok(to_signed(h).to_bits()));
        }
    }

    #[test]
    fn check_hash_selftest_reports_mismatch_and_short_output() {
        let mut all: Vec<u32> = TEST_VECTORS.iter().map(|v| v.expected).collect();
        all[3] ^= 1;
        assert!(check_hash_selftest(&all).is_err_and(|e| e.contains("vector 3")));
        assert!(check_hash_selftest(&all[..2]).is_err());
    }

    #[test]
    fn strips_cover_the_grid_in_order() {
        let s = strips([100, 150], 64);
        assert_eq!(s.len(), 3);
        assert_eq!(
            s.iter().map(|x| (x.row0, x.rows)).collect::<Vec<_>>(),
            vec![(0, 64), (64, 64), (128, 22)]
        );
        assert_eq!(s[0].workgroups(), [13, 8, 1]);
        assert_eq!(s[2].workgroups(), [13, 3, 1]);
        assert!(strips([0, 10], 64).is_empty());
        assert_eq!(strips([5, 3], 0).len(), 3, "0 rows per strip means 1");
        assert_eq!(bytemuck::bytes_of(&s[1]).len(), 16);
        assert_eq!(
            bytemuck::cast::<StripUniform, [u32; 4]>(s[1]),
            [100, 150, 64, 64]
        );
    }

    #[test]
    fn cell_edge_cases() {
        for &(a, b) in &[
            (0i64, 0i64),
            (-1, 1),
            (u32::MAX as i64, 1),
            (i64::MAX, 1),
            (i64::MIN, -1),
            (-(1 << 32), -5),
        ] {
            assert_eq!(cell_fn("cell_add", vec![c(a), c(b)]), a.wrapping_add(b));
            assert_eq!(cell_fn("cell_sub", vec![c(a), c(b)]), a.wrapping_sub(b));
            assert_eq!(cell_fn("cell_neg", vec![c(a)]), a.wrapping_neg());
        }
        for k in [0u32, 1, 31, 32, 33, 63] {
            assert_eq!(cell_fn("cell_shr", vec![c(-3), u(k)]), -3i64 >> k);
            assert_eq!(
                cell_fn("cell_shl", vec![c(-3), u(k)]),
                (-3i64).wrapping_shl(k)
            );
        }
        assert_eq!(cell_fn("cell_from_i32", vec![Val::I32(-7)]), -7);
        assert_eq!(cell_fn("cell_from_u32", vec![u(u32::MAX)]), u32::MAX as i64);
        let off = LIB
            .call("cell_offset_f32", vec![c(1 << 40), c((1 << 40) + 1000)])
            .and_then(|v| v.as_f32());
        assert_eq!(off, Ok(-1000.0));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(96))]

        #[test]
        fn wgsl_hash_equals_rust_hash(seed: u64, salt: u32, ix: i64, iy: i64, round: u32) {
            let got = LIB.call("terrane_hash",
                vec![Val::v2(u64_words(seed)), u(salt), c(ix), c(iy), u(round)])
                .and_then(|x| x.as_u32());
            prop_assert_eq!(got, Ok(hash(seed, salt, ix, iy, round)));
        }

        #[test]
        fn cell_arithmetic_equals_i64(a: i64, b: i64, d: i32, k in 0u32..64, m: u32) {
            prop_assert_eq!(cell_fn("cell_add", vec![c(a), c(b)]), a.wrapping_add(b));
            prop_assert_eq!(cell_fn("cell_sub", vec![c(a), c(b)]), a.wrapping_sub(b));
            prop_assert_eq!(cell_fn("cell_add_i32", vec![c(a), Val::I32(d)]), a.wrapping_add(d as i64));
            prop_assert_eq!(cell_fn("cell_shr", vec![c(a), u(k)]), a >> k);
            prop_assert_eq!(cell_fn("cell_shl", vec![c(a), u(k)]), a.wrapping_shl(k));
            prop_assert_eq!(cell_fn("cell_mul_u32", vec![c(a), u(m)]), a.wrapping_mul(m as i64));
            prop_assert_eq!(
                LIB.call("cell_mul_wide", vec![u(a as u32), u(m)]).and_then(|v| v.as_v2()).map(to_i64),
                Ok((u64::from(a as u32) * u64::from(m)) as i64)
            );
            prop_assert_eq!(LIB.call("cell_lt", vec![c(a), c(b)]), Ok(Val::Bool(a < b)));
            prop_assert_eq!(LIB.call("cell_eq", vec![c(a), c(a)]), Ok(Val::Bool(true)));
            prop_assert_eq!(LIB.call("cell_eq", vec![c(a), c(b)]), Ok(Val::Bool(a == b)));
            let kb = k.min(32);
            let want = if kb == 32 { a as u32 } else { a.rem_euclid(1i64 << kb) as u32 };
            prop_assert_eq!(LIB.call("cell_low_bits", vec![c(a), u(kb)]), Ok(u(want)));
        }
    }
}
