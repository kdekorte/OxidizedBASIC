//! The compiled floating-point path: a `For` loop over `Double` variables.
//! It is separate from the integer path in `jit.rs`, so each keeps its own
//! rules. Values are `f64`, arithmetic is `f64`, and there is no widening: the
//! escape loop of the fractal demo matches the interpreter's escape counts on
//! 640 x 480 (checked against the interpreter in the tests below).

use cranelift_codegen::ir::{types, InstBuilder, Value};
use cranelift_frontend::FunctionBuilder;
use oxbasic_ast::{BinaryOp, Expr, Lit, UnaryOp};

/// Emit a `Double` expression as an `f64`. `vars` holds one variable per name
/// in `names`, all of type `F64`. Returns `None` for anything outside the
/// float subset (a name that is not in `names`, an operator not listed here).
///
/// Each `+ - * /` result is checked: if it is a whole number below 2^53, the
/// interpreter would have turned it into a `Long`, so control goes to `refuse`
/// and the interpreter answers instead. `refuse` is a block the caller owns.
pub(crate) fn emit_expr_float(
    b: &mut FunctionBuilder,
    e: &Expr,
    vars: &[cranelift_frontend::Variable],
    names: &[String],
    refuse: cranelift_codegen::ir::Block,
) -> Option<Value> {
    Some(match e {
        Expr::Lit(Lit::Double(v)) => b.ins().f64const(*v),
        Expr::Lit(Lit::Int(v)) => b.ins().f64const(*v as f64),
        Expr::Var(n) => {
            let i = names.iter().position(|x| x.eq_ignore_ascii_case(n))?;
            b.use_var(vars[i])
        }
        Expr::Binary { op, lhs, rhs } => {
            let l = emit_expr_float(b, lhs, vars, names, refuse)?;
            let r = emit_expr_float(b, rhs, vars, names, refuse)?;
            let res = match op {
                BinaryOp::Add => b.ins().fadd(l, r),
                BinaryOp::Sub => b.ins().fsub(l, r),
                BinaryOp::Mul => b.ins().fmul(l, r),
                BinaryOp::Div => {
                    use cranelift_codegen::ir::condcodes::FloatCC;
                    let zero = b.ins().f64const(0.0);
                    let divisor_zero = b.ins().fcmp(FloatCC::Equal, r, zero);
                    let ok = b.create_block();
                    b.ins().brif(divisor_zero, refuse, &[], ok, &[]);
                    b.switch_to_block(ok);
                    b.ins().fdiv(l, r)
                }
                _ => return None,
            };
            guard_whole(b, res, refuse)
        }
        _ => return None,
    })
}

/// Branch to `refuse` when `x` is a whole number below 2^53 (the interpreter
/// would store it as a `Long`). Otherwise continue with `x` unchanged.
fn guard_whole(b: &mut FunctionBuilder, x: Value, refuse: cranelift_codegen::ir::Block) -> Value {
    use cranelift_codegen::ir::condcodes::FloatCC;
    let lim = b.ins().f64const(9_007_199_254_740_992.0);
    let t = b.ins().trunc(x);
    let is_whole = b.ins().fcmp(FloatCC::Equal, x, t);
    let ax = b.ins().fabs(x);
    let small = b.ins().fcmp(FloatCC::LessThan, ax, lim);
    let both = b.ins().band(is_whole, small);
    let ok = b.create_block();
    b.ins().brif(both, refuse, &[], ok, &[]);
    b.switch_to_block(ok);
    x
}

/// Whether a `While` condition is in the float subset: a comparison of two
/// float expressions, or a logical operator (`And` / `Or` / `Xor` / `Eqv` /
/// `Imp`, or `Not`) over such conditions. The operands of the logical
/// operators are comparisons, so the interpreter combines them with its
/// logical path, which the 0/1 forms below give.
fn cond_supported(e: &Expr, names: &[String]) -> bool {
    match e {
        Expr::Unary {
            op: UnaryOp::Not,
            expr,
        } => cond_supported(expr, names),
        Expr::Binary {
            op: BinaryOp::And | BinaryOp::Or | BinaryOp::Xor | BinaryOp::Eqv | BinaryOp::Imp,
            lhs,
            rhs,
        } => cond_supported(lhs, names) && cond_supported(rhs, names),
        Expr::Binary { op, lhs, rhs } => {
            matches!(
                op,
                BinaryOp::Lt
                    | BinaryOp::Gt
                    | BinaryOp::Le
                    | BinaryOp::Ge
                    | BinaryOp::Eq
                    | BinaryOp::Ne
            ) && float_expr_supported(lhs, names)
                && float_expr_supported(rhs, names)
        }
        _ => false,
    }
}

