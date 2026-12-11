//! The compiled path for a `While` loop whose names mix `Long` and `Double`.
//! Each name keeps its own type: a `Long` is an exact `i64` (checked `+ - *`,
//! so an overflow refuses and the interpreter raises Overflow), and a `Double`
//! is an `f64` (reusing `emit_expr_float` and its whole-number guard). A
//! comparison runs on `i64` when both sides are `Long` expressions, on `f64`
//! when both are `Double` expressions, and refuses otherwise: converting a
//! `Long` past 2^53 to compare with a `Double` would round it, so the
//! interpreter answers those instead.

use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{types, Block, InstBuilder, MemFlagsData as MemFlags, Value};
use cranelift_frontend::{FunctionBuilder, Variable};
use oxbasic_ast::{BinaryOp, Expr, Lit, Stmt, UnaryOp};

use crate::jit_float::NameKind;
/// Native math the compiled code calls. Each is the same `f64` operation the
/// interpreter's `stdlib` uses, so the results match exactly.
extern "C" fn oxb_sin(x: f64) -> f64 {
    x.sin()
}
extern "C" fn oxb_cos(x: f64) -> f64 {
    x.cos()
}
extern "C" fn oxb_tan(x: f64) -> f64 {
    x.tan()
}
extern "C" fn oxb_atn(x: f64) -> f64 {
    x.atan()
}
extern "C" fn oxb_exp(x: f64) -> f64 {
    x.exp()
}
extern "C" fn oxb_log(x: f64) -> f64 {
    x.ln()
}
/// `x ^ y`, the interpreter's `Pow`: `to_f64(l)?.powf(to_f64(r)?)`. Two
/// arguments, unlike the table above. Shared with the `Long` engine in
/// `jit.rs`, whose whole-result `^` also calls it.
pub(crate) extern "C" fn oxb_pow(x: f64, y: f64) -> f64 {
    x.powf(y)
}

/// The math functions the compiled loops call: the BASIC name, the symbol it
/// is registered under, and its address.
const MATH_FUNCS: [(&str, &str, *const u8); 6] = [
    ("sin", "oxb_sin", oxb_sin as *const u8),
    ("cos", "oxb_cos", oxb_cos as *const u8),
    ("tan", "oxb_tan", oxb_tan as *const u8),
    ("atn", "oxb_atn", oxb_atn as *const u8),
    ("exp", "oxb_exp", oxb_exp as *const u8),
    ("log", "oxb_log", oxb_log as *const u8),
];

/// A JIT module for the mixed compilers, with the math symbols registered so
/// the compiled code can call them.
fn mixed_module(isa: std::sync::Arc<dyn cranelift_codegen::isa::TargetIsa>) -> cranelift_jit::JITModule {
    use cranelift_jit::{JITBuilder, JITModule};
    use cranelift_module::default_libcall_names;
    let mut jb = JITBuilder::with_isa(isa, default_libcall_names());
    for (_, sym, addr) in MATH_FUNCS.iter() {
        jb.symbol(*sym, *addr);
    }
    jb.symbol(POW_SYM, oxb_pow as *const u8);
    JITModule::new(jb)
}

/// The registered symbol for the two-argument `x ^ y` (`Pow`) call.
pub(crate) const POW_SYM: &str = "oxb_pow";

/// The registered symbol for a one-argument math call, or `None` for any other
/// call. `Int` is not here: it is a native floor.
fn math_sym(name: &str, args: &[Expr]) -> Option<&'static str> {
    if args.len() != 1 {
        return None;
    }
    MATH_FUNCS
        .iter()
        .find(|(basic, _, _)| name.eq_ignore_ascii_case(basic))
        .map(|(_, sym, _)| *sym)
}

/// The math functions a compiled loop imports, by symbol name, to their
/// references in the function being built.
type MathRefs = std::collections::HashMap<&'static str, cranelift_codegen::ir::FuncRef>;

/// What the compiled code needs beyond its variables: the imported math functions.
struct Ctx<'a> {
    mref: MathRefs,
    /// the arrays the loop reads and writes, in buffer order
    arrays: &'a [crate::jit::ArraySpec],
    /// the buffer's pointer, set once the function's entry is built
    base: Option<Value>,
    /// each array's first element slot in the buffer, parallel to `arrays`
    offsets: Vec<i64>,
}

/// Import each math symbol into the function being built, with the signature
/// `f64 -> f64`, and return their references.
fn import_math(
    b: &mut FunctionBuilder,
    module: &mut cranelift_jit::JITModule,
) -> Option<MathRefs> {
    use cranelift_codegen::ir::AbiParam;
    use cranelift_module::{Linkage, Module};
    let mut refs = MathRefs::new();
    for (_, sym, _) in MATH_FUNCS.iter() {
        let mut sig = module.make_signature();
        sig.params.push(AbiParam::new(types::F64));
        sig.returns.push(AbiParam::new(types::F64));
        let id = module.declare_function(sym, Linkage::Import, &sig).ok()?;
        refs.insert(*sym, module.declare_func_in_func(id, b.func));
    }
    // `x ^ y` takes two `f64` arguments
    let mut sig = module.make_signature();
    sig.params.push(AbiParam::new(types::F64));
    sig.params.push(AbiParam::new(types::F64));
    sig.returns.push(AbiParam::new(types::F64));
    let id = module.declare_function(POW_SYM, Linkage::Import, &sig).ok()?;
    refs.insert(POW_SYM, module.declare_func_in_func(id, b.func));
    Some(refs)
}


/// Whether `e` is a whole `Long` expression: an integer literal, a `Long` name,
/// or `+ - *` on those. Only such an expression may be read as an `i64`.
fn is_long_expr(
    e: &Expr,
    names: &[String],
    kinds: &[NameKind],
    arrays: &[crate::jit::ArraySpec],
) -> bool {
    match e {
        // an array element read: a loop array, with `Long` subscripts
        Expr::Call { name, args }
            if arrays.iter().any(|a| a.name.eq_ignore_ascii_case(name)) =>
        {
            args.iter().all(|a| is_long_expr(a, names, kinds, arrays))
        }
        Expr::Call { name, args }
            if is_int_call(name, args) && is_double_expr(&args[0], names, kinds, arrays) => true,
        // RGB accepts Long expressions or Int(Double-expression) channels.
        Expr::Call { name, args } if is_rgb_call(name, args) => args
            .iter()
            .all(|a| is_rgb_channel(a, names, kinds, arrays)),

        Expr::Lit(Lit::Int(_)) => true,
        Expr::Var(n) => names
            .iter()
            .position(|x| x.eq_ignore_ascii_case(n))
            .is_some_and(|i| kinds[i] == NameKind::Long),
        Expr::Binary {
            op: BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Mod | BinaryOp::IntDiv,
            lhs,
            rhs,
        } => is_long_expr(lhs, names, kinds, arrays) && is_long_expr(rhs, names, kinds, arrays),
        _ => false,
    }
}

