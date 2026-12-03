//! The Cranelift JIT (docs/jit.md). It compiles a `For`, `While`, `Do While`,
//! `Do Until` or `Do ... Loop While/Until` loop whose body uses only numeric
//! variables, numeric literals, `+ - * / \ Mod`, comparisons,
//! `And`/`Or`/`Not`/`-`, `If`, `Select Case`, nested loops of the same kinds,
//! `RGB`, calls to simple numeric `Function`s (compiled into the loop), and
//! `PSet (x, y), colour` on a control. Anything else is left to the interpreter.
//!
//! Compiled code must give the interpreter's answer to the bit. Where it cannot
//! be sure it does (a `Long` result out of range, a zero divisor or step, and a
//! few cases where the interpreter would hold a whole-number result as a `Long`
//! that then behaves differently), the run reports no answer and the
//! interpreter runs the loop. Nothing is written back until a compiled run has
//! succeeded. A `PSet` has already drawn when a run is refused; the interpreter
//! then draws the same pixels again, so the picture ends the same.

use oxbasic_ast::{
    BinaryOp, CaseItem, ExitKind, Expr, Graphic, Lit, ProcDecl, ProcKind, Stmt, UnaryOp,
};
use std::collections::HashMap;

/// How deep calls are compiled into one another (`Pal` calling `Shade` is 2).
const MAX_INLINE: usize = 4;

/// Whether `body` is entirely within the subset.
pub fn supported(body: &[Stmt]) -> bool {
    body.iter().all(stmt_supported)
}

pub(crate) fn stmt_supported(s: &Stmt) -> bool {
    match s {
        // the debugger's line markers: compiled code does not step
        Stmt::LineMarker(_) => true,
        Stmt::Assign { target, value } => {
            let target_ok = match target {
                Expr::Var(_) => true,
                // an element of an array: one index, supported
                Expr::Call { args, .. } => args.len() == 1 && args.iter().all(expr_supported),
                _ => false,
            };
            target_ok && expr_supported(value)
        }
        Stmt::If { arms, else_body } => {
            arms.iter()
                .all(|a| expr_supported(&a.cond) && supported(&a.body))
                && else_body.as_ref().is_none_or(|b| supported(b))
        }
        Stmt::Select {
            expr,
            arms,
            else_body,
        } => {
            expr_supported(expr)
                && arms
                    .iter()
                    .all(|a| a.items.iter().all(case_item_supported) && supported(&a.body))
                && else_body.as_ref().is_none_or(|b| supported(b))
        }
        // A single numeric line can be buffered and committed after a compiled
        // chunk succeeds. Separator continuations and strings remain interpreted.
        Stmt::Print {
            items,
            trailing_sep,
        } => {
            !trailing_sep
                && items.len() == 1
                && items[0].sep.is_none()
                && expr_supported(&items[0].expr)
        }
        // `Picture1.PSet (x, y), colour`; whether `Picture1` is a control is
        // decided when the loop runs
        Stmt::Graphics {
            target: Some(Expr::Var(_)),
            shape: Graphic::PSet { at, color: Some(c) },
        } => !at.step && expr_supported(&at.x) && expr_supported(&at.y) && expr_supported(c),
        Stmt::For {
            start,
            end,
            step,
            body,
            ..
        } => {
            expr_supported(start)
                && expr_supported(end)
                && step.as_ref().is_none_or(expr_supported)
                && supported(body)
        }
        Stmt::While { cond, body } | Stmt::DoWhile { cond, body, .. } => {
            expr_supported(cond) && supported(body)
        }
        // a `Do ... Loop` without a condition only ends by `Exit Do`, which is
        // not in the subset
        Stmt::DoLoop {
            body,
            cond: Some((c, _)),
        } => expr_supported(c) && supported(body),
        // inside an inlined function: a local declared with a numeric type, and
        // `Exit Function` (the code generator refuses both outside one)
        Stmt::Dim(decls) => decls.iter().all(|d| {
            d.dims.is_none()
                && d.ty
                    .as_deref()
                    .and_then(kind_of_type)
                    .is_some_and(|k| k != Kind::DeclByte)
        }),
        Stmt::Exit(ExitKind::Function) => true,
        // `Exit Sub` is only compiled inside a `Sub` compiled into a loop: `sub_ok`
        // admits it there, and this arm is reached only through `emit_sub`
        Stmt::Exit(ExitKind::Sub) => true,
        // a call as a statement: `loop_shape` decides whether it is a `Sub` that
        // can be compiled in, since it sees the program's procedures
        Stmt::Call {
            target: Expr::Var(_),
            args,
            ..
        } => args.iter().all(expr_supported),
        _ => false,
    }
}

/// Printed output is paused back to the interpreter between loop passes. A
/// pause cannot preserve a nested loop's local counter, so those loops stay
/// interpreted when they contain Print.
fn contains_nested_loop(s: &Stmt) -> bool {
    fn has_loop(stmts: &[Stmt]) -> bool {
        stmts.iter().any(|s| match s {
            Stmt::For { .. } | Stmt::While { .. } | Stmt::DoWhile { .. } | Stmt::DoLoop { .. } => {
                true
            }
            Stmt::If { arms, else_body } => {
                arms.iter().any(|a| has_loop(&a.body))
                    || else_body.as_ref().is_some_and(|b| has_loop(b))
            }
            Stmt::Select {
                arms, else_body, ..
            } => {
                arms.iter().any(|a| has_loop(&a.body))
                    || else_body.as_ref().is_some_and(|b| has_loop(b))
            }
            _ => false,
        })
    }
    match s {
        Stmt::For { body, .. }
        | Stmt::While { body, .. }
        | Stmt::DoWhile { body, .. }
        | Stmt::DoLoop { body, .. } => has_loop(body),
        _ => false,
    }
}

pub(crate) fn expr_supported(e: &Expr) -> bool {
    match e {
        Expr::Lit(Lit::Int(_))
        | Expr::Lit(Lit::Double(_))
        | Expr::Lit(Lit::Bool(_))
        | Expr::Var(_) => true,
        // `RGB`, or a user `Function`: the code generator decides which
        Expr::Call { args, .. } => args.iter().all(expr_supported),
        Expr::Unary { op, expr } => {
            matches!(op, UnaryOp::Neg | UnaryOp::Not) && expr_supported(expr)
        }
        Expr::Binary { op, lhs, rhs } => {
            matches!(
                op,
                BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::IntDiv
                    | BinaryOp::Mod
                    | BinaryOp::Eq
                    | BinaryOp::Ne
                    | BinaryOp::Lt
                    | BinaryOp::Gt
                    | BinaryOp::Le
                    | BinaryOp::Ge
                    | BinaryOp::And
                    | BinaryOp::Or
            ) && expr_supported(lhs)
                && expr_supported(rhs)
        }
        _ => false,
    }
}

fn case_item_supported(i: &CaseItem) -> bool {
    match i {
        CaseItem::Value(e) => expr_supported(e),
        CaseItem::Range(a, b) => expr_supported(a) && expr_supported(b),
        CaseItem::Is(op, e) => is_comparison(*op) && expr_supported(e),
    }
}

fn is_comparison(op: BinaryOp) -> bool {
    matches!(
        op,
        BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Gt | BinaryOp::Le | BinaryOp::Ge
    )
}

/// The declared type `ty` (`As Long`...) as compiled code holds it, if it can.
fn kind_of_type(ty: &str) -> Option<Kind> {
    Some(match ty.to_ascii_lowercase().as_str() {
        "long" => Kind::DeclLong,
        "integer" => Kind::DeclInteger,
        "short" => Kind::DeclShort,
        "double" => Kind::DeclDouble,
        "single" => Kind::DeclSingle,
        "currency" => Kind::DeclCurrency,
        "date" => Kind::DeclDate,
        "byte" => Kind::DeclByte,
        _ => return None,
    })
}

/// The element tag of a numeric array declared `ty`, if compiled code can hold it.
fn array_element_tag(ty: &str) -> Option<i64> {
    Some(match ty.to_ascii_lowercase().as_str() {
        "long" => native::TAG_LONG,
        "integer" => native::TAG_INTEGER,
        "double" => native::TAG_DOUBLE,
        "single" => native::TAG_SINGLE,
        "currency" => native::TAG_CURRENCY,
        "date" => native::TAG_DATE,
        _ => return None,
    })
}

/// The element tag of a stored `Variant`, if it is one of the admitted numeric types.
fn variant_tag(v: &crate::Variant) -> Option<i64> {
    Some(match v {
        crate::Variant::Long(_) => native::TAG_LONG,
        crate::Variant::Integer(_) => native::TAG_INTEGER,
        crate::Variant::Double(_) => native::TAG_DOUBLE,
        crate::Variant::Single(_) => native::TAG_SINGLE,
        crate::Variant::Currency(_) => native::TAG_CURRENCY,
        crate::Variant::Date(_) => native::TAG_DATE,
        _ => return None,
    })
}

/// A `Long` as compiled code holds it: an `f64`, exact only up to 2^53. A `Long`
/// beyond that is refused (`None`), so the loop stays with the interpreter's exact
/// 64-bit arithmetic.
fn long_to_f64(x: i64) -> Option<f64> {
    const EXACT: i64 = 1 << 53;
    if (-EXACT..=EXACT).contains(&x) {
        Some(x as f64)
    } else {
        None
    }
}

/// `value` coerced to an element of `tag`, as the interpreter's `coerce_typed` does
/// on store. `None` where the interpreter would raise an error (the run then refuses).
fn coerce_element(value: f64, tag: i64) -> Option<f64> {
    Some(match tag {
        native::TAG_LONG => {
            let n = value.round();
            if !(-9007199254740992.0..=9007199254740992.0).contains(&n) {
                return None;
            }
            n
        }
        native::TAG_INTEGER => {
            let n = value.round();
            if !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&n) {
                return None;
            }
            n
        }
        native::TAG_SINGLE => f64::from(value as f32),
        native::TAG_CURRENCY => crate::to_currency(value).ok()?,
        _ => value,
    })
}

/// The `Variant` an element of `tag` holds for the stored `value`.
fn element_variant(value: f64, tag: i64) -> crate::Variant {
    match tag {
        native::TAG_INTEGER => crate::Variant::Integer(value as i32),
        native::TAG_SHORT => crate::Variant::Short(value as i16),
        native::TAG_SINGLE => crate::Variant::Single(value as f32),
        native::TAG_DOUBLE => crate::Variant::Double(value),
        native::TAG_CURRENCY => crate::Variant::Currency(value),
        native::TAG_DATE => crate::Variant::Date(value),
        _ => crate::Variant::Long(value as i64),
    }
}

/// What a statement list uses, by lower-case name, in first-use order.
#[derive(Default)]
pub(crate) struct Used {
    pub reads: Vec<String>,
    pub writes: Vec<String>,
    pub fors: Vec<String>,
    pub calls: Vec<String>,
    pub psets: Vec<String>,
    pub dims: Vec<String>,
    pub prints: bool,
}

fn add_name(list: &mut Vec<String>, name: &str) {
    let l = name.to_lowercase();
    if !list.contains(&l) {
        list.push(l);
    }
}

impl Used {
    pub fn of(stmts: &[Stmt]) -> Used {
        let mut u = Used::default();
        u.stmts(stmts);
        u
    }

    /// Every variable a loop touches (not a called function, not a drawing target).
    pub fn variables(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for n in self.reads.iter().chain(&self.writes).chain(&self.fors) {
            if !out.contains(n) {
                out.push(n.clone());
            }
        }
        out
    }

