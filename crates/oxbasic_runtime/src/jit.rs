//! The compiled `For` loop path (docs/jit.md). A `For` loop whose body uses only
//! `Long` variables, whole-number literals, `+ - * \ Mod`, comparisons, `If`
//! and `Assign` compiles to native code. Every value is an exact `i64`, and the
//! arithmetic is the same rules as the interpreter, so it matches it.
//!
//! A run that cannot give the interpreter's answer (an overflow, a zero divisor)
//! reports `Refused`, and the interpreter runs the loop itself, so the error and
//! its message come from the interpreter. Nothing is written back until the
//! whole loop has succeeded.

use cranelift_codegen::ir::{types, AbiParam, BlockArg, InstBuilder, Value};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{default_libcall_names, Linkage, Module};
use oxbasic_ast::{BinaryOp, CaseItem, Expr, Lit, Stmt, UnaryOp};

/// The result of running a compiled loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// The loop ran to its end; the variables hold its final values.
    Done,
    /// The compiled run could not give the interpreter's answer; nothing was
    /// written back and the interpreter runs the loop.
    Refused,
    /// A pass reached its top-level `Sub` call. `vals` holds the variables and
    /// the counter's value for that pass; the interpreter runs the call and the
    /// rest of the pass, then runs the loop again from the next counter value.
    Paused,
}

/// Status codes returned by compiled code.
const ST_OK: i64 = 0;
const ST_REFUSED: i64 = 1;
/// The pass reached a top-level `Sub` call: the variables and the counter's
/// value for that pass are stored, and the interpreter runs the rest of it.
const ST_PAUSE: i64 = 2;

/// Where a `For` pass pauses for a `Sub` call: the index of the body's first
/// top-level `Stmt::Call`, if any.
pub(crate) fn pause_index(body: &[Stmt]) -> Option<usize> {
    body.iter().position(|s| matches!(s, Stmt::Call { .. }))
}

/// A compiled `For` loop over `Long` locals.
pub(crate) struct Compiled {
    module: JITModule,
    func: cranelift_module::FuncId,
    /// How many `i64` slots `run` expects: the variables, plus the counter
    /// end for a `For` loop.
    slots: usize,
}

impl Compiled {
    /// Run the loop over `vals`: one `i64` per name in order, then the counter's end.
    /// On `Done`, `vals` holds the final values; on `Refused` it is unchanged.
    pub(crate) fn run(&self, vals: &mut [i64]) -> Outcome {
        if vals.len() != self.slots {
            return Outcome::Refused;
        }
        let mut work = vals.to_vec();
        let code = self.module.get_finalized_function(self.func);
        // SAFETY: the function was compiled by `compile` with the signature
        // `extern "C" fn(*mut i64) -> i64`, and `work` holds one slot per name.
        let f: extern "C" fn(*mut i64) -> i64 = unsafe { std::mem::transmute(code) };
        let status = f(work.as_mut_ptr());
        match status {
            ST_OK => {
                vals.copy_from_slice(&work);
                Outcome::Done
            }
            ST_PAUSE => {
                vals.copy_from_slice(&work);
                Outcome::Paused
            }
            _ => Outcome::Refused,
        }
    }
}

/// A `Long` expression the compiled loop supports.
/// The result shape of an expression in the compiled subset: `Boolean` for a
/// comparison or a logical combination of them (the interpreter stores a
/// `Variant::Boolean`), `Long` for arithmetic and bitwise results. `None` is
/// anything outside the subset.
///
/// The interpreter's rule for `And | Or | Xor | Eqv | Imp` is logical when
/// both operands are `Boolean` and bitwise on `i64` otherwise, and
/// `to_i64(Boolean)` is 1/0 — so a bitwise `band`/`bor`/`bxor` on the 0/1
/// forms gives the same answer as the logical path. `Eqv` and `Imp` differ
/// between the two paths (`!(a ^ b)` is not `(a == b)` on 0/1), so they are
/// compiled only over boolean-shaped operands, where the logical form is the
/// right one.
/// A 1-D array a compiled `For` loop reads and writes through the flat region
/// of its buffer: `lower` is the first valid index, `len` the element count.
/// The elements live in the buffer after the scalar slots, and a written-mask
/// after them records which elements a store touched, so the hook writes back
/// only those: an untouched element keeps its exact variant.
pub(crate) struct ArraySpec {
    pub name: String,
    pub lower: i64,
    pub len: i64,
}

/// The buffer length a compiled `For` over `names` and `arrays` needs: the
/// variables, the counter's end, one slot per array element, then the
/// written-mask words.
pub(crate) fn for_buffer_len(names_len: usize, arrays: &[ArraySpec]) -> usize {
    let total: i64 = arrays.iter().map(|a| a.len).sum();
    let mask_words = ((total + 63) / 64) as usize;
    names_len + 1 + total as usize + mask_words
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Boolean,
    Long,
}

fn shape_of(e: &Expr, names: &[String], arrays: &[ArraySpec]) -> Option<Shape> {
    Some(match e {
        Expr::Lit(Lit::Int(_)) => Shape::Long,
        Expr::Lit(Lit::Bool(_)) => Shape::Boolean,
        Expr::Var(n) => {
            if arrays.iter().any(|a| a.name.eq_ignore_ascii_case(n)) {
                // a bare array name, without an index
                return None;
            }
            if !names.iter().any(|x| x.eq_ignore_ascii_case(n)) {
                return None;
            }
            Shape::Long
        }
        // an array element: `squares(i)`, a one-argument call on an array name
        Expr::Call { name, args } if args.len() == 1 => {
            if !arrays.iter().any(|a| a.name.eq_ignore_ascii_case(name)) {
                return None;
            }
            if shape_of(&args[0], names, arrays)? != Shape::Long {
                return None;
            }
            Shape::Long
        }
        Expr::Unary {
            op: UnaryOp::Neg,
            expr,
        } => {
            // negating a Boolean widens to a Double in the interpreter
            if shape_of(expr, names, arrays)? != Shape::Long {
                return None;
            }
            Shape::Long
        }
        Expr::Unary {
            op: UnaryOp::Not,
            expr,
        } => shape_of(expr, names, arrays)?,
        Expr::Binary {
            op:
                BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Gt | BinaryOp::Le | BinaryOp::Ge,
            lhs,
            rhs,
        } => {
            // comparing two Booleans (`(a < b) = (c < d)`) is not compiled
            if shape_of(lhs, names, arrays)? != Shape::Long
                || shape_of(rhs, names, arrays)? != Shape::Long
            {
                return None;
            }
            Shape::Boolean
        }
        Expr::Binary {
            op: BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::IntDiv | BinaryOp::Mod,
            lhs,
            rhs,
        } => {
            if shape_of(lhs, names, arrays)? != Shape::Long
                || shape_of(rhs, names, arrays)? != Shape::Long
            {
                return None;
            }
            Shape::Long
        }
        Expr::Binary {
            op: BinaryOp::And | BinaryOp::Or | BinaryOp::Xor,
            lhs,
            rhs,
        } => {
            let l = shape_of(lhs, names, arrays)?;
            let r = shape_of(rhs, names, arrays)?;
            if l == Shape::Boolean && r == Shape::Boolean {
                Shape::Boolean
            } else {
                Shape::Long
            }
        }
        Expr::Binary {
            op: BinaryOp::Eqv | BinaryOp::Imp,
            lhs,
            rhs,
        } => {
            let l = shape_of(lhs, names, arrays)?;
            let r = shape_of(rhs, names, arrays)?;
            if l == Shape::Boolean && r == Shape::Boolean {
                Shape::Boolean
            } else {
                return None;
            }
        }
        _ => return None,
    })
}

fn expr_supported(e: &Expr, names: &[String], arrays: &[ArraySpec]) -> bool {
    shape_of(e, names, arrays).is_some()
}

/// Whether `body` is entirely within the compiled subset. `declared` says per
/// name whether it is declared `Long`: an assignment whose value is
/// boolean-shaped stores a `Variant::Boolean` in the interpreter, which a
/// declared `Long` coerces to 1/0 (what the compiled path stores), but an
/// undeclared name would keep — so those assignments need a declared target.
pub(crate) fn body_supported(
    body: &[Stmt],
    names: &[String],
    declared: &[bool],
    arrays: &[ArraySpec],
) -> bool {
    body.iter().all(|s| match s {
        // a line marker is for the debugger, which compiled code does not run under
        Stmt::LineMarker(_) => true,
        Stmt::Assign {
            target: Expr::Var(n),
            value,
        } => {
            match names
                .iter()
                .position(|x| x.eq_ignore_ascii_case(n))
                .and_then(|i| declared.get(i).copied())
            {
                Some(d) => {
                    expr_supported(value, names, arrays)
                        && (shape_of(value, names, arrays) != Some(Shape::Boolean) || d)
                }
                None => false,
            }
        }
        // an array element: the array is known, the index and value are whole
        // `Long` expressions
        Stmt::Assign {
            target: Expr::Call { name, args },
            value,
        } if args.len() == 1 => {
            arrays.iter().any(|a| a.name.eq_ignore_ascii_case(name))
                && shape_of(&args[0], names, arrays) == Some(Shape::Long)
                && shape_of(value, names, arrays) == Some(Shape::Long)
        }
        // a `Select Case` over a whole `Long` subject: every case item a
        // `Long` expression, the bodies in the subset
        Stmt::Select {
            expr,
            arms,
            else_body,
        } => {
            shape_of(expr, names, arrays) == Some(Shape::Long)
                && arms.iter().all(|a| {
                    a.items.iter().all(|it| item_supported(it, names, arrays))
                        && body_supported(&a.body, names, declared, arrays)
                })
                && else_body
                    .as_ref()
                    .is_none_or(|b| body_supported(b, names, declared, arrays))
        }
        Stmt::If { arms, else_body } => {
            arms.iter().all(|a| {
                expr_supported(&a.cond, names, arrays)
                    && body_supported(&a.body, names, declared, arrays)
            }) && else_body
                .as_ref()
                .is_none_or(|b| body_supported(b, names, declared, arrays))
        }
        _ => false,
    })
}