/// Emit a `Double` expression as an `f64`, without the whole-number guard.
/// In the mixed path every `Double` name is declared (an undeclared name is
/// never `Double`, see `while_kind`), and `coerce_typed` stores a declared
/// `Double` as a `Double` even when the value is whole, so no guard is needed.
/// Returns `None` for anything outside the `+ - * / ^` subset.
fn emit_double(
    b: &mut FunctionBuilder,
    e: &Expr,
    vars: &[Variable],
    names: &[String],
    kinds: &[NameKind],
    cx: &Ctx,
    refuse: Block,
) -> Option<Value> {
    if is_long_expr(e, names, kinds, cx.arrays) {
        let x = emit_long(b, e, vars, names, kinds, cx, refuse)?;
        let limit = b.ins().iconst(types::I64, 1i64 << 53);
        let neg = b.ins().ineg(limit);
        let hi = b.ins().icmp(IntCC::SignedGreaterThan, x, limit);
        let lo = b.ins().icmp(IntCC::SignedLessThan, x, neg);
        let out = b.ins().bor(hi, lo);
        let ok = b.create_block();
        b.ins().brif(out, refuse, &[], ok, &[]);
        b.switch_to_block(ok);
        return Some(b.ins().fcvt_from_sint(types::F64, x));
    }
    Some(match e {
        Expr::Lit(Lit::Double(v)) => b.ins().f64const(*v),
        Expr::Lit(Lit::Int(v)) => b.ins().f64const(*v as f64),
        Expr::Var(n) => {
            let i = names.iter().position(|x| x.eq_ignore_ascii_case(n))?;
            // a `Long` leaf converts to `f64` exactly only within +/-2^53, so a
            // larger value refuses and the interpreter answers
            if kinds[i] == NameKind::Long {
                let x = b.use_var(vars[i]);
                let limit = b.ins().iconst(types::I64, 1i64 << 53);
                let neg = b.ins().ineg(limit);
                let hi = b.ins().icmp(IntCC::SignedGreaterThan, x, limit);
                let lo = b.ins().icmp(IntCC::SignedLessThan, x, neg);
                let out = b.ins().bor(hi, lo);
                let ok = b.create_block();
                b.ins().brif(out, refuse, &[], ok, &[]);
                b.switch_to_block(ok);
                b.ins().fcvt_from_sint(types::F64, x)
            } else {
                b.use_var(vars[i])
            }
        }
        // A `Long` array element used in a Double expression converts exactly
        // only within +/-2^53; otherwise refuse so the interpreter answers.
        Expr::Call { name, args } if array_index(name, cx).is_some() => {
            let x = emit_long(b, e, vars, names, kinds, cx, refuse)?;
            let limit = b.ins().iconst(types::I64, 1i64 << 53);
            let neg = b.ins().ineg(limit);
            let hi = b.ins().icmp(IntCC::SignedGreaterThan, x, limit);
            let lo = b.ins().icmp(IntCC::SignedLessThan, x, neg);
            let out = b.ins().bor(hi, lo);
            let ok = b.create_block();
            b.ins().brif(out, refuse, &[], ok, &[]);
            b.switch_to_block(ok);
            b.ins().fcvt_from_sint(types::F64, x)
        }
        // the math functions: a native call to the same `f64` operation the
        // interpreter uses. `Log` of a non-positive value refuses, so the
        // interpreter raises its error.
        // `Int(x)`: the floor, a native instruction, as the interpreter's `floor`
        Expr::Call { name, args } if is_int_call(name, args) => {
            let x = emit_double(b, &args[0], vars, names, kinds, cx, refuse)?;
            b.ins().floor(x)
        }

        Expr::Call { name, args } if math_sym(name, args).is_some() => {
            let sym = math_sym(name, args)?;
            let x = emit_double(b, &args[0], vars, names, kinds, cx, refuse)?;
            let x = if name.eq_ignore_ascii_case("log") {
                let zero = b.ins().f64const(0.0);
                let bad = b.ins().fcmp(FloatCC::LessThanOrEqual, x, zero);
                let ok = b.create_block();
                b.ins().brif(bad, refuse, &[], ok, &[]);
                b.switch_to_block(ok);
                x
            } else {
                x
            };
            let fref = *cx.mref.get(sym)?;
            let call = b.ins().call(fref, &[x]);
            b.inst_results(call)[0]
        }

        Expr::Binary { op, lhs, rhs } => {
            let l = emit_double(b, lhs, vars, names, kinds, cx, refuse)?;
            let r = emit_double(b, rhs, vars, names, kinds, cx, refuse)?;
            match op {
                BinaryOp::Add => b.ins().fadd(l, r),
                BinaryOp::Sub => b.ins().fsub(l, r),
                BinaryOp::Mul => b.ins().fmul(l, r),
                BinaryOp::Div => {
                    let zero = b.ins().f64const(0.0);
                    let divisor_zero = b.ins().fcmp(FloatCC::Equal, r, zero);
                    let ok = b.create_block();
                    b.ins().brif(divisor_zero, refuse, &[], ok, &[]);
                    b.switch_to_block(ok);
                    b.ins().fdiv(l, r)
                }
                // `x ^ y`: a native call to the same `f64::powf` the
                // interpreter's `Pow` uses, so the results match exactly
                BinaryOp::Pow => {
                    let fref = *cx.mref.get(POW_SYM)?;
                    let call = b.ins().call(fref, &[l, r]);
                    b.inst_results(call)[0]
                }
                _ => return None,
            }
        }
        _ => return None,
    })
}

/// Whether `e` is a `Double` expression: a float literal, an integer literal,
/// or a name (of either kind) combined with `+ - * / ^`. A `Long` leaf is
/// converted to `f64` by `emit_double`, which refuses past 2^53.
/// Whether a call is the built-in `Int(x)` with one argument.
/// Whether a call is the built-in `RGB(r, g, b)` with three arguments.
fn is_rgb_call(name: &str, args: &[Expr]) -> bool {
    name.eq_ignore_ascii_case("rgb") && args.len() == 3
}


fn is_int_call(name: &str, args: &[Expr]) -> bool {
    name.eq_ignore_ascii_case("int") && args.len() == 1
}

fn is_double_expr(
    e: &Expr,
    names: &[String],
    kinds: &[NameKind],
    arrays: &[crate::jit::ArraySpec],
) -> bool {
    match e {
        Expr::Call { name, args }
            if arrays.iter().any(|a| a.name.eq_ignore_ascii_case(name)) =>
        {
            args.iter().all(|a| is_long_expr(a, names, kinds, arrays))
        }
        _ if is_long_expr(e, names, kinds, arrays) => true,
        Expr::Lit(Lit::Double(_) | Lit::Int(_)) => true,
        // a math function or `Int` of a Double expression is a Double expression
        Expr::Call { name, args }
            if math_sym(name, args).is_some() || is_int_call(name, args) =>
        {
            is_double_expr(&args[0], names, kinds, arrays)
        }
        Expr::Var(n) => names.iter().position(|x| x.eq_ignore_ascii_case(n)).is_some(),
        Expr::Binary {
            // `^` is a `Double` expression: the interpreter's `Pow` result goes
            // through `numeric()`, so it may be fractional and never a whole
            // `Long` expression
            op: BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Pow,
            lhs,
            rhs,
        } => is_double_expr(lhs, names, kinds, arrays) && is_double_expr(rhs, names, kinds, arrays),
        _ => false,
    }
}