    fn stmts(&mut self, ss: &[Stmt]) {
        for s in ss {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Assign { target, value } => {
                if let Expr::Var(n) = target {
                    add_name(&mut self.writes, n);
                } else if let Expr::Call { name, args } = target {
                    // an element of an array is used as a call, as a read is
                    add_name(&mut self.calls, name);
                    for a in args {
                        self.expr(a);
                    }
                }
                self.expr(value);
            }
            Stmt::If { arms, else_body } => {
                for arm in arms {
                    self.expr(&arm.cond);
                    self.stmts(&arm.body);
                }
                if let Some(b) = else_body {
                    self.stmts(b);
                }
            }
            Stmt::Select {
                expr,
                arms,
                else_body,
            } => {
                self.expr(expr);
                for arm in arms {
                    for item in &arm.items {
                        match item {
                            CaseItem::Value(e) | CaseItem::Is(_, e) => self.expr(e),
                            CaseItem::Range(lo, hi) => {
                                self.expr(lo);
                                self.expr(hi);
                            }
                        }
                    }
                    self.stmts(&arm.body);
                }
                if let Some(b) = else_body {
                    self.stmts(b);
                }
            }
            Stmt::For {
                var,
                start,
                end,
                step,
                body,
            } => {
                add_name(&mut self.fors, var);
                self.expr(start);
                self.expr(end);
                if let Some(e) = step {
                    self.expr(e);
                }
                self.stmts(body);
            }
            Stmt::While { cond, body } | Stmt::DoWhile { cond, body, .. } => {
                self.expr(cond);
                self.stmts(body);
            }
            Stmt::DoLoop { body, cond } => {
                self.stmts(body);
                if let Some((c, _)) = cond {
                    self.expr(c);
                }
            }
            Stmt::Graphics { target, shape } => {
                if let Some(Expr::Var(t)) = target {
                    // kept as written: the host is given the name the program used
                    if !self.psets.iter().any(|p| p.eq_ignore_ascii_case(t)) {
                        self.psets.push(t.clone());
                    }
                }
                if let Graphic::PSet { at, color } = shape {
                    self.expr(&at.x);
                    self.expr(&at.y);
                    if let Some(c) = color {
                        self.expr(c);
                    }
                }
            }
            Stmt::Dim(ds) => {
                for d in ds {
                    add_name(&mut self.dims, &d.name);
                }
            }
            Stmt::Print { items, .. } => {
                self.prints = true;
                for item in items {
                    self.expr(&item.expr);
                }
            }
            // a `Sub` called as a statement: `Inner` or `Inner 1, 2`. It is a
            // call of that name, so the analysis sees the writes it makes.
            Stmt::Call { target, args, .. } => {
                if let Expr::Var(name) = target {
                    add_name(&mut self.calls, name);
                }
                for a in args {
                    self.expr(a);
                }
            }
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        match e {
            Expr::Var(n) => add_name(&mut self.reads, n),
            Expr::Call { name, args } => {
                add_name(&mut self.calls, name);
                for a in args {
                    self.expr(a);
                }
            }
            Expr::Unary { expr, .. } => self.expr(expr),
            Expr::Binary { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            _ => {}
        }
    }
}

/// Whether a `Dim` is anywhere nested inside `s` (a `Dim` is only allowed at the
/// top level of an inlined function, where it runs once per call).
fn contains_dim(s: &Stmt) -> bool {
    let any = |ss: &[Stmt]| ss.iter().any(contains_dim);
    match s {
        Stmt::Dim(_) => true,
        Stmt::If { arms, else_body } => {
            arms.iter().any(|a| any(&a.body)) || else_body.as_ref().is_some_and(|b| any(b))
        }
        Stmt::Select {
            arms, else_body, ..
        } => arms.iter().any(|a| any(&a.body)) || else_body.as_ref().is_some_and(|b| any(b)),
        Stmt::For { body, .. }
        | Stmt::While { body, .. }
        | Stmt::DoWhile { body, .. }
        | Stmt::DoLoop { body, .. } => any(body),
        _ => false,
    }
}

/// How control leaves a statement list while checking a function's result.
#[derive(Clone, Copy)]
enum Flow {
    /// It runs off the end; the result is assigned on every path to here or not.
    Falls(bool),
    /// Every path has left the function through `Exit Function`.
    Ends,
}

fn join(a: Flow, b: Flow) -> Flow {
    match (a, b) {
        (Flow::Ends, x) | (x, Flow::Ends) => x,
        (Flow::Falls(x), Flow::Falls(y)) => Flow::Falls(x && y),
    }
}

/// Follow `stmts` for the function `fname`: `None` when an `Exit Function` can be
/// reached before the result is assigned (the interpreter returns `Empty`, which
/// compiled code does not model).
fn flow(stmts: &[Stmt], fname: &str, mut assigned: bool) -> Option<Flow> {
    for s in stmts {
        match s {
            Stmt::Assign {
                target: Expr::Var(n),
                ..
            } if n.eq_ignore_ascii_case(fname) => assigned = true,
            Stmt::Exit(ExitKind::Function) => {
                return if assigned { Some(Flow::Ends) } else { None }
            }
            Stmt::If { arms, else_body } => {
                let mut out = Flow::Ends;
                for a in arms {
                    out = join(out, flow(&a.body, fname, assigned)?);
                }
                let rest = match else_body {
                    Some(b) => flow(b, fname, assigned)?,
                    None => Flow::Falls(assigned),
                };
                match join(out, rest) {
                    Flow::Ends => return Some(Flow::Ends),
                    Flow::Falls(a) => assigned = a,
                }
            }
            Stmt::Select {
                arms, else_body, ..
            } => {
                let mut out = Flow::Ends;
                for a in arms {
                    out = join(out, flow(&a.body, fname, assigned)?);
                }
                let rest = match else_body {
                    Some(b) => flow(b, fname, assigned)?,
                    None => Flow::Falls(assigned),
                };
                match join(out, rest) {
                    Flow::Ends => return Some(Flow::Ends),
                    Flow::Falls(a) => assigned = a,
                }
            }
            // a loop body may not run at all: what it assigns does not count
            Stmt::For { body, .. }
            | Stmt::While { body, .. }
            | Stmt::DoWhile { body, .. }
            | Stmt::DoLoop { body, .. } => {
                flow(body, fname, assigned)?;
            }
            _ => {}
        }
    }
    Some(Flow::Falls(assigned))
}

/// Whether a user `Function` can be compiled into a loop: numeric parameters
/// that it only reads, locals declared first, its result assigned by its name
/// on every path, and no other variable, array, drawing or `Sub`.
fn inline_ok(decl: &ProcDecl) -> bool {
    if decl.kind != ProcKind::Function || decl.params.iter().any(|p| p.optional || p.param_array) {
        return false;
    }
    if decl
        .params
        .iter()
        .any(|p| p.ty.as_deref().and_then(kind_of_type).is_none())
    {
        return false;
    }
    if !supported(&decl.body) {
        return false;
    }
    // every `Dim` comes before the first other statement, so it runs on entry
    let mut seen_other = false;
    for s in decl.body.iter() {
        match s {
            Stmt::Dim(_) if seen_other => return false,
            Stmt::Dim(_) | Stmt::LineMarker(_) => {}
            other => {
                seen_other = true;
                if contains_dim(other) {
                    return false;
                }
            }
        }
    }
    let fname = decl.name.to_lowercase();
    if !matches!(
        flow(&decl.body, &fname, false),
        Some(Flow::Ends | Flow::Falls(true))
    ) {
        return false;
    }
    let u = Used::of(&decl.body);
    let params: Vec<String> = decl.params.iter().map(|p| p.name.to_lowercase()).collect();
    if u.reads.contains(&fname)
        || u.writes.iter().chain(&u.fors).any(|n| params.contains(n))
        || u.dims.iter().any(|n| params.contains(n) || *n == fname)
        || !u.psets.is_empty()
    {
        return false;
    }
    // a name that is neither a parameter, a local nor the result is a global:
    // `emit_function` binds it to the caller loop's register
    true
}

/// Whether a user `Sub` can be compiled into a loop: numeric parameters, numeric
/// locals declared first, no drawing, no call to another procedure, and no write
/// to any name that is not its own parameter or local. An `Exit Sub` is allowed:
/// the compiled body jumps to its end block.
fn sub_ok(decl: &ProcDecl) -> bool {
    if decl.kind != ProcKind::Sub || decl.params.iter().any(|p| p.optional || p.param_array) {
        return false;
    }
    if decl
        .params
        .iter()
        .any(|p| p.ty.as_deref().and_then(kind_of_type).is_none())
    {
        return false;
    }
    if !supported(&decl.body) {
        return false;
    }
    let mut seen_other = false;
    for s in decl.body.iter() {
        match s {
            Stmt::Dim(_) if seen_other => return false,
            Stmt::Dim(_) | Stmt::LineMarker(_) => {}
            other => {
                seen_other = true;
                if contains_dim(other) {
                    return false;
                }
            }
        }
    }
    let u = Used::of(&decl.body);
    let params: Vec<String> = decl.params.iter().map(|p| p.name.to_lowercase()).collect();
    if u.writes.iter().chain(&u.fors).any(|n| params.contains(n))
        || u.dims.iter().any(|n| params.contains(n))
        || !u.psets.is_empty()
        || !u.calls.is_empty()
        || u.prints
    {
        return false;
    }
    // a name that is neither a parameter nor a local is a global: `emit_sub`
    // binds it to the caller loop's register, and refuses it when there is none
    true
}

/// The variables and the draw targets of loop `s` (lower case, and as written),
/// or `None` when the loop is outside what compiled code can run: a call to
/// something other than `RGB` or a function that can be compiled into it.
fn loop_shape(s: &Stmt, procs: Procs) -> Option<(Vec<String>, Vec<String>, bool, Vec<String>)> {
    if !stmt_supported(s) {
        return None;
    }
    let u = Used::of(std::slice::from_ref(s));
    if u.prints && contains_nested_loop(s) {
        return None;
    }
    // a call to a name that is not a procedure may be an array element; the
    // frame decides in `jit_prepare`, so it is not refused here
    for c in &u.calls {
        if procs.is_proc(c) && procs.inlinable(c).is_none() && procs.sub_inlinable(c).is_none() {
            return None;
        }
    }
    // a function compiled into the loop brings no variable of the loop's own
    let mut sub_globals: Vec<String> = Vec::new();
    let mut names: Vec<String> = u
        .variables()
        .into_iter()
        .filter(|n| !u.calls.contains(n) && !u.psets.iter().any(|p| p.eq_ignore_ascii_case(n)))
        .collect();
    // a called `Sub`'s globals are the loop's variables too: `jit_prepare` admits
    // only those that are globals, so a same-named caller local is refused
    for c in &u.calls {
        if let Some(d) = procs.sub_inlinable(c) {
            let body = Used::of(&d.body);
            for n in body.reads.iter().chain(&body.writes).chain(&body.fors) {
                let local = d.params.iter().any(|p| p.name.eq_ignore_ascii_case(n))
                    || body.dims.contains(n);
                if !local && !names.contains(n) {
                    names.push(n.clone());
                }
                if !local && !sub_globals.contains(n) {
                    sub_globals.push(n.clone());
                }
            }
        }
    }
    // a called `Function`'s globals: the same rule as for a `Sub`
    for c in &u.calls {
        if let Some(d) = procs.inlinable(c) {
            // every global the Function reaches, through the Subs and Functions
            // it calls at any depth: the loop needs a register for each
            let reach = procs.touched.get(&d.name.to_lowercase());
            for n in reach.into_iter().flatten() {
                if !names.contains(n) {
                    names.push(n.clone());
                }
                if !sub_globals.contains(n) {
                    sub_globals.push(n.clone());
                }
            }
        }
    }
    Some((names, u.psets, u.prints, sub_globals))
}

/// The program's procedures, for compiling a call into a loop.
#[derive(Clone, Copy)]
pub(crate) struct Procs<'a> {
    pub decls: &'a [std::rc::Rc<ProcDecl>],
    pub index: &'a crate::fastmap::NameMap<usize>,
    /// Each procedure's globals, reached directly or through the procedures it
    /// calls (`jit_writes::may_touch_globals`), computed when the loop is compiled.
    pub touched: &'a std::collections::HashMap<String, std::collections::HashSet<String>>,
}

impl Procs<'_> {
    /// Whether `lname` is a user procedure (which wins over a built-in).
    fn is_proc(&self, lname: &str) -> bool {
        self.index.contains_key(lname)
    }

    /// The function `lname` when it can be compiled into a loop.
    fn inlinable(&self, lname: &str) -> Option<std::rc::Rc<ProcDecl>> {
        let d = self.decls.get(*self.index.get(lname)?)?.clone();
        inline_ok(&d).then_some(d)
    }

    /// The `Sub` `lname` when it can be compiled into a loop.
    fn sub_inlinable(&self, lname: &str) -> Option<std::rc::Rc<ProcDecl>> {
        let d = self.decls.get(*self.index.get(lname)?)?.clone();
        (d.kind == ProcKind::Sub && sub_ok(&d)).then_some(d)
    }
}

/// The type compiled code keeps for one of a loop's variables, from how it was
/// declared when the loop starts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Declared `As Long`: what is assigned to it is rounded to a `Long`.
    DeclLong,
    /// Declared `As Double`: what is assigned to it becomes a `Double`.
    DeclDouble,
    /// Declared `As Integer`: what is assigned to it is cut to 16 bits.
    DeclInteger,
    /// Declared `As Short`: what is assigned to it wraps to its low 16 bits.
    DeclShort,
    /// Declared `As Single`: what is assigned to it is rounded to 32-bit float.
    DeclSingle,
    /// Declared `As Currency`: held as a whole number of ten-thousandths.
    DeclCurrency,
    /// Declared `As Date`: a plain `f64`, in the range VB allows.
    DeclDate,
    /// Declared `As Byte`: a `Long` that must stay within 0 to 255.
    DeclByte,
    /// Not declared, holding a value of the given type tag (`native::TAG_*`) when
    /// the loop starts: it takes the type of whatever is assigned to it. Compiled
    /// code works out whether that type can change; when it cannot, the variable
    /// is as fast as a declared one.
    Free(i64),
}

/// What a compiled loop is for: the variables' kinds, and for a root `For` loop
/// whether its bounds are whole numbers (the counter is then a `Long`).
#[cfg(feature = "jit")]
type CompileKey = (Vec<Kind>, Option<bool>, Vec<String>);

/// A `For` loop is compiled when it will run at least this many times...
#[cfg(feature = "jit")]
const MIN_TRIPS: f64 = 1000.0;
/// ...or, as any loop is, once it has been entered this many times (a `For`
/// loop then needs at least `MIN_ENTRY_TRIPS` passes to be worth the call).
#[cfg(feature = "jit")]
const MIN_ENTRIES: u32 = 16;
#[cfg(feature = "jit")]
const MIN_ENTRY_TRIPS: f64 = 16.0;
/// A `While` or `Do` loop still running after this many passes is taken over by
/// compiled code from where it is.
#[cfg(feature = "jit")]
pub(crate) const JIT_AFTER: u64 = 1000;
/// How many loop passes a compiled run makes before it pauses (or, inside a
/// nested loop, gives up) so the interpreter can look at breakpoints.
#[cfg(feature = "jit")]
const BUDGET: i64 = 1 << 26;
/// A loop given up this many times (a `Long` overflow, a zero divisor...) is
/// left to the interpreter from then on.
#[cfg(feature = "jit")]
const MAX_REFUSALS: u32 = 4;

/// Whether the JIT starts on: it does, unless the environment variable
/// `OXBASIC_JIT` is `0`.
#[cfg(feature = "jit")]
pub(crate) fn env_enabled() -> bool {
    std::env::var("OXBASIC_JIT").map_or(true, |v| v != "0")
}

/// What the JIT did with a loop at the top of a pass.
#[cfg(feature = "jit")]
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum JitOutcome {
    /// Nothing: the interpreter runs this pass (the loop is not hot yet, is
    /// outside the subset, has variables of other types, a breakpoint or step
    /// wants the interpreter, or a compiled run could not give its answer).
    No,
    /// Compiled code ran the loop to its end; its variables are updated.
    Done,
    /// Compiled code ran for a long time and stopped at the top of a pass so
    /// the interpreter can look at breakpoints; the variables are updated (and,
    /// for a `For` loop, this is its next counter value). The interpreter runs
    /// one pass and asks again.
    Paused(Option<f64>),
}

/// What the interpreter keeps about one loop statement.
#[cfg(feature = "jit")]
#[derive(Default)]
pub(crate) struct LoopEntry {
    /// It is outside the subset, or has been given up: never tried again.
    never: bool,
    /// Its shape has been checked.
    checked: bool,
    /// How many times it has been entered, and how many runs were refused.
    entries: u32,
    refusals: u32,
    /// Its variables, lower case, in the order compiled code takes them.
    names: std::rc::Rc<[String]>,
    /// The controls it draws on (`PSet`), as the program names them.
    psets: std::rc::Rc<[String]>,
    /// Whether the loop buffers numeric Print lines.
    prints: bool,
    /// The globals a called `Sub` reads or writes: the loop must not have a
    /// local of any of these names in the frame it runs in.
    sub_globals: std::rc::Rc<[String]>,
    /// Compiled code for each set of variable kinds it has met, statically typed
    /// (`false`) or with run-time types (`true`); `None`: not compilable that way.
    compiled: Vec<(CompileKey, bool, Option<std::rc::Rc<native::Compiled>>)>,
}

/// A loop's variables as read from the frame before a compiled run.
#[cfg(feature = "jit")]
struct Prepared {
    kinds: Vec<Kind>,
    /// Each value as a number (a `Boolean` is 1 or 0), and its type tag
    /// (`native::TAG_*`). A root `For` loop adds its own counter, end and step
    /// to `nums`, and whether its counter is a `Long` to `tags`.
    nums: Vec<f64>,
    tags: Vec<i64>,
    /// Each variable's cell (`None`: a `For` counter that does not exist yet).
    cells: Vec<Option<std::rc::Rc<std::cell::RefCell<crate::Variant>>>>,
    /// The cell of each array the loop uses, which must hold a `Long` array when
    /// the loop starts. Compiled code reads and writes its elements through the
    /// interpreter's storage, and refuses the run if the array is replaced.
    arrays: Vec<std::rc::Rc<std::cell::RefCell<crate::Variant>>>,
    /// The names of those arrays, in the order of `arrays`.
    array_names: Vec<String>,
    /// The element tag of each array (`TAG_*`), in the order of `arrays`.
    array_tags: Vec<i64>,
}