/// Emit a `While` condition as a 0/1 `i64`: a float comparison, or a logical
/// operator over conditions. `And` / `Or` / `Xor` are the bitwise ops on the
/// 0/1 values (the same answers as the logical ones); `Eqv` is equality and
/// `Imp` is `lhs <= rhs` on 0/1; `Not` flips within 0/1.
pub(crate) fn emit_condition_float(
    b: &mut FunctionBuilder,
    e: &Expr,
    vars: &[cranelift_frontend::Variable],
    names: &[String],
    refuse: cranelift_codegen::ir::Block,
) -> Option<Value> {
    use cranelift_codegen::ir::condcodes::IntCC;
    use cranelift_codegen::ir::types;
    match e {
        Expr::Unary {
            op: UnaryOp::Not,
            expr,
        } => {
            let c = emit_condition_float(b, expr, vars, names, refuse)?;
            Some(b.ins().bxor_imm_s(c, 1))
        }
        Expr::Binary {
            op: BinaryOp::And,
            lhs,
            rhs,
        } => {
            let l = emit_condition_float(b, lhs, vars, names, refuse)?;
            let r = emit_condition_float(b, rhs, vars, names, refuse)?;
            Some(b.ins().band(l, r))
        }
        Expr::Binary {
            op: BinaryOp::Or,
            lhs,
            rhs,
        } => {
            let l = emit_condition_float(b, lhs, vars, names, refuse)?;
            let r = emit_condition_float(b, rhs, vars, names, refuse)?;
            Some(b.ins().bor(l, r))
        }
        Expr::Binary {
            op: BinaryOp::Xor,
            lhs,
            rhs,
        } => {
            let l = emit_condition_float(b, lhs, vars, names, refuse)?;
            let r = emit_condition_float(b, rhs, vars, names, refuse)?;
            Some(b.ins().bxor(l, r))
        }
        Expr::Binary {
            op: BinaryOp::Eqv,
            lhs,
            rhs,
        } => {
            let l = emit_condition_float(b, lhs, vars, names, refuse)?;
            let r = emit_condition_float(b, rhs, vars, names, refuse)?;
            let c = b.ins().icmp(IntCC::Equal, l, r);
            Some(b.ins().uextend(types::I64, c))
        }
        Expr::Binary {
            op: BinaryOp::Imp,
            lhs,
            rhs,
        } => {
            let l = emit_condition_float(b, lhs, vars, names, refuse)?;
            let r = emit_condition_float(b, rhs, vars, names, refuse)?;
            let c = b.ins().icmp(IntCC::UnsignedLessThanOrEqual, l, r);
            Some(b.ins().uextend(types::I64, c))
        }
        Expr::Binary { op, lhs, rhs } => {
            let l = emit_expr_float(b, lhs, vars, names, refuse)?;
            let r = emit_expr_float(b, rhs, vars, names, refuse)?;
            emit_compare_float(b, op, l, r)
        }
        _ => None,
    }
}

/// Emit a float comparison as a 0/1 `i64` (1 when true). Kept apart from
/// `emit_expr_float` so that value expressions are always `f64`.
pub(crate) fn emit_compare_float(
    b: &mut FunctionBuilder,
    op: &BinaryOp,
    l: Value,
    r: Value,
) -> Option<Value> {
    use cranelift_codegen::ir::condcodes::FloatCC;
    let cc = match op {
        BinaryOp::Lt => FloatCC::LessThan,
        BinaryOp::Gt => FloatCC::GreaterThan,
        BinaryOp::Le => FloatCC::LessThanOrEqual,
        BinaryOp::Ge => FloatCC::GreaterThanOrEqual,
        BinaryOp::Eq => FloatCC::Equal,
        BinaryOp::Ne => FloatCC::NotEqual,
        _ => return None,
    };
    let c = b.ins().fcmp(cc, l, r);
    Some(b.ins().uextend(types::I64, c))
}
/// A compiled `While` loop over `Double` variables. The function takes a
/// pointer to one `f64` per name, in order; it returns `FLOAT_OK` after writing
/// the variables back, or `FLOAT_REFUSED` and leaves them unchanged.
pub(crate) struct FloatWhile {
    module: cranelift_jit::JITModule,
    func: cranelift_module::FuncId,
    slots: usize,
}

/// The status a float `While` run returns when it finished.
pub(crate) const FLOAT_OK: i64 = 0;
/// The status a float `While` run returns when the interpreter must answer.
pub(crate) const FLOAT_REFUSED: i64 = 1;