fn is_rgb_channel(
    e: &Expr,
    names: &[String],
    kinds: &[NameKind],
    arrays: &[crate::jit::ArraySpec],
) -> bool {
    is_long_expr(e, names, kinds, arrays)
        || matches!(e, Expr::Call { name, args } if is_int_call(name, args) && is_double_expr(&args[0], names, kinds, arrays))
}

/// Whether a `While` condition is in the mixed subset: a logical operator
/// (`And` / `Or` / `Xor` / `Eqv` / `Imp`, or `Not`) over comparisons, each
/// comparison between two `Long` expressions or two `Double` expressions.
fn cond_supported(
    e: &Expr,
    names: &[String],
    kinds: &[NameKind],
    arrays: &[crate::jit::ArraySpec],
) -> bool {
    match e {
        Expr::Unary {
            op: UnaryOp::Not,
            expr,
        } => cond_supported(expr, names, kinds, arrays),
        Expr::Binary {
            op: BinaryOp::And | BinaryOp::Or | BinaryOp::Xor | BinaryOp::Eqv | BinaryOp::Imp,
            lhs,
            rhs,
        } => cond_supported(lhs, names, kinds, arrays) && cond_supported(rhs, names, kinds, arrays),
        Expr::Binary { op, lhs, rhs } => {
            matches!(
                op,
                BinaryOp::Lt
                    | BinaryOp::Gt
                    | BinaryOp::Le
                    | BinaryOp::Ge
                    | BinaryOp::Eq
                    | BinaryOp::Ne
            ) && ((is_long_expr(lhs, names, kinds, arrays) && is_long_expr(rhs, names, kinds, arrays))
                || (is_double_expr(lhs, names, kinds, arrays) && is_double_expr(rhs, names, kinds, arrays)))
        }
        _ => false,
    }
}

/// The index into `cx.arrays` of the array named `name`, or `None` if it is
/// not one of the loop's arrays.
fn array_index(name: &str, cx: &Ctx) -> Option<usize> {
    cx.arrays
        .iter()
        .position(|a| a.name.eq_ignore_ascii_case(name))
}


/// Emit a `Long` expression as an exact `i64`. The caller has checked it with
/// `is_long_expr`, so every `Var` index holds an `I64` variable. An overflowed
/// `+ - *` branches to `refuse`, so the interpreter raises Overflow.
fn emit_long(
    b: &mut FunctionBuilder,
    e: &Expr,
    vars: &[Variable],
    names: &[String],
    kinds: &[NameKind],
    cx: &Ctx,
    refuse: Block,
) -> Option<Value> {
    Some(match e {
        // an array element read: the bounds check, then the element's slot in the
        // buffer, an i64 as the buffer holds it
        Expr::Call { name, args } if array_index(name, cx).is_some() => {
            let ai = array_index(name, cx)?;
            let spec = &cx.arrays[ai];
            let base = cx.base?;
            let mut idxs = Vec::with_capacity(args.len());
            for a in args {
                idxs.push(emit_long(b, a, vars, names, kinds, cx, refuse)?);
            }
            let flat = crate::jit::emit_flat_index(b, spec, &idxs, refuse)?;
            let slot = b.ins().iadd_imm_s(flat, cx.offsets[ai]);
            let scaled = b.ins().imul_imm_s(slot, 8);
            let addr = b.ins().iadd(base, scaled);
            b.ins().load(types::I64, MemFlags::new(), addr, 0)
        }
        // RGB(r, g, b) = r | g << 8 | b << 16, as the interpreter packs it; a
        // channel outside 0 to 255 refuses, so the interpreter raises its error
        // Int(Double) is a floor result. Refuse outside the exact Long-safe range.
        Expr::Call { name, args } if is_int_call(name, args) => {
            let x = emit_double(b, &args[0], vars, names, kinds, cx, refuse)?;
            let x = b.ins().floor(x);
            let lower = b.ins().f64const(-9_007_199_254_740_992.0);
            let upper = b.ins().f64const(9_007_199_254_740_992.0);
            let lo = b.ins().fcmp(FloatCC::LessThan, x, lower);
            let hi = b.ins().fcmp(FloatCC::GreaterThanOrEqual, x, upper);
            let out = b.ins().bor(lo, hi);
            let ok = b.create_block();
            b.ins().brif(out, refuse, &[], ok, &[]);
            b.switch_to_block(ok);
            b.ins().fcvt_to_sint_sat(types::I64, x)
        }
        Expr::Call { name, args } if is_rgb_call(name, args) => {
            let mut parts = Vec::with_capacity(3);
            for a in args {
                let v = if is_long_expr(a, names, kinds, cx.arrays) {
                    let v = emit_long(b, a, vars, names, kinds, cx, refuse)?;
                    let lo = b.ins().icmp_imm_s(IntCC::SignedLessThan, v, 0);
                    let hi = b.ins().icmp_imm_s(IntCC::SignedGreaterThan, v, 255);
                    let out = b.ins().bor(lo, hi);
                    let ok = b.create_block();
                    b.ins().brif(out, refuse, &[], ok, &[]);
                    b.switch_to_block(ok);
                    v
                } else {
                    let Expr::Call { args, .. } = a else { return None; };
                    let x = emit_double(b, &args[0], vars, names, kinds, cx, refuse)?;
                    let x = b.ins().floor(x);
                    let zero = b.ins().f64const(0.0);
                    let max = b.ins().f64const(255.0);
                    let lo = b.ins().fcmp(FloatCC::LessThan, x, zero);
                    let hi = b.ins().fcmp(FloatCC::GreaterThan, x, max);
                    let out = b.ins().bor(lo, hi);
                    let ok = b.create_block();
                    b.ins().brif(out, refuse, &[], ok, &[]);
                    b.switch_to_block(ok);
                    b.ins().fcvt_to_sint_sat(types::I64, x)
                };
                parts.push(v);
            }
            let g8 = b.ins().ishl_imm_s(parts[1], 8);
            let b16 = b.ins().ishl_imm_s(parts[2], 16);
            let rg = b.ins().bor(parts[0], g8);
            b.ins().bor(rg, b16)
        }

        Expr::Lit(Lit::Int(v)) => b.ins().iconst(types::I64, *v),
        Expr::Var(n) => {
            let i = names.iter().position(|x| x.eq_ignore_ascii_case(n))?;
            b.use_var(vars[i])
        }
        Expr::Binary {
            op: op @ (BinaryOp::IntDiv | BinaryOp::Mod),
            lhs,
            rhs,
        } => {
            let l = emit_long(b, lhs, vars, names, kinds, cx, refuse)?;
            let r = emit_long(b, rhs, vars, names, kinds, cx, refuse)?;
            // a zero divisor, and `MIN \ -1` (no i64 quotient), are refused so
            // the interpreter raises its error
            let zero = b.ins().icmp_imm_s(IntCC::Equal, r, 0);
            let m1 = b.ins().icmp_imm_s(IntCC::Equal, r, -1);
            let min = b.ins().icmp_imm_s(IntCC::Equal, l, i64::MIN);
            let edge = b.ins().band(m1, min);
            let fail = b.ins().bor(zero, edge);
            let safe = b.create_block();
            b.ins().brif(fail, refuse, &[], safe, &[]);
            b.switch_to_block(safe);
            if matches!(op, BinaryOp::IntDiv) {
                b.ins().sdiv(l, r)
            } else {
                b.ins().srem(l, r)
            }
        }
        Expr::Binary { op, lhs, rhs } => {
            let l = emit_long(b, lhs, vars, names, kinds, cx, refuse)?;
            let r = emit_long(b, rhs, vars, names, kinds, cx, refuse)?;
            let (res, of) = match op {
                BinaryOp::Add => b.ins().sadd_overflow(l, r),
                BinaryOp::Sub => b.ins().ssub_overflow(l, r),
                BinaryOp::Mul => b.ins().smul_overflow(l, r),
                _ => return None,
            };
            let ok = b.create_block();
            b.ins().brif(of, refuse, &[], ok, &[]);
            b.switch_to_block(ok);
            res
        }
        _ => return None,
    })
}