#[cfg(feature = "jit")]
impl crate::Interpreter<'_> {
    /// Whether compiled code may run now: the JIT is on and no statement of the
    /// loop could stop for the debugger. A breakpoint stops the program at its
    /// line, so with any set the interpreter runs; a pending step stops it at
    /// the next statement of depth `d` or less, and a loop's statements are at
    /// the current depth, so a step pending for a shallower depth (the IDE's
    /// "break on start", which the first top-level statement normally clears)
    /// does not reach them. A breakpoint added while a compiled loop runs takes
    /// effect after it.
    fn jit_allowed(&self) -> bool {
        let breakpoints_set = self
            .breakpoints
            .as_ref()
            .is_some_and(|b| b.lock().map_or(true, |b| !b.is_empty()));
        let step_reaches_here = self.step_depth.is_some_and(|d| self.depth <= d);
        self.jit_on && !breakpoints_set && !step_reaches_here
    }

    /// Note one look at loop `s`; its variables, or `None` when it is outside
    /// the subset or has been given up. `entry` counts it as entered.
    fn jit_entry(&mut self, s: &Stmt, entry: bool) -> Option<(std::rc::Rc<[String]>, u32)> {
        // A statement is known by its address. Loop statements live in the
        // program's procedures or in the main body cloned once per run (the
        // cache is emptied there), so an address is not reused while cached.
        let key = s as *const Stmt as usize;
        if !self.jit_cache.get(&key).is_some_and(|e| e.checked) {
            let shape = {
                let touched = crate::jit_writes::may_touch_globals(&self.decls);
                let procs = Procs {
                    decls: &self.decls,
                    index: &self.proc_index,
                    touched: &touched,
                };
                loop_shape(s, procs)
            };
            let e = self.jit_cache.entry(key).or_default();
            e.checked = true;
            match shape {
                Some((names, psets, prints, sub_globals)) => {
                    e.sub_globals = sub_globals.into();
                    e.names = names.into();
                    e.psets = psets.into();
                    e.prints = prints;
                }
                None => e.never = true,
            }
        }
        let e = self.jit_cache.get_mut(&key)?;
        if e.never {
            return None;
        }
        if entry {
            e.entries = e.entries.saturating_add(1);
        }
        Some((e.names.clone(), e.entries))
    }

    /// Read the variables `names` of loop `s` from frame `f`, as compiled code
    /// takes them; `None` when one cannot be compiled (it does not exist, is a
    /// constant or the function's result, has another type, or shares its cell
    /// with another of them, as a `ByRef` argument passed twice does).
    fn jit_prepare(&self, s: &Stmt, names: &[String], f: &crate::Frame) -> Option<Prepared> {
        use crate::Variant;
        let counter = match s {
            Stmt::For { var, .. } => Some(var.to_lowercase()),
            _ => None,
        };
        let mut p = Prepared {
            kinds: Vec::new(),
            nums: Vec::new(),
            tags: Vec::new(),
            cells: Vec::new(),
            arrays: Vec::new(),
            array_names: Vec::new(),
            array_tags: Vec::new(),
        };
        for n in names {
            if f.ret_name.as_deref() == Some(n.as_str()) || self.constants.contains_key(n.as_str())
            {
                return None;
            }
            let Some(rc) = self.lookup_ref(f, n) else {
                // a new counter: the loop makes it, as a Long or a Double
                if counter.as_deref() != Some(n.as_str())
                    || self.option_explicit
                    || self.implicit_type(n).is_some()
                    || self.is_host_object(n, f)
                {
                    return None;
                }
                p.kinds.push(Kind::Free(native::TAG_UNSET));
                p.nums.push(0.0);
                p.tags.push(native::TAG_UNSET);
                p.cells.push(None);
                continue;
            };
            let declared = self.declared_type_ref(f, n);
            let free = declared.is_none_or(|t| t.eq_ignore_ascii_case("variant"));
            let (kind, num, tag) = match (&*rc.borrow(), free) {
                (Variant::Long(x), true) => (
                    Kind::Free(native::TAG_LONG),
                    long_to_f64(*x)?,
                    native::TAG_LONG,
                ),
                (Variant::Double(x), true) => {
                    (Kind::Free(native::TAG_DOUBLE), *x, native::TAG_DOUBLE)
                }
                (Variant::Integer(x), true) => (
                    Kind::Free(native::TAG_INTEGER),
                    f64::from(*x),
                    native::TAG_INTEGER,
                ),
                (Variant::Single(x), true) => (
                    Kind::Free(native::TAG_SINGLE),
                    f64::from(*x),
                    native::TAG_SINGLE,
                ),
                (Variant::Currency(x), true) => {
                    (Kind::Free(native::TAG_CURRENCY), *x, native::TAG_CURRENCY)
                }
                (Variant::Date(x), true) => (Kind::Free(native::TAG_DATE), *x, native::TAG_DATE),
                (Variant::Boolean(b), true) => (
                    Kind::Free(native::TAG_BOOL),
                    if *b { 1.0 } else { 0.0 },
                    native::TAG_BOOL,
                ),
                // a `Byte` is a `Long` held within 0 to 255
                (Variant::Long(x), false)
                    if declared.is_some_and(|t| t.eq_ignore_ascii_case("byte")) =>
                {
                    (Kind::DeclByte, long_to_f64(*x)?, native::TAG_LONG)
                }
                (Variant::Long(x), false)
                    if declared.is_some_and(|t| t.eq_ignore_ascii_case("long")) =>
                {
                    (Kind::DeclLong, long_to_f64(*x)?, native::TAG_LONG)
                }
                (Variant::Currency(x), false)
                    if declared.is_some_and(|t| t.eq_ignore_ascii_case("currency")) =>
                {
                    (Kind::DeclCurrency, *x, native::TAG_CURRENCY)
                }
                (Variant::Date(x), false)
                    if declared.is_some_and(|t| t.eq_ignore_ascii_case("date")) =>
                {
                    (Kind::DeclDate, *x, native::TAG_DATE)
                }
                (Variant::Integer(x), false)
                    if declared.is_some_and(|t| t.eq_ignore_ascii_case("integer")) =>
                {
                    (Kind::DeclInteger, f64::from(*x), native::TAG_INTEGER)
                }
                (Variant::Short(x), false)
                    if declared.is_some_and(|t| t.eq_ignore_ascii_case("short")) =>
                {
                    (Kind::DeclShort, f64::from(*x), native::TAG_SHORT)
                }
                (Variant::Single(x), false)
                    if declared.is_some_and(|t| t.eq_ignore_ascii_case("single")) =>
                {
                    (Kind::DeclSingle, f64::from(*x), native::TAG_SINGLE)
                }
                (Variant::Double(x), false)
                    if declared.is_some_and(|t| t.eq_ignore_ascii_case("double")) =>
                {
                    (Kind::DeclDouble, *x, native::TAG_DOUBLE)
                }
                _ => return None,
            };
            if p.cells.iter().flatten().any(|c| std::rc::Rc::ptr_eq(c, rc)) {
                return None;
            }
            p.kinds.push(kind);
            p.nums.push(num);
            p.tags.push(tag);
            p.cells.push(Some(rc.clone()));
        }
        // the arrays the loop uses: each must be a `Long` array when the loop
        // starts, or the loop is refused (compiled code handles only `Long`
        // elements for now). A call to a name that is not a procedure or `RGB`
        // is an array reference: it must be one of these arrays.
        let u = Used::of(std::slice::from_ref(s));
        let mut arrays_used: Vec<String> = names.to_vec();
        for c in &u.calls {
            if !self.proc_index.contains_key(c.as_str()) && c != "rgb" && !arrays_used.contains(c) {
                arrays_used.push(c.clone());
            }
        }
        for n in &arrays_used {
            let Some(rc) = self.lookup_ref(f, n) else {
                continue;
            };
            // a scalar is not an array: only real arrays are checked here
            let elements = match &*rc.borrow() {
                Variant::Array(arr) => arr.borrow().data.clone(),
                _ => continue,
            };
            // the declared element type must be a numeric type with a `Variant`
            // form, and every element must hold exactly that type
            let Some(tag) = self
                .declared_type_ref(f, n)
                .and_then(|t| array_element_tag(&t))
            else {
                return None;
            };
            if !elements.iter().all(|v| variant_tag(v) == Some(tag)) {
                return None;
            }
            p.arrays.push(rc.clone());
            p.array_names.push(n.clone());
            p.array_tags.push(tag);
        }
        Some(p)
    }

    /// Ask the JIT about loop statement `s` at the top of a pass. `entry` is the
    /// pass that enters it; `min_entries` how many entries it needs before it is
    /// worth compiling; `for_state` a root `For` loop's next counter value, end,
    /// step and whether its bounds were whole numbers.
    pub(crate) fn jit_loop(
        &mut self,
        s: &Stmt,
        f: &mut crate::Frame,
        entry: bool,
        min_entries: u32,
        for_state: Option<(f64, f64, f64, bool)>,
    ) -> crate::ExecResult<JitOutcome> {
        use crate::Variant;
        if !self.jit_allowed() {
            return Ok(JitOutcome::No);
        }
        let Some((names, entries)) = self.jit_entry(s, entry) else {
            return Ok(JitOutcome::No);
        };
        if entries < min_entries {
            return Ok(JitOutcome::No);
        }
        let key = s as *const Stmt as usize;
        let sub_globals = self
            .jit_cache
            .get(&(s as *const Stmt as usize))
            .map(|e| e.sub_globals.clone())
            .unwrap_or_else(|| Vec::new().into());
        if sub_globals
            .iter()
            .any(|g| f.locals.contains_key(g.as_str()))
        {
            self.jit_refused(s as *const Stmt as usize, false);
            return Ok(JitOutcome::No);
        }
        let Some(p) = self.jit_prepare(s, &names, f) else {
            self.jit_refused(key, false);
            return Ok(JitOutcome::No);
        };
        // the controls drawn on: each must be a host object and no variable
        let (psets, prints) = self
            .jit_cache
            .get(&key)
            .map(|e| (e.psets.clone(), e.prints))
            .unwrap_or_else(|| (Vec::new().into(), false));
        let mut targets = Vec::with_capacity(psets.len());
        for t in psets.iter() {
            if !self.is_host_object(t, f) {
                self.jit_refused(key, false);
                return Ok(JitOutcome::No);
            }
            targets.push(crate::ObjectRef {
                name: t.clone(),
                index: None,
            });
        }
        let ckey: CompileKey = (
            p.kinds.clone(),
            for_state.map(|s| s.3),
            p.array_names.clone(),
        );
        let mut nums = p.nums.clone();
        let mut tags = p.tags.clone();
        if let Some((i, end, step, integral)) = for_state {
            nums.extend([i, end, step]);
            tags.push(i64::from(integral));
        }
        let objects = self.objects.clone();
        let array_cells = p.arrays.clone();
        let array_tags = p.array_tags.clone();
        // the statically typed compile first; a run it refuses leaves everything
        // as it was, so the compile with run-time types gets the same start
        let mut status = native::ST_REFUSED;
        let mut ran = false;
        let mut drew_error = None;
        let mut print_output = String::new();
        let mut print_overflow = false;
        let mut array_writes: Vec<(usize, usize, f64)> = Vec::new();
        for dynamic in [false, true] {
            let compiled = {
                let touched = crate::jit_writes::may_touch_globals(&self.decls);
                let procs = Procs {
                    decls: &self.decls,
                    index: &self.proc_index,
                    touched: &touched,
                };
                let Some(e) = self.jit_cache.get_mut(&key) else {
                    return Ok(JitOutcome::No);
                };
                match e
                    .compiled
                    .iter()
                    .find(|(k, d, _)| *k == ckey && *d == dynamic)
                {
                    Some((_, _, c)) => c.clone(),
                    None => {
                        let c = native::compile(
                            s, &names, &ckey.0, ckey.1, dynamic, procs, &psets, prints, &ckey.2,
                        )
                        .map(std::rc::Rc::new);
                        e.compiled.push((ckey.clone(), dynamic, c.clone()));
                        c
                    }
                }
            };
            let Some(compiled) = compiled else {
                // not typeable this way: the other way is tried
                continue;
            };
            let (mut n2, mut t2) = (nums.clone(), tags.clone());
            let mut draw = native::DrawCtx {
                host: objects.as_deref(),
                targets: targets.clone(),
                error: None,
                print_output: String::new(),
                print_overflow: false,
                arrays: native::ArrayCtx {
                    arrays: p.arrays.clone(),
                    tags: p.array_tags.clone(),
                    writes: Vec::new(),
                },
            };
            status = compiled.run(&mut n2, &mut t2, BUDGET, &mut draw);
            ran = true;
            if status == native::ST_REFUSED && compiled.is_static() {
                continue;
            }
            drew_error = draw.error;
            print_output = draw.print_output;
            print_overflow = draw.print_overflow;
            array_writes = std::mem::take(&mut draw.arrays.writes);
            nums = n2;
            tags = t2;
            break;
        }
        let _ = drew_error;
        if !ran || (status != native::ST_DONE && status != native::ST_PAUSED) {
            self.jit_refused(key, status == native::ST_ABANDONED || print_overflow);
            return Ok(JitOutcome::No);
        }
        self.jit_runs += 1;
        for (idx, n) in names.iter().enumerate() {
            let v = match tags[idx] {
                native::TAG_LONG => Variant::Long(nums[idx] as i64),
                native::TAG_DOUBLE => Variant::Double(nums[idx]),
                native::TAG_INTEGER => Variant::Integer(nums[idx] as i32),
                native::TAG_SHORT => Variant::Short(nums[idx] as i16),
                native::TAG_SINGLE => Variant::Single(nums[idx] as f32),
                native::TAG_CURRENCY => Variant::Currency(nums[idx]),
                native::TAG_DATE => Variant::Date(nums[idx]),
                native::TAG_BOOL => Variant::Boolean(nums[idx] != 0.0),
                // a variable the loop would have made but never assigned
                _ => continue,
            };
            match &p.cells[idx] {
                Some(rc) => *rc.borrow_mut() = v,
                None => self.set_var(f, n, v)?,
            }
        }
        if prints && !print_output.is_empty() {
            self.out.write(&print_output);
        }
        // the logged array writes, applied in order now that the run succeeded
        // (a refused run returns above, so its arrays are left as they were)
        for (slot, at, value) in array_writes {
            if let Some(rc) = array_cells.get(slot) {
                if let Variant::Array(arr) = &*rc.borrow() {
                    let mut arr = arr.borrow_mut();
                    if let Some(elem) = arr.data.get_mut(at) {
                        *elem = element_variant(value, array_tags[slot]);
                    }
                }
            }
        }
        Ok(if status == native::ST_DONE {
            JitOutcome::Done
        } else {
            JitOutcome::Paused(for_state.map(|_| nums[names.len()]))
        })
    }

    /// A compiled run of loop `key` was refused (or could not start); after a
    /// few, or one that was abandoned, the loop is left to the interpreter.
    fn jit_refused(&mut self, key: usize, give_up: bool) {
        if let Some(e) = self.jit_cache.get_mut(&key) {
            e.refusals += 1;
            if give_up || e.refusals >= MAX_REFUSALS {
                e.never = true;
                e.compiled.clear();
            }
        }
    }

    /// `jit_loop` for a `For` loop at the top of a pass with counter value `i`:
    /// worth trying at its entry when it has many passes left, or few but is
    /// entered often (an inner loop), and on later passes when the JIT asks.
    pub(crate) fn jit_for(
        &mut self,
        s: &Stmt,
        f: &mut crate::Frame,
        entry: bool,
        (i, end, step, integral): (f64, f64, f64, bool),
    ) -> crate::ExecResult<JitOutcome> {
        let left = ((end - i) / step).floor() + 1.0;
        let min_entries = if left >= MIN_TRIPS && !left.is_nan() {
            0
        } else if left >= MIN_ENTRY_TRIPS {
            if entry {
                MIN_ENTRIES
            } else {
                0
            }
        } else {
            return Ok(JitOutcome::No);
        };
        self.jit_loop(s, f, entry, min_entries, Some((i, end, step, integral)))
    }

    /// `jit_loop` for a `While` or `Do` loop at the top of a pass: at its entry
    /// once it has been entered often, and on later passes when the JIT asks.
    pub(crate) fn jit_while(
        &mut self,
        s: &Stmt,
        f: &mut crate::Frame,
        entry: bool,
    ) -> crate::ExecResult<JitOutcome> {
        self.jit_loop(s, f, entry, if entry { MIN_ENTRIES } else { 0 }, None)
    }
}