/// Whether a `Select Case` item is in the compiled subset: a `Long`
/// expression, a `Long`-to-`Long` range, or a comparison against one.
fn item_supported(it: &CaseItem, names: &[String], arrays: &[ArraySpec]) -> bool {
    match it {
        CaseItem::Value(e) => shape_of(e, names, arrays) == Some(Shape::Long),
        CaseItem::Range(lo, hi) => {
            shape_of(lo, names, arrays) == Some(Shape::Long)
                && shape_of(hi, names, arrays) == Some(Shape::Long)
        }
        CaseItem::Is(op, e) => {
            matches!(
                op,
                BinaryOp::Eq
                    | BinaryOp::Ne
                    | BinaryOp::Lt
                    | BinaryOp::Gt
                    | BinaryOp::Le
                    | BinaryOp::Ge
            ) && shape_of(e, names, arrays) == Some(Shape::Long)
        }
    }
}

/// Whether a condition or body uses a logical operator (`And | Or | Xor |
/// Eqv | Imp`) or `Not`. The hooks refuse such a loop when a name currently
/// holds a `Boolean`: the interpreter would then take the logical path where
/// the compiled code assumed the bitwise one, and `Not` on a Boolean is 1/0
/// in the interpreter but a bitwise complement of 1/0 compiled.
pub(crate) fn uses_logical_ops(cond: Option<&Expr>, body: &[Stmt]) -> bool {
    fn expr_uses(e: &Expr) -> bool {
        match e {
            Expr::Unary { op, expr } => matches!(op, UnaryOp::Not) || expr_uses(expr),
            Expr::Binary { op, lhs, rhs } => {
                matches!(
                    op,
                    BinaryOp::And | BinaryOp::Or | BinaryOp::Xor | BinaryOp::Eqv | BinaryOp::Imp
                ) || expr_uses(lhs)
                    || expr_uses(rhs)
            }
            _ => false,
        }
    }
    if cond.is_some_and(expr_uses) {
        return true;
    }
    body.iter().any(|s| match s {
        Stmt::Assign { value, .. } => expr_uses(value),
        Stmt::If { arms, .. } => arms.iter().any(|a| expr_uses(&a.cond)),
        _ => false,
    })
}

/// Emit `e` as an `i64` into `b`, or `None` if it is outside the subset. An
/// arithmetic step that the interpreter refuses (overflow, a zero divisor, the
/// one quotient that overflows) jumps to `refuse` instead of producing a value.
/// The value of each step is passed to its join block as a block parameter, so
/// it dominates every use.
/// The array context the emitters share: the specs, each one's slot offset
/// in the loop's buffer, the buffer's base pointer, and the slot the
/// written-mask starts at.
struct ArrayCtx<'a> {
    specs: &'a [ArraySpec],
    offsets: &'a [i64],
    base: Value,
    mask_base: i64,
}

fn emit_expr(
    b: &mut FunctionBuilder,
    e: &Expr,
    vars: &[Variable],
    names: &[String],
    arrays: &ArrayCtx,
    refuse: cranelift_codegen::ir::Block,
) -> Option<Value> {
    use cranelift_codegen::ir::condcodes::IntCC;
    Some(match e {
        Expr::Lit(Lit::Int(v)) => b.ins().iconst(types::I64, *v),
        Expr::Lit(Lit::Bool(v)) => b.ins().iconst(types::I64, *v as i64),
        Expr::Var(n) => {
            let i = names.iter().position(|x| x.eq_ignore_ascii_case(n))?;
            b.use_var(vars[i])
        }
        // an array element: bounds-checked, then read from the flat region
        Expr::Call { name, args } if args.len() == 1 => {
            use cranelift_codegen::ir::MemFlagsData as MemFlags;
            let ai = arrays
                .specs
                .iter()
                .position(|a| a.name.eq_ignore_ascii_case(name))?;
            let spec = &arrays.specs[ai];
            let idx = emit_expr(b, &args[0], vars, names, arrays, refuse)?;
            // out of bounds refuses, and the interpreter raises error 9
            let ge = b
                .ins()
                .icmp_imm_s(IntCC::SignedGreaterThanOrEqual, idx, spec.lower);
            let lt = b
                .ins()
                .icmp_imm_s(IntCC::SignedLessThan, idx, spec.lower + spec.len);
            let inb = b.ins().band(ge, lt);
            let safe = b.create_block();
            b.ins().brif(inb, safe, &[], refuse, &[]);
            b.switch_to_block(safe);
            let slot = b.ins().iadd_imm_s(idx, arrays.offsets[ai] - spec.lower);
            let scaled = b.ins().imul_imm_s(slot, 8);
            let addr = b.ins().iadd(arrays.base, scaled);
            b.ins().load(types::I64, MemFlags::new(), addr, 0)
        }
        Expr::Unary {
            op: UnaryOp::Neg,
            expr,
        } => {
            let x = emit_expr(b, expr, vars, names, arrays, refuse)?;
            // the interpreter's checked negation: MIN has no positive twin
            let zero = b.ins().iconst(types::I64, 0);
            let (v, of) = b.ins().ssub_overflow(zero, x);
            let join = b.create_block();
            b.append_block_param(join, types::I64);
            b.ins().brif(of, refuse, &[], join, &[BlockArg::Value(v)]);
            b.switch_to_block(join);
            b.block_params(join)[0]
        }
        Expr::Unary {
            op: UnaryOp::Not,
            expr,
        } => {
            let x = emit_expr(b, expr, vars, names, arrays, refuse)?;
            // a Boolean flips within 0/1; a Long takes the bitwise complement
            match shape_of(expr, names, arrays.specs) {
                Some(Shape::Boolean) => b.ins().bxor_imm_s(x, 1),
                _ => b.ins().bxor_imm_s(x, -1),
            }
        }
        Expr::Binary { op, lhs, rhs } => {
            let l = emit_expr(b, lhs, vars, names, arrays, refuse)?;
            let r = emit_expr(b, rhs, vars, names, arrays, refuse)?;
            let join = b.create_block();
            b.append_block_param(join, types::I64);
            match op {
                BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul => {
                    let (v, of) = match op {
                        BinaryOp::Add => b.ins().sadd_overflow(l, r),
                        BinaryOp::Sub => b.ins().ssub_overflow(l, r),
                        _ => b.ins().smul_overflow(l, r),
                    };
                    b.ins().brif(of, refuse, &[], join, &[BlockArg::Value(v)]);
                }
                BinaryOp::Eq
                | BinaryOp::Ne
                | BinaryOp::Lt
                | BinaryOp::Gt
                | BinaryOp::Le
                | BinaryOp::Ge => {
                    let cc = match op {
                        BinaryOp::Eq => IntCC::Equal,
                        BinaryOp::Ne => IntCC::NotEqual,
                        BinaryOp::Lt => IntCC::SignedLessThan,
                        BinaryOp::Gt => IntCC::SignedGreaterThan,
                        BinaryOp::Le => IntCC::SignedLessThanOrEqual,
                        _ => IntCC::SignedGreaterThanOrEqual,
                    };
                    let c = b.ins().icmp(cc, l, r);
                    let c = b.ins().uextend(types::I64, c);
                    b.ins().jump(join, &[BlockArg::Value(c)]);
                }
                // on 0/1 booleans the bitwise forms give the logical answers,
                // and on Longs they are the interpreter's bitwise operators
                BinaryOp::And => {
                    let v = b.ins().band(l, r);
                    b.ins().jump(join, &[BlockArg::Value(v)]);
                }
                BinaryOp::Or => {
                    let v = b.ins().bor(l, r);
                    b.ins().jump(join, &[BlockArg::Value(v)]);
                }
                BinaryOp::Xor => {
                    let v = b.ins().bxor(l, r);
                    b.ins().jump(join, &[BlockArg::Value(v)]);
                }
                // compiled only over booleans (see `shape_of`): equivalence is
                // equality, implication is `lhs <= rhs`, on the 0/1 forms
                BinaryOp::Eqv => {
                    let c = b.ins().icmp(IntCC::Equal, l, r);
                    let c = b.ins().uextend(types::I64, c);
                    b.ins().jump(join, &[BlockArg::Value(c)]);
                }
                BinaryOp::Imp => {
                    let c = b.ins().icmp(IntCC::UnsignedLessThanOrEqual, l, r);
                    let c = b.ins().uextend(types::I64, c);
                    b.ins().jump(join, &[BlockArg::Value(c)]);
                }
                BinaryOp::IntDiv | BinaryOp::Mod => {
                    // a zero divisor, and `MIN \ -1` (no i64 quotient), are refused
                    let zero = b.ins().icmp_imm_s(IntCC::Equal, r, 0);
                    let m1 = b.ins().icmp_imm_s(IntCC::Equal, r, -1);
                    let min = b.ins().icmp_imm_s(IntCC::Equal, l, i64::MIN);
                    let edge = b.ins().band(m1, min);
                    let fail = b.ins().bor(zero, edge);
                    let safe = b.create_block();
                    b.ins().brif(fail, refuse, &[], safe, &[]);
                    b.switch_to_block(safe);
                    let v = if matches!(op, BinaryOp::IntDiv) {
                        b.ins().sdiv(l, r)
                    } else {
                        b.ins().srem(l, r)
                    };
                    b.ins().jump(join, &[BlockArg::Value(v)]);
                }
                _ => return None,
            }
            b.switch_to_block(join);
            b.block_params(join)[0]
        }
        _ => return None,
    })
}