/// Emit a comparison of two `i64` values as a 0/1 `i64`.
fn emit_icompare(b: &mut FunctionBuilder, op: &BinaryOp, l: Value, r: Value) -> Option<Value> {
    let cc = match op {
        BinaryOp::Lt => IntCC::SignedLessThan,
        BinaryOp::Gt => IntCC::SignedGreaterThan,
        BinaryOp::Le => IntCC::SignedLessThanOrEqual,
        BinaryOp::Ge => IntCC::SignedGreaterThanOrEqual,
        BinaryOp::Eq => IntCC::Equal,
        BinaryOp::Ne => IntCC::NotEqual,
        _ => return None,
    };
    Some(b.ins().icmp(cc, l, r))
}

/// Emit a comparison of two `f64` values as a 0/1 `i64`.
fn emit_fcompare(b: &mut FunctionBuilder, op: &BinaryOp, l: Value, r: Value) -> Option<Value> {
    let cc = match op {
        BinaryOp::Lt => FloatCC::LessThan,
        BinaryOp::Gt => FloatCC::GreaterThan,
        BinaryOp::Le => FloatCC::LessThanOrEqual,
        BinaryOp::Ge => FloatCC::GreaterThanOrEqual,
        BinaryOp::Eq => FloatCC::Equal,
        BinaryOp::Ne => FloatCC::NotEqual,
        _ => return None,
    };
    Some(b.ins().fcmp(cc, l, r))
}

/// Emit a `While` condition as a 0/1 `i64`: a logical operator over
/// comparisons, each integer (two `Long` sides) or float (two `Double` sides).
/// `And` / `Or` / `Xor` are the bitwise ops on the 0/1 values (the same
/// answers as the logical ones); `Eqv` is equality and `Imp` is `lhs <= rhs`
/// on 0/1; `Not` flips within 0/1. `vars` holds one variable per name, typed
/// by its kind.
fn emit_condition(
    b: &mut FunctionBuilder,
    e: &Expr,
    vars: &[Variable],
    names: &[String],
    kinds: &[NameKind],
    cx: &Ctx,
    refuse: Block,
) -> Option<Value> {
    match e {
        Expr::Unary {
            op: UnaryOp::Not,
            expr,
        } => {
            let c = emit_condition(b, expr, vars, names, kinds, cx, refuse)?;
            Some(b.ins().bxor_imm_s(c, 1))
        }
        Expr::Binary {
            op: BinaryOp::And,
            lhs,
            rhs,
        } => {
            let l = emit_condition(b, lhs, vars, names, kinds, cx, refuse)?;
            let r = emit_condition(b, rhs, vars, names, kinds, cx, refuse)?;
            Some(b.ins().band(l, r))
        }
        Expr::Binary {
            op: BinaryOp::Or,
            lhs,
            rhs,
        } => {
            let l = emit_condition(b, lhs, vars, names, kinds, cx, refuse)?;
            let r = emit_condition(b, rhs, vars, names, kinds, cx, refuse)?;
            Some(b.ins().bor(l, r))
        }
        Expr::Binary {
            op: BinaryOp::Xor,
            lhs,
            rhs,
        } => {
            let l = emit_condition(b, lhs, vars, names, kinds, cx, refuse)?;
            let r = emit_condition(b, rhs, vars, names, kinds, cx, refuse)?;
            Some(b.ins().bxor(l, r))
        }
        Expr::Binary {
            op: BinaryOp::Eqv,
            lhs,
            rhs,
        } => {
            let l = emit_condition(b, lhs, vars, names, kinds, cx, refuse)?;
            let r = emit_condition(b, rhs, vars, names, kinds, cx, refuse)?;
            let eq = b.ins().icmp(IntCC::Equal, l, r);
            Some(b.ins().uextend(types::I64, eq))
        }
        Expr::Binary {
            op: BinaryOp::Imp,
            lhs,
            rhs,
        } => {
            let l = emit_condition(b, lhs, vars, names, kinds, cx, refuse)?;
            let r = emit_condition(b, rhs, vars, names, kinds, cx, refuse)?;
            let imp = b.ins().icmp(IntCC::UnsignedLessThanOrEqual, l, r);
            Some(b.ins().uextend(types::I64, imp))
        }
        Expr::Binary { op, lhs, rhs } => {
            if is_long_expr(lhs, names, kinds, &[]) && is_long_expr(rhs, names, kinds, &[]) {
                let l = emit_long(b, lhs, vars, names, kinds, cx, refuse)?;
                let r = emit_long(b, rhs, vars, names, kinds, cx, refuse)?;
                emit_icompare(b, op, l, r)
            } else {
                let l = emit_double(b, lhs, vars, names, kinds, cx, refuse)?;
                let r = emit_double(b, rhs, vars, names, kinds, cx, refuse)?;
                emit_fcompare(b, op, l, r)
            }
        }
        _ => None,
    }
}