/// The JIT's code generator. A compiled loop is a function
/// `fn(nums: *mut f64, tags: *mut i64, budget: i64) -> i64`: it reads each
/// variable's value from `nums` (as a number) and its type from `tags`, runs
/// the loop, writes them back, and returns `ST_DONE`, `ST_PAUSED` (it stopped at
/// the top of a pass of the root loop after `budget` passes), `ST_REFUSED` (it
/// met something it cannot be sure matches the interpreter; `nums` and `tags`
/// are then not to be used) or `ST_ABANDONED` (a nested loop ran past
/// `budget` passes).
///
/// Every value is a `f64` paired with a type tag known at compile time (a
/// declared variable, a literal, most operators) or carried at run time (an
/// undeclared variable, which takes the type of what is assigned to it). A
/// `Long` is held as a whole-number `f64`, exact for every 32-bit value, and
/// arithmetic on two of them is done in `f64` and checked to be a whole number
/// in range (the interpreter's rule for keeping a `Long`); integer `\` and `Mod`
/// work on `i64`.
#[cfg(feature = "jit")]
mod native {
    use super::*;
    use crate::Variant;
    use crate::{DATE_MAX, DATE_MIN};
    use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
    use cranelift_codegen::ir::{types, AbiParam, InstBuilder, MemFlagsData, Value};
    use cranelift_codegen::settings::{self, Configurable};
    use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
    use cranelift_jit::{JITBuilder, JITModule};
    use cranelift_module::{default_libcall_names, FuncId, Linkage, Module};

    /// The type tags. Bit 0 is set for a floating-point type (`Double`,
    /// `Single`), so `tag & 1` tells whole numbers from the rest.
    pub const TAG_LONG: i64 = 0;
    pub const TAG_DOUBLE: i64 = 1;
    pub const TAG_BOOL: i64 = 2;
    pub const TAG_INTEGER: i64 = 4;
    /// A `Short` (16-bit whole number): an integer tag, bit 0 clear.
    pub const TAG_SHORT: i64 = 3;
    pub const TAG_SINGLE: i64 = 5;
    /// A `For` counter the loop has not made yet.
    pub const TAG_UNSET: i64 = 6;
    pub const TAG_CURRENCY: i64 = 7;
    pub const TAG_DATE: i64 = 9;

    pub const ST_DONE: i64 = 0;
    pub const ST_PAUSED: i64 = 1;
    pub const ST_REFUSED: i64 = 2;
    pub const ST_ABANDONED: i64 = 3;

    type LoopFn = unsafe extern "C" fn(*mut f64, *mut i64, i64, *mut DrawCtx) -> i64;

    /// A compiled loop, and the module that owns its code.
    pub struct Compiled {
        module: Option<JITModule>,
        func: FuncId,
        /// How many entries `nums` and `tags` have.
        n_nums: usize,
        n_tags: usize,
        /// Compiled with every undeclared variable's type fixed.
        statically_typed: bool,
    }

    impl Compiled {
        pub fn is_static(&self) -> bool {
            self.statically_typed
        }
    }

    impl Drop for Compiled {
        fn drop(&mut self) {
            if let Some(m) = self.module.take() {
                // SAFETY: the code is only reached through `run`, which takes
                // `&self`; once this is dropped nothing can call it.
                unsafe { m.free_memory() };
            }
        }
    }

    impl Compiled {
        /// Run the loop over `nums` and `tags` (see the module docs), drawing
        /// through `draw`; returns the `ST_*` status.
        pub fn run(
            &self,
            nums: &mut [f64],
            tags: &mut [i64],
            budget: i64,
            draw: &mut DrawCtx,
        ) -> i64 {
            if nums.len() != self.n_nums || tags.len() != self.n_tags {
                return ST_REFUSED;
            }
            let Some(m) = self.module.as_ref() else {
                return ST_REFUSED;
            };
            let code = m.get_finalized_function(self.func);
            // SAFETY: `code` was compiled with the signature of `LoopFn`; it reads
            // and writes `n_nums` values and `n_tags` tags through the pointers,
            // and only hands `draw` to `oxb_pset`, while `draw` is borrowed here.
            let f: LoopFn = unsafe { std::mem::transmute(code) };
            unsafe {
                f(
                    nums.as_mut_ptr(),
                    tags.as_mut_ptr(),
                    budget,
                    draw as *mut DrawCtx,
                )
            }
        }
    }

    /// A value's type: known when the code is compiled, or carried at run time
    /// (an `i64` holding a `TAG_*`).
    #[derive(Clone, Copy)]
    enum Tag {
        K(i64),
        V(Value),
    }

    /// A yes/no known when the code is compiled, or computed at run time (an `i8`).
    #[derive(Clone, Copy)]
    enum Flag {
        K(bool),
        V(Value),
    }

    /// A value: the number (`f64`; a `Long` is a whole number with no negative
    /// zero, a `Boolean` 1 or 0) and its type.
    #[derive(Clone, Copy)]
    struct Val {
        n: Value,
        t: Tag,
    }

    /// One of the loop's variables in compiled code.
    #[derive(Clone, Copy)]
    struct Slot {
        kind: Kind,
        num: Variable,
        /// Its type, for a variable that takes the type of what it is given.
        tag: Option<Variable>,
        /// In a statically typed compile, the type an undeclared variable keeps
        /// for the whole loop (an assignment of another type fails the compile).
        stat: Option<i64>,
    }

    struct Gen<'a, 'b> {
        b: &'a mut FunctionBuilder<'b>,
        vars: HashMap<String, Slot>,
        names: &'a [String],
        nums: Value,
        tags: Value,
        /// Where a run that cannot give the interpreter's answer goes, a nested
        /// loop that ran too long, and the root loop when it pauses.
        refuse: cranelift_codegen::ir::Block,
        abandon: cranelift_codegen::ir::Block,
        pause: cranelift_codegen::ir::Block,
        /// Passes left before the root loop pauses; a nested loop gives up at
        /// `floor`.
        budget: Variable,
        floor: Value,
        /// A root `For` loop's counter state, which a pause hands back.
        root_i: Option<Variable>,
        /// A statically typed compile: an undeclared variable keeps the type it
        /// has at entry, so values carry no run-time type; arithmetic whose result
        /// type would depend on the data (a `Long` sum that overflows, which the
        /// interpreter turns into a `Double`) is refused instead. A loop that
        /// cannot be typed this way is compiled again with run-time types.
        static_types: bool,
        /// For a root `For` loop, whether its bounds are whole numbers.
        root_integral: Option<bool>,
        /// The program's procedures, for calls compiled into the loop.
        procs: Procs<'a>,
        /// The functions being compiled into the loop, innermost last.
        inlining: Vec<Inl>,
        /// The controls the loop draws on, in the order of the run's draw table.
        psets: &'a [String],
        /// The arrays the loop reads and writes, by slot (empty until codegen uses them).
        arrays: &'a [String],
        /// The run's context (for drawing), and the drawing call.
        ctx: Value,
        draw_fn: Option<cranelift_codegen::ir::FuncRef>,
        print_fn: Option<cranelift_codegen::ir::FuncRef>,
        /// The array read and write helpers, when the loop uses arrays.
        get_fn: Option<cranelift_codegen::ir::FuncRef>,
        set_fn: Option<cranelift_codegen::ir::FuncRef>,
    }

    /// A function being compiled into the loop.
    struct Inl {
        name: String,
        /// Where its `Exit Function` goes.
        end: cranelift_codegen::ir::Block,
        /// Whether it is a `Sub` (no result, `Exit Sub` leaves it) rather than a
        /// `Function`.
        is_sub: bool,
        /// The type of what it assigns to its result: the same constant type on
        /// every assignment, or `mixed` (the result then carries its type).
        seen: Option<Tag>,
        mixed: bool,
    }

    impl Gen<'_, '_> {
        fn fconst(&mut self, x: f64) -> Value {
            self.b.ins().f64const(x)
        }

        fn tag_value(&mut self, t: Tag) -> Value {
            match t {
                Tag::K(k) => self.b.ins().iconst(types::I64, k),
                Tag::V(v) => v,
            }
        }

        fn tag_is(&mut self, t: Tag, k: i64, equal: bool) -> Flag {
            match t {
                Tag::K(x) => Flag::K((x == k) == equal),
                Tag::V(v) => {
                    let cc = if equal { IntCC::Equal } else { IntCC::NotEqual };
                    Flag::V(self.b.ins().icmp_imm_s(cc, v, k))
                }
            }
        }

        /// A `Long`, an `Integer` or a `Boolean`: what the interpreter calls
        /// integral (bit 0 of a tag is set for `Double` and `Single`).
        fn integral(&mut self, t: Tag) -> Flag {
            match t {
                Tag::K(x) => Flag::K(x & 1 == 0),
                Tag::V(v) => {
                    let bit = self.b.ins().band_imm_s(v, 1);
                    Flag::V(self.b.ins().icmp_imm_s(IntCC::Equal, bit, 0))
                }
            }
        }

        fn and(&mut self, a: Flag, b: Flag) -> Flag {
            match (a, b) {
                (Flag::K(false), _) | (_, Flag::K(false)) => Flag::K(false),
                (Flag::K(true), x) | (x, Flag::K(true)) => x,
                (Flag::V(x), Flag::V(y)) => Flag::V(self.b.ins().band(x, y)),
            }
        }

        fn flag_value(&mut self, f: Flag) -> Value {
            match f {
                Flag::K(x) => self.b.ins().iconst(types::I8, i64::from(x)),
                Flag::V(v) => v,
            }
        }

        fn sel_f(&mut self, f: Flag, a: Value, b: Value) -> Value {
            match f {
                Flag::K(true) => a,
                Flag::K(false) => b,
                Flag::V(c) => self.b.ins().select(c, a, b),
            }
        }

        fn sel_tag(&mut self, f: Flag, a: Tag, b: Tag) -> Tag {
            match (f, a, b) {
                (Flag::K(true), a, _) => a,
                (Flag::K(false), _, b) => b,
                (_, Tag::K(x), Tag::K(y)) if x == y => Tag::K(x),
                (Flag::V(c), a, b) => {
                    let (x, y) = (self.tag_value(a), self.tag_value(b));
                    Tag::V(self.b.ins().select(c, x, y))
                }
            }
        }

        /// Go to `refuse` when `f` holds.
        fn refuse_if(&mut self, f: Flag) {
            if matches!(f, Flag::K(false)) {
                return;
            }
            let c = self.flag_value(f);
            let cont = self.b.create_block();
            self.b.ins().brif(c, self.refuse, &[], cont, &[]);
            self.b.switch_to_block(cont);
        }

        /// `x` as the interpreter's `numeric` holds it: a negative zero is a `Long`
        /// 0, so it is made a positive zero. Anything else is unchanged, so one
        /// addition does what a conversion and a select did.
        fn canon(&mut self, x: Value) -> Value {
            let zero = self.fconst(0.0);
            self.b.ins().fadd(x, zero)
        }

        /// Rust's `f64::round`: halves away from zero.
        fn round_away(&mut self, x: Value) -> Value {
            let t = self.b.ins().trunc(x);
            let d = self.b.ins().fsub(x, t);
            let ad = self.b.ins().fabs(d);
            let half = self.fconst(0.5);
            let ge = self.b.ins().fcmp(FloatCC::GreaterThanOrEqual, ad, half);
            let one = self.fconst(1.0);
            let s1 = self.b.ins().fcopysign(one, x);
            let up = self.b.ins().fadd(t, s1);
            self.b.ins().select(ge, up, t)
        }

        /// The interpreter's `to_i64`: a `Double` or `Single` rounded, then saturated.
        fn to_i64(&mut self, v: Val) -> Value {
            let x = match v.t {
                Tag::K(t) if t & 1 == 0 => v.n,
                _ => self.round_away(v.n),
            };
            self.b.ins().fcvt_to_sint_sat(types::I64, x)
        }

        /// A `Long` result as the interpreter holds it. A `Long` is 64-bit now, so
        /// there is no 32-bit truncation to apply: the value is kept as it is.
        fn wrap32(&mut self, x: Value) -> Value {
            x
        }

        fn i2f(&mut self, x: Value) -> Value {
            self.b.ins().fcvt_from_sint(types::F64, x)
        }

        fn or(&mut self, a: Flag, b: Flag) -> Flag {
            match (a, b) {
                (Flag::K(true), _) | (_, Flag::K(true)) => Flag::K(true),
                (Flag::K(false), x) | (x, Flag::K(false)) => x,
                (Flag::V(x), Flag::V(y)) => Flag::V(self.b.ins().bor(x, y)),
            }
        }

        fn not(&mut self, f: Flag) -> Flag {
            match f {
                Flag::K(b) => Flag::K(!b),
                Flag::V(v) => Flag::V(self.b.ins().bxor_imm_s(v, 1)),
            }
        }

        fn sel_flag(&mut self, f: Flag, a: Flag, b: Flag) -> Flag {
            match f {
                Flag::K(true) => a,
                Flag::K(false) => b,
                Flag::V(c) => {
                    let (x, y) = (self.flag_value(a), self.flag_value(b));
                    Flag::V(self.b.ins().select(c, x, y))
                }
            }
        }

        fn fcmp(&mut self, cc: FloatCC, a: Value, b: Value) -> Flag {
            Flag::V(self.b.ins().fcmp(cc, a, b))
        }

        /// `x` is in the range a compiled `Long` holds exactly (within 2^53, the
        /// largest whole number an `f64` holds without rounding).
        fn in_long_range(&mut self, x: Value) -> Flag {
            let lo = self.fconst(-9007199254740992.0);
            let hi = self.fconst(9007199254740992.0);
            let a = self.fcmp(FloatCC::GreaterThanOrEqual, x, lo);
            let b = self.fcmp(FloatCC::LessThanOrEqual, x, hi);
            self.and(a, b)
        }

        /// The interpreter's `numeric`: a whole number within 2^53 in size
        /// is a `Long`, anything else a `Double`.
        fn numeric_is_long(&mut self, x: Value) -> Flag {
            let t = self.b.ins().trunc(x);
            let whole = self.fcmp(FloatCC::Equal, x, t);
            let ax = self.b.ins().fabs(x);
            let m = self.fconst(9007199254740992.0);
            let small = self.fcmp(FloatCC::LessThan, ax, m);
            self.and(whole, small)
        }

        /// `x` as a `Long` when `is_long` holds, else as a `Double`. The number is
        /// the same either way (a negative zero is a `Long` 0, a larger magnitude
        /// is itself), so only the type depends on `is_long`.
        fn long_or_double(&mut self, is_long: Flag, x: Value) -> Val {
            let n = match is_long {
                Flag::K(false) => x,
                _ => self.canon(x),
            };
            let t = self.sel_tag(is_long, Tag::K(TAG_LONG), Tag::K(TAG_DOUBLE));
            Val { n, t }
        }

        fn long_of_i64(&mut self, x: Value) -> Val {
            Val {
                n: self.i2f(x),
                t: Tag::K(TAG_LONG),
            }
        }

        fn bool_of(&mut self, c: Value) -> Val {
            let one = self.fconst(1.0);
            let zero = self.fconst(0.0);
            Val {
                n: self.b.ins().select(c, one, zero),
                t: Tag::K(TAG_BOOL),
            }
        }

        /// The interpreter's `to_bool` of `v`: not zero (a NaN is true).
        fn truthy(&mut self, v: Val) -> Value {
            let zero = self.fconst(0.0);
            self.b.ins().fcmp(FloatCC::NotEqual, v.n, zero)
        }