/// Emit `stmts` in order: assignments, and `If` blocks as branches. Each branch
/// joins after it, so later statements see the values the branch left.
fn emit_stmts(
    b: &mut FunctionBuilder,
    stmts: &[Stmt],
    vars: &[Variable],
    names: &[String],
    arrays: &ArrayCtx,
    refuse: cranelift_codegen::ir::Block,
) -> Option<()> {
    for s in stmts {
        match s {
            Stmt::LineMarker(_) => {}
            Stmt::Assign {
                target: Expr::Var(n),
                value,
            } => {
                let t = names.iter().position(|x| x.eq_ignore_ascii_case(n))?;
                let v = emit_expr(b, value, vars, names, arrays, refuse)?;
                b.def_var(vars[t], v);
            }
            // an array element store: bounds-checked, written to the flat
            // region, and its mask bit set so the hook writes it back
            Stmt::Assign {
                target: Expr::Call { name, args },
                value,
            } if args.len() == 1 => {
                use cranelift_codegen::ir::condcodes::IntCC;
                use cranelift_codegen::ir::MemFlagsData as MemFlags;
                let ai = arrays
                    .specs
                    .iter()
                    .position(|a| a.name.eq_ignore_ascii_case(name))?;
                let spec = &arrays.specs[ai];
                let idx = emit_expr(b, &args[0], vars, names, arrays, refuse)?;
                // out of bounds refuses, and the interpreter raises error 9
                let ge = b
                    .ins()
                    .icmp_imm_s(IntCC::SignedGreaterThanOrEqual, idx, spec.lower);
                let lt = b
                    .ins()
                    .icmp_imm_s(IntCC::SignedLessThan, idx, spec.lower + spec.len);
                let inb = b.ins().band(ge, lt);
                let safe = b.create_block();
                b.ins().brif(inb, safe, &[], refuse, &[]);
                b.switch_to_block(safe);
                let v = emit_expr(b, value, vars, names, arrays, refuse)?;
                let slot = b.ins().iadd_imm_s(idx, arrays.offsets[ai] - spec.lower);
                let scaled = b.ins().imul_imm_s(slot, 8);
                let addr = b.ins().iadd(arrays.base, scaled);
                b.ins().store(MemFlags::new(), v, addr, 0);
                // the mask word holds this element's bit
                let shifted = b.ins().ushr_imm_s(slot, 6);
                let wslot = b.ins().iadd_imm_s(shifted, arrays.mask_base);
                let wscaled = b.ins().imul_imm_s(wslot, 8);
                let waddr = b.ins().iadd(arrays.base, wscaled);
                let old = b.ins().load(types::I64, MemFlags::new(), waddr, 0);
                let bits = b.ins().band_imm_s(slot, 63);
                let one = b.ins().iconst(types::I64, 1);
                let bit = b.ins().ishl(one, bits);
                let marked = b.ins().bor(old, bit);
                b.ins().store(MemFlags::new(), marked, waddr, 0);
            }
            Stmt::If { arms, else_body } => {
                let join = b.create_block();
                for arm in arms {
                    let c = emit_expr(b, &arm.cond, vars, names, arrays, refuse)?;
                    let then_b = b.create_block();
                    let next = b.create_block();
                    b.ins().brif(c, then_b, &[], next, &[]);
                    b.switch_to_block(then_b);
                    emit_stmts(b, &arm.body, vars, names, arrays, refuse)?;
                    b.ins().jump(join, &[]);
                    b.switch_to_block(next);
                }
                if let Some(eb) = else_body {
                    emit_stmts(b, eb, vars, names, arrays, refuse)?;
                }
                b.ins().jump(join, &[]);
                b.switch_to_block(join);
            }
            // a `Select Case`: the subject once, then the arms in order, each
            // item tested in turn and only when reached — the interpreter
            // evaluates an item's expression lazily, and a refusal inside a
            // later item must not happen when an earlier item already hit
            Stmt::Select {
                expr,
                arms,
                else_body,
            } => {
                use cranelift_codegen::ir::condcodes::IntCC;
                let subject = emit_expr(b, expr, vars, names, arrays, refuse)?;
                let join = b.create_block();
                let mut arm_blocks: Vec<(&Vec<Stmt>, cranelift_codegen::ir::Block)> = Vec::new();
                for arm in arms {
                    let arm_b = b.create_block();
                    arm_blocks.push((&arm.body, arm_b));
                    for item in &arm.items {
                        let c = match item {
                            CaseItem::Value(e) => {
                                let v = emit_expr(b, e, vars, names, arrays, refuse)?;
                                b.ins().icmp(IntCC::Equal, subject, v)
                            }
                            CaseItem::Range(lo, hi) => {
                                let l = emit_expr(b, lo, vars, names, arrays, refuse)?;
                                let h = emit_expr(b, hi, vars, names, arrays, refuse)?;
                                let ge = b.ins().icmp(IntCC::SignedGreaterThanOrEqual, subject, l);
                                let le = b.ins().icmp(IntCC::SignedLessThanOrEqual, subject, h);
                                b.ins().band(ge, le)
                            }
                            CaseItem::Is(op, e) => {
                                let v = emit_expr(b, e, vars, names, arrays, refuse)?;
                                let cc = match op {
                                    BinaryOp::Eq => IntCC::Equal,
                                    BinaryOp::Ne => IntCC::NotEqual,
                                    BinaryOp::Lt => IntCC::SignedLessThan,
                                    BinaryOp::Gt => IntCC::SignedGreaterThan,
                                    BinaryOp::Le => IntCC::SignedLessThanOrEqual,
                                    _ => IntCC::SignedGreaterThanOrEqual,
                                };
                                b.ins().icmp(cc, subject, v)
                            }
                        };
                        let next_miss = b.create_block();
                        b.ins().brif(c, arm_b, &[], next_miss, &[]);
                        b.switch_to_block(next_miss);
                    }
                }
                // no arm matched
                if let Some(eb) = else_body {
                    emit_stmts(b, eb, vars, names, arrays, refuse)?;
                }
                b.ins().jump(join, &[]);
                // the arm bodies, filled after the miss chain so the items'
                // lazy order stays as written
                for (body, arm_b) in arm_blocks {
                    b.switch_to_block(arm_b);
                    emit_stmts(b, body, vars, names, arrays, refuse)?;
                    b.ins().jump(join, &[]);
                }
                b.switch_to_block(join);
            }
            _ => return None,
        }
    }
    Some(())
}