/// Emit a validated statement list: assignments, and `If` blocks as branches
/// that join after them, so later statements see the values the branch left.
/// Each condition is a 0/1 value from `emit_condition`. `body_ok` has checked
/// the list, so every statement here is one this emits.
fn emit_body(
    b: &mut FunctionBuilder,
    body: &[Stmt],
    vars: &[Variable],
    names: &[String],
    kinds: &[NameKind],
    cx: &Ctx,
    refuse: Block,
) -> Option<()> {
    for s in body {
        match s {
            Stmt::LineMarker(_) => {}
            Stmt::Assign {
                target: Expr::Var(n),
                value,
            } => {
                let i = names.iter().position(|x| x.eq_ignore_ascii_case(n))?;
                let v = match kinds[i] {
                    NameKind::Long => emit_long(b, value, vars, names, kinds, cx, refuse)?,
                    NameKind::Double => emit_double(b, value, vars, names, kinds, cx, refuse)?,
                };
                b.def_var(vars[i], v);
            }
            Stmt::If { arms, else_body } => {
                let join = b.create_block();
                for arm in arms {
                    let c = emit_condition(b, &arm.cond, vars, names, kinds, cx, refuse)?;
                    let then_b = b.create_block();
                    let next = b.create_block();
                    b.ins().brif(c, then_b, &[], next, &[]);
                    b.switch_to_block(then_b);
                    emit_body(b, &arm.body, vars, names, kinds, cx, refuse)?;
                    b.ins().jump(join, &[]);
                    b.switch_to_block(next);
                }
                if let Some(eb) = else_body {
                    emit_body(b, eb, vars, names, kinds, cx, refuse)?;
                }
                b.ins().jump(join, &[]);
                b.switch_to_block(join);
            }
            // an array element store: the bounds check, the value, then the
            // element's slot and its written-mask bit, as the integral store does
            Stmt::Assign {
                target: Expr::Call { name, args },
                value,
            } => {
                let ai = array_index(name, cx)?;
                let spec = &cx.arrays[ai];
                let base = cx.base?;
                let mut idxs = Vec::with_capacity(args.len());
                for a in args {
                    idxs.push(emit_long(b, a, vars, names, kinds, cx, refuse)?);
                }
                let flat = crate::jit::emit_flat_index(b, spec, &idxs, refuse)?;
                let v = emit_long(b, value, vars, names, kinds, cx, refuse)?;
                let slot = b.ins().iadd_imm_s(flat, cx.offsets[ai]);
                let scaled = b.ins().imul_imm_s(slot, 8);
                let addr = b.ins().iadd(base, scaled);
                b.ins().store(MemFlags::new(), v, addr, 0);
                // the mask follows the elements: this element's bit is set
                let total: i64 = cx.arrays.iter().map(|a| a.len).sum();
                let mask_base = names.len() as i64 + 1 + total;
                let element_base = names.len() as i64 + 1;
                let element_slot = b.ins().iadd_imm_s(slot, -element_base);
                let shifted = b.ins().ushr_imm_s(element_slot, 6);
                let wslot = b.ins().iadd_imm_s(shifted, mask_base);
                let wscaled = b.ins().imul_imm_s(wslot, 8);
                let waddr = b.ins().iadd(base, wscaled);
                let old = b.ins().load(types::I64, MemFlags::new(), waddr, 0);
                let bits = b.ins().band_imm_s(element_slot, 63);
                let one = b.ins().iconst(types::I64, 1);
                let bit = b.ins().ishl(one, bits);
                let marked = b.ins().bor(old, bit);
                b.ins().store(MemFlags::new(), marked, waddr, 0);
            }

            _ => return None,
        }
    }
    Some(())
}

/// Whether a statement list is in the mixed subset: assignments whose value
/// matches the target's kind, `LineMarker`s, and `If` blocks whose conditions
/// and bodies are in the subset. Recursive, so an `If` may nest.
fn body_ok(
    body: &[Stmt],
    names: &[String],
    kinds: &[NameKind],
    arrays: &[crate::jit::ArraySpec],
) -> bool {
    body.iter().all(|s| {
        let supported = match s {
        Stmt::LineMarker(_) => true,
        Stmt::Assign {
            target: Expr::Var(n),
            value,
        } => match names.iter().position(|x| x.eq_ignore_ascii_case(n)) {
            Some(i) => match kinds[i] {
                NameKind::Long => is_long_expr(value, names, kinds, arrays),
                NameKind::Double => is_double_expr(value, names, kinds, arrays),
            },
            None => false,
        },
        // an array element store: a loop array, with `Long` subscripts and a
        // `Long` value, as the integral path stores them
        Stmt::Assign {
            target: Expr::Call { name, args },
            value,
        } => {
            arrays.iter().any(|a| a.name.eq_ignore_ascii_case(name))
                && args.iter().all(|a| is_long_expr(a, names, kinds, arrays))
                && is_long_expr(value, names, kinds, arrays)
        }

        Stmt::If { arms, else_body } => {
            arms.iter()
                .all(|arm| cond_supported(&arm.cond, names, kinds, arrays) && body_ok(&arm.body, names, kinds, arrays))
                && else_body
                    .as_ref()
                    .is_none_or(|eb| body_ok(eb, names, kinds, arrays))
        }
        _ => false,
        };
        supported
    })
}