        fn binary(&mut self, op: BinaryOp, l: Val, r: Val) -> Option<Val> {
            use BinaryOp::*;
            let li = self.integral(l.t);
            let ri = self.integral(r.t);
            let both_int = self.and(li, ri);
            Some(match op {
                // two integral values: a Long while the exact result fits, else
                // a Double; otherwise the interpreter's `numeric`
                Add | Mul => {
                    let x = if op == Add {
                        self.b.ins().fadd(l.n, r.n)
                    } else {
                        self.b.ins().fmul(l.n, r.n)
                    };
                    // statically typed, two integral values: the sum or product is
                    // a `Long` while it fits, and a result that would be a
                    // `Double` is refused, so the type does not depend on the data
                    if self.static_types && matches!(both_int, Flag::K(true)) {
                        let fits = self.in_long_range(x);
                        let bad = self.not(fits);
                        self.refuse_if(bad);
                        let n = if op == Mul { self.canon(x) } else { x };
                        return Some(Val {
                            n,
                            t: Tag::K(TAG_LONG),
                        });
                    }
                    let fits = match both_int {
                        Flag::K(false) => Flag::K(false),
                        _ => self.in_long_range(x),
                    };
                    let num = match both_int {
                        Flag::K(true) => Flag::K(false),
                        _ => self.numeric_is_long(x),
                    };
                    let is_long = self.sel_flag(both_int, fits, num);
                    let plain = self.long_or_double(is_long, x);
                    if op == Add {
                        self.date_override(l, r, x, plain)
                    } else {
                        plain
                    }
                }
                // two integral values: the difference cut to 32 bits, as the
                // interpreter's `as i32` does; otherwise `numeric`
                Sub => {
                    let x = self.b.ins().fsub(l.n, r.n);
                    let wrapped = match both_int {
                        Flag::K(false) => None,
                        _ => {
                            let i = self.b.ins().fcvt_to_sint_sat(types::I64, x);
                            let w = self.wrap32(i);
                            Some(self.i2f(w))
                        }
                    };
                    let dbl = match both_int {
                        Flag::K(true) => None,
                        _ => {
                            let f = self.numeric_is_long(x);
                            Some(self.long_or_double(f, x))
                        }
                    };
                    let plain = match (wrapped, dbl) {
                        (Some(w), None) => Val {
                            n: w,
                            t: Tag::K(TAG_LONG),
                        },
                        (None, Some(d)) => d,
                        (Some(w), Some(d)) => {
                            let n = self.sel_f(both_int, w, d.n);
                            let t = self.sel_tag(both_int, Tag::K(TAG_LONG), d.t);
                            Val { n, t }
                        }
                        (None, None) => return None,
                    };
                    self.date_override(l, r, x, plain)
                }
                Div => {
                    let zero = self.fconst(0.0);
                    let z = self.fcmp(FloatCC::Equal, r.n, zero);
                    self.refuse_if(z);
                    Val {
                        n: self.b.ins().fdiv(l.n, r.n),
                        t: Tag::K(TAG_DOUBLE),
                    }
                }
                // on whole numbers (a Double rounded); a zero divisor is an
                // error, and i64::MIN by -1 would stop the interpreter
                IntDiv | Mod => {
                    let a = self.to_i64(l);
                    let d = self.to_i64(r);
                    let z = Flag::V(self.b.ins().icmp_imm_s(IntCC::Equal, d, 0));
                    let m1 = Flag::V(self.b.ins().icmp_imm_s(IntCC::Equal, d, -1));
                    let mn = Flag::V(self.b.ins().icmp_imm_s(IntCC::Equal, a, i64::MIN));
                    let ov = self.and(m1, mn);
                    let bad = self.or(z, ov);
                    self.refuse_if(bad);
                    let x = if op == IntDiv {
                        self.b.ins().sdiv(a, d)
                    } else {
                        self.b.ins().srem(a, d)
                    };
                    let w = self.wrap32(x);
                    self.long_of_i64(w)
                }
                Eq | Ne | Lt | Gt | Le | Ge => self.compare(op, l, r),
                // two Booleans: a Boolean; otherwise bitwise on whole numbers
                And | Or => {
                    let a = self.to_i64(l);
                    let d = self.to_i64(r);
                    let x = if op == And {
                        self.b.ins().band(a, d)
                    } else {
                        self.b.ins().bor(a, d)
                    };
                    let w = self.wrap32(x);
                    let lb = self.tag_is(l.t, TAG_BOOL, true);
                    let rb = self.tag_is(r.t, TAG_BOOL, true);
                    let both_bool = self.and(lb, rb);
                    let n = self.i2f(w);
                    Val {
                        n,
                        t: self.sel_tag(both_bool, Tag::K(TAG_BOOL), Tag::K(TAG_LONG)),
                    }
                }
                _ => return None,
            })
        }

        /// Whether the interpreter compares a value of this type by its general
        /// rule, where a NaN counts as equal: anything but a `Long` or `Double`,
        /// which have a fast path where a NaN is unequal to everything.
        fn general_cmp(&mut self, t: Tag) -> Flag {
            let not_long = self.tag_is(t, TAG_LONG, false);
            let not_double = self.tag_is(t, TAG_DOUBLE, false);
            self.and(not_long, not_double)
        }

        /// A `Date` plus or minus anything is a `Date` (the interpreter checks
        /// this before the numeric rules); `plain` is the result otherwise.
        fn date_override(&mut self, l: Val, r: Val, x: Value, plain: Val) -> Val {
            let ld = self.tag_is(l.t, TAG_DATE, true);
            let rd = self.tag_is(r.t, TAG_DATE, true);
            let any = self.or(ld, rd);
            let n = self.sel_f(any, x, plain.n);
            let t = self.sel_tag(any, Tag::K(TAG_DATE), plain.t);
            Val { n, t }
        }

        /// A comparison. Two numbers of the fast-path types compare as Rust's
        /// operators do; otherwise the interpreter's general rule applies.
        fn compare(&mut self, op: BinaryOp, l: Val, r: Val) -> Val {
            use BinaryOp::*;
            let (fast, general) = match op {
                Eq => (FloatCC::Equal, FloatCC::UnorderedOrEqual),
                Ne => (FloatCC::NotEqual, FloatCC::OrderedNotEqual),
                Lt => (FloatCC::LessThan, FloatCC::LessThan),
                Gt => (FloatCC::GreaterThan, FloatCC::GreaterThan),
                Le => (
                    FloatCC::LessThanOrEqual,
                    FloatCC::UnorderedOrLessThanOrEqual,
                ),
                _ => (
                    FloatCC::GreaterThanOrEqual,
                    FloatCC::UnorderedOrGreaterThanOrEqual,
                ),
            };
            let lg = self.general_cmp(l.t);
            let rg = self.general_cmp(r.t);
            let c = match self.or(lg, rg) {
                Flag::K(true) => self.b.ins().fcmp(general, l.n, r.n),
                Flag::K(false) => self.b.ins().fcmp(fast, l.n, r.n),
                Flag::V(sel) => {
                    let g = self.b.ins().fcmp(general, l.n, r.n);
                    let f = self.b.ins().fcmp(fast, l.n, r.n);
                    self.b.ins().select(sel, g, f)
                }
            };
            self.bool_of(c)
        }

        fn unary(&mut self, op: UnaryOp, v: Val) -> Val {
            match op {
                // a `Long` or `Integer` negated; its most negative value has no
                // twin of its type and widens (`Integer` to `Long`, `Long` to
                // `Double`), as the interpreter does. The float types, and a
                // Boolean (which becomes a Double), are sign-flipped.
                UnaryOp::Neg => {
                    // statically typed, a `Long` or `Integer`: its most negative
                    // value would widen, so it is refused and the type stays put
                    if self.static_types {
                        if let Tag::K(t) = v.t {
                            if t == TAG_LONG || t == TAG_INTEGER {
                                // the most negative Long is i64::MIN; a compiled
                                // Long is exact only to 2^53, so that is the bound
                                // (values beyond it are refused before this point)
                                let min = if t == TAG_LONG {
                                    -9007199254740992.0
                                } else {
                                    -2147483648.0
                                };
                                let m = self.fconst(min);
                                let at_min = self.fcmp(FloatCC::Equal, v.n, m);
                                self.refuse_if(at_min);
                                let zero = self.fconst(0.0);
                                let n = self.b.ins().fsub(zero, v.n);
                                return Val { n, t: Tag::K(t) };
                            }
                        }
                    }
                    let is_long = self.tag_is(v.t, TAG_LONG, true);
                    let is_int = self.tag_is(v.t, TAG_INTEGER, true);
                    let m_long = self.fconst(-9007199254740992.0);
                    let m_int = self.fconst(-2147483648.0);
                    let l_at_min = self.fcmp(FloatCC::Equal, v.n, m_long);
                    let i_at_min = self.fcmp(FloatCC::Equal, v.n, m_int);
                    let long_min = self.and(is_long, l_at_min);
                    let int_min = self.and(is_int, i_at_min);
                    let whole = self.or(is_long, is_int);
                    let zero = self.fconst(0.0);
                    let as_whole = self.b.ins().fsub(zero, v.n);
                    let flipped = self.b.ins().fneg(v.n);
                    let n = self.sel_f(whole, as_whole, flipped);
                    let is_bool = self.tag_is(v.t, TAG_BOOL, true);
                    // the type: a Boolean or a Long at its minimum is a Double, an
                    // Integer at its minimum a Long, anything else keeps its type
                    let t = self.sel_tag(is_bool, Tag::K(TAG_DOUBLE), v.t);
                    // negating a Date gives a Double (the interpreter's catch-all)
                    let is_date = self.tag_is(v.t, TAG_DATE, true);
                    let t = self.sel_tag(is_date, Tag::K(TAG_DOUBLE), t);
                    let t = self.sel_tag(int_min, Tag::K(TAG_LONG), t);
                    let t = self.sel_tag(long_min, Tag::K(TAG_DOUBLE), t);
                    Val { n, t }
                }
                // a Boolean's opposite; otherwise the bits of the whole number
                UnaryOp::Not => {
                    let is_bool = self.tag_is(v.t, TAG_BOOL, true);
                    let one = self.fconst(1.0);
                    let opposite = self.b.ins().fsub(one, v.n);
                    let i = self.to_i64(v);
                    let x = self.b.ins().bnot(i);
                    let w = self.wrap32(x);
                    let bits = self.i2f(w);
                    let n = self.sel_f(is_bool, opposite, bits);
                    Val {
                        n,
                        t: self.sel_tag(is_bool, Tag::K(TAG_BOOL), Tag::K(TAG_LONG)),
                    }
                }
            }
        }

        fn read(&mut self, name: &str) -> Option<Val> {
            let s = *self.vars.get(name)?;
            let n = self.b.use_var(s.num);
            let t = match (s.kind, s.tag) {
                (Kind::DeclLong, _) | (Kind::DeclByte, _) => Tag::K(TAG_LONG),
                (Kind::DeclDouble, _) => Tag::K(TAG_DOUBLE),
                (Kind::DeclInteger, _) => Tag::K(TAG_INTEGER),
                (Kind::DeclShort, _) => Tag::K(TAG_SHORT),
                (Kind::DeclSingle, _) => Tag::K(TAG_SINGLE),
                (Kind::DeclCurrency, _) => Tag::K(TAG_CURRENCY),
                (Kind::DeclDate, _) => Tag::K(TAG_DATE),
                (Kind::Free(_), Some(t)) => {
                    // a For counter the loop has not made yet is read as Empty
                    // by the interpreter: not something compiled code handles
                    let t = self.b.use_var(t);
                    let unset = Flag::V(self.b.ins().icmp_imm_s(IntCC::Equal, t, TAG_UNSET));
                    self.refuse_if(unset);
                    Tag::V(t)
                }
                // statically typed: the type is a constant
                (Kind::Free(_), None) => Tag::K(s.stat?),
            };
            Some(Val { n, t })
        }

        /// Store `v` in variable `name` as the interpreter's `set_var` does: a
        /// declared `Long` takes the value rounded and held in range, a declared
        /// `Double` the value as a number, an undeclared variable the value as it is.
        fn assign(&mut self, name: &str, v: Val) -> Option<()> {
            let s = *self.vars.get(name)?;
            self.assign_slot(s, v)
        }

        /// `assign` for a variable already looked up.
        fn assign_slot(&mut self, s: Slot, v: Val) -> Option<()> {
            match s.kind {
                Kind::DeclLong => {
                    let n = match v.t {
                        Tag::K(TAG_LONG) | Tag::K(TAG_BOOL) => v.n,
                        _ => {
                            let i = self.to_i64(v);
                            // a declared Long holds the full i64 range
                            let lo = self.b.ins().iconst(types::I64, i64::MIN);
                            let hi = self.b.ins().iconst(types::I64, i64::MAX);
                            let c = self.b.ins().smax(i, lo);
                            let c = self.b.ins().smin(c, hi);
                            self.i2f(c)
                        }
                    };
                    self.b.def_var(s.num, n);
                }
                // a `Byte` takes the value as a `Long` does, then must be 0 to 255
                Kind::DeclByte => {
                    let i = self.to_i64(v);
                    let lo = self.b.ins().iconst(types::I64, i64::from(i32::MIN));
                    let hi = self.b.ins().iconst(types::I64, i64::from(i32::MAX));
                    let c = self.b.ins().smax(i, lo);
                    let c = self.b.ins().smin(c, hi);
                    let high = self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThan, c, 255);
                    self.refuse_if(Flag::V(high));
                    let n = self.i2f(c);
                    self.b.def_var(s.num, n);
                }
                // a `Currency` is rounded to ten-thousandths; one past its range
                // is an overflow, which the interpreter reports
                Kind::DeclCurrency => {
                    let k = self.fconst(10_000.0);
                    let scaled = self.b.ins().fmul(v.n, k);
                    let r = self.round_away(scaled);
                    let lim = self.fconst(9_223_372_036_854_775_808.0);
                    let nlim = self.fconst(-9_223_372_036_854_775_808.0);
                    let hi = self.fcmp(FloatCC::GreaterThan, r, lim);
                    let lo = self.fcmp(FloatCC::LessThan, r, nlim);
                    // a NaN fails both comparisons: refuse it too
                    let ord = self.fcmp(FloatCC::Ordered, r, r);
                    let bad = self.or(hi, lo);
                    let ordv = self.flag_value(ord);
                    let nan = self.b.ins().bxor_imm_s(ordv, 1);
                    let bad = self.or(bad, Flag::V(nan));
                    self.refuse_if(bad);
                    let n = self.b.ins().fdiv(r, k);
                    self.b.def_var(s.num, n);
                }
                // a `Date` must be in VB's range of years 100 to 9999
                Kind::DeclDate => {
                    let lo = self.fconst(DATE_MIN);
                    let hi = self.fconst(DATE_MAX);
                    let ge = self.fcmp(FloatCC::GreaterThanOrEqual, v.n, lo);
                    let lt = self.fcmp(FloatCC::LessThan, v.n, hi);
                    let ok = self.and(ge, lt);
                    let okv = self.flag_value(ok);
                    let bad = self.b.ins().bxor_imm_s(okv, 1);
                    self.refuse_if(Flag::V(bad));
                    self.b.def_var(s.num, v.n);
                }
                Kind::DeclDouble => self.b.def_var(s.num, v.n),
                // `coerce_typed`: the rounded value cut to its low 16 bits
                Kind::DeclInteger => {
                    // a value that is already an Integer is in range: copy it
                    if let Tag::K(TAG_INTEGER) = v.t {
                        self.b.def_var(s.num, v.n);
                        return Some(());
                    }
                    let i = self.to_i64(v);
                    let lo = self.b.ins().iconst(types::I64, i64::from(i32::MIN));
                    let hi = self.b.ins().iconst(types::I64, i64::from(i32::MAX));
                    let c = self.b.ins().smax(i, lo);
                    let c = self.b.ins().smin(c, hi);
                    let n = self.i2f(c);
                    self.b.def_var(s.num, n);
                }
                // the value as a 32-bit float
                // `Short` wraps to its low 16 bits, as the interpreter's store does
                Kind::DeclShort => {
                    // a value that is already a Short is in range: copy it
                    if let Tag::K(TAG_SHORT) = v.t {
                        self.b.def_var(s.num, v.n);
                        return Some(());
                    }
                    let i = self.to_i64(v);
                    let n16 = self.b.ins().ireduce(types::I16, i);
                    let w = self.b.ins().sextend(types::I64, n16);
                    let n = self.i2f(w);
                    self.b.def_var(s.num, n);
                }
                Kind::DeclSingle => {
                    let f32v = self.b.ins().fdemote(types::F32, v.n);
                    let n = self.b.ins().fpromote(types::F64, f32v);
                    self.b.def_var(s.num, n);
                }
                Kind::Free(_) => {
                    // statically typed: the value must already have the variable's
                    // type, or this compile cannot be used (the run-time typed one is)
                    if let Some(st) = s.stat {
                        if !matches!(v.t, Tag::K(k) if k == st) {
                            return None;
                        }
                        self.b.def_var(s.num, v.n);
                    } else {
                        self.b.def_var(s.num, v.n);
                        let t = self.tag_value(v.t);
                        self.b.def_var(s.tag?, t);
                    }
                }
            }
            Some(())
        }