/// Compile `For counter = <start> To <end> Step <step>` with the body `body`,
/// over the `Long` variables `names` (lower case). The compiled function takes a
/// pointer to `names.len() + 1` `i64`s: the variables, then the counter's end.
/// It returns `ST_OK` after writing the variables back, or `ST_REFUSED` and
/// leaves them unchanged. `step` is a constant of this compile.
pub(crate) fn compile_for(
    names: &[String],
    counter: &str,
    step: i64,
    body: &[Stmt],
    declared: &[bool],
    arrays: &[ArraySpec],
) -> Option<Compiled> {
    use cranelift_codegen::ir::condcodes::IntCC;
    use cranelift_codegen::ir::MemFlagsData as MemFlags;
    // A top-level `Sub` call ends the compiled prefix of the body: the prefix
    // is compiled and the rest of the pass is left to the interpreter.
    let pause = pause_index(body);
    let prefix: &[Stmt] = match pause {
        Some(k) => &body[..k],
        None => body,
    };
    if !body_supported(prefix, names, declared, arrays) || step == 0 {
        return None;
    }
    let ci = names.iter().position(|x| x.eq_ignore_ascii_case(counter))?;
    // the flat array region starts after the variables and the counter's end;
    // the written-mask follows the elements
    let mut off = (names.len() + 1) as i64;
    let arr_off: Vec<i64> = arrays
        .iter()
        .map(|a| {
            let o = off;
            off += a.len;
            o
        })
        .collect();
    let mask_base = off;

    let mut flags = settings::builder();
    flags.set("opt_level", "speed").ok()?;
    let isa = cranelift_native::builder()
        .ok()?
        .finish(settings::Flags::new(flags))
        .ok()?;
    let frontend = isa.frontend_config();
    let mut module = JITModule::new(JITBuilder::with_isa(isa, default_libcall_names()));

    let mut sig = module.make_signature();
    sig.params.push(AbiParam::new(types::I64));
    sig.returns.push(AbiParam::new(types::I64));
    let func = module
        .declare_function("oxb_for", Linkage::Export, &sig)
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

        // the variables, loaded from the caller's array; the counter's end
        // follows them
        let vars: Vec<Variable> = (0..names.len())
            .map(|_| b.declare_var(types::I64))
            .collect();
        for (i, v) in vars.iter().enumerate() {
            let x = b
                .ins()
                .load(types::I64, MemFlags::new(), base, (i * 8) as i32);
            b.def_var(*v, x);
        }
        let end = b
            .ins()
            .load(types::I64, MemFlags::new(), base, (names.len() * 8) as i32);

        let refuse = b.create_block();
        let head = b.create_block();
        let body_b = b.create_block();
        let exit = b.create_block();

        // The stepping counter lives in its own variable `cv`, starting at the
        // caller's value. The loop's slot is written only at the start of a
        // pass, so after the loop it holds the last value the body saw, as the
        // interpreter leaves it. A loop with no passes never writes it.
        let cv = b.declare_var(types::I64);
        let start = b.use_var(vars[ci]);
        b.def_var(cv, start);
        b.ins().jump(head, &[]);

        // head: the interpreter's `For` test. A positive step runs while the
        // counter is at most the end; a negative one while it is at least it.
        b.switch_to_block(head);
        let counter_v = b.use_var(cv);
        let go = if step > 0 {
            b.ins().icmp(IntCC::SignedLessThanOrEqual, counter_v, end)
        } else {
            b.ins()
                .icmp(IntCC::SignedGreaterThanOrEqual, counter_v, end)
        };
        b.ins().brif(go, body_b, &[], exit, &[]);

        // body: the counter's value for this pass goes into its slot, then each
        // assignment, then the counter's step
        b.switch_to_block(body_b);
        b.def_var(vars[ci], counter_v);
        let ctx = ArrayCtx {
            specs: arrays,
            offsets: &arr_off,
            base,
            mask_base,
        };
        emit_stmts(&mut b, prefix, &vars, names, &ctx, refuse)?;
        if pause.is_some() {
            // a `Sub` call comes next: store the variables, and hand this pass
            // to the interpreter with the status. The interpreter steps the
            // counter, so compiled code takes no step on this pass.
            for (i, v) in vars.iter().enumerate() {
                let x = b.use_var(*v);
                b.ins().store(MemFlags::new(), x, base, (i * 8) as i32);
            }
            let paused = b.ins().iconst(types::I64, ST_PAUSE);
            b.ins().return_(&[paused]);
        } else {
            let stepc = b.ins().iconst(types::I64, step);
            let (next, of) = b.ins().sadd_overflow(counter_v, stepc);
            // the counter past the Long range is an Overflow: the interpreter raises it
            let next_block = b.create_block();
            b.ins().brif(of, refuse, &[], next_block, &[]);
            b.switch_to_block(next_block);
            b.def_var(cv, next);
            b.ins().jump(head, &[]);
        }

        // exit: write the variables back, then succeed
        b.switch_to_block(exit);
        for (i, v) in vars.iter().enumerate() {
            let x = b.use_var(*v);
            b.ins().store(MemFlags::new(), x, base, (i * 8) as i32);
        }
        let ok = b.ins().iconst(types::I64, ST_OK);
        b.ins().return_(&[ok]);

        // refuse: nothing has been stored, so the caller's array is unchanged
        b.switch_to_block(refuse);
        let bad = b.ins().iconst(types::I64, ST_REFUSED);
        b.ins().return_(&[bad]);

        b.seal_all_blocks();
        b.finalize(frontend);
    }
    module.define_function(func, &mut ctx).ok()?;
    module.clear_context(&mut ctx);
    module.finalize_definitions().ok()?;
    Some(Compiled {
        module,
        func,
        slots: for_buffer_len(names.len(), arrays),
    })
}

/// Compile `While cond ... Wend` with the body `body`, over the `Long` variables
/// `names` (lower case). The compiled function takes a pointer to `names.len()`
/// `i64`s, the variables. It returns `ST_OK` after writing them back, or
/// `ST_REFUSED` and leaves them unchanged. Each pass tests `cond` first, as the
/// interpreter does; a nonzero value is true.
pub(crate) fn compile_while(
    names: &[String],
    cond: &Expr,
    body: &[Stmt],
    declared: &[bool],
) -> Option<Compiled> {
    use cranelift_codegen::ir::MemFlagsData as MemFlags;
    // a `While` loop has no arrays in its subset: a one-argument call on an
    // array name would have no flat region to live in here
    if !body_supported(body, names, declared, &[]) || !expr_supported(cond, names, &[]) {
        return None;
    }

    let mut flags = settings::builder();
    flags.set("opt_level", "speed").ok()?;
    let isa = cranelift_native::builder()
        .ok()?
        .finish(settings::Flags::new(flags))
        .ok()?;
    let frontend = isa.frontend_config();
    let mut module = JITModule::new(JITBuilder::with_isa(isa, default_libcall_names()));

    let mut sig = module.make_signature();
    sig.params.push(AbiParam::new(types::I64));
    sig.returns.push(AbiParam::new(types::I64));
    let func = module
        .declare_function("oxb_while", Linkage::Export, &sig)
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

        let vars: Vec<Variable> = (0..names.len())
            .map(|_| b.declare_var(types::I64))
            .collect();
        for (i, v) in vars.iter().enumerate() {
            let x = b
                .ins()
                .load(types::I64, MemFlags::new(), base, (i * 8) as i32);
            b.def_var(*v, x);
        }

        let refuse = b.create_block();
        let head = b.create_block();
        let body_b = b.create_block();
        let exit = b.create_block();
        b.ins().jump(head, &[]);

        // head: the condition, tested before each pass
        b.switch_to_block(head);
        let arrays = ArrayCtx {
            specs: &[],
            offsets: &[],
            base,
            mask_base: 0,
        };
        let c = emit_expr(&mut b, cond, &vars, names, &arrays, refuse)?;
        b.ins().brif(c, body_b, &[], exit, &[]);

        b.switch_to_block(body_b);
        emit_stmts(&mut b, body, &vars, names, &arrays, refuse)?;
        b.ins().jump(head, &[]);

        b.switch_to_block(exit);
        for (i, v) in vars.iter().enumerate() {
            let x = b.use_var(*v);
            b.ins().store(MemFlags::new(), x, base, (i * 8) as i32);
        }
        let ok = b.ins().iconst(types::I64, ST_OK);
        b.ins().return_(&[ok]);

        b.switch_to_block(refuse);
        let bad = b.ins().iconst(types::I64, ST_REFUSED);
        b.ins().return_(&[bad]);

        b.seal_all_blocks();
        b.finalize(frontend);
    }
    module.define_function(func, &mut ctx).ok()?;
    module.clear_context(&mut ctx);
    module.finalize_definitions().ok()?;
    Some(Compiled {
        module,
        func,
        slots: names.len(),
    })
}

/// Whether a `For` loop may run compiled. It must be in the main frame, with no
/// debugger attached (a breakpoint or step needs the interpreter), and every
/// variable the loop touches (the counter and each name in `names`) either
/// declared `Long`, or undeclared but holding a `Long` right now. `declared`
/// gives each name's declared type, lower case, or `None` if it has none, and
/// `holds_long` says whether the name currently holds a `Long`. The loop itself
/// is checked by `body_supported` at compile time.
pub(crate) fn may_compile(
    names: &[String],
    counter: &str,
    declared: &dyn Fn(&str) -> Option<String>,
    holds_long: &dyn Fn(&str) -> bool,
    in_main: bool,
    debugger_attached: bool,
) -> bool {
    if !in_main || debugger_attached {
        return false;
    }
    if !names.iter().any(|n| n.eq_ignore_ascii_case(counter)) {
        return false;
    }
    names.iter().all(|n| match declared(n) {
        Some(t) => t.eq_ignore_ascii_case("long"),

        None => n.eq_ignore_ascii_case(counter) || holds_long(n),
    })
}