/// Compile a `While` loop over mixed names. `kinds` gives each name's kind,
/// with at least one `Long` and one `Double`. The buffer holds one 8-byte slot
/// per name: an `i64` for `Long` names and an `f64` bit pattern for `Double`
/// names. The body may hold `LineMarker`s and assignments to the loop's names,
/// each value matching its target's kind. Returns `None` when the loop is
/// outside this subset.
pub(crate) fn compile_mixed_while(
    names: &[String],
    kinds: &[NameKind],
    cond: &Expr,
    body: &[Stmt],
) -> Option<MixedWhile> {
    use cranelift_codegen::ir::{AbiParam, MemFlagsData as MemFlags};
    use cranelift_codegen::settings::{self, Configurable};
    use cranelift_frontend::FunctionBuilderContext;
    use cranelift_module::{Linkage, Module};

    if kinds.len() != names.len() || kinds.is_empty() {
        return None;
    }
    if !cond_supported(cond, names, kinds, &[]) {
        return None;
    }
    if !body_ok(body, names, kinds, &[]) {
        return None;
    }

    let mut flags = settings::builder();
    flags.set("opt_level", "speed").ok()?;
    let isa = cranelift_native::builder()
        .ok()?
        .finish(settings::Flags::new(flags))
        .ok()?;
    let frontend = isa.frontend_config();
    let ptr_ty = isa.pointer_type();
    let mut module = mixed_module(isa);

    let mut sig = module.make_signature();
    sig.params.push(AbiParam::new(ptr_ty));
    sig.returns.push(AbiParam::new(types::I64));
    let func = module
        .declare_function("oxb_mixed_while", Linkage::Export, &sig)
        .ok()?;

    let mut ctx = module.make_context();
    ctx.func.signature = sig;
    let mut fbc = FunctionBuilderContext::new();
    {
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fbc);
        let mut cx = Ctx {
            mref: import_math(&mut b, &mut module)?,
            arrays: &[],
            base: None,
            offsets: Vec::new(),
        };
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let base = b.block_params(entry)[0];
        cx.base = Some(base);

        // one variable per name, typed by its kind
        let vars: Vec<Variable> = kinds
            .iter()
            .map(|k| {
                b.declare_var(match k {
                    NameKind::Long => types::I64,
                    NameKind::Double => types::F64,
                })
            })
            .collect();
        for (i, k) in kinds.iter().enumerate() {
            let x = match k {
                NameKind::Long => b
                    .ins()
                    .load(types::I64, MemFlags::new(), base, (i * 8) as i32),
                NameKind::Double => b
                    .ins()
                    .load(types::F64, MemFlags::new(), base, (i * 8) as i32),
            };
            b.def_var(vars[i], x);
        }

        let refuse = b.create_block();
        let head = b.create_block();
        let body_b = b.create_block();
        let exit = b.create_block();
        b.ins().jump(head, &[]);

        b.switch_to_block(head);
        let c = emit_condition(&mut b, cond, &vars, names, kinds, &cx, refuse)?;
        b.ins().brif(c, body_b, &[], exit, &[]);

        b.switch_to_block(body_b);
        emit_body(&mut b, body, &vars, names, kinds, &cx, refuse)?;
        b.ins().jump(head, &[]);

        b.switch_to_block(exit);
        for (i, _k) in kinds.iter().enumerate() {
            let x = b.use_var(vars[i]);
            b.ins().store(MemFlags::new(), x, base, (i * 8) as i32);
        }
        let ok = b.ins().iconst(types::I64, crate::jit_float::FLOAT_OK);
        b.ins().return_(&[ok]);

        b.switch_to_block(refuse);
        let bad = b.ins().iconst(types::I64, crate::jit_float::FLOAT_REFUSED);
        b.ins().return_(&[bad]);

        b.seal_all_blocks();
        b.finalize(frontend);
    }
    module.define_function(func, &mut ctx).ok()?;
    module.clear_context(&mut ctx);
    module.finalize_definitions().ok()?;
    Some(MixedWhile {
        module,
        func,
        slots: names.len(),
    })
}

/// Compile a `For` loop over mixed names. `counter` is a `Long` name, and the
/// buffer is the `While` buffer plus one trailing `i64` slot for the end. The
/// counter steps by the constant `step`, and the loop runs while the counter
/// is at most (or, for a negative step, at least) the end. Returns `None` when
/// the loop is outside this subset.
pub(crate) fn compile_mixed_for(
    names: &[String],
    kinds: &[NameKind],
    counter: &str,
    step: i64,
    body: &[Stmt],
    arrays: &[crate::jit::ArraySpec],
) -> Option<MixedWhile> {
    use cranelift_codegen::ir::{AbiParam, MemFlagsData as MemFlags};
    use cranelift_codegen::settings::{self, Configurable};
    use cranelift_frontend::FunctionBuilderContext;
    use cranelift_module::{Linkage, Module};

    if kinds.len() != names.len() || kinds.is_empty() || step == 0 {
        return None;
    }
    let ci = names.iter().position(|x| x.eq_ignore_ascii_case(counter))?;
    if kinds[ci] != NameKind::Long {
        return None;
    }
    if !body_ok(body, names, kinds, arrays) {
        return None;
    }

    let mut flags = settings::builder();
    flags.set("opt_level", "speed").ok()?;
    let isa = cranelift_native::builder()
        .ok()?
        .finish(settings::Flags::new(flags))
        .ok()?;
    let frontend = isa.frontend_config();
    let ptr_ty = isa.pointer_type();
    let mut module = mixed_module(isa);

    let mut sig = module.make_signature();
    sig.params.push(AbiParam::new(ptr_ty));
    sig.returns.push(AbiParam::new(types::I64));
    let func = module
        .declare_function("oxb_mixed_for", Linkage::Export, &sig)
        .ok()?;

    let mut ctx = module.make_context();
    ctx.func.signature = sig;
    let mut fbc = FunctionBuilderContext::new();
    {
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fbc);
        let mut cx = Ctx {
            mref: import_math(&mut b, &mut module)?,
            arrays,
            base: None,
            offsets: {
                // the elements start after the names and the end slot, one run per array
                let mut off = names.len() as i64 + 1;
                arrays
                    .iter()
                    .map(|a| {
                        let o = off;
                        off += a.len;
                        o
                    })
                    .collect()
            },
        };
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let base = b.block_params(entry)[0];
        cx.base = Some(base);

        let vars: Vec<Variable> = kinds
            .iter()
            .map(|k| {
                b.declare_var(match k {
                    NameKind::Long => types::I64,
                    NameKind::Double => types::F64,
                })
            })
            .collect();
        for (i, k) in kinds.iter().enumerate() {
            let x = match k {
                NameKind::Long => b
                    .ins()
                    .load(types::I64, MemFlags::new(), base, (i * 8) as i32),
                NameKind::Double => b
                    .ins()
                    .load(types::F64, MemFlags::new(), base, (i * 8) as i32),
            };
            b.def_var(vars[i], x);
        }
        // the loop's end, after the names
        let end = b
            .ins()
            .load(types::I64, MemFlags::new(), base, (names.len() * 8) as i32);


        let refuse = b.create_block();
        let head = b.create_block();
        let body_b = b.create_block();
        let exit = b.create_block();

        // the counter steps in its own variable, so its slot holds the last
        // pass value after the loop, as the interpreter leaves it
        let cv = b.declare_var(types::I64);
        let start = b.use_var(vars[ci]);
        b.def_var(cv, start);
        b.ins().jump(head, &[]);

        b.switch_to_block(head);
        let counter_v = b.use_var(cv);
        let go = if step > 0 {
            b.ins().icmp(IntCC::SignedLessThanOrEqual, counter_v, end)
        } else {
            b.ins()
                .icmp(IntCC::SignedGreaterThanOrEqual, counter_v, end)
        };
        b.ins().brif(go, body_b, &[], exit, &[]);

        b.switch_to_block(body_b);
        b.def_var(vars[ci], counter_v);
        emit_body(&mut b, body, &vars, names, kinds, &cx, refuse)?;
        // the counter's step, refused on overflow as the interpreter raises it
        let stepc = b.ins().iconst(types::I64, step);
        let (next, of) = b.ins().sadd_overflow(counter_v, stepc);
        let next_block = b.create_block();
        b.ins().brif(of, refuse, &[], next_block, &[]);
        b.switch_to_block(next_block);
        b.def_var(cv, next);
        b.ins().jump(head, &[]);

        b.switch_to_block(exit);
        for (i, _k) in kinds.iter().enumerate() {
            let x = b.use_var(vars[i]);
            b.ins().store(MemFlags::new(), x, base, (i * 8) as i32);
        }
        let ok = b.ins().iconst(types::I64, crate::jit_float::FLOAT_OK);
        b.ins().return_(&[ok]);

        b.switch_to_block(refuse);
        let bad = b.ins().iconst(types::I64, crate::jit_float::FLOAT_REFUSED);
        b.ins().return_(&[bad]);


        b.seal_all_blocks();
        b.finalize(frontend);
    }
    module.define_function(func, &mut ctx).ok()?;
    module.clear_context(&mut ctx);
    module.finalize_definitions().ok()?;
    Some(MixedWhile {
        module,
        func,
        slots: names.len()
            + 1
            + arrays.iter().map(|a| a.len as usize).sum::<usize>()
            + ((arrays.iter().map(|a| a.len).sum::<i64>() + 63) / 64) as usize,
    })
}