        fn expr(&mut self, e: &Expr) -> Option<Val> {
            Some(match e {
                Expr::Lit(Lit::Int(v)) => Val {
                    n: self.fconst(f64::from(*v)),
                    t: Tag::K(TAG_LONG),
                },
                Expr::Lit(Lit::Double(x)) => Val {
                    n: self.fconst(*x),
                    t: Tag::K(TAG_DOUBLE),
                },
                Expr::Lit(Lit::Bool(b)) => Val {
                    n: self.fconst(if *b { 1.0 } else { 0.0 }),
                    t: Tag::K(TAG_BOOL),
                },
                Expr::Var(n) => self.read(&n.to_lowercase())?,
                Expr::Unary { op, expr } => {
                    let v = self.expr(expr)?;
                    self.unary(*op, v)
                }
                Expr::Binary { op, lhs, rhs } => {
                    let l = self.expr(lhs)?;
                    let r = self.expr(rhs)?;
                    self.binary(*op, l, r)?
                }
                Expr::Call { name, args } => {
                    if self.arrays.iter().any(|a| a.eq_ignore_ascii_case(name)) {
                        let [index] = args.as_slice() else {
                            return None;
                        };
                        self.emit_array_get(name, index)?
                    } else {
                        self.call(name, args)?
                    }
                }
                _ => return None,
            })
        }

        /// The interpreter's `compare` (`values_eq`, `Case`): numbers as `f64`,
        /// a NaN counted as equal, which is the general rule every type follows
        /// when it is not taken by `binary_op`'s fast path.
        fn compare_general(&mut self, op: BinaryOp, l: Val, r: Val) -> Value {
            use BinaryOp::*;
            let cc = match op {
                Eq => FloatCC::UnorderedOrEqual,
                Ne => FloatCC::OrderedNotEqual,
                Lt => FloatCC::LessThan,
                Gt => FloatCC::GreaterThan,
                Le => FloatCC::UnorderedOrLessThanOrEqual,
                _ => FloatCC::UnorderedOrGreaterThanOrEqual,
            };
            self.b.ins().fcmp(cc, l.n, r.n)
        }

        /// `Select Case expr`: the subject is read once; each arm's items are
        /// tried in order, and the first arm that matches runs.
        fn emit_select(
            &mut self,
            expr: &Expr,
            arms: &[oxbasic_ast::CaseArm],
            else_body: &Option<Vec<Stmt>>,
        ) -> Option<()> {
            let subject = self.expr(expr)?;
            let join = self.b.create_block();
            for arm in arms {
                let body_b = self.b.create_block();
                let next_arm = self.b.create_block();
                for item in &arm.items {
                    let hit = match item {
                        CaseItem::Value(e) => {
                            let v = self.expr(e)?;
                            self.compare_general(BinaryOp::Eq, subject, v)
                        }
                        CaseItem::Is(op, e) => {
                            let v = self.expr(e)?;
                            self.compare_general(*op, subject, v)
                        }
                        CaseItem::Range(lo, hi) => {
                            let l = self.expr(lo)?;
                            let h = self.expr(hi)?;
                            let a = self.compare_general(BinaryOp::Ge, subject, l);
                            let b = self.compare_general(BinaryOp::Le, subject, h);
                            self.b.ins().band(a, b)
                        }
                    };
                    let next_item = self.b.create_block();
                    self.b.ins().brif(hit, body_b, &[], next_item, &[]);
                    self.b.switch_to_block(next_item);
                }
                self.b.ins().jump(next_arm, &[]);
                self.b.switch_to_block(body_b);
                self.block(&arm.body)?;
                self.b.ins().jump(join, &[]);
                self.b.switch_to_block(next_arm);
            }
            if let Some(eb) = else_body {
                self.block(eb)?;
            }
            self.b.ins().jump(join, &[]);
            self.b.switch_to_block(join);
            Some(())
        }