/// Whether a `While` loop may run compiled: no debugger that can pause (a
/// breakpoint set or a step pending), and every name declared `Long` or
/// `Double`. When they are all one kind, that kind is returned; when both
/// appear, `Mixed`. Returns `None` to leave the loop to the interpreter. An
/// undeclared name is accepted only when it holds a `Long` right now, which
/// makes the kind `Long`. Works in any frame: the names are read and written
/// through the current frame, whose locals take precedence over globals.
pub(crate) fn while_kind(
    names: &[String],
    declared: &dyn Fn(&str) -> Option<String>,
    holds_long: &dyn Fn(&str) -> bool,
    debugger_attached: bool,
) -> Option<WhileKind> {
    if debugger_attached || names.is_empty() {
        return None;
    }
    let mut kinds: Vec<WhileKind> = Vec::with_capacity(names.len());
    for n in names {
        kinds.push(match declared(n) {
            Some(t) if t.eq_ignore_ascii_case("long") => WhileKind::Long,
            Some(t) if t.eq_ignore_ascii_case("double") => WhileKind::Double,
            Some(_) => return None,
            None if holds_long(n) => WhileKind::Long,
            None => return None,
        });
    }
    let has_long = kinds.contains(&WhileKind::Long);
    let has_double = kinds.contains(&WhileKind::Double);
    if has_long && has_double {
        Some(WhileKind::Mixed)
    } else {
        kinds.first().copied()
    }
}

/// The value kind a compiled `While` loop works on. `Mixed` is a loop whose
/// names are both `Long` and `Double`; it is compiled by `jit_mixed`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum WhileKind {
    Long,
    Double,
    Mixed,
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxbasic_ast::{BinaryOp, Expr, Lit, Stmt};

    fn var(n: &str) -> Expr {
        Expr::Var(n.to_string())
    }

    fn int(v: i64) -> Expr {
        Expr::Lit(Lit::Int(v))
    }

    fn bin(op: BinaryOp, l: Expr, r: Expr) -> Expr {
        Expr::Binary {
            op,
            lhs: Box::new(l),
            rhs: Box::new(r),
        }
    }

    fn assign(name: &str, value: Expr) -> Stmt {
        Stmt::Assign {
            target: Expr::Var(name.to_string()),
            value,
        }
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    /// Compile the loop, then run it on `vals` (the variables, then the end).
    fn run(names: &[String], counter: &str, step: i64, body: &[Stmt], vals: &mut [i64]) -> Outcome {
        let c = compile_for(names, counter, step, body, &vec![true; names.len()], &[])
            .expect("the loop compiles");
        c.run(vals)
    }

    #[test]
    fn a_sum_over_a_counter_is_exact_past_2_to_the_53() {
        // total = total + i, for i from start to start + 2: exact in i64 and
        // far past 2^53, where an f64 would round
        let start = 9_007_199_254_740_993_i64;
        let ns = names(&["i", "total"]);
        let body = vec![assign("total", bin(BinaryOp::Add, var("total"), var("i")))];
        let mut vals = [start, 0, start + 2];
        assert_eq!(run(&ns, "i", 1, &body, &mut vals), Outcome::Done);
        assert_eq!(vals[1], start + (start + 1) + (start + 2));
        // the counter keeps the last value the body saw, as the interpreter
        // leaves it
        assert_eq!(vals[0], start + 2);
    }

    #[test]
    fn a_counter_that_would_step_past_i64_max_is_refused() {
        // the step past i64::MAX is the interpreter's Overflow, so the run is refused
        let ns = names(&["i"]);
        let mut vals = [i64::MAX - 1, i64::MAX];
        assert_eq!(run(&ns, "i", 1, &[], &mut vals), Outcome::Refused);
        assert_eq!(
            vals[0],
            i64::MAX - 1,
            "a refused run leaves the array as it was"
        );
    }

    #[test]
    fn a_long_overflow_in_the_body_is_refused_and_nothing_is_written_back() {
        let ns = names(&["i", "x"]);
        let body = vec![assign("x", bin(BinaryOp::Mul, var("x"), int(2)))];
        let mut vals = [1, i64::MAX / 2 + 1, 3];
        let before = vals;
        assert_eq!(run(&ns, "i", 1, &body, &mut vals), Outcome::Refused);
        assert_eq!(vals, before);
    }

    #[test]
    fn a_zero_divisor_is_refused() {
        let ns = names(&["i", "x"]);
        let body = vec![assign("x", bin(BinaryOp::IntDiv, int(10), var("i")))];
        // i runs 0 to 2: i = 0 divides by zero, so the run is refused
        let mut vals = [0, 0, 2];
        assert_eq!(run(&ns, "i", 1, &body, &mut vals), Outcome::Refused);
    }

    #[test]
    fn mod_and_intdiv_follow_the_interpreter_on_negative_values() {
        let ns = names(&["i", "m", "q"]);
        let body = vec![
            assign("m", bin(BinaryOp::Mod, int(-7), int(2))),
            assign("q", bin(BinaryOp::IntDiv, int(-7), int(2))),
        ];
        let mut vals = [1, 0, 0, 1];
        assert_eq!(run(&ns, "i", 1, &body, &mut vals), Outcome::Done);
        assert_eq!(vals[1], -1, "Mod takes the sign of the dividend");
        assert_eq!(vals[2], -3, "IntDiv truncates toward zero");
    }

    #[test]
    fn a_negative_step_counts_down_to_the_end() {
        let ns = names(&["i", "total"]);
        let body = vec![assign("total", bin(BinaryOp::Add, var("total"), var("i")))];
        let mut vals = [5, 0, 1];
        assert_eq!(run(&ns, "i", -1, &body, &mut vals), Outcome::Done);
        assert_eq!(vals[1], 5 + 4 + 3 + 2 + 1);
    }

    #[test]
    fn a_loop_past_its_end_runs_no_passes() {
        let ns = names(&["i", "total"]);
        let body = vec![assign("total", int(99))];
        let mut vals = [10, 0, 1];
        assert_eq!(run(&ns, "i", 1, &body, &mut vals), Outcome::Done);
        assert_eq!(vals[1], 0);
        // no pass runs, so the counter keeps the value it had before the loop
        assert_eq!(vals[0], 10);
    }
}

#[cfg(test)]
mod call_refusal {
    use super::*;
    use oxbasic_ast::{BinaryOp, Expr, Lit, Stmt};

    fn names() -> Vec<String> {
        vec!["i".to_string(), "total".to_string()]
    }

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

    fn assign(name: &str, value: Expr) -> Stmt {
        Stmt::Assign {
            target: Expr::Var(name.to_string()),
            value,
        }
    }

    /// A `Sub` call as a statement of the body is the pause point: the loop
    /// compiles up to the call and then pauses, so the interpreter runs the call.
    #[test]
    fn a_sub_call_statement_pauses_the_compiled_loop() {
        let body = vec![
            assign("total", bin(BinaryOp::Add, var("total"), var("i"))),
            Stmt::Call {
                target: Expr::Var("AddTo".to_string()),
                args: vec![Expr::Var("i".to_string())],
                bare: true,
            },
        ];
        // the prefix is compiled; the call itself is not
        assert_eq!(pause_index(&body), Some(1));
        let c = compile_for(&names(), "i", 1, &body, &[true; 2], &[]).expect("the prefix compiles");
        // vals: i = 3, total = 10, end = 5
        let mut vals = vec![3, 10, 5];
        assert_eq!(c.run(&mut vals), Outcome::Paused);
        // the pass ran its prefix: total += i, and i holds this pass's value
        assert_eq!(vals, vec![3, 13, 5]);
    }

    /// A Function call inside an arithmetic expression is not compiled.
    #[test]
    fn a_function_call_in_an_expression_is_refused() {
        let call = Expr::Call {
            name: "Tally".to_string(),
            args: vec![Expr::Var("i".to_string())],
        };
        let body = vec![Stmt::Assign {
            target: Expr::Var("total".to_string()),
            value: Expr::Binary {
                op: BinaryOp::Add,
                lhs: Box::new(Expr::Var("total".to_string())),
                rhs: Box::new(call),
            },
        }];
        assert!(!body_supported(&body, &names(), &[true; 2], &[]));
        assert!(compile_for(&names(), "i", 1, &body, &[true; 2], &[]).is_none());
    }

    /// A body of plain arithmetic is still compiled.
    #[test]
    fn plain_arithmetic_is_still_compiled() {
        let body = vec![Stmt::Assign {
            target: Expr::Var("total".to_string()),
            value: Expr::Binary {
                op: BinaryOp::Add,
                lhs: Box::new(Expr::Var("total".to_string())),
                rhs: Box::new(Expr::Lit(Lit::Int(1))),
            },
        }];
        assert!(body_supported(&body, &names(), &[true; 2], &[]));
        assert!(compile_for(&names(), "i", 1, &body, &[true; 2], &[]).is_some());
    }
}

#[cfg(test)]
mod equivalence {
    use super::*;
    use oxbasic_ast::{Expr, Item, Lit, Stmt};

    struct Buf(String);
    impl crate::Output for Buf {
        fn write(&mut self, s: &str) {
            self.0.push_str(s);
        }
    }

    /// The interpreter's printed output for `src`.
    fn interpret(src: &str) -> String {
        let mut b = Buf(String::new());
        crate::run_source(src, &mut b).expect("the program runs");
        b.0
    }