/// A compiled mixed `While` loop.
pub(crate) struct MixedWhile {
    module: cranelift_jit::JITModule,
    func: cranelift_module::FuncId,
    slots: usize,
}

impl MixedWhile {
    /// Run over `slots`, one 8-byte slot per name (`i64` for `Long`, `f64`
    /// bits for `Double`). Returns `true` when the loop finished and `slots`
    /// holds the final values, `false` on a refusal with `slots` unchanged.
    pub(crate) fn run(&self, slots: &mut [u64]) -> bool {
        if slots.len() != self.slots {
            return false;
        }
        let mut work = slots.to_vec();
        let code = self.module.get_finalized_function(self.func);
        // SAFETY: compiled with the signature `extern "C" fn(*mut u64) -> i64`,
        // and `work` has one slot per name.
        let f: extern "C" fn(*mut u64) -> i64 = unsafe { std::mem::transmute(code) };
        if f(work.as_mut_ptr()) == crate::jit_float::FLOAT_OK {
            slots.copy_from_slice(&work);
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jit_float::NameKind;
    use oxbasic_ast::{Item, Stmt};

    /// The first top-level `While` of a program: its condition and body.
    fn first_while(src: &str) -> (Expr, Vec<Stmt>) {
        let prog = oxbasic_parser::parse(src).expect("parses");
        for item in &prog.items {
            if let Item::Stmt(s) = item {
                if let Stmt::While { cond, body } = &**s {
                    return (cond.clone(), body.clone());
                }
            }
        }
        panic!("no While in the program");
    }

    /// The fractal's escape loop, the shape `jit_mixed` exists for: `Long` `k`
    /// and `maxiter` beside `Double` iteration variables, with the `Long`
    /// comparison `k < maxiter` and the `Double` comparison on `zr2 + zi2`.
    #[test]
    fn the_fractal_escape_loop_compiles_mixed() {
        let src = "Dim maxiter As Long, k As Long\nDim zr As Double, zi As Double, zr2 As Double, zi2 As Double, ci As Double, cr As Double\nmaxiter = 128\nk = 0\nzr = 0.0\nzi = 0.0\nzr2 = 0.0\nzi2 = 0.0\nWhile (zr2 + zi2 <= 4.0) And (k < maxiter)\n  zi = 2.0 * zr * zi + ci\n  zr = zr2 - zi2 + cr\n  zr2 = zr * zr\n  zi2 = zi * zi\n  k = k + 1\nWend\n";
        let (cond, body) = first_while(src);
        let names: Vec<String> = ["maxiter", "zi", "zr", "ci", "zr2", "zi2", "cr", "k"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let kinds = [
            NameKind::Long,
            NameKind::Double,
            NameKind::Double,
            NameKind::Double,
            NameKind::Double,
            NameKind::Double,
            NameKind::Double,
            NameKind::Long,
        ];
        assert!(compile_mixed_while(&names, &kinds, &cond, &body).is_some());
    }

    /// A `Long` compared with a `Double` compiles, and converts the `Long` to
    /// `f64` only within +/-2^53. Past that the run refuses, so the interpreter
    /// answers; the compile itself does not refuse.
    #[test]
    fn a_long_compared_with_a_double_refuses_past_2_to_53_at_run_time() {
        let src =
            "Dim k As Long\nDim d As Double\nk = 0\nd = 1.5\nWhile k < d\n  k = k + 1\nWend\n";
        let (cond, body) = first_while(src);
        let names: Vec<String> = ["k", "d"].iter().map(|s| s.to_string()).collect();
        let kinds = [NameKind::Long, NameKind::Double];
        let c = compile_mixed_while(&names, &kinds, &cond, &body).expect("compiles");
        // k past 2^53 cannot be converted exactly, so the run refuses
        let mut slots = [((1i64 << 53) + 1) as u64, 0.0f64.to_bits()];
        assert!(!c.run(&mut slots), "a Long past 2^53 must refuse");
    }

    /// A whole-number `Double` result is fine in the mixed path: every
    /// `Double` name is declared, and a declared `Double` keeps the value.

    #[test]
    fn whole_number_double_results_compile() {
        let src = "Dim d As Double, k As Long\nd = 1.0\nk = 0\nWhile k < 4\n  d = d * 2.0\n  k = k + 1\nWend\n";
        let (cond, body) = first_while(src);
        let names: Vec<String> = ["d", "k"].iter().map(|s| s.to_string()).collect();
        let kinds = [NameKind::Double, NameKind::Long];
        assert!(compile_mixed_while(&names, &kinds, &cond, &body).is_some());
    }
}

#[cfg(test)]
mod division_refusal_tests {
    use super::*;
    use oxbasic_ast::{Item, Stmt};

    #[test]
    fn mixed_while_division_by_zero_refuses_without_mutating_slots() {
        let src = "Dim k As Long, x As Double\nk = 0\nx = 1.0\nWhile k < 1\n  x = x / 0.0\n  k = k + 1\nWend\n";
        let prog = oxbasic_parser::parse(src).expect("program parses");
        let (cond, body) = prog
            .items
            .iter()
            .find_map(|item| match item {
                Item::Stmt(s) => match &**s {
                    Stmt::While { cond, body } => Some((cond, body)),
                    _ => None,
                },
                _ => None,
            })
            .expect("While found");
        let names = vec!["k".to_string(), "x".to_string()];
        let kinds = [NameKind::Long, NameKind::Double];
        let compiled =
            compile_mixed_while(&names, &kinds, cond, body).expect("mixed While compiles");
        let mut slots = vec![0u64, 1.0f64.to_bits()];
        assert!(
            !compiled.run(&mut slots),
            "zero divisor must refuse to interpreter"
        );
        assert_eq!(
            slots,
            vec![0, 1.0f64.to_bits()],
            "refusal must not commit partial state"
        );
    }
}

#[cfg(test)]
mod mixed_for_tests {
    use super::*;
    use oxbasic_ast::{Item, Stmt};

    #[test]
    fn a_mixed_for_with_a_long_counter_in_a_double_expression_compiles() {
        let src = "Dim i As Long, t As Double\nt = 0.0\nFor i = 1 To 5000\n  t = t + i * 0.5\nNext i\n";
        let prog = oxbasic_parser::parse(src).expect("parses");
        let body = prog
            .items
            .iter()
            .find_map(|item| match item {
                Item::Stmt(s) => match &**s {
                    Stmt::For { body, .. } => Some(body.clone()),
                    _ => None,
                },
                _ => None,
            })
            .expect("a For loop");
        let names: Vec<String> = ["i", "t"].iter().map(|s| s.to_string()).collect();
        let kinds = [NameKind::Long, NameKind::Double];
        let c = compile_mixed_for(&names, &kinds, "i", 1, &body, &[]).expect("compiles");
        let mut slots = [1u64, 0.0f64.to_bits(), 5000u64];
        assert!(c.run(&mut slots));
        assert_eq!(f64::from_bits(slots[1]), 0.5 * 5000.0 * 5001.0 / 2.0);
    }

    /// A mixed `For` that reads and writes a `Long` array compiles: the array's
    /// element reads and stores are in the subset, not refused as a call.
    #[test]
    fn a_mixed_for_over_an_array_compiles() {
        let src = "Dim a(4) As Long, i As Long, t As Double\nt = 0.0\nFor i = 0 To 4\n  a(i) = i * 3\n  t = t + a(i) * 0.5\nNext i\n";
        let prog = oxbasic_parser::parse(src).expect("parses");
        let mut found = None;
        for item in &prog.items {
            if let Item::Stmt(s) = item {
                if let Stmt::For { body, .. } = &**s {
                    found = Some(body.clone());
                }
            }
        }
        let body = found.expect("a For loop");
        let names: Vec<String> = ["i", "t"].iter().map(|s| s.to_string()).collect();
        let kinds = [NameKind::Long, NameKind::Double];
        let arrays = [crate::jit::ArraySpec {
            name: "a".to_string(),
            lower: vec![0],
            dims: vec![5],
            len: 5,
        }];
        let compiled = compile_mixed_for(&names, &kinds, "i", 1, &body, &arrays)
            .expect("mixed array loop compiles");
        let mut slots = vec![0u64, 0.0f64.to_bits(), 4, 0, 0, 0, 0, 0, 0];
        assert!(compiled.run(&mut slots));
        assert_eq!(f64::from_bits(slots[1]), 15.0);
        assert_eq!(slots[7], 12, "the array store is present in the flat buffer");
    }


    /// `^` compiles natively in a `Double` expression: a call to the same
    /// `f64::powf` the interpreter's `Pow` uses.
    #[test]
    fn a_mixed_for_with_exponentiation_compiles_and_matches_powf() {
        let src = "Dim i As Long, t As Double\nt = 0.0\nFor i = 1 To 10\n  t = t + i ^ 2\nNext i\n";
        let prog = oxbasic_parser::parse(src).expect("parses");
        let body = prog
            .items
            .iter()
            .find_map(|item| match item {
                Item::Stmt(s) => match &**s {
                    Stmt::For { body, .. } => Some(body.clone()),
                    _ => None,
                },
                _ => None,
            })
            .expect("a For loop");
        let names: Vec<String> = ["i", "t"].iter().map(|s| s.to_string()).collect();
        let kinds = [NameKind::Long, NameKind::Double];
        let c = compile_mixed_for(&names, &kinds, "i", 1, &body, &[]).expect("compiles");
        let mut slots = [1u64, 0.0f64.to_bits(), 10u64];
        assert!(c.run(&mut slots));
        let mut want = 0.0f64;
        for i in 1..=10i64 {
            want += (i as f64).powf(2.0);
        }
        assert_eq!(f64::from_bits(slots[1]), want);
    }

    /// A fractional exponent and a `Double` base both stay in the subset.
    #[test]
    fn a_mixed_for_with_a_fractional_exponent_compiles() {
        let src = "Dim i As Long, t As Double\nt = 0.0\nFor i = 1 To 8\n  t = 2.0 ^ (i / 4.0)\nNext i\n";
        let prog = oxbasic_parser::parse(src).expect("parses");
        let body = prog
            .items
            .iter()
            .find_map(|item| match item {
                Item::Stmt(s) => match &**s {
                    Stmt::For { body, .. } => Some(body.clone()),
                    _ => None,
                },
                _ => None,
            })
            .expect("a For loop");
        let names: Vec<String> = ["i", "t"].iter().map(|s| s.to_string()).collect();
        let kinds = [NameKind::Long, NameKind::Double];
        let c = compile_mixed_for(&names, &kinds, "i", 1, &body, &[]).expect("compiles");
        let mut slots = [1u64, 0.0f64.to_bits(), 8u64];
        assert!(c.run(&mut slots));
        assert_eq!(f64::from_bits(slots[1]), 2.0f64.powf(2.0));
    }

    /// `^` is not a `Long` expression: a whole exponent result may be
    /// fractional, so a `Long` target keeps the loop out of the subset.
    #[test]
    fn exponentiation_into_a_long_target_does_not_compile() {
        let src = "Dim i As Long, p As Long\nFor i = 1 To 4\n  p = i ^ 2\nNext i\n";
        let prog = oxbasic_parser::parse(src).expect("parses");
        let body = prog
            .items
            .iter()
            .find_map(|item| match item {
                Item::Stmt(s) => match &**s {
                    Stmt::For { body, .. } => Some(body.clone()),
                    _ => None,
                },
                _ => None,
            })
            .expect("a For loop");
        let names: Vec<String> = ["i", "p"].iter().map(|s| s.to_string()).collect();
        let kinds = [NameKind::Long, NameKind::Long];
        assert!(compile_mixed_for(&names, &kinds, "i", 1, &body, &[]).is_none());
    }

    #[test]
    fn mixed_for_compiles_rgb_of_int_double_channels() {
        let src = "Dim i As Long, r As Double, out As Long\nFor i = 0 To 2\n  r = i * 80.5\n  out = RGB(Int(r), Int(r + 1.0), Int(r + 2.0))\nNext i\n";
        let prog = oxbasic_parser::parse(src).expect("parses");
        let body = prog.items.iter().find_map(|item| match item {
            Item::Stmt(s) => match &**s {
                Stmt::For { body, .. } => Some(body.clone()),
                _ => None,
            },
            _ => None,
        }).expect("For body");
        let names: Vec<String> = ["i", "r", "out"].iter().map(|s| s.to_string()).collect();
        let kinds = [NameKind::Long, NameKind::Double, NameKind::Long];
        let compiled = compile_mixed_for(&names, &kinds, "i", 1, &body, &[])
            .expect("RGB(Int(Double)) mixed loop compiles");
        let mut slots = vec![0, 0.0f64.to_bits(), 0, 2];
        assert!(compiled.run(&mut slots));
        assert_eq!(slots[2], 10_724_001);
    }

}