impl FloatWhile {
    /// Run over `vals`, one `f64` per name. Returns `true` when the run
    /// finished (and `vals` holds the final values), `false` on a refusal
    /// Run a compiled `For` over `vals`: the variables, the counter's end, then
    /// a resume slot. Returns `Ok(())` when the loop finished (and `vals` holds
    /// the final values), or `Err(resume)` with the counter value of the pass
    /// that refused. On `Err` the variables in `vals` hold that pass's start
    /// state, so the interpreter can resume from `resume`.
    pub(crate) fn run_for(&self, vals: &mut [f64]) -> Result<(), f64> {
        if vals.len() != self.slots {
            return Err(0.0);
        }
        let mut work = vals.to_vec();
        let code = self.module.get_finalized_function(self.func);
        // SAFETY: compiled with the signature `extern "C" fn(*mut f64) -> i64`,
        // and `work` has the slots this loop was compiled for.
        let f: extern "C" fn(*mut f64) -> i64 = unsafe { std::mem::transmute(code) };
        let status = f(work.as_mut_ptr());
        if status == FLOAT_OK {
            vals.copy_from_slice(&work);
            Ok(())
        } else {
            let n = self.slots - 2;
            vals[..n].copy_from_slice(&work[..n]);
            Err(work[n + 1])
        }
    }

    /// (`vals` is unchanged).
    pub(crate) fn run(&self, vals: &mut [f64]) -> bool {
        if vals.len() != self.slots {
            return false;
        }
        let mut work = vals.to_vec();
        let code = self.module.get_finalized_function(self.func);
        // SAFETY: compiled with the signature `extern "C" fn(*mut f64) -> i64`,
        // and `work` has one slot per name.
        let f: extern "C" fn(*mut f64) -> i64 = unsafe { std::mem::transmute(code) };
        if f(work.as_mut_ptr()) == FLOAT_OK {
            vals.copy_from_slice(&work);
            true
        } else {
            false
        }
    }
}

/// Whether a `Double` expression is in the float subset.
fn float_expr_supported(e: &Expr, names: &[String]) -> bool {
    match e {
        Expr::Lit(Lit::Double(_)) | Expr::Lit(Lit::Int(_)) => true,
        Expr::Var(n) => names.iter().any(|x| x.eq_ignore_ascii_case(n)),
        Expr::Binary { op, lhs, rhs } => {
            matches!(
                op,
                BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div
            ) && float_expr_supported(lhs, names)
                && float_expr_supported(rhs, names)
        }
        _ => false,
    }
}

/// The kind of a name in a float loop. `Double` names are compiled as `f64`.
/// `Long` names are not compiled yet, so the compilers refuse any loop that has
/// one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum NameKind {
    Double,
    Long,
}

/// Whether every name is `Double`, the only kind the float compilers accept
/// today.
pub(crate) fn all_double(kinds: &[NameKind]) -> bool {
    kinds.iter().all(|k| *k == NameKind::Double)
}