    /// The first top-level `For` loop of `src`: its counter, its start and end
    /// as whole numbers, its step, and its body.
    struct Loop {
        counter: String,
        start: i64,
        end: i64,
        step: i64,
        body: Vec<Stmt>,
    }

    fn whole(e: &Expr) -> i64 {
        match e {
            Expr::Lit(Lit::Int(v)) => *v,
            Expr::Unary { expr, .. } => -whole(expr),
            _ => panic!("the bounds must be whole-number literals"),
        }
    }

    fn first_for(src: &str) -> Loop {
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
                    return Loop {
                        counter: var.to_lowercase(),
                        start: whole(start),
                        end: whole(end),
                        step: step.as_ref().map_or(1, whole),
                        body: body.clone(),
                    };
                }
            }
        }
        panic!("no For loop in the program");
    }

    /// The loop of `src` compiled and run from `start` (the variables are the
    /// `Dim`ed ones, all starting at 0), then the variables' final values.
    fn compiled_values(src: &str, names: &[&str]) -> Vec<i64> {
        let lp = first_for(src);
        let names: Vec<String> = names.iter().map(|s| s.to_string()).collect();
        let c = compile_for(
            &names,
            &lp.counter,
            lp.step,
            &lp.body,
            &vec![true; names.len()],
            &[],
        )
        .expect("the loop compiles");
        let mut vals = vec![0i64; names.len() + 1];
        let ci = names
            .iter()
            .position(|n| *n == lp.counter)
            .expect("counter named");
        vals[ci] = lp.start;
        vals[names.len()] = lp.end;
        assert_eq!(
            c.run(&mut vals),
            Outcome::Done,
            "the compiled run must finish"
        );
        vals.truncate(names.len());
        vals
    }

    /// The same loop's totals as the interpreter prints them.
    fn interpreted_line(src: &str) -> String {
        interpret(src)
    }

    #[test]
    fn a_compiled_sum_matches_the_interpreter_past_2_to_the_53() {
        let start: i64 = 9_007_199_254_740_990;
        let src = format!(
            "Dim total As Long\ntotal = 0\nFor i = {start} To {end}\n  total = total + i\nNext i\nPrint total\n",
            end = start + 6
        );
        let expected = interpreted_line(&src);
        let vals = compiled_values(&src, &["i", "total"]);
        assert_eq!(expected.trim(), vals[1].to_string(), "the printed total");
    }

    #[test]
    fn a_compiled_countdown_with_mod_matches_the_interpreter() {
        let src = "Dim total As Long\ntotal = 0\nFor i = 100 To 1 Step -1\n  total = total + i Mod 7\nNext i\nPrint total\n";
        let expected = interpreted_line(src);
        let vals = compiled_values(src, &["i", "total"]);
        assert_eq!(expected.trim(), vals[1].to_string(), "the printed total");
    }

    #[test]
    fn a_compiled_intdiv_with_negative_operands_matches_the_interpreter() {
        let src = "Dim q As Long\nq = 0\nFor i = -9 To -1\n  q = q + i \\ 2\nNext i\nPrint q\n";
        let expected = interpreted_line(src);
        let vals = compiled_values(src, &["i", "q"]);
        assert_eq!(expected.trim(), vals[1].to_string(), "the printed total");
    }

    #[test]
    fn the_counter_keeps_its_last_value_after_an_ordinary_loop() {
        // the interpreter leaves the counter at the last value the body saw
        let src = "Dim total As Long, i As Long\ntotal = 0\nFor i = 1 To 3\n  total = total + i\nNext i\nPrint i\n";
        let expected = interpreted_line(src);
        let vals = compiled_values(src, &["i", "total"]);
        assert_eq!(
            expected.trim(),
            vals[0].to_string(),
            "the counter after the loop"
        );
    }

    #[test]
    fn the_counter_keeps_its_last_value_after_a_negative_step() {
        let src = "Dim total As Long, i As Long\ntotal = 0\nFor i = 5 To 1 Step -1\n  total = total + i\nNext i\nPrint i\n";
        let expected = interpreted_line(src);
        let vals = compiled_values(src, &["i", "total"]);
        assert_eq!(
            expected.trim(),
            vals[0].to_string(),
            "the counter after the loop"
        );
    }

    /// The declared types the tests use: every name `Long` unless a test says otherwise.
    fn all_long(_: &str) -> Option<String> {
        Some("long".to_string())
    }

    /// No name currently holds a `Long`.
    fn never(_: &str) -> bool {
        false
    }

    #[test]
    fn a_long_loop_in_the_main_frame_may_compile() {
        let ns = vec!["i".to_string(), "total".to_string()];
        assert!(may_compile(&ns, "i", &all_long, &never, true, false));
    }

    #[test]
    fn a_loop_outside_the_main_frame_may_not_compile() {
        let ns = vec!["i".to_string()];
        assert!(!may_compile(&ns, "i", &all_long, &never, false, false));
    }

    #[test]
    fn a_debugger_attached_keeps_the_loop_interpreted() {
        let ns = vec!["i".to_string()];
        assert!(!may_compile(&ns, "i", &all_long, &never, true, true));
    }

    #[test]
    fn a_name_not_declared_long_keeps_the_loop_interpreted() {
        let ns = vec!["i".to_string(), "x".to_string()];
        let declared = |n: &str| {
            if n == "x" {
                Some("double".to_string())
            } else {
                Some("long".to_string())
            }
        };
        assert!(!may_compile(&ns, "i", &declared, &never, true, false));
    }

    #[test]
    fn an_undeclared_name_holding_a_long_may_compile() {
        let ns = vec!["i".to_string(), "x".to_string()];
        let declared = |n: &str| {
            if n == "x" {
                None
            } else {
                Some("long".to_string())
            }
        };
        let holds_long = |n: &str| n == "x";
        assert!(may_compile(&ns, "i", &declared, &holds_long, true, false));
    }

    #[test]
    fn an_undeclared_name_not_holding_a_long_keeps_the_loop_interpreted() {
        let ns = vec!["i".to_string(), "x".to_string()];
        let declared = |n: &str| {
            if n == "x" {
                None
            } else {
                Some("long".to_string())
            }
        };
        assert!(!may_compile(&ns, "i", &declared, &never, true, false));
    }

    #[test]
    fn a_counter_not_among_the_names_keeps_the_loop_interpreted() {
        let ns = vec!["total".to_string()];
        assert!(!may_compile(&ns, "i", &all_long, &never, true, false));
    }

    #[cfg(test)]
    mod whole_programs {
        struct Buf(String);
        impl crate::Output for Buf {
            fn write(&mut self, s: &str) {
                self.0.push_str(s);
            }
        }

        fn output(src: &str) -> String {
            let mut b = Buf(String::new());
            crate::run_source(src, &mut b).expect("the program runs");
            b.0.split_whitespace().collect::<Vec<_>>().join(" ")
        }

        #[test]
        fn a_select_case_in_a_compiled_loop_matches_the_interpreter() {
            let src = "Dim i As Long, r As Long, t As Long\nt = 0\nFor i = 1 To 9\n  Select Case i Mod 3\n    Case 0\n      r = 100\n    Case 1\n      r = 201\n    Case Else\n      r = r + i\n  End Select\n  t = t + r\nNext i\nPrint r\nPrint t\n";
            let jit = output(src);
            unsafe { std::env::set_var("OXB_JIT", "0") };
            let interp = output(src);
            unsafe { std::env::remove_var("OXB_JIT") };
            assert_eq!(jit, interp);
            assert_eq!(jit, "100 1521");
        }

        #[test]
        fn select_case_value_lists_ranges_and_is_comparisons_compile() {
            let src = "Dim i As Long, a As Long, b As Long, c As Long
t = 0
For i = 1 To 12
  Select Case i
    Case 1, 2
      a = a + 1
    Case 3 To 5
      b = b + 1
    Case Is > 10
      c = c + 1
  End Select
Next i
Print a
Print b
Print c
";
            let jit = output(src);
            unsafe { std::env::set_var("OXB_JIT", "0") };
            let interp = output(src);
            unsafe { std::env::remove_var("OXB_JIT") };
            assert_eq!(jit, interp);
            assert_eq!(jit, "2 3 2");
        }

        #[test]
        fn a_name_assigned_only_inside_a_case_body_is_written_back() {
            let src = "Dim i As Long, only_in_case As Long\nFor i = 1 To 5\n  Select Case i\n    Case Is >= 3\n      only_in_case = only_in_case + i\n  End Select\nNext i\nPrint only_in_case\n";
            let jit = output(src);
            unsafe { std::env::set_var("OXB_JIT", "0") };
            let interp = output(src);
            unsafe { std::env::remove_var("OXB_JIT") };
            assert_eq!(jit, interp);
            assert_eq!(jit, "12");
        }

        #[test]
        fn a_compiled_sum_prints_the_interpreters_total() {
            let src = "Dim i As Long, t As Long\nt = 0\nFor i = 1 To 100\n  t = t + i\nNext i\nPrint t\nPrint i\n";
            assert_eq!(output(src), "5050 100");
        }

        #[test]
        fn a_compiled_negative_step_keeps_the_last_counter_value() {
            let src = "Dim i As Long, t As Long\nt = 0\nFor i = 5 To 1 Step -1\n  t = t + i\nNext i\nPrint t\nPrint i\n";
            assert_eq!(output(src), "15 1");
        }

        #[test]
        fn a_compiled_loop_past_2_to_the_53_is_exact() {
            let src = "Dim k As Long, n As Long\nn = 0\nFor k = 9007199254740990 To 9007199254740996\n  n = n + 1\nNext k\nPrint n\nPrint k\n";
            assert_eq!(output(src), "7 9007199254740996");
        }

        #[test]
        fn a_while_with_a_read_only_long_limit_matches_the_interpreter() {
            // `lim` is a Long the body never assigns: it is read as an f64 by the
            // compiled float loop. The same program with the JIT off is the reference.
            let src = "Dim x As Double, lim As Long\nlim = 50\nx = 0.5\nWhile x < lim\n  x = x * 1.5 + 0.25\nWend\nPrint x\n";
            let compiled = output(src);
            std::env::set_var("OXB_JIT", "0");
            let interpreted = output(src);
            std::env::remove_var("OXB_JIT");
            assert_eq!(compiled, interpreted);
        }

        /// A `Sub` call in the body pauses the pass: the callee changes a global
        /// the loop reads, so the rest of the pass must see the new value.
        #[test]
        fn a_sub_call_that_changes_a_global_is_seen_by_the_rest_of_the_pass() {
            let src = "Dim total As Long, i As Long\ntotal = 0\nSub Bump(n As Long)\n  total = total + n\nEnd Sub\nFor i = 1 To 3\n  total = total + i\n  Bump i\n  total = total + 100\nNext i\nPrint total\n";
            // pass 1: 0+1=1, Bump 1 -> 2, +100 -> 102
            // pass 2: 102+2=104, Bump 2 -> 106, +100 -> 206
            // pass 3: 206+3=209, Bump 3 -> 212, +100 -> 312
            assert_eq!(output(src), "312");
        }

        /// `Exit For` after a `Sub` call, in the tail the interpreter runs, leaves
        /// the loop with the counter at the pass that exited.
        #[test]
        fn exit_for_after_a_sub_call_leaves_the_counter_at_its_pass() {
            let src = "Dim i As Long\nSub Note(n As Long)\n  Print n\nEnd Sub\nFor i = 1 To 10\n  Note i\n  If i = 3 Then Exit For\nNext i\nPrint i\n";
            assert_eq!(output(src), "1 2 3 3");
        }

        /// The final counter value after a loop that paused on every pass.
        #[test]
        fn the_counter_after_a_paused_loop_is_its_last_pass_value() {
            let src = "Dim i As Long\nSub Nothing1(n As Long)\nEnd Sub\nFor i = 2 To 6 Step 2\n  Nothing1 i\nNext i\nPrint i\n";
            assert_eq!(output(src), "6");
        }

        /// A `While` loop with both `Long` and `Double` names (the fractal's
        /// escape-loop shape) runs compiled and matches the interpreter.
        #[test]
        fn a_mixed_long_and_double_while_matches_the_interpreter() {
            let src = "Dim maxiter As Long, k As Long\nDim zr As Double, zi As Double, ci As Double\nmaxiter = 64\nci = 0.35\nzr = 0.0\nzi = 0.0\nk = 0\nWhile (zr * zr + zi * zi <= 4.0) And (k < maxiter)\n  zi = 2.0 * zr * zi + ci\n  zr = zr * zr - zi * zi\n  k = k + 1\nWend\nPrint k\nPrint zr\nPrint zi\n";
            let compiled = output(src);
            std::env::set_var("OXB_JIT", "0");
            let interpreted = output(src);
            std::env::remove_var("OXB_JIT");
            assert_eq!(compiled, interpreted);
        }

        /// A declared `Double` keeps whole-number values in a mixed loop: the
        /// compiled path stores them as `Double`s, as the interpreter does.
        #[test]
        fn a_mixed_while_stores_whole_doubles_as_doubles() {
            let src = "Dim d As Double, k As Long\nd = 1.0\nk = 0\nWhile k < 4\n  d = d * 2.0\n  k = k + 1\nWend\nPrint d\n";
            let compiled = output(src);
            std::env::set_var("OXB_JIT", "0");
            let interpreted = output(src);
            std::env::remove_var("OXB_JIT");
            assert_eq!(compiled, interpreted);
        }

        /// A `While` inside a `Sub` compiles too: its names are the Sub's
        /// locals, read and written through its frame. The Sub is called
        /// twice, so the compiled site is entered again with fresh locals.
        #[test]
        fn a_while_inside_a_sub_matches_the_interpreter() {
            let src = "Dim r As Long\nSub CountUp(n As Long)\n  Dim k As Long\n  k = 0\n  While k < n\n    k = k + 3\n  Wend\n  r = r + k\nEnd Sub\nr = 0\nCountUp 7\nCountUp 10\nPrint r\n";
            let compiled = output(src);
            std::env::set_var("OXB_JIT", "0");
            let interpreted = output(src);
            std::env::remove_var("OXB_JIT");
            assert_eq!(compiled, interpreted);
            assert_eq!(compiled, "21");
        }

        /// The fractal's escape loop inside a `Sub`, as the app runs it: the
        /// mixed `Long`/`Double` `While` compiles in the Sub's frame.
        #[test]
        fn a_mixed_while_inside_a_sub_matches_the_interpreter() {
            let src = "Dim outk As Long\nSub Escape(ci As Double)\n  Dim k As Long, maxiter As Long\n  Dim zr As Double, zi As Double\n  maxiter = 64\n  zr = 0.0\n  zi = 0.0\n  k = 0\n  While (zr * zr + zi * zi <= 4.0) And (k < maxiter)\n    zi = 2.0 * zr * zi + ci\n    zr = zr * zr - zi * zi\n    k = k + 1\n  Wend\n  outk = outk + k\nEnd Sub\noutk = 0\nEscape 0.35\nEscape -0.75\nPrint outk\n";
            let compiled = output(src);
            std::env::set_var("OXB_JIT", "0");
            let interpreted = output(src);
            std::env::remove_var("OXB_JIT");
            assert_eq!(compiled, interpreted);
        }

        /// A debugger hook alone (the IDE's Run button) does not stop the
        /// compiled path; a breakpoint set does, and the loop still gives the
        /// interpreter's answer while the breakpoint pauses.
        #[test]
        fn a_while_with_a_breakpoint_set_pauses_and_still_matches() {
            use std::collections::HashSet;
            use std::sync::{Arc, Mutex};
            let src = "Dim n As Long, k As Long\nn = 0\nk = 0\nWhile n < 5\n  n = n + 1\n  k = k + 10\nWend\nPrint n\nPrint k\n";
            let prog = oxbasic_parser::parse(src).expect("parses");
            let mut b = Buf(String::new());
            let mut it = crate::Interpreter::new(&prog, &mut b);
            let bps: Arc<Mutex<HashSet<usize>>> = Arc::new(Mutex::new(HashSet::from([5])));
            it.set_breakpoints(bps);
            let pauses = Arc::new(Mutex::new(0));
            let counted = pauses.clone();
            it.set_debug_hook(Box::new(move |_info: &crate::PausedInfo| {
                *counted.lock().unwrap() += 1;
                crate::DebugAction::Continue
            }));
            it.run().expect("the program runs");
            assert_eq!(b.0.split_whitespace().collect::<Vec<_>>().join(" "), "5 50");
            assert!(
                *pauses.lock().unwrap() >= 1,
                "the breakpoint paused execution"
            );
        }

        /// A comparison assigned to an undeclared name stores a `Boolean` in
        /// the interpreter, which the compiled path cannot represent, so the
        /// loop is refused and both modes print the same thing.
        #[test]
        fn a_comparison_assigned_to_an_undeclared_name_matches() {
            let src = "Dim i As Long, v\nv = 0\nFor i = 1 To 3\n  v = (i < 2)\nNext i\nPrint v\n";
            let compiled = output(src);
            std::env::set_var("OXB_JIT", "0");
            let interpreted = output(src);
            std::env::remove_var("OXB_JIT");
            assert_eq!(compiled, interpreted);
            assert_eq!(compiled, "False");
        }

        /// A declared `Long` coerces a boolean result to 1/0, which is what
        /// the compiled path stores: the logical and bitwise operators, `Not`
        /// and negation all match the interpreter.
        #[test]
        fn logical_and_bitwise_values_match_the_interpreter() {
            let src = "Dim i As Long, a As Long, b As Long, r As Long\na = 12\nb = 10\nr = 0\nFor i = 1 To 4\n  r = a And b\n  r = r Or 3\n  r = r Xor 6\n  r = Not r\n  r = -r\nNext i\nPrint r\n";
            let compiled = output(src);
            std::env::set_var("OXB_JIT", "0");
            let interpreted = output(src);
            std::env::remove_var("OXB_JIT");
            assert_eq!(compiled, interpreted);
        }

        /// Every logical operator in an `If` guard inside a compiled `For`:
        /// `And`, `Or`, `Xor`, `Eqv`, `Imp` and `Not` over comparisons.
        #[test]
        fn every_logical_operator_in_an_if_guard_matches() {
            let src = "Dim i As Long, n As Long\nn = 0\nFor i = 1 To 12\n  If (i Mod 3 = 0) And (i Mod 4 = 0) Then n = n + 1\n  If (i < 3) Or (i > 9) Then n = n + 10\n  If (i < 6) Xor (i Mod 2 = 0) Then n = n + 100\n  If (i > 5) Eqv (i Mod 2 = 1) Then n = n + 1000\n  If (i < 2) Imp (i < 10) Then n = n + 10000\n  If Not (i Mod 5 = 0) Then n = n + 100000\nNext i\nPrint n\n";
            let compiled = output(src);
            std::env::set_var("OXB_JIT", "0");
            let interpreted = output(src);
            std::env::remove_var("OXB_JIT");
            assert_eq!(compiled, interpreted);
        }

        /// A `While` condition over `Long`s with `And` and `Not`, which the
        /// all-`Long` path did not accept before.
        #[test]
        fn a_long_while_condition_with_and_and_not_matches() {
            let src = "Dim a As Long, b As Long\na = 0\nb = 10\nWhile (a < 20) And Not (b = 0)\n  a = a + 3\n  b = b - 1\nWend\nPrint a\nPrint b\n";
            let compiled = output(src);
            std::env::set_var("OXB_JIT", "0");
            let interpreted = output(src);
            std::env::remove_var("OXB_JIT");
            assert_eq!(compiled, interpreted);
        }

        /// A float `While` condition with `Xor` and `Not`.
        #[test]
        fn a_float_while_condition_with_xor_and_not_matches() {
            let src = "Dim x As Double, y As Double\nx = 0.5\ny = 4.0\nWhile Not (x > 10.0) Xor (y < 0.0)\n  x = x * 1.7\n  y = y - 0.9\nWend\nPrint x\n";
            let compiled = output(src);
            std::env::set_var("OXB_JIT", "0");
            let interpreted = output(src);
            std::env::remove_var("OXB_JIT");
            assert_eq!(compiled, interpreted);
        }

        /// The fractal's escape condition with `Not` over the `Or`, in the
        /// mixed path.
        #[test]
        fn a_mixed_while_condition_with_not_matches() {
            let src = "Dim maxiter As Long, k As Long\nDim zr As Double, zi As Double, ci As Double\nmaxiter = 64\nci = 0.35\nzr = 0.0\nzi = 0.0\nk = 0\nWhile Not ((zr * zr + zi * zi > 4.0) Or (k >= maxiter))\n  zi = 2.0 * zr * zi + ci\n  zr = zr * zr - zi * zi\n  k = k + 1\nWend\nPrint k\n";
            let compiled = output(src);
            std::env::set_var("OXB_JIT", "0");
            let interpreted = output(src);
            std::env::remove_var("OXB_JIT");
            assert_eq!(compiled, interpreted);
        }

        /// A compiled `For` stores array elements: `squares(i) = i * i`, read
        /// back after the loop.
        #[test]
        fn an_array_element_store_matches_the_interpreter() {
            let src = "Dim squares(9) As Long\nDim i As Long\nFor i = 0 To 9\n  squares(i) = i * i\nNext i\nFor i = 0 To 9\n  Print squares(i);\nNext\nPrint \"\"\n";
            let compiled = output(src);
            std::env::set_var("OXB_JIT", "0");
            let interpreted = output(src);
            std::env::remove_var("OXB_JIT");
            assert_eq!(compiled, interpreted);
            assert_eq!(compiled, "0 1 4 9 16 25 36 49 64 81");
        }

        /// Array elements read inside the same compiled loop that writes
        /// them, and an accumulator over them.
        #[test]
        fn an_array_read_in_the_loop_matches_the_interpreter() {
            let src = "Dim a(9) As Long\nDim i As Long, total As Long\nFor i = 0 To 9\n  a(i) = i + 1\nNext i\ntotal = 0\nFor i = 0 To 9\n  a(i) = a(i) + a(9 - i)\n  total = total + a(i)\nNext i\nPrint total\nPrint a(0)\nPrint a(9)\n";
            let compiled = output(src);
            std::env::set_var("OXB_JIT", "0");
            let interpreted = output(src);
            std::env::remove_var("OXB_JIT");
            assert_eq!(compiled, interpreted);
        }

        /// An out-of-bounds index refuses the compiled run, and the
        /// interpreter raises error 9, as it does without the JIT.
        #[test]
        fn an_out_of_bounds_array_index_raises_error_9() {
            let src = "Dim a(9) As Long\nDim i As Long\nFor i = 0 To 10\n  a(i) = i\nNext i\nPrint a(0)\n";
            // the run ends in error 9 in both modes: compare the errors
            let result = |src: &str| {
                let mut b = Buf(String::new());
                match crate::run_source(src, &mut b) {
                    Ok(()) => b.0.split_whitespace().collect::<Vec<_>>().join(" "),
                    Err(e) => e,
                }
            };
            let compiled = result(src);
            std::env::set_var("OXB_JIT", "0");
            let interpreted = result(src);
            std::env::remove_var("OXB_JIT");
            assert_eq!(compiled, interpreted);
            assert!(
                compiled.contains("subscript out of range"),
                "error 9: {compiled}"
            );
        }

        /// An element the loop never stores keeps its exact variant: the
        /// untouched `Empty` elements of an undeclared array print as the
        /// interpreter prints them.
        #[test]
        fn an_untouched_array_element_keeps_its_variant() {
            let src = "Dim v(4)\nDim i As Long\nFor i = 0 To 1\n  v(i) = i + 1\nNext i\nPrint v(0)\nPrint v(1)\nPrint v(2)\n";
            let compiled = output(src);
            std::env::set_var("OXB_JIT", "0");
            let interpreted = output(src);
            std::env::remove_var("OXB_JIT");
            assert_eq!(compiled, interpreted);
        }

        /// A `Sub` call after an array store: the callee sees the stored
        /// value, because the pause writes the arrays back first.
        #[test]
        fn a_sub_call_after_an_array_store_sees_it() {
            let src = "Dim a(3) As Long\nDim i As Long, total As Long\nSub Bump(n As Long)\n  total = total + a(n)\nEnd Sub\nFor i = 0 To 3\n  a(i) = i * 10\n  Bump i\nNext i\nPrint total\n";
            let compiled = output(src);
            std::env::set_var("OXB_JIT", "0");
            let interpreted = output(src);
            std::env::remove_var("OXB_JIT");
            assert_eq!(compiled, interpreted);
        }
    }
}

