//! The Cranelift JIT (docs/jit.md). It compiles a `For`, `While`, `Do While`,
//! `Do Until` or `Do ... Loop While/Until` loop whose body uses only `Long` and
//! `Double` variables, numeric literals, `+ - * / \ Mod`, comparisons,
//! `And`/`Or`/`Not`/`-`, `If`, and nested loops of the same kinds. Anything else
//! is left to the interpreter.
//!
//! Compiled code must give the interpreter's answer to the bit. Where it cannot
//! be sure it does (a `Long` result out of range, a zero divisor or step, and a
//! few cases where the interpreter would hold a whole-number result as a `Long`
//! that then behaves differently), the run reports no answer and the
//! interpreter runs the loop. Nothing is written back until a compiled run has
//! succeeded.

use oxbasic_ast::{BinaryOp, Expr, Lit, Stmt, UnaryOp};
use std::collections::HashMap;

/// Whether `body` is entirely within the subset.
pub fn supported(body: &[Stmt]) -> bool {
    body.iter().all(stmt_supported)
}

pub(crate) fn stmt_supported(s: &Stmt) -> bool {
    match s {
        // the debugger's line markers: compiled code does not step
        Stmt::LineMarker(_) => true,
        Stmt::Assign { target, value } => matches!(target, Expr::Var(_)) && expr_supported(value),
        Stmt::If { arms, else_body } => {
            arms.iter().all(|a| expr_supported(&a.cond) && supported(&a.body))
                && else_body.as_ref().is_none_or(|b| supported(b))
        }
        Stmt::For { start, end, step, body, .. } => {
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
        Stmt::DoLoop { body, cond: Some((c, _)) } => expr_supported(c) && supported(body),
        _ => false,
    }
}

pub(crate) fn expr_supported(e: &Expr) -> bool {
    match e {
        Expr::Lit(Lit::Int(_)) | Expr::Lit(Lit::Double(_)) | Expr::Lit(Lit::Bool(_)) | Expr::Var(_) => true,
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
type CompileKey = (Vec<Kind>, Option<bool>);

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
        let e = self.jit_cache.entry(s as *const Stmt as usize).or_default();
        if !e.checked {
            e.checked = true;
            e.never = !stmt_supported(s);
            let names: Vec<String> = crate::varnames::names_in_stmts(std::slice::from_ref(s))
                .iter()
                .map(|n| n.to_lowercase())
                .collect();
            e.names = names.into();
        }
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
        let mut p = Prepared { kinds: Vec::new(), nums: Vec::new(), tags: Vec::new(), cells: Vec::new() };
        for n in names {
            if f.ret_name.as_deref() == Some(n.as_str()) || self.constants.contains_key(n.as_str()) {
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
                (Variant::Long(x), true) => (Kind::Free(native::TAG_LONG), f64::from(*x), native::TAG_LONG),
                (Variant::Double(x), true) => (Kind::Free(native::TAG_DOUBLE), *x, native::TAG_DOUBLE),
                (Variant::Integer(x), true) => (Kind::Free(native::TAG_INTEGER), f64::from(*x), native::TAG_INTEGER),
                (Variant::Single(x), true) => (Kind::Free(native::TAG_SINGLE), f64::from(*x), native::TAG_SINGLE),
                (Variant::Currency(x), true) => (Kind::Free(native::TAG_CURRENCY), *x, native::TAG_CURRENCY),
                (Variant::Date(x), true) => (Kind::Free(native::TAG_DATE), *x, native::TAG_DATE),
                (Variant::Boolean(b), true) => (Kind::Free(native::TAG_BOOL), if *b { 1.0 } else { 0.0 }, native::TAG_BOOL),
                // a `Byte` is a `Long` held within 0 to 255
                (Variant::Long(x), false) if declared.is_some_and(|t| t.eq_ignore_ascii_case("byte")) => {
                    (Kind::DeclByte, f64::from(*x), native::TAG_LONG)
                }
                (Variant::Long(x), false) if declared.is_some_and(|t| t.eq_ignore_ascii_case("long")) => {
                    (Kind::DeclLong, f64::from(*x), native::TAG_LONG)
                }
                (Variant::Currency(x), false) if declared.is_some_and(|t| t.eq_ignore_ascii_case("currency")) => {
                    (Kind::DeclCurrency, *x, native::TAG_CURRENCY)
                }
                (Variant::Date(x), false) if declared.is_some_and(|t| t.eq_ignore_ascii_case("date")) => {
                    (Kind::DeclDate, *x, native::TAG_DATE)
                }
                (Variant::Integer(x), false) if declared.is_some_and(|t| t.eq_ignore_ascii_case("integer")) => {
                    (Kind::DeclInteger, f64::from(*x), native::TAG_INTEGER)
                }
                (Variant::Single(x), false) if declared.is_some_and(|t| t.eq_ignore_ascii_case("single")) => {
                    (Kind::DeclSingle, f64::from(*x), native::TAG_SINGLE)
                }
                (Variant::Double(x), false) if declared.is_some_and(|t| t.eq_ignore_ascii_case("double")) => {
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
        let Some(p) = self.jit_prepare(s, &names, f) else {
            self.jit_refused(key, false);
            return Ok(JitOutcome::No);
        };
        let ckey: CompileKey = (p.kinds.clone(), for_state.map(|s| s.3));
        let mut nums = p.nums.clone();
        let mut tags = p.tags.clone();
        if let Some((i, end, step, integral)) = for_state {
            nums.extend([i, end, step]);
            tags.push(i64::from(integral));
        }
        // the statically typed compile first; a run it refuses leaves everything
        // as it was, so the compile with run-time types gets the same start
        let mut status = native::ST_REFUSED;
        let mut ran = false;
        for dynamic in [false, true] {
            let compiled = {
                let Some(e) = self.jit_cache.get_mut(&key) else {
                    return Ok(JitOutcome::No);
                };
                match e.compiled.iter().find(|(k, d, _)| *k == ckey && *d == dynamic) {
                    Some((_, _, c)) => c.clone(),
                    None => {
                        let c = native::compile(s, &names, &ckey.0, ckey.1, dynamic).map(std::rc::Rc::new);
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
            status = compiled.run(&mut n2, &mut t2, BUDGET);
            ran = true;
            if status == native::ST_REFUSED && compiled.is_static() {
                continue;
            }
            nums = n2;
            tags = t2;
            break;
        }
        if !ran || (status != native::ST_DONE && status != native::ST_PAUSED) {
            self.jit_refused(key, status == native::ST_ABANDONED);
            return Ok(JitOutcome::No);
        }
        self.jit_runs += 1;
        for (idx, n) in names.iter().enumerate() {
            let v = match tags[idx] {
                native::TAG_LONG => Variant::Long(nums[idx] as i32),
                native::TAG_DOUBLE => Variant::Double(nums[idx]),
                native::TAG_INTEGER => Variant::Integer(nums[idx] as i16),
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
    pub(crate) fn jit_while(&mut self, s: &Stmt, f: &mut crate::Frame, entry: bool) -> crate::ExecResult<JitOutcome> {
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
    use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
    use cranelift_codegen::ir::{types, AbiParam, InstBuilder, MemFlagsData, Value};
    use cranelift_codegen::settings::{self, Configurable};
    use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
    use cranelift_jit::{JITBuilder, JITModule};
    use cranelift_module::{default_libcall_names, FuncId, Linkage, Module};
    use crate::{DATE_MAX, DATE_MIN};

    /// The type tags. Bit 0 is set for a floating-point type (`Double`,
    /// `Single`), so `tag & 1` tells whole numbers from the rest.
    pub const TAG_LONG: i64 = 0;
    pub const TAG_DOUBLE: i64 = 1;
    pub const TAG_BOOL: i64 = 2;
    pub const TAG_INTEGER: i64 = 4;
    pub const TAG_SINGLE: i64 = 5;
    /// A `For` counter the loop has not made yet.
    pub const TAG_UNSET: i64 = 6;
    pub const TAG_CURRENCY: i64 = 7;
    pub const TAG_DATE: i64 = 9;

    pub const ST_DONE: i64 = 0;
    pub const ST_PAUSED: i64 = 1;
    pub const ST_REFUSED: i64 = 2;
    pub const ST_ABANDONED: i64 = 3;

    type LoopFn = unsafe extern "C" fn(*mut f64, *mut i64, i64) -> i64;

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
        /// Run the loop over `nums` and `tags` (see the module docs); returns
        /// the `ST_*` status.
        pub fn run(&self, nums: &mut [f64], tags: &mut [i64], budget: i64) -> i64 {
            if nums.len() != self.n_nums || tags.len() != self.n_tags {
                return ST_REFUSED;
            }
            let Some(m) = self.module.as_ref() else {
                return ST_REFUSED;
            };
            let code = m.get_finalized_function(self.func);
            // SAFETY: `code` was compiled with the signature of `LoopFn`; it reads
            // and writes `n_nums` values and `n_tags` tags through the pointers.
            let f: LoopFn = unsafe { std::mem::transmute(code) };
            unsafe { f(nums.as_mut_ptr(), tags.as_mut_ptr(), budget) }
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

        /// `x as i32` back to `i64`: the low 32 bits, sign-extended.
        fn wrap32(&mut self, x: Value) -> Value {
            let n = self.b.ins().ireduce(types::I32, x);
            self.b.ins().sextend(types::I64, n)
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

        /// `x` is in the 32-bit range a `Long` holds.
        fn in_long_range(&mut self, x: Value) -> Flag {
            let lo = self.fconst(-2147483648.0);
            let hi = self.fconst(2147483647.0);
            let a = self.fcmp(FloatCC::GreaterThanOrEqual, x, lo);
            let b = self.fcmp(FloatCC::LessThanOrEqual, x, hi);
            self.and(a, b)
        }

        /// The interpreter's `numeric`: a whole number below `i32::MAX` in size
        /// is a `Long`, anything else a `Double`.
        fn numeric_is_long(&mut self, x: Value) -> Flag {
            let t = self.b.ins().trunc(x);
            let whole = self.fcmp(FloatCC::Equal, x, t);
            let ax = self.b.ins().fabs(x);
            let m = self.fconst(2147483647.0);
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
            Val { n: self.i2f(x), t: Tag::K(TAG_LONG) }
        }

        fn bool_of(&mut self, c: Value) -> Val {
            let one = self.fconst(1.0);
            let zero = self.fconst(0.0);
            Val { n: self.b.ins().select(c, one, zero), t: Tag::K(TAG_BOOL) }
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
                    let x = if op == Add { self.b.ins().fadd(l.n, r.n) } else { self.b.ins().fmul(l.n, r.n) };
                    // statically typed, two integral values: the sum or product is
                    // a `Long` while it fits, and a result that would be a
                    // `Double` is refused, so the type does not depend on the data
                    if self.static_types && matches!(both_int, Flag::K(true)) {
                        let fits = self.in_long_range(x);
                        let bad = self.not(fits);
                        self.refuse_if(bad);
                        let n = if op == Mul { self.canon(x) } else { x };
                        return Some(Val { n, t: Tag::K(TAG_LONG) });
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
                        (Some(w), None) => Val { n: w, t: Tag::K(TAG_LONG) },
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
                    Val { n: self.b.ins().fdiv(l.n, r.n), t: Tag::K(TAG_DOUBLE) }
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
                    let x = if op == IntDiv { self.b.ins().sdiv(a, d) } else { self.b.ins().srem(a, d) };
                    let w = self.wrap32(x);
                    self.long_of_i64(w)
                }
                Eq | Ne | Lt | Gt | Le | Ge => self.compare(op, l, r),
                // two Booleans: a Boolean; otherwise bitwise on whole numbers
                And | Or => {
                    let a = self.to_i64(l);
                    let d = self.to_i64(r);
                    let x = if op == And { self.b.ins().band(a, d) } else { self.b.ins().bor(a, d) };
                    let w = self.wrap32(x);
                    let lb = self.tag_is(l.t, TAG_BOOL, true);
                    let rb = self.tag_is(r.t, TAG_BOOL, true);
                    let both_bool = self.and(lb, rb);
                    let n = self.i2f(w);
                    Val { n, t: self.sel_tag(both_bool, Tag::K(TAG_BOOL), Tag::K(TAG_LONG)) }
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
                Le => (FloatCC::LessThanOrEqual, FloatCC::UnorderedOrLessThanOrEqual),
                _ => (FloatCC::GreaterThanOrEqual, FloatCC::UnorderedOrGreaterThanOrEqual),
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
                                let min = if t == TAG_LONG { -2147483648.0 } else { -32768.0 };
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
                    let m_long = self.fconst(-2147483648.0);
                    let m_int = self.fconst(-32768.0);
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
                    Val { n, t: self.sel_tag(is_bool, Tag::K(TAG_BOOL), Tag::K(TAG_LONG)) }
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
            match s.kind {
                Kind::DeclLong => {
                    let n = match v.t {
                        Tag::K(TAG_LONG) | Tag::K(TAG_BOOL) => v.n,
                        _ => {
                            let i = self.to_i64(v);
                            let lo = self.b.ins().iconst(types::I64, i64::from(i32::MIN));
                            let hi = self.b.ins().iconst(types::I64, i64::from(i32::MAX));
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
                    let i = self.to_i64(v);
                    let lo = self.b.ins().iconst(types::I64, i64::from(i32::MIN));
                    let hi = self.b.ins().iconst(types::I64, i64::from(i32::MAX));
                    let c = self.b.ins().smax(i, lo);
                    let c = self.b.ins().smin(c, hi);
                    let n16 = self.b.ins().ireduce(types::I16, c);
                    let w = self.b.ins().sextend(types::I64, n16);
                    let n = self.i2f(w);
                    self.b.def_var(s.num, n);
                }
                // the value as a 32-bit float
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
                Expr::Lit(Lit::Int(v)) => Val { n: self.fconst(f64::from(*v)), t: Tag::K(TAG_LONG) },
                Expr::Lit(Lit::Double(x)) => Val { n: self.fconst(*x), t: Tag::K(TAG_DOUBLE) },
                Expr::Lit(Lit::Bool(b)) => {
                    Val { n: self.fconst(if *b { 1.0 } else { 0.0 }), t: Tag::K(TAG_BOOL) }
                }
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
                _ => return None,
            })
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
                (self.pause, self.b.ins().icmp_imm_s(IntCC::SignedLessThanOrEqual, b, 0))
            } else {
                (self.abandon, self.b.ins().icmp(IntCC::SignedLessThanOrEqual, b, self.floor))
            };
            let cont = self.b.create_block();
            self.b.ins().brif(out, target, &[], cont, &[]);
            self.b.switch_to_block(cont);
            let nb = self.b.ins().iadd_imm_s(b, -1);
            self.b.def_var(self.budget, nb);
        }

        /// `While cond` (`until` false) or `Do Until cond` (`until` true): the
        /// test, then the body.
        fn emit_while(&mut self, cond: &Expr, until: bool, body: &[Stmt], root: bool) -> Option<()> {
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
        fn emit_do_loop(&mut self, cond: &Expr, until: bool, body: &[Stmt], root: bool) -> Option<()> {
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
                None => Val { n: self.fconst(1.0), t: Tag::K(TAG_LONG) },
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
                Stmt::Assign { target: Expr::Var(n), value } => {
                    let v = self.expr(value)?;
                    self.assign(&n.to_lowercase(), v)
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
                Stmt::DoLoop { body, cond: Some((c, until)) } => {
                    self.emit_do_loop(c, *until, body, root)
                }
                Stmt::For { var, start, end, step, body } if !root => {
                    self.emit_nested_for(var, start, end, step, body)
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
                    let x = self.b.ins().load(types::F64, MemFlagsData::new(), self.nums, at(n));
                    self.b.def_var(i, x);
                    let end = self.b.ins().load(types::F64, MemFlagsData::new(), self.nums, at(n + 1));
                    let step = self.b.ins().load(types::F64, MemFlagsData::new(), self.nums, at(n + 2));
                    let whole = self.b.ins().load(types::I64, MemFlagsData::new(), self.tags, at(n));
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
                self.b.ins().store(MemFlagsData::new(), x, self.nums, (n * 8) as i32);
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
                self.b.ins().store(MemFlagsData::new(), n, self.nums, (i * 8) as i32);
                let t = match (s.kind, s.tag) {
                    (Kind::DeclLong, _) | (Kind::DeclByte, _) => self.b.ins().iconst(types::I64, TAG_LONG),
                    (Kind::DeclDouble, _) => self.b.ins().iconst(types::I64, TAG_DOUBLE),
                    (Kind::DeclInteger, _) => self.b.ins().iconst(types::I64, TAG_INTEGER),
                    (Kind::DeclSingle, _) => self.b.ins().iconst(types::I64, TAG_SINGLE),
                    (Kind::DeclCurrency, _) => self.b.ins().iconst(types::I64, TAG_CURRENCY),
                    (Kind::DeclDate, _) => self.b.ins().iconst(types::I64, TAG_DATE),
                    (Kind::Free(_), Some(t)) => self.b.use_var(t),
                    (Kind::Free(_), None) => match s.stat {
                        Some(t) => self.b.ins().iconst(types::I64, t),
                        None => continue,
                    },
                };
                self.b.ins().store(MemFlagsData::new(), t, self.tags, (i * 8) as i32);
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
            let x = b.ins().load(types::F64, MemFlagsData::new(), nums, (i * 8) as i32);
            b.def_var(num, x);
            let (tag, stat) = match kind {
                // the type is a constant of this compile
                Kind::Free(t) if static_types => {
                    // a new `For` counter takes the type its bounds give it
                    let t = if *t == TAG_UNSET {
                        if root_integral? { TAG_LONG } else { TAG_DOUBLE }
                    } else {
                        *t
                    };
                    (None, Some(t))
                }
                // the type is carried at run time
                Kind::Free(_) => {
                    let t = b.declare_var(types::I64);
                    let v = b.ins().load(types::I64, MemFlagsData::new(), tags, (i * 8) as i32);
                    b.def_var(t, v);
                    (Some(t), None)
                }
                _ => (None, None),
            };
            vars.insert(name.clone(), Slot { kind: *kind, num, tag, stat });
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
    ) -> Option<Compiled> {
        compile_with(s, names, kinds, root_integral, !dynamic)
    }

    fn compile_with(
        s: &Stmt,
        names: &[String],
        kinds: &[Kind],
        root_integral: Option<bool>,
        static_types: bool,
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
        let isa = cranelift_native::builder().ok()?.finish(settings::Flags::new(flags)).ok()?;
        let frontend = isa.frontend_config();
        let ptr = frontend.pointer_type();
        let mut module = JITModule::new(JITBuilder::with_isa(isa, default_libcall_names()));
        let mut sig = module.make_signature();
        sig.params.push(AbiParam::new(ptr));
        sig.params.push(AbiParam::new(ptr));
        sig.params.push(AbiParam::new(types::I64));
        sig.returns.push(AbiParam::new(types::I64));
        let id = module.declare_function("jit_loop", Linkage::Export, &sig).ok()?;
        let mut ctx = module.make_context();
        ctx.func.signature = sig;
        let mut fbc = FunctionBuilderContext::new();
        let n = names.len();
        let ok;
        {
            let mut b = FunctionBuilder::new(&mut ctx.func, &mut fbc);
            let entry = b.create_block();
            b.append_block_params_for_function_params(entry);
            b.switch_to_block(entry);
            let (nums, tags, budget_arg) = {
                let p = b.block_params(entry);
                (p[0], p[1], p[2])
            };
            let Some(vars) = load_vars(&mut b, names, kinds, nums, tags, static_types, root_integral) else {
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