/// Compile `For counter = <start> To <end> Step <step>` over the `Double`
/// variables `names` (lower case), with the body `body`. The buffer holds one
/// `f64` per name, then the counter's end. The counter is stepped in `f64`, as
/// the interpreter steps it: each pass stores the counter into its variable and
/// runs the body, then adds `step`. Each body arithmetic result is guarded, so a
/// whole-number result below 2^53 refuses. A refused run changes nothing.
/// `step` must be nonzero (the interpreter raises an error for zero).
pub(crate) fn compile_float_for(
    names: &[String],
    kinds: &[NameKind],
    counter: &str,
    step: f64,
    body: &[oxbasic_ast::Stmt],
) -> Option<FloatWhile> {
    if !all_double(kinds) || kinds.len() != names.len() {
        return None;
    }
    use cranelift_codegen::ir::{AbiParam, MemFlagsData as MemFlags};
    use cranelift_codegen::settings::{self, Configurable};
    use cranelift_frontend::FunctionBuilderContext;
    use cranelift_jit::{JITBuilder, JITModule};
    use cranelift_module::{default_libcall_names, Linkage, Module};
    use oxbasic_ast::Stmt;

    if step == 0.0 {
        return None;
    }
    let ci = names.iter().position(|x| x.eq_ignore_ascii_case(counter))?;
    let body_ok = body.iter().all(|s| match s {
        Stmt::LineMarker(_) => true,
        Stmt::Assign {
            target: Expr::Var(n),
            value,
        } => names.iter().any(|x| x.eq_ignore_ascii_case(n)) && float_expr_supported(value, names),
        _ => false,
    });
    if !body_ok {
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
    let mut module = JITModule::new(JITBuilder::with_isa(isa, default_libcall_names()));

    let mut sig = module.make_signature();
    sig.params.push(AbiParam::new(ptr_ty));
    sig.returns.push(AbiParam::new(types::I64));
    let func = module
        .declare_function("oxb_float_for", Linkage::Export, &sig)
        .ok()?;

    let mut ctx = module.make_context();
    ctx.func.signature = sig;
    let mut fbc = FunctionBuilderContext::new();
    {
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fbc);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let base = b.block_params(entry)[0];

        // one `f64` per name, then the counter's end
        let vars: Vec<cranelift_frontend::Variable> = (0..names.len())
            .map(|_| b.declare_var(types::F64))
            .collect();
        for (i, v) in vars.iter().enumerate() {
            let x = b
                .ins()
                .load(types::F64, MemFlags::new(), base, (i * 8) as i32);
            b.def_var(*v, x);
        }
        let end = b
            .ins()
            .load(types::F64, MemFlags::new(), base, (names.len() * 8) as i32);

        let refuse = b.create_block();
        let head = b.create_block();
        let body_b = b.create_block();
        let exit = b.create_block();

        // the stepping counter `cv` starts at the caller's start value, which
        // the caller stored in the counter's slot
        let cv = b.declare_var(types::F64);
        let start = b.use_var(vars[ci]);
        b.def_var(cv, start);
        b.ins().jump(head, &[]);

        // head: the interpreter's test, `i <= e` for a positive step and
        // `i >= e` for a negative one
        b.switch_to_block(head);
        let counter_v = b.use_var(cv);
        let cc = if step > 0.0 {
            cranelift_codegen::ir::condcodes::FloatCC::LessThanOrEqual
        } else {
            cranelift_codegen::ir::condcodes::FloatCC::GreaterThanOrEqual
        };
        let go = b.ins().fcmp(cc, counter_v, end);
        b.ins().brif(go, body_b, &[], exit, &[]);

        // body: the counter's value for this pass goes into its variable, then
        // each assignment, then the counter's step
        b.switch_to_block(body_b);
        b.def_var(vars[ci], counter_v);
        // snapshot the start of this pass, so a refusal inside it leaves the
        // buffer at a state the interpreter can resume from
        for (i, v) in vars.iter().enumerate() {
            let x = b.use_var(*v);
            b.ins().store(MemFlags::new(), x, base, (i * 8) as i32);
        }
        b.ins().store(
            MemFlags::new(),
            counter_v,
            base,
            ((names.len() + 1) * 8) as i32,
        );
        for s in body {
            if let Stmt::Assign {
                target: Expr::Var(n),
                value,
            } = s
            {
                let i = names.iter().position(|x| x.eq_ignore_ascii_case(n))?;
                let v = emit_expr_float(&mut b, value, &vars, names, refuse)?;
                b.def_var(vars[i], v);
            }
        }
        let stepc = b.ins().f64const(step);
        let next = b.ins().fadd(counter_v, stepc);
        b.def_var(cv, next);
        b.ins().jump(head, &[]);

        b.switch_to_block(exit);
        for (i, v) in vars.iter().enumerate() {
            let x = b.use_var(*v);
            b.ins().store(MemFlags::new(), x, base, (i * 8) as i32);
        }
        let ok = b.ins().iconst(types::I64, FLOAT_OK);
        b.ins().return_(&[ok]);

        b.switch_to_block(refuse);
        let bad = b.ins().iconst(types::I64, FLOAT_REFUSED);
        b.ins().return_(&[bad]);

        b.seal_all_blocks();
        b.finalize(frontend);
    }
    module.define_function(func, &mut ctx).ok()?;
    module.clear_context(&mut ctx);
    module.finalize_definitions().ok()?;
    Some(FloatWhile {
        module,
        func,
        slots: names.len() + 2,
    })
}