#[cfg(test)]
mod while_equivalence {
    use super::*;
    use oxbasic_ast::{Item, Stmt};

    struct Buf(String);
    impl crate::Output for Buf {
        fn write(&mut self, s: &str) {
            self.0.push_str(s);
        }
    }

    fn interpret(src: &str) -> String {
        let mut b = Buf(String::new());
        crate::run_source(src, &mut b).expect("the program runs");
        b.0.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// The first top-level `While` of `src`: its condition and body.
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

    /// Compile the first `While` of `src` over `names` and run it from `start`.
    /// Returns the variables' values, or `None` if the run refused.
    fn compiled(src: &str, names: &[&str], start: &[i64]) -> Option<Vec<i64>> {
        let (cond, body) = first_while(src);
        let names: Vec<String> = names.iter().map(|s| s.to_lowercase()).collect();
        let c = compile_while(&names, &cond, &body, &vec![true; names.len()])
            .expect("the while loop compiles");
        let mut vals = start.to_vec();
        match c.run(&mut vals) {
            Outcome::Done => Some(vals),
            _ => None,
        }
    }

    #[test]
    fn a_while_loop_matches_the_interpreter_and_passes_2_to_the_53() {
        let src = "Dim n As Long, k As Long\n\
                   n = 9007199254740990\n\
                   k = 0\n\
                   While n < 9007199254740996\n  n = n + 1\n  k = k + 1\nWend\n\
                   Print n\nPrint k\n";
        let want = interpret(src);
        let got = compiled(src, &["n", "k"], &[9007199254740990, 0]).expect("the run finishes");
        assert_eq!(format!("{} {}", got[0], got[1]), want);
        assert_eq!(want, "9007199254740996 6");
    }

    #[test]
    fn a_while_loop_that_overflows_refuses_and_leaves_the_values() {
        // n doubles past the Long range: the compiled run must refuse
        let src =
            "Dim n As Long\nn = 4611686018427387904\nWhile n > 0\n  n = n * 2\nWend\nPrint n\n";
        let (cond, body) = first_while(src);
        let names = vec!["n".to_string()];
        let c = compile_while(&names, &cond, &body, &vec![true; names.len()])
            .expect("the while loop compiles");
        let mut vals = vec![4611686018427387904i64];
        assert!(matches!(c.run(&mut vals), Outcome::Refused));
        assert_eq!(
            vals,
            vec![4611686018427387904i64],
            "a refused run changes nothing"
        );
    }
}