        /// `RGB(r, g, b)`: each part is a whole number from 0 to 255 (the
        /// interpreter rounds it first and raises error 5 outside the range),
        /// packed as `r + g*256 + b*65536`.
        fn emit_rgb(&mut self, args: &[Expr]) -> Option<Val> {
            if args.len() != 3 {
                return None;
            }
            let mut packed: Option<Value> = None;
            for (i, a) in args.iter().enumerate() {
                let v = self.expr(a)?;
                let n = self.to_i64(v);
                let big = self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThan, n, 255);
                self.refuse_if(Flag::V(big));
                let shifted = self.b.ins().ishl_imm_s(n, 8 * i as i64);
                packed = Some(match packed {
                    Some(p) => self.b.ins().bor(p, shifted),
                    None => shifted,
                });
            }
            Some(self.long_of_i64(packed?))
        }

        /// A call: `RGB`, or a user function compiled into the loop. Its
        /// parameters and locals are variables of its own (the loop's are hidden
        /// for the length of the call), its body is emitted here, and its result
        /// is the last value assigned to its name.
        fn call(&mut self, name: &str, args: &[Expr]) -> Option<Val> {
            let lname = name.to_lowercase();
            if !self.procs.is_proc(&lname) {
                return if lname == "rgb" {
                    self.emit_rgb(args)
                } else {
                    None
                };
            }
            let decl = self.procs.inlinable(&lname)?;
            // no recursion, and a bounded depth
            if self.inlining.len() >= MAX_INLINE || self.inlining.iter().any(|i| i.name == lname) {
                return None;
            }
            if args.len() != decl.params.len() {
                return None;
            }
            // the arguments are evaluated first, in the caller's scope
            let mut values = Vec::with_capacity(args.len());
            for a in args {
                values.push(self.expr(a)?);
            }
            let saved = std::mem::take(&mut self.vars);
            let result = self.emit_function(&decl, args, values, &saved);
            self.vars = saved;
            result
        }

        /// A fresh variable of the function being compiled in, starting at 0.
        fn local(&mut self, name: &str, kind: Kind) -> Slot {
            let num = self.b.declare_var(types::F64);
            let zero = self.fconst(0.0);
            self.b.def_var(num, zero);
            let s = Slot {
                kind,
                num,
                tag: None,
                stat: None,
            };
            self.vars.insert(name.to_string(), s);
            s
        }

        /// A variable holding `v` as it is, with `v`'s own type: a `ByRef`
        /// parameter given a variable, which takes the caller's value unconverted.
        fn shared(&mut self, name: &str, v: Val) -> Slot {
            let num = self.b.declare_var(types::F64);
            self.b.def_var(num, v.n);
            let s = match v.t {
                Tag::K(k) => Slot {
                    kind: Kind::Free(k),
                    num,
                    tag: None,
                    stat: Some(k),
                },
                Tag::V(t) => {
                    let tag = self.b.declare_var(types::I64);
                    self.b.def_var(tag, t);
                    Slot {
                        kind: Kind::Free(TAG_UNSET),
                        num,
                        tag: Some(tag),
                        stat: None,
                    }
                }
            };
            self.vars.insert(name.to_string(), s);
            s
        }

        /// Emit `decl`'s body for a call with `args`, which evaluated to `values`.
        fn emit_function(
            &mut self,
            decl: &ProcDecl,
            args: &[Expr],
            values: Vec<Val>,
            caller: &HashMap<String, Slot>,
        ) -> Option<Val> {
            let fname = decl.name.to_lowercase();
            // parameters, as the interpreter's `call_proc` binds them: a `ByRef`
            // one given a plain variable shares it (no conversion), any other is
            // the value converted to the parameter's type (`coerce_typed`)
            for ((p, a), v) in decl.params.iter().zip(args).zip(values) {
                let pname = p.name.to_lowercase();
                if p.by_ref && matches!(a, Expr::Var(_)) {
                    self.shared(&pname, v);
                } else {
                    let kind = p.ty.as_deref().and_then(kind_of_type)?;
                    let s = self.local(&pname, kind);
                    self.assign_slot(s, v)?;
                }
            }
            // locals: declared numeric types, starting at zero
            for d in decl.body.iter() {
                if let Stmt::Dim(ds) = d {
                    for v in ds {
                        let kind = v.ty.as_deref().and_then(kind_of_type)?;
                        self.local(&v.name.to_lowercase(), kind);
                    }
                }
            }
            // a `For` counter must be one of those
            let u = Used::of(&decl.body);
            if u.fors.iter().any(|n| !self.vars.contains_key(n)) {
                return None;
            }
            // a name that is neither a parameter, a local nor the result is a
            // global: it takes the caller loop's register for it, or is refused
            for n in u.reads.iter().chain(&u.writes).chain(&u.fors) {
                if !self.vars.contains_key(n) && *n != fname {
                    let s = *caller.get(n)?;
                    self.vars.insert(n.clone(), s);
                }
            }
            // and every global a callee reaches, at any depth: its own binding
            // is what the callee's inlined body reads
            if let Some(reach) = self.procs.touched.get(&fname) {
                for n in reach {
                    if !self.vars.contains_key(n) {
                        let s = *caller.get(n)?;
                        self.vars.insert(n.clone(), s);
                    }
                }
            }
            // the result takes the type of what is assigned to it
            let num = self.b.declare_var(types::F64);
            let zero = self.fconst(0.0);
            self.b.def_var(num, zero);
            let tag = self.b.declare_var(types::I64);
            let unset = self.b.ins().iconst(types::I64, TAG_UNSET);
            self.b.def_var(tag, unset);
            let slot = Slot {
                kind: Kind::Free(TAG_UNSET),
                num,
                tag: Some(tag),
                stat: None,
            };
            self.vars.insert(fname.clone(), slot);
            let end = self.b.create_block();
            self.inlining.push(Inl {
                name: fname,
                end,
                is_sub: false,
                seen: None,
                mixed: false,
            });
            let ok = decl
                .body
                .iter()
                .try_for_each(|s| self.stmt(s, false))
                .is_some();
            let inl = self.inlining.pop()?;
            if !ok {
                return None;
            }
            self.b.ins().jump(end, &[]);
            self.b.switch_to_block(end);
            let n = self.b.use_var(num);
            // one constant type on every assignment keeps the result's type known
            let t = match (inl.seen, inl.mixed) {
                (Some(Tag::K(k)), false) => Tag::K(k),
                _ => Tag::V(self.b.use_var(tag)),
            };
            Some(Val { n, t })
        }

        /// Emit `decl`'s body for a `Sub` call with `args`, which evaluated to
        /// `values`. Like `emit_function`, but with no result: the body falls
        /// through to a fresh end block. `sub_ok` has already refused any `Sub`
        /// that writes a non-local name, so nothing it does is visible outside it.
        #[allow(dead_code)]
        fn emit_sub(
            &mut self,
            decl: &ProcDecl,
            args: &[Expr],
            values: Vec<Val>,
            caller: &HashMap<String, Slot>,
        ) -> Option<()> {
            for ((p, a), v) in decl.params.iter().zip(args).zip(values) {
                let pname = p.name.to_lowercase();
                if p.by_ref && matches!(a, Expr::Var(_)) {
                    self.shared(&pname, v);
                } else {
                    let kind = p.ty.as_deref().and_then(kind_of_type)?;
                    let s = self.local(&pname, kind);
                    self.assign_slot(s, v)?;
                }
            }
            for d in decl.body.iter() {
                if let Stmt::Dim(ds) = d {
                    for v in ds {
                        let kind = v.ty.as_deref().and_then(kind_of_type)?;
                        self.local(&v.name.to_lowercase(), kind);
                    }
                }
            }
            let u = Used::of(&decl.body);
            if u.fors.iter().any(|n| !self.vars.contains_key(n)) {
                return None;
            }
            // a name that is neither a parameter nor a local is a global: it
            // takes the caller loop's register for it, or the `Sub` is refused
            for n in u.reads.iter().chain(&u.writes).chain(&u.fors) {
                if !self.vars.contains_key(n) {
                    let s = *caller.get(n)?;
                    self.vars.insert(n.clone(), s);
                }
            }
            let end = self.b.create_block();
            self.inlining.push(Inl {
                name: decl.name.to_lowercase(),
                end,
                is_sub: true,
                seen: None,
                mixed: false,
            });
            let ok = decl
                .body
                .iter()
                .try_for_each(|s| self.stmt(s, false))
                .is_some();
            let _inl = self.inlining.pop()?;
            if !ok {
                return None;
            }
            self.b.ins().jump(end, &[]);
            self.b.switch_to_block(end);
            Some(())
        }

        /// An element of a loop array: `name(index)` reads it through the run's
        /// helper. A refused read returns NaN, which is unordered with itself, so
        /// the run is refused and the interpreter reports the error.
        fn emit_array_get(&mut self, name: &str, index: &Expr) -> Option<Val> {
            let slot = self
                .arrays
                .iter()
                .position(|a| a.eq_ignore_ascii_case(name))?;
            let f = self.get_fn?;
            let iv = self.expr(index)?;
            let ii = self.to_i64(iv);
            let si = self.b.ins().iconst(types::I64, slot as i64);
            let ctx = self.ctx;
            let call = self.b.ins().call(f, &[ctx, si, ii]);
            let value = self.b.inst_results(call)[0];
            let refused = self.b.ins().fcmp(FloatCC::Unordered, value, value);
            self.refuse_if(Flag::V(refused));
            Some(Val {
                n: value,
                t: Tag::K(native::TAG_LONG),
            })
        }

        /// `name(index) = value` on a loop array: the write is logged by the
        /// helper; a refused write (a bad index) refuses the run.
        fn emit_array_set(&mut self, name: &str, index: &Expr, value: &Expr) -> Option<()> {
            let slot = self
                .arrays
                .iter()
                .position(|a| a.eq_ignore_ascii_case(name))?;
            let f = self.set_fn?;
            let iv = self.expr(index)?;
            let ii = self.to_i64(iv);
            let vv = self.expr(value)?;
            let si = self.b.ins().iconst(types::I64, slot as i64);
            let ctx = self.ctx;
            let call = self.b.ins().call(f, &[ctx, si, ii, vv.n]);
            let r = self.b.inst_results(call)[0];
            let bad = self.b.ins().icmp_imm_s(IntCC::NotEqual, r, 0);
            self.refuse_if(Flag::V(bad));
            Some(())
        }

        /// `target.PSet (x, y), colour`: the interpreter's `exec_graphics` works
        /// out the point (`as f32`) and colour (`to_i64`, then `as u32`) and hands
        /// them to the host; compiled code does the same through the run's draw
        /// call. A draw the host refuses makes the run refused, so the
        /// interpreter reports it.
        fn emit_pset(&mut self, target: &str, x: &Expr, y: &Expr, color: &Expr) -> Option<()> {
            let idx = self
                .psets
                .iter()
                .position(|p| p.eq_ignore_ascii_case(target))?;
            let f = self.draw_fn?;
            let xv = self.expr(x)?;
            let yv = self.expr(y)?;
            let cv = self.expr(color)?;
            let ci = self.to_i64(cv);
            let ti = self.b.ins().iconst(types::I64, idx as i64);
            let ctx = self.ctx;
            let call = self.b.ins().call(f, &[ctx, ti, xv.n, yv.n, ci]);
            let r = self.b.inst_results(call)[0];
            let bad = self.b.ins().icmp_imm_s(IntCC::NotEqual, r, 0);
            self.refuse_if(Flag::V(bad));
            Some(())
        }

        fn emit_print(&mut self, expr: &Expr) -> Option<()> {
            let f = self.print_fn?;
            let value = self.expr(expr)?;
            let tag = self.tag_value(value.t);
            let call = self.b.ins().call(f, &[self.ctx, value.n, tag]);
            let failed = self.b.inst_results(call)[0];
            let failed = Flag::V(self.b.ins().icmp_imm_s(IntCC::NotEqual, failed, 0));
            self.refuse_if(failed);
            Some(())
        }

        fn block(&mut self, body: &[Stmt]) -> Option<()> {
            body.iter().try_for_each(|s| self.stmt(s, false))
        }

        /// One pass of a loop: take one from the budget. The root loop pauses
        /// (at the top of the pass, which is where it is now) when the budget is
        /// spent; a nested loop gives up when it is far past it.
        fn tick(&mut self, root: bool) {
            let b = self.b.use_var(self.budget);
            let (target, out) = if root {
                (
                    self.pause,
                    self.b.ins().icmp_imm_s(IntCC::SignedLessThanOrEqual, b, 0),
                )
            } else {
                (
                    self.abandon,
                    self.b
                        .ins()
                        .icmp(IntCC::SignedLessThanOrEqual, b, self.floor),
                )
            };
            let cont = self.b.create_block();
            self.b.ins().brif(out, target, &[], cont, &[]);
            self.b.switch_to_block(cont);
            let nb = self.b.ins().iadd_imm_s(b, -1);
            self.b.def_var(self.budget, nb);
        }

        /// `While cond` (`until` false) or `Do Until cond` (`until` true): the
        /// test, then the body.
        fn emit_while(
            &mut self,
            cond: &Expr,
            until: bool,
            body: &[Stmt],
            root: bool,
        ) -> Option<()> {
            let head = self.b.create_block();
            let body_b = self.b.create_block();
            let exit = self.b.create_block();
            self.b.ins().jump(head, &[]);
            self.b.switch_to_block(head);
            let c = self.expr(cond)?;
            let t = self.truthy(c);
            if until {
                self.b.ins().brif(t, exit, &[], body_b, &[]);
            } else {
                self.b.ins().brif(t, body_b, &[], exit, &[]);
            }
            self.b.switch_to_block(body_b);
            self.tick(root);
            self.block(body)?;
            self.b.ins().jump(head, &[]);
            self.b.switch_to_block(exit);
            Some(())
        }

        /// `Do ... Loop While/Until cond`: the body, then the test.
        fn emit_do_loop(
            &mut self,
            cond: &Expr,
            until: bool,
            body: &[Stmt],
            root: bool,
        ) -> Option<()> {
            let head = self.b.create_block();
            let exit = self.b.create_block();
            self.b.ins().jump(head, &[]);
            self.b.switch_to_block(head);
            self.tick(root);
            self.block(body)?;
            let c = self.expr(cond)?;
            let t = self.truthy(c);
            if until {
                self.b.ins().brif(t, exit, &[], head, &[]);
            } else {
                self.b.ins().brif(t, head, &[], exit, &[]);
            }
            self.b.switch_to_block(exit);
            Some(())
        }

        /// A `For` loop from counter state `i` (a variable), end `e`, step `st`,
        /// with `integral` saying the counter is a `Long`: the interpreter's
        /// `For`, which tests `i` against `e`, sets the counter, runs the body
        /// and adds the step, all on `f64`.
        #[allow(clippy::too_many_arguments)]
        fn emit_for(
            &mut self,
            var: &str,
            i: Variable,
            e: Value,
            st: Value,
            integral: Flag,
            body: &[Stmt],
            root: bool,
        ) -> Option<()> {
            let head = self.b.create_block();
            let body_b = self.b.create_block();
            let exit = self.b.create_block();
            self.b.ins().jump(head, &[]);
            self.b.switch_to_block(head);
            let iv = self.b.use_var(i);
            let zero = self.fconst(0.0);
            let up = self.b.ins().fcmp(FloatCC::GreaterThanOrEqual, st, zero);
            let down = self.b.ins().fcmp(FloatCC::LessThan, st, zero);
            let le = self.b.ins().fcmp(FloatCC::LessThanOrEqual, iv, e);
            let ge = self.b.ins().fcmp(FloatCC::GreaterThanOrEqual, iv, e);
            let a = self.b.ins().band(up, le);
            let d = self.b.ins().band(down, ge);
            let go = self.b.ins().bor(a, d);
            self.b.ins().brif(go, body_b, &[], exit, &[]);
            self.b.switch_to_block(body_b);
            self.tick(root);
            // the counter: `i as i32` when the bounds are whole numbers, else `i`
            let iv = self.b.use_var(i);
            let n = match integral {
                Flag::K(false) => iv,
                _ => {
                    let w = self.b.ins().fcvt_to_sint_sat(types::I32, iv);
                    let w = self.b.ins().fcvt_from_sint(types::F64, w);
                    self.sel_f(integral, w, iv)
                }
            };
            let t = self.sel_tag(integral, Tag::K(TAG_LONG), Tag::K(TAG_DOUBLE));
            self.assign(var, Val { n, t })?;
            self.block(body)?;
            let iv = self.b.use_var(i);
            let next = self.b.ins().fadd(iv, st);
            self.b.def_var(i, next);
            self.b.ins().jump(head, &[]);
            self.b.switch_to_block(exit);
            Some(())
        }

        /// A `For` loop nested in the root loop: its bounds are read once.
        fn emit_nested_for(
            &mut self,
            var: &str,
            start: &Expr,
            end: &Expr,
            step: &Option<Expr>,
            body: &[Stmt],
        ) -> Option<()> {
            let s0 = self.expr(start)?;
            let e0 = self.expr(end)?;
            let st = match step {
                Some(x) => self.expr(x)?,
                None => Val {
                    n: self.fconst(1.0),
                    t: Tag::K(TAG_LONG),
                },
            };
            let zero = self.fconst(0.0);
            let z = self.fcmp(FloatCC::Equal, st.n, zero);
            self.refuse_if(z);
            let a = self.integral(s0.t);
            let b = self.integral(e0.t);
            let c = self.integral(st.t);
            let ab = self.and(a, b);
            let integral = self.and(ab, c);
            let i = self.b.declare_var(types::F64);
            self.b.def_var(i, s0.n);
            self.emit_for(&var.to_lowercase(), i, e0.n, st.n, integral, body, false)
        }

        fn stmt(&mut self, s: &Stmt, root: bool) -> Option<()> {
            match s {
                Stmt::LineMarker(_) => Some(()),
                Stmt::Assign {
                    target: Expr::Call { name, args },
                    value,
                } if self.arrays.iter().any(|a| a.eq_ignore_ascii_case(name)) => {
                    let [index] = args.as_slice() else {
                        return None;
                    };
                    self.emit_array_set(name, index, value)
                }
                Stmt::Assign {
                    target: Expr::Var(n),
                    value,
                } => {
                    let v = self.expr(value)?;
                    let ln = n.to_lowercase();
                    // the result of a function being compiled in: note its type
                    if let Some(inl) = self.inlining.last_mut() {
                        if inl.name == ln {
                            match inl.seen {
                                None => inl.seen = Some(v.t),
                                Some(Tag::K(a)) if matches!(v.t, Tag::K(b) if a == b) => {}
                                _ => inl.mixed = true,
                            }
                        }
                    }
                    self.assign(&ln, v)
                }
                Stmt::If { arms, else_body } => {
                    let join = self.b.create_block();
                    for arm in arms {
                        let c = self.expr(&arm.cond)?;
                        let t = self.truthy(c);
                        let then_b = self.b.create_block();
                        let next = self.b.create_block();
                        self.b.ins().brif(t, then_b, &[], next, &[]);
                        self.b.switch_to_block(then_b);
                        self.block(&arm.body)?;
                        self.b.ins().jump(join, &[]);
                        self.b.switch_to_block(next);
                    }
                    if let Some(eb) = else_body {
                        self.block(eb)?;
                    }
                    self.b.ins().jump(join, &[]);
                    self.b.switch_to_block(join);
                    Some(())
                }
                Stmt::While { cond, body } => self.emit_while(cond, false, body, root),
                Stmt::DoWhile { cond, body, until } => self.emit_while(cond, *until, body, root),
                Stmt::DoLoop {
                    body,
                    cond: Some((c, until)),
                } => self.emit_do_loop(c, *until, body, root),
                Stmt::For {
                    var,
                    start,
                    end,
                    step,
                    body,
                } if !root => self.emit_nested_for(var, start, end, step, body),
                Stmt::Select {
                    expr,
                    arms,
                    else_body,
                } => self.emit_select(expr, arms, else_body),
                Stmt::Print { items, .. } if items.len() == 1 => self.emit_print(&items[0].expr),
                Stmt::Call {
                    target: Expr::Var(name),
                    args,
                    ..
                } => {
                    let lname = name.to_lowercase();
                    let decl = self.procs.sub_inlinable(&lname)?;
                    if self.inlining.len() >= MAX_INLINE
                        || self.inlining.iter().any(|i| i.name == lname)
                        || args.len() != decl.params.len()
                    {
                        return None;
                    }
                    let mut values = Vec::with_capacity(args.len());
                    for a in args {
                        values.push(self.expr(a)?);
                    }
                    let saved = std::mem::take(&mut self.vars);
                    let result = self.emit_sub(&decl, args, values, &saved);
                    self.vars = saved;
                    result
                }
                Stmt::Graphics {
                    target: Some(Expr::Var(t)),
                    shape: Graphic::PSet { at, color: Some(c) },
                } => self.emit_pset(t, &at.x, &at.y, c),
                // only inside a function compiled into the loop
                Stmt::Dim(_) if !self.inlining.is_empty() => Some(()),
                Stmt::Exit(ExitKind::Function) => {
                    let end = self.inlining.last()?.end;
                    self.b.ins().jump(end, &[]);
                    // code after it in this block is unreachable
                    let dead = self.b.create_block();
                    self.b.switch_to_block(dead);
                    Some(())
                }
                // `Exit Sub`: only inside a `Sub` compiled into the loop, where the
                // innermost procedure is that `Sub` (a `Function` refuses it)
                Stmt::Exit(ExitKind::Sub) => {
                    let inl = self.inlining.last()?;
                    if !inl.is_sub {
                        return None;
                    }
                    let end = inl.end;
                    self.b.ins().jump(end, &[]);
                    let dead = self.b.create_block();
                    self.b.switch_to_block(dead);
                    Some(())
                }
                _ => None,
            }
        }

        /// The root loop. A `For` loop has its counter state passed in (after
        /// the `n` variables); the others are statements like any other.
        fn root(&mut self, s: &Stmt, for_root: bool, n: usize) -> Option<()> {
            match s {
                Stmt::For { var, body, .. } if for_root => {
                    let i = self.b.declare_var(types::F64);
                    let at = |k: usize| (k * 8) as i32;
                    let x = self
                        .b
                        .ins()
                        .load(types::F64, MemFlagsData::new(), self.nums, at(n));
                    self.b.def_var(i, x);
                    let end =
                        self.b
                            .ins()
                            .load(types::F64, MemFlagsData::new(), self.nums, at(n + 1));
                    let step =
                        self.b
                            .ins()
                            .load(types::F64, MemFlagsData::new(), self.nums, at(n + 2));
                    let whole =
                        self.b
                            .ins()
                            .load(types::I64, MemFlagsData::new(), self.tags, at(n));
                    // statically typed, the bounds' kind is known: a constant
                    let integral = match (self.static_types, self.root_integral) {
                        (true, Some(k)) => Flag::K(k),
                        _ => Flag::V(self.b.ins().icmp_imm_s(IntCC::NotEqual, whole, 0)),
                    };
                    self.root_i = Some(i);
                    self.emit_for(&var.to_lowercase(), i, end, step, integral, body, true)
                }
                other => self.stmt(other, true),
            }
        }

        /// The four ways out: done, paused (handing back the root `For`
        /// counter's next value), refused and abandoned.
        fn finish(
            &mut self,
            done: cranelift_codegen::ir::Block,
            pause: cranelift_codegen::ir::Block,
            refuse: cranelift_codegen::ir::Block,
            abandon: cranelift_codegen::ir::Block,
            n: usize,
        ) {
            self.b.switch_to_block(done);
            self.write_back();
            self.status(ST_DONE);
            self.b.switch_to_block(pause);
            self.write_back();
            if let Some(i) = self.root_i {
                let x = self.b.use_var(i);
                self.b
                    .ins()
                    .store(MemFlagsData::new(), x, self.nums, (n * 8) as i32);
            }
            self.status(ST_PAUSED);
            self.b.switch_to_block(refuse);
            self.status(ST_REFUSED);
            self.b.switch_to_block(abandon);
            self.status(ST_ABANDONED);
        }

        fn status(&mut self, v: i64) {
            let r = self.b.ins().iconst(types::I64, v);
            self.b.ins().return_(&[r]);
        }

        /// Store every variable's value and type where the interpreter reads them.
        fn write_back(&mut self) {
            let names = self.names;
            for (i, name) in names.iter().enumerate() {
                let s = self.vars[name];
                let n = self.b.use_var(s.num);
                self.b
                    .ins()
                    .store(MemFlagsData::new(), n, self.nums, (i * 8) as i32);
                let t = match (s.kind, s.tag) {
                    (Kind::DeclLong, _) | (Kind::DeclByte, _) => {
                        self.b.ins().iconst(types::I64, TAG_LONG)
                    }
                    (Kind::DeclDouble, _) => self.b.ins().iconst(types::I64, TAG_DOUBLE),
                    (Kind::DeclInteger, _) => self.b.ins().iconst(types::I64, TAG_INTEGER),
                    (Kind::DeclShort, _) => self.b.ins().iconst(types::I64, TAG_SHORT),
                    (Kind::DeclSingle, _) => self.b.ins().iconst(types::I64, TAG_SINGLE),
                    (Kind::DeclCurrency, _) => self.b.ins().iconst(types::I64, TAG_CURRENCY),
                    (Kind::DeclDate, _) => self.b.ins().iconst(types::I64, TAG_DATE),
                    (Kind::Free(_), Some(t)) => self.b.use_var(t),
                    (Kind::Free(_), None) => match s.stat {
                        Some(t) => self.b.ins().iconst(types::I64, t),
                        None => continue,
                    },
                };
                self.b
                    .ins()
                    .store(MemFlagsData::new(), t, self.tags, (i * 8) as i32);
            }
        }
    }

    /// Load every variable of the loop into Cranelift variables, from `nums`
    /// (the number) and, for an undeclared one, `tags` (its type).
    fn load_vars(
        b: &mut FunctionBuilder,
        names: &[String],
        kinds: &[Kind],
        nums: Value,
        tags: Value,
        static_types: bool,
        root_integral: Option<bool>,
    ) -> Option<HashMap<String, Slot>> {
        let mut vars = HashMap::new();
        for (i, (name, kind)) in names.iter().zip(kinds).enumerate() {
            let num = b.declare_var(types::F64);
            let x = b
                .ins()
                .load(types::F64, MemFlagsData::new(), nums, (i * 8) as i32);
            b.def_var(num, x);
            let (tag, stat) = match kind {
                // the type is a constant of this compile
                Kind::Free(t) if static_types => {
                    // a new `For` counter takes the type its bounds give it
                    let t = if *t == TAG_UNSET {
                        if root_integral? {
                            TAG_LONG
                        } else {
                            TAG_DOUBLE
                        }
                    } else {
                        *t
                    };
                    (None, Some(t))
                }
                // the type is carried at run time
                Kind::Free(_) => {
                    let t = b.declare_var(types::I64);
                    let v = b
                        .ins()
                        .load(types::I64, MemFlagsData::new(), tags, (i * 8) as i32);
                    b.def_var(t, v);
                    (Some(t), None)
                }
                _ => (None, None),
            };
            vars.insert(
                name.clone(),
                Slot {
                    kind: *kind,
                    num,
                    tag,
                    stat,
                },
            );
        }
        Some(vars)
    }

    /// Compile loop statement `s` over the variables `names` (lower case) of the
    /// given kinds. `root_integral` is `Some` when `s` is a `For` loop whose
    /// counter state (the next counter value, end and step, after the variables
    /// in `nums`, and whether its bounds are whole numbers, after them in
    /// `tags`) is passed in; it then says whether the bounds are whole numbers.
    /// The loop is compiled either with every undeclared variable keeping the type
    /// it has at entry (`dynamic` false), which is as fast as declared types, or
    /// with types carried at run time (`dynamic` true). The first refuses what
    /// would change a type; the second handles it.
    /// `None` when the loop is outside the subset.
    pub fn compile(
        s: &Stmt,
        names: &[String],
        kinds: &[Kind],
        root_integral: Option<bool>,
        dynamic: bool,
        procs: Procs,
        psets: &[String],
        prints: bool,
        arrays: &[String],
    ) -> Option<Compiled> {
        compile_with(
            s,
            names,
            kinds,
            root_integral,
            !dynamic,
            procs,
            psets,
            prints,
            arrays,
        )
    }

    /// What compiled code is given to draw with: the interpreter's host and the
    /// controls the loop draws on. Its address is the run's context pointer.
    pub struct DrawCtx<'h> {
        pub host: Option<&'h std::cell::RefCell<dyn crate::ObjectHost>>,
        pub targets: Vec<crate::ObjectRef>,
        /// The error of a draw the host refused (the run is then refused).
        pub error: Option<crate::VbError>,
        /// Buffered Print output. It is committed only if the compiled run succeeds.
        pub print_output: String,
        /// The output cap was reached, so this loop should stop retrying JIT.
        pub print_overflow: bool,
        /// The arrays a compiled run reads and writes, and the writes it has logged.
        pub arrays: ArrayCtx,
    }

    /// The arrays a compiled run reads and writes, by slot, and the element
    /// writes it has made. Writes are logged, not applied: they are applied to
    /// the arrays only when the run succeeds, so a refused run leaves them as they
    /// were for the interpreter to rerun.
    #[allow(dead_code)]
    pub struct ArrayCtx {
        // `Variant` is named in the helpers below
        pub arrays: Vec<std::rc::Rc<std::cell::RefCell<crate::Variant>>>,
        /// The declared element tag of each array (`TAG_*`), by slot. A write
        /// is coerced to it, as the interpreter's `coerce_typed` does.
        pub tags: Vec<i64>,
        /// (slot, zero-based element position, value), in the order written.
        pub writes: Vec<(usize, usize, f64)>,
    }

    /// Read the numeric element `ix` of array `slot` as a number. Returns the
    /// value, and whether it failed (a bad index or a non-numeric element), which
    /// refuses the run so the interpreter reports the error itself. A logged
    /// write is seen first.
    ///
    /// # Safety
    /// `ctx` is the live `ArrayCtx` of the run.
    #[allow(dead_code)]
    pub(super) unsafe extern "C" fn oxb_array_get_long(
        ctx: *mut ArrayCtx,
        slot: i64,
        ix: i64,
        failed: *mut i64,
    ) -> f64 {
        let ctx = unsafe { &mut *ctx };
        // a failure is reported through `failed`, so the value is a plain f64
        let fail = |failed: *mut i64| unsafe { *failed = 1 };
        let Some(rc) = ctx.arrays.get(slot as usize) else {
            fail(failed);
            return 0.0;
        };
        let borrowed = rc.borrow();
        let Variant::Array(arr) = &*borrowed else {
            fail(failed);
            return 0.0;
        };
        let arr = arr.borrow();
        let Ok(at) = arr.index_1d(ix) else {
            fail(failed);
            return 0.0;
        };
        if let Some((_, _, v)) = ctx
            .writes
            .iter()
            .rev()
            .find(|(s, p, _)| *s == slot as usize && *p == at)
        {
            unsafe { *failed = 0 };
            return *v;
        }
        let value = match &arr.data[at] {
            Variant::Long(v) => *v as f64,
            Variant::Integer(v) => f64::from(*v),
            Variant::Single(v) => f64::from(*v),
            Variant::Double(v) => *v,
            Variant::Currency(v) => *v,
            Variant::Date(v) => *v,
            _ => {
                fail(failed);
                return 0.0;
            }
        };
        unsafe { *failed = 0 };
        value
    }

    /// Set the numeric element `ix` of array `slot` to `value`, coerced to the
    /// array's declared tag. The write is logged and applied only if the run
    /// succeeds. Returns 1 for a bad index, else 0.
    ///
    /// # Safety
    /// `ctx` is the live `ArrayCtx` of the run.
    #[allow(dead_code)]
    pub(super) unsafe extern "C" fn oxb_array_set_long(
        ctx: *mut ArrayCtx,
        slot: i64,
        ix: i64,
        value: f64,
    ) -> i64 {
        let ctx = unsafe { &mut *ctx };
        let tag = ctx
            .tags
            .get(slot as usize)
            .copied()
            .unwrap_or(native::TAG_LONG);
        let Some(rc) = ctx.arrays.get(slot as usize) else {
            return 1;
        };
        let borrowed = rc.borrow();
        let Variant::Array(arr) = &*borrowed else {
            return 1;
        };
        let arr = arr.borrow();
        let Ok(at) = arr.index_1d(ix) else {
            return 1;
        };
        // coerce to the declared element type, as the interpreter's `coerce_typed`
        // does on store; a value it would refuse (an overflow) refuses the run, so
        // the interpreter raises the error itself
        let Some(stored) = coerce_element(value, tag) else {
            return 1;
        };
        ctx.writes.push((slot as usize, at, stored));
        0
    }

    /// `PSet (x, y), colour` on target `t` of the run's context, as
    /// `exec_graphics` does it: the point `as f32`, the colour `as u32` of its
    /// rounded whole number. Returns 0 when it drew, 1 when the host refused.
    ///
    /// # Safety
    /// `ctx` is the `DrawCtx` the run was given, alive for the whole run.
    unsafe extern "C" fn oxb_pset(ctx: *mut DrawCtx, t: i64, x: f64, y: f64, color: i64) -> i64 {
        let ctx = unsafe { &mut *ctx };
        let (Some(host), Some(target)) = (ctx.host, ctx.targets.get(t as usize)) else {
            return 1;
        };
        let cmd = crate::DrawCmd::PSet {
            at: (x as f32, y as f32),
            color: Some(color as u32),
        };
        let Ok(mut h) = host.try_borrow_mut() else {
            return 1;
        };
        match h.draw(Some(target), cmd) {
            Ok(()) => 0,
            Err(e) => {
                ctx.error = Some(e);
                1
            }
        }
    }

    /// Format a supported numeric Variant and append a complete Print line to
    /// the run buffer. The caller commits the buffer only for successful chunks.
    ///
    /// `oxb_array_get_long` on the array table of the run's `DrawCtx`.
    ///
    /// # Safety
    /// `ctx` is the live DrawCtx passed to the compiled loop.
    #[allow(dead_code)]
    unsafe extern "C" fn oxb_array_get_ctx(ctx: *mut DrawCtx, slot: i64, ix: i64) -> f64 {
        let ctx = unsafe { &mut *ctx };
        let mut failed: i64 = 0;
        let value = unsafe { oxb_array_get_long(&mut ctx.arrays, slot, ix, &mut failed) };
        // a `Long` element is never NaN, so NaN marks a refused read
        if failed != 0 {
            f64::NAN
        } else {
            value
        }
    }

    /// `oxb_array_set_long` on the array table of the run's `DrawCtx`.
    ///
    /// # Safety
    /// `ctx` is the live DrawCtx passed to the compiled loop.
    #[allow(dead_code)]
    unsafe extern "C" fn oxb_array_set_ctx(
        ctx: *mut DrawCtx,
        slot: i64,
        ix: i64,
        value: f64,
    ) -> i64 {
        let ctx = unsafe { &mut *ctx };
        unsafe { oxb_array_set_long(&mut ctx.arrays, slot, ix, value) }
    }

    /// # Safety
    /// `ctx` is the live DrawCtx passed to the compiled loop.
    unsafe extern "C" fn oxb_print(ctx: *mut DrawCtx, value: f64, tag: i64) -> i64 {
        let ctx = unsafe { &mut *ctx };
        let variant = match tag {
            TAG_LONG => crate::Variant::Long(value as i64),
            TAG_DOUBLE => crate::Variant::Double(value),
            TAG_BOOL => crate::Variant::Boolean(value != 0.0),
            TAG_INTEGER => crate::Variant::Integer(value as i32),
            TAG_SHORT => crate::Variant::Short(value as i16),
            TAG_SINGLE => crate::Variant::Single(value as f32),
            TAG_CURRENCY => crate::Variant::Currency(value),
            TAG_DATE => crate::Variant::Date(value),
            _ => return 1,
        };
        let Ok(mut text) = crate::print_repr(&variant) else {
            return 1;
        };
        text.push('\n');
        // Keep a refused loop from allocating unbounded output before fallback.
        if ctx.print_output.len().saturating_add(text.len()) > 1_048_576 {
            ctx.print_overflow = true;
            return 1;
        }
        ctx.print_output.push_str(&text);
        0
    }

    fn compile_with(
        s: &Stmt,
        names: &[String],
        kinds: &[Kind],
        root_integral: Option<bool>,
        static_types: bool,
        procs: Procs,
        psets: &[String],
        prints: bool,
        arrays: &[String],
    ) -> Option<Compiled> {
        let for_root = root_integral.is_some();
        if names.len() != kinds.len() || !stmt_supported(s) {
            return None;
        }
        if for_root != matches!(s, Stmt::For { .. }) {
            return None;
        }
        let mut flags = settings::builder();
        flags.set("opt_level", "speed").ok()?;
        let isa = cranelift_native::builder()
            .ok()?
            .finish(settings::Flags::new(flags))
            .ok()?;
        let frontend = isa.frontend_config();
        let ptr = frontend.pointer_type();
        let mut jb = JITBuilder::with_isa(isa, default_libcall_names());
        jb.symbol("oxb_pset", oxb_pset as *const u8);
        jb.symbol("oxb_print", oxb_print as *const u8);
        jb.symbol("oxb_array_get_ctx", oxb_array_get_ctx as *const u8);
        jb.symbol("oxb_array_set_ctx", oxb_array_set_ctx as *const u8);
        let mut module = JITModule::new(jb);
        // (nums, tags, budget, ctx) -> status
        let mut sig = module.make_signature();
        sig.params.push(AbiParam::new(ptr));
        sig.params.push(AbiParam::new(ptr));
        sig.params.push(AbiParam::new(types::I64));
        sig.params.push(AbiParam::new(ptr));
        sig.returns.push(AbiParam::new(types::I64));
        let id = module
            .declare_function("jit_loop", Linkage::Export, &sig)
            .ok()?;
        // the draw call, declared only when the loop draws
        let pset_id = if psets.is_empty() {
            None
        } else {
            let mut ds = module.make_signature();
            ds.params.push(AbiParam::new(ptr));
            ds.params.push(AbiParam::new(types::I64));
            ds.params.push(AbiParam::new(types::F64));
            ds.params.push(AbiParam::new(types::F64));
            ds.params.push(AbiParam::new(types::I64));
            ds.returns.push(AbiParam::new(types::I64));
            Some(
                module
                    .declare_function("oxb_pset", Linkage::Import, &ds)
                    .ok()?,
            )
        };
        let print_id = if prints {
            let mut ds = module.make_signature();
            ds.params.push(AbiParam::new(ptr));
            ds.params.push(AbiParam::new(types::F64));
            ds.params.push(AbiParam::new(types::I64));
            ds.returns.push(AbiParam::new(types::I64));
            Some(
                module
                    .declare_function("oxb_print", Linkage::Import, &ds)
                    .ok()?,
            )
        } else {
            None
        };
        let mut ctx = module.make_context();
        ctx.func.signature = sig;
        let draw_fn = pset_id.map(|pid| module.declare_func_in_func(pid, &mut ctx.func));
        let print_fn = print_id.map(|pid| module.declare_func_in_func(pid, &mut ctx.func));
        // the array helpers, declared only when the loop uses arrays
        let (get_fn, set_fn) = if arrays.is_empty() {
            (None, None)
        } else {
            let mut gs = module.make_signature();
            gs.params.push(AbiParam::new(ptr));
            gs.params.push(AbiParam::new(types::I64));
            gs.params.push(AbiParam::new(types::I64));
            gs.returns.push(AbiParam::new(types::F64));
            let get_id = module
                .declare_function("oxb_array_get_ctx", Linkage::Import, &gs)
                .ok()?;
            let mut ss = module.make_signature();
            ss.params.push(AbiParam::new(ptr));
            ss.params.push(AbiParam::new(types::I64));
            ss.params.push(AbiParam::new(types::I64));
            ss.params.push(AbiParam::new(types::F64));
            ss.returns.push(AbiParam::new(types::I64));
            let set_id = module
                .declare_function("oxb_array_set_ctx", Linkage::Import, &ss)
                .ok()?;
            (
                Some(module.declare_func_in_func(get_id, &mut ctx.func)),
                Some(module.declare_func_in_func(set_id, &mut ctx.func)),
            )
        };
        let mut fbc = FunctionBuilderContext::new();
        let n = names.len();
        let ok;
        {
            let mut b = FunctionBuilder::new(&mut ctx.func, &mut fbc);
            let entry = b.create_block();
            b.append_block_params_for_function_params(entry);
            b.switch_to_block(entry);
            let (nums, tags, budget_arg, run_ctx) = {
                let p = b.block_params(entry);
                (p[0], p[1], p[2], p[3])
            };
            let Some(vars) = load_vars(
                &mut b,
                names,
                kinds,
                nums,
                tags,
                static_types,
                root_integral,
            ) else {
                return None;
            };
            let budget = b.declare_var(types::I64);
            b.def_var(budget, budget_arg);
            let floor = b.ins().iconst(types::I64, -BUDGET);
            let refuse = b.create_block();
            let abandon = b.create_block();
            let pause = b.create_block();
            let done = b.create_block();
            let mut g = Gen {
                b: &mut b,
                vars,
                names,
                nums,
                tags,
                refuse,
                abandon,
                pause,
                budget,
                floor,
                root_i: None,
                static_types,
                root_integral,
                procs,
                inlining: Vec::new(),
                psets,
                arrays,
                ctx: run_ctx,
                draw_fn,
                print_fn,
                get_fn,
                set_fn,
            };
            ok = g.root(s, for_root, n).is_some();
            g.b.ins().jump(if ok { done } else { refuse }, &[]);
            g.finish(done, pause, refuse, abandon, n);
            b.seal_all_blocks();
            b.finalize(frontend);
        }
        if !ok {
            return None;
        }
        module.define_function(id, &mut ctx).ok()?;
        module.clear_context(&mut ctx);
        module.finalize_definitions().ok()?;
        Some(Compiled {
            module: Some(module),
            func: id,
            n_nums: if for_root { n + 3 } else { n },
            n_tags: if for_root { n + 1 } else { n },
            statically_typed: static_types,
        })
    }
}

#[cfg(all(test, feature = "jit"))]
#[path = "jit_tests.rs"]
mod tests;