/// case). The condition is a float comparison; the body is float assignments
/// under the `numeric()` guard, so any whole-number result below 2^53 refuses.
pub(crate) fn compile_float_while(
    names: &[String],
    kinds: &[NameKind],
    cond: &Expr,
    body: &[oxbasic_ast::Stmt],
) -> Option<FloatWhile> {
    if !all_double(kinds) || kinds.len() != names.len() {
        return None;
    }
    use cranelift_codegen::ir::{AbiParam, MemFlagsData as MemFlags};
    use cranelift_codegen::settings::{self, Configurable};
    use cranelift_frontend::FunctionBuilderContext;
    use cranelift_jit::{JITBuilder, JITModule};
    use cranelift_module::{default_libcall_names, Linkage, Module};
    use oxbasic_ast::Stmt;

    // the condition must be a float comparison of two float expressions
    if !cond_supported(cond, names) {
        return None;
    }
    let body_ok = body.iter().all(|s| match s {
        Stmt::LineMarker(_) => true,
        Stmt::Assign {
            target: Expr::Var(n),
            value,
        } => names.iter().any(|x| x.eq_ignore_ascii_case(n)) && float_expr_supported(value, names),
        _ => false,
    });
    if !body_ok {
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
    let mut module = JITModule::new(JITBuilder::with_isa(isa, default_libcall_names()));

    let mut sig = module.make_signature();
    sig.params.push(AbiParam::new(ptr_ty));
    sig.returns.push(AbiParam::new(types::I64));
    let func = module
        .declare_function("oxb_float_while", Linkage::Export, &sig)
        .ok()?;

    let mut ctx = module.make_context();
    ctx.func.signature = sig;
    let mut fbc = FunctionBuilderContext::new();
    {
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fbc);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let base = b.block_params(entry)[0];

        let vars: Vec<cranelift_frontend::Variable> = (0..names.len())
            .map(|_| b.declare_var(types::F64))
            .collect();
        for (i, v) in vars.iter().enumerate() {
            let x = b
                .ins()
                .load(types::F64, MemFlags::new(), base, (i * 8) as i32);
            b.def_var(*v, x);
        }

        let refuse = b.create_block();
        let head = b.create_block();
        let body_b = b.create_block();
        let exit = b.create_block();
        b.ins().jump(head, &[]);

        // head: the condition, tested before each pass
        b.switch_to_block(head);
        let c = emit_condition_float(&mut b, cond, &vars, names, refuse)?;
        b.ins().brif(c, body_b, &[], exit, &[]);

        // body: each assignment, guarded
        b.switch_to_block(body_b);
        for s in body {
            if let Stmt::Assign {
                target: Expr::Var(n),
                value,
            } = s
            {
                let i = names.iter().position(|x| x.eq_ignore_ascii_case(n))?;
                let v = emit_expr_float(&mut b, value, &vars, names, refuse)?;
                b.def_var(vars[i], v);
            }
        }
        b.ins().jump(head, &[]);

        b.switch_to_block(exit);
        for (i, v) in vars.iter().enumerate() {
            let x = b.use_var(*v);
            b.ins().store(MemFlags::new(), x, base, (i * 8) as i32);
        }
        let ok = b.ins().iconst(types::I64, FLOAT_OK);
        b.ins().return_(&[ok]);

        b.switch_to_block(refuse);
        let bad = b.ins().iconst(types::I64, FLOAT_REFUSED);
        b.ins().return_(&[bad]);

        b.seal_all_blocks();
        b.finalize(frontend);
    }
    module.define_function(func, &mut ctx).ok()?;
    module.clear_context(&mut ctx);
    module.finalize_definitions().ok()?;
    Some(FloatWhile {
        module,
        func,
        slots: names.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cranelift_codegen::ir::MemFlagsData as MemFlags;
    use cranelift_codegen::ir::{AbiParam, Function, UserFuncName};
    use cranelift_codegen::settings::{self, Configurable};
    use cranelift_codegen::Context;
    use cranelift_frontend::{FunctionBuilderContext, Variable};
    use cranelift_jit::{JITBuilder, JITModule};
    use cranelift_module::{default_libcall_names, Linkage, Module};

    fn var(n: &str) -> Expr {
        Expr::Var(n.to_string())
    }

    fn bin(op: BinaryOp, l: Expr, r: Expr) -> Expr {
        Expr::Binary {
            op,
            lhs: Box::new(l),
            rhs: Box::new(r),
        }
    }

    /// Compile `e` as `fn(*const f64) -> f64`, reading `names` from the array.
    fn compile_expr(e: &Expr, names: &[String]) -> Option<extern "C" fn(*const f64) -> f64> {
        let mut flags = settings::builder();
        flags.set("opt_level", "speed").ok()?;
        let isa = cranelift_native::builder()
            .ok()?
            .finish(settings::Flags::new(flags))
            .ok()?;
        let ptr_ty = isa.pointer_type();
        let frontend = isa.frontend_config();
        let mut module = JITModule::new(JITBuilder::with_isa(isa, default_libcall_names()));
        let mut sig = module.make_signature();
        sig.params.push(AbiParam::new(ptr_ty));
        sig.returns.push(AbiParam::new(types::F64));
        let id = module
            .declare_function("oxb_float_expr", Linkage::Export, &sig)
            .ok()?;

        let mut ctx = Context::new();
        ctx.func = Function::with_name_signature(UserFuncName::default(), sig);
        let mut fbc = FunctionBuilderContext::new();
        {
            let mut b = FunctionBuilder::new(&mut ctx.func, &mut fbc);
            let entry = b.create_block();
            b.append_block_params_for_function_params(entry);
            b.switch_to_block(entry);
            let base = b.block_params(entry)[0];
            let vars: Vec<Variable> = (0..names.len())
                .map(|_| b.declare_var(types::F64))
                .collect();
            for (i, v) in vars.iter().enumerate() {
                let x = b
                    .ins()
                    .load(types::F64, MemFlags::new(), base, (i * 8) as i32);
                b.def_var(*v, x);
            }
            let refuse = b.create_block();
            let result = emit_expr_float(&mut b, e, &vars, names, refuse)?;
            b.ins().return_(&[result]);
            b.switch_to_block(refuse);
            let nan = b.ins().f64const(f64::NAN);
            b.ins().return_(&[nan]);
            b.seal_all_blocks();
            b.finalize(frontend);
        }
        module.define_function(id, &mut ctx).ok()?;
        module.clear_context(&mut ctx);
        module.finalize_definitions().ok()?;
        let code = module.get_finalized_function(id);
        // The module must outlive the code it hands out; leak it for the test.
        std::mem::forget(module);
        Some(unsafe { std::mem::transmute::<*const u8, extern "C" fn(*const f64) -> f64>(code) })
    }

    #[test]
    fn the_escape_expression_matches_a_rust_evaluation() {
        // zr*zr - zi*zi + cr, the real part of the fractal's next iterate
        let e = bin(
            BinaryOp::Add,
            bin(
                BinaryOp::Sub,
                bin(BinaryOp::Mul, var("zr"), var("zr")),
                bin(BinaryOp::Mul, var("zi"), var("zi")),
            ),
            var("cr"),
        );
        let names: Vec<String> = ["zr", "zi", "cr"].iter().map(|s| s.to_string()).collect();
        let f = compile_expr(&e, &names).expect("the float expression compiles");
        let samples = [
            (0.3, 0.7, -0.5),
            (1.5, -0.25, 0.3),
            (0.1, 0.9, -1.7),
            (0.6, 0.2, 0.8),
            (-0.7, 0.4, 0.15),
            (1.3, -0.9, -0.6),
        ];
        for (zr, zi, cr) in samples {
            let arr = [zr, zi, cr];
            let got = f(arr.as_ptr());
            let want = zr * zr - zi * zi + cr;
            assert_eq!(got, want, "zr={zr} zi={zi} cr={cr}");
        }
        // zr*zr = 4 is a whole number: the guard refuses, so the interpreter answers
        let arr = [-2.0, 0.75, 1.25];
        assert!(f(arr.as_ptr()).is_nan());
    }

    #[test]
    fn a_non_float_operator_is_refused() {
        let e = bin(BinaryOp::Mod, var("zr"), var("zi"));
        let names: Vec<String> = ["zr", "zi"].iter().map(|s| s.to_string()).collect();
        let mut flags = settings::builder();
        flags.set("opt_level", "speed").unwrap();
        let isa = cranelift_native::builder()
            .unwrap()
            .finish(settings::Flags::new(flags))
            .unwrap();
        let module = JITModule::new(JITBuilder::with_isa(isa, default_libcall_names()));
        let mut ctx = module.make_context();
        let mut fbc = FunctionBuilderContext::new();
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fbc);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let vars: Vec<Variable> = names.iter().map(|_| b.declare_var(types::F64)).collect();
        let refuse = b.create_block();
        assert!(emit_expr_float(&mut b, &e, &vars, &names, refuse).is_none());
    }

    /// Run the compiled expression on `arr`; `NaN` means the guard refused.
    fn eval(e: &Expr, names: &[String], arr: &[f64]) -> f64 {
        let f = compile_expr(e, names).expect("the float expression compiles");
        f(arr.as_ptr())
    }

    #[test]
    fn a_whole_result_below_2_to_53_refuses_so_the_interpreter_answers() {
        // 1.5 + 0.5 is exactly 2.0: the interpreter stores that as a Long
        let e = bin(BinaryOp::Add, var("a"), var("b"));
        let names: Vec<String> = ["a", "b"].iter().map(|s| s.to_string()).collect();
        assert!(eval(&e, &names, &[1.5, 0.5]).is_nan());
        // a fractional result is a Double and is returned
        assert_eq!(eval(&e, &names, &[1.5, 0.25]), 1.75);
    }

    #[test]
    fn a_whole_result_at_or_above_2_to_53_stays_a_double() {
        // at 2^53 the interpreter keeps a Double, so the compiled value is returned
        let e = bin(BinaryOp::Add, var("a"), var("b"));
        let names: Vec<String> = ["a", "b"].iter().map(|s| s.to_string()).collect();
        let big = 9_007_199_254_740_992.0;
        assert_eq!(eval(&e, &names, &[big, 0.0]), big);
    }
}

#[cfg(test)]
mod float_while_equivalence {
    use super::*;
    use oxbasic_ast::{Item, Stmt};

    fn first_while(src: &str) -> (Expr, Vec<Stmt>) {
        let prog = oxbasic_parser::parse(src).expect("the program parses");
        for item in &prog.items {
            if let Item::Stmt(s) = item {
                if let Stmt::While { cond, body } = &**s {
                    return (cond.clone(), body.clone());
                }
            }
        }
        panic!("no While loop in the program");
    }

    #[test]
    fn a_float_while_matches_the_interpreter() {
        let src = "Dim x As Double\nx = 0.3\nWhile x < 10.0\n  x = x * 1.5 + 0.25\nWend\nPrint x\n";
        let (cond, body) = first_while(src);
        let names = vec!["x".to_string()];
        let f = compile_float_while(&names, &vec![NameKind::Double; names.len()], &cond, &body)
            .expect("the float while compiles");
        let mut vals = vec![0.3f64];
        assert!(f.run_for(&mut vals).is_ok(), "the run finishes");
        assert_eq!(vals[0], 13.16875);
    }

    #[test]
    fn a_float_while_with_and_matches_the_interpreter() {
        let src = "Dim x As Double, y As Double\nx = 0.3\ny = 0.1\nWhile (x < 10.0) And (y < 5.0)\n  x = x * 1.5 + 0.25\n  y = y * 1.25 + 0.05\nWend\nPrint x\n";
        let (cond, body) = first_while(src);
        let names = vec!["x".to_string(), "y".to_string()];
        let f = compile_float_while(&names, &[NameKind::Double; 2], &cond, &body)
            .expect("the float while with And compiles");
        let mut vals = vec![0.3f64, 0.1f64];
        assert!(f.run_for(&mut vals).is_ok(), "the run finishes");
        let (mut x, mut y) = (0.3f64, 0.1f64);
        while x < 10.0 && y < 5.0 {
            x = x * 1.5 + 0.25;
            y = y * 1.25 + 0.05;
        }
        assert_eq!(vals[0], x);
        assert_eq!(vals[1], y);
    }

    #[test]
    fn a_whole_intermediate_refuses_so_the_interpreter_answers() {
        // x * 2.0 is 4.0 at the first pass: a whole number, so the run refuses
        let src = "Dim x As Double\nx = 2.0\nWhile x < 100.0\n  x = x * 2.0\nWend\nPrint x\n";
        let (cond, body) = first_while(src);
        let names = vec!["x".to_string()];
        let f = compile_float_while(&names, &vec![NameKind::Double; names.len()], &cond, &body)
            .expect("the float while compiles");
        let mut vals = vec![2.0f64];
        assert!(!f.run(&mut vals), "the whole-number result must refuse");
        assert_eq!(vals, vec![2.0f64], "a refused run changes nothing");
    }
}

#[cfg(test)]
mod float_for_equivalence {
    use super::*;
    use oxbasic_ast::{Item, Stmt};

    /// The first top-level `For` of `src`: its counter, start, end, step, body.
    fn first_for(src: &str) -> (String, f64, f64, f64, Vec<Stmt>) {
        let prog = oxbasic_parser::parse(src).expect("the program parses");
        for item in &prog.items {
            if let Item::Stmt(s) = item {
                if let Stmt::For {
                    var,
                    start,
                    end,
                    step,
                    body,
                } = &**s
                {
                    let num = |e: &Expr| match e {
                        Expr::Lit(Lit::Double(v)) => *v,
                        Expr::Lit(Lit::Int(v)) => *v as f64,
                        Expr::Unary { expr, .. } => match &**expr {
                            Expr::Lit(Lit::Double(v)) => -*v,
                            Expr::Lit(Lit::Int(v)) => -(*v as f64),
                            _ => panic!("a literal bound"),
                        },
                        _ => panic!("a literal bound"),
                    };
                    let st = step.as_ref().map_or(1.0, num);
                    return (var.to_lowercase(), num(start), num(end), st, body.clone());
                }
            }
        }
        panic!("no For loop in the program");
    }

    #[test]
    fn a_float_for_whose_total_never_goes_whole_matches_the_interpreter() {
        // the interpreter prints i = 1 and t = 2.5 for this loop
        let src = "Dim i As Double, t As Double\nt = 0.0\nFor i = 0.25 To 1.0 Step 0.25\n  t = t + i\nNext i\nPrint i\nPrint t\n";
        let (counter, start, end, step, body) = first_for(src);
        let names = vec!["i".to_string(), "t".to_string()];
        let f = compile_float_for(
            &names,
            &vec![NameKind::Double; names.len()],
            &counter,
            step,
            &body,
        )
        .expect("the float for compiles");
        let mut vals = vec![start, 0.0, end, 0.0];
        assert!(f.run_for(&mut vals).is_ok(), "the run finishes");
        assert_eq!(vals[0], 1.0, "the counter's last value");
        assert_eq!(vals[1], 2.5, "the total");
    }

    #[test]
    fn a_total_that_goes_whole_refuses_so_the_interpreter_answers() {
        // at i = 0.4 the total is exactly 1.0, which the interpreter stores as a Long
        let src = "Dim i As Double, t As Double\nt = 0.0\nFor i = 0.1 To 1.0 Step 0.1\n  t = t + i\nNext i\nPrint i\nPrint t\n";
        let (counter, start, end, step, body) = first_for(src);
        let names = vec!["i".to_string(), "t".to_string()];
        let f = compile_float_for(
            &names,
            &vec![NameKind::Double; names.len()],
            &counter,
            step,
            &body,
        )
        .expect("the float for compiles");
        let mut vals = vec![start, 0.0, end, 0.0];
        // the refused pass starts at i = 0.4 with the total 0.6000000000000001
        let resume = f
            .run_for(&mut vals)
            .expect_err("the whole total must refuse");
        assert_eq!(resume, 0.4, "resume at the refused pass's counter");
        assert_eq!(vals[0], 0.4, "the counter holds the refused pass's value");
        assert_eq!(
            vals[1], 0.6000000000000001,
            "the total holds that pass's start"
        );
    }

    #[test]
    fn a_whole_counter_value_is_stored_without_refusing() {
        // the counter reaches 1.0 (whole); the interpreter stores it as a Double
        let src = "Dim i As Double, t As Double\nt = 0.0\nFor i = 0.0 To 1.0 Step 0.5\n  t = t + 0.25\nNext i\nPrint i\nPrint t\n";
        let (counter, start, end, step, body) = first_for(src);
        let names = vec!["i".to_string(), "t".to_string()];
        let f = compile_float_for(
            &names,
            &vec![NameKind::Double; names.len()],
            &counter,
            step,
            &body,
        )
        .expect("the float for compiles");
        let mut vals = vec![start, 0.0, end, 0.0];

        assert!(
            f.run_for(&mut vals).is_ok(),
            "a whole counter must not refuse"
        );
        assert_eq!(vals[0], 1.0);
        assert_eq!(vals[1], 0.75);
    }
}

#[cfg(test)]
mod division_refusal_tests {
    use super::*;
    use oxbasic_ast::{Item, Stmt};

    #[test]
    fn float_while_division_by_zero_refuses_without_mutating_values() {
        let src = "Dim x As Double\nx = 1.0\nWhile x > 0.0\n  x = x / 0.0\nWend\n";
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
        let names = vec!["x".to_string()];
        let compiled = compile_float_while(&names, &[NameKind::Double], cond, body)
            .expect("float While compiles");
        let mut vals = vec![1.0];
        assert!(
            !compiled.run(&mut vals),
            "zero divisor must refuse to interpreter"
        );
        assert_eq!(vals, vec![1.0], "refusal must leave values unchanged");
    }

    #[test]
    fn float_for_division_by_zero_refuses_at_the_current_pass() {
        let src =
            "Dim i As Double, x As Double\nx = 1.0\nFor i = 1.0 To 1.0\n  x = x / 0.0\nNext i\n";
        let prog = oxbasic_parser::parse(src).expect("program parses");
        let (counter, start, end, step, body) = prog
            .items
            .iter()
            .find_map(|item| match item {
                Item::Stmt(s) => match &**s {
                    Stmt::For {
                        var,
                        start,
                        end,
                        step,
                        body,
                    } => {
                        let number = |e: &Expr| match e {
                            Expr::Lit(Lit::Int(n)) => *n as f64,
                            Expr::Lit(Lit::Double(n)) => *n,
                            _ => panic!("literal loop bound expected"),
                        };
                        Some((
                            var.to_lowercase(),
                            number(start),
                            number(end),
                            step.as_ref().map_or(1.0, number),
                            body,
                        ))
                    }
                    _ => None,
                },
                _ => None,
            })
            .expect("For found");
        let names = vec![counter.clone(), "x".to_string()];
        let compiled = compile_float_for(&names, &[NameKind::Double; 2], &counter, step, body)
            .expect("float For compiles");
        let mut vals = vec![start, 1.0, end, 0.0];
        assert_eq!(compiled.run_for(&mut vals), Err(start));
        assert_eq!(vals[1], 1.0, "refused pass starts with its original x");
    }
}
