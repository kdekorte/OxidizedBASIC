//! Interpreter, Variant system, and standard library for OxidizedBASIC.
//!
//! Phase 1 execution engine: a tree-walking interpreter over the
//! `oxbasic_ast` with a VB-style `Variant` tagged enum, procedure scopes
//! with ByRef parameter sharing (`Rc<RefCell<...>>`), arrays, and
//! `On Error GoTo` / `On Error Resume Next` trapping.

mod foreign;

mod fastmap;
mod files;
#[cfg(feature = "jit")]
mod jit;
#[cfg(feature = "jit")]
mod jit_float;
#[cfg(feature = "jit")]
mod jit_mixed;
use files::Field;
mod stdlib;
mod vbbinary;
mod vbtypes;

pub use stdlib::{is_builtin, pattern_matches};
pub use vbbinary::{decode_value, encode_value, FileType};
pub use vbtypes::{encode_record, file_type_of, fixed_size};

use fastmap::{Lowered, NameMap};
use oxbasic_ast::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

fn proc_key(owner: Option<&str>, name: &str) -> String {
    match owner {
        Some(class) => format!("{}::{}", class.to_lowercase(), name.to_lowercase()),
        None => name.to_lowercase(),
    }
}

fn class_member_key(class: &str, name: &str, kind: ProcKind) -> String {
    let kind = match kind {
        ProcKind::PropertyGet => "get",
        ProcKind::PropertyLet => "let",
        ProcKind::PropertySet => "set",
        _ => "method",
    };
    format!(
        "{}::{}::{}",
        class.to_lowercase(),
        name.to_lowercase(),
        kind
    )
}

fn member_lookup_key(class: &str, name: &str, kind: Option<ProcKind>) -> String {
    match kind {
        Some(kind) => class_member_key(class, name, kind),
        None => proc_key(Some(class), name),
    }
}

// ---------------------------------------------------------------------------
// Variant system
// ---------------------------------------------------------------------------

/// A classic-BASIC dynamic value. Dates are stored as days since
/// 1899-12-30 (the VB `DateSerial` epoch), with the fraction as time of day.
#[derive(Clone, Debug)]
pub enum Variant {
    Empty,
    Null,
    Nothing,
    Boolean(bool),
    /// A 16-bit whole number. Stored into a `Short`, a value wraps to its low 16 bits.
    Short(i16),
    Integer(i32),
    Long(i64),
    Single(f32),
    Double(f64),
    Currency(f64),
    Date(f64),
    String(String),
    Array(Rc<RefCell<VbArray>>),
    /// A dynamic JSON object. Property names are case-sensitive; assignment
    /// shares the object's identity, like a class instance but with arbitrary keys.
    JsonObject(Rc<RefCell<std::collections::BTreeMap<String, Variant>>>),
    /// A user-defined `Type` value. Its fields are held inline, so assigning
    /// a record copies it, as VB does.
    Record(Record),
    /// A reference to a user-defined class instance. Unlike `Record`, object
    /// assignment shares identity and its mutable fields.
    Object(Rc<RefCell<ClassInstance>>),
}

impl PartialEq for Variant {
    fn eq(&self, other: &Self) -> bool {
        use Variant::*;
        match (self, other) {
            (Empty, Empty) | (Null, Null) | (Nothing, Nothing) => true,
            (Boolean(a), Boolean(b)) => a == b,
            (Integer(a), Integer(b)) => a == b,
            (Long(a), Long(b)) => a == b,
            (Single(a), Single(b)) => a == b,
            (Double(a), Double(b)) => a == b,
            (Currency(a), Currency(b)) | (Date(a), Date(b)) => a == b,
            (String(a), String(b)) => a == b,
            (Array(a), Array(b)) => Rc::ptr_eq(a, b),
            (JsonObject(a), JsonObject(b)) => Rc::ptr_eq(a, b),
            (Record(a), Record(b)) => a.ty == b.ty && a.fields == b.fields,
            (Object(a), Object(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// A field of a user-defined `Type`, resolved when the type is declared.
#[derive(Clone, Debug)]
pub(crate) struct TypeField {
    pub name: String,
    /// `None` for a scalar field; the element count per dimension otherwise.
    pub dims: Option<Vec<usize>>,
    pub ty: Option<String>,
}

/// A record of a user-defined `Type`: its type name and its fields in order.
#[derive(Clone, Debug)]
pub struct Record {
    pub ty: String,
    pub fields: Vec<(String, Variant)>,
}

#[derive(Clone)]
pub struct ClassInstance {
    class_name: String,
    fields: NameMap<Rc<RefCell<Variant>>>,
}

impl std::fmt::Debug for ClassInstance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClassInstance")
            .field("class_name", &self.class_name)
            .field("field_count", &self.fields.len())
            .finish()
    }
}

/// A BASIC array. `dims` is empty for dynamic (auto-growing) arrays.
/// `lower` is the first valid index: 0, or 1 under `Option Base 1`.
#[derive(Clone, Debug)]
pub struct VbArray {
    pub dims: Vec<usize>,
    pub data: Vec<Variant>,
    pub lower: i64,
}

impl Variant {
    /// The value as VB's `CStr` would give it.
    pub fn as_string(&self) -> ExecResult<String> {
        to_string(self)
    }

    /// The value as a number (`CDbl`).
    pub fn as_f64(&self) -> ExecResult<f64> {
        to_f64(self)
    }

    /// The value as a whole number (`CLng`, rounded).
    pub fn as_i64(&self) -> ExecResult<i64> {
        to_i64(self)
    }

    /// The value as a Boolean (`CBool`).
    pub fn as_bool(&self) -> ExecResult<bool> {
        to_bool(self)
    }

    /// Whether this Variant contains a live class instance.
    pub fn is_object(&self) -> bool {
        matches!(self, Variant::Object(_))
    }
}

impl VbArray {
    fn flat_index(&self, idxs: &[i64]) -> ExecResult<usize> {
        if self.dims.is_empty() {
            return err(9, "subscript out of range (dynamic arrays take 1 index)");
        }
        if idxs.len() != self.dims.len() {
            return err(9, "wrong number of array subscripts");
        }
        let mut flat = 0usize;
        for (i, &ix) in idxs.iter().enumerate() {
            let zero_based = ix - self.lower;
            if zero_based < 0 || zero_based as usize >= self.dims[i] {
                return err(9, "subscript out of range");
            }
            flat = flat * self.dims[i] + zero_based as usize;
        }
        Ok(flat)
    }

    /// The position in `data` of a 1-D index (a dynamic array or a vector).
    pub(crate) fn index_1d(&self, ix: i64) -> ExecResult<usize> {
        let zero_based = ix - self.lower;
        if zero_based < 0 || zero_based as usize >= self.data.len() {
            return err(9, "subscript out of range");
        }
        Ok(zero_based as usize)
    }
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// A trappable BASIC runtime error (VB-compatible numbers where possible).
#[derive(Clone, Debug)]
pub struct VbError {
    pub number: i32,
    pub description: String,
    /// The source line the error happened on, when the interpreter knows it
    /// (a host's own error has none until the statement that raised it is
    /// reached).
    pub line: Option<usize>,
}

// ---------------------------------------------------------------------------
// Output abstraction (console / test buffers / future GPUI bridge)
// ---------------------------------------------------------------------------

/// Where `Print` / `MsgBox` output goes and where `InputBox` reads from.
pub trait Output {
    fn write(&mut self, s: &str);
    /// Primary display dimensions in logical pixels and VB twips per pixel.
    /// Headless output hosts default to 1024x768 logical pixels at 96 DPI.
    fn screen_metrics(&self) -> (f64, f64, f64, f64) {
        (1024.0, 768.0, 15.0, 15.0)
    }
    /// Application identity supplied by a host; defaults to the current process.
    fn application_identity(&self) -> Option<(String, String)> {
        None
    }
    fn read_line(&mut self) -> Option<String> {
        None
    }
    /// The native file dialog behind `OpenFileDialog` / `SaveFileDialog`:
    /// the path chosen, or `None` when cancelled (or no dialog is shown).
    /// `filter` is a semicolon list of patterns such as `*.bas;*.oxproj`.
    fn choose_file(&mut self, _filter: &str, _save: bool) -> Option<String> {
        None
    }
    /// `MsgBox prompt, buttons`: show `prompt` with the buttons `buttons` asks
    /// for (VB's button set in its low bits, and icon in the next bits), and
    /// return the result: the VB code of the button chosen (`vbOK` 1, `vbYes`
    /// 6, `vbCancel` 2...). The default writes the prompt to the output, the
    /// console form, and answers with the first button of the set.
    fn message_box(&mut self, prompt: &str, buttons: i32) -> i32 {
        self.write(prompt);
        self.write("\n");
        message_box_default_answer(buttons)
    }
}

/// The VB result of the first button of a `MsgBox` button set: OK for the
/// OK-only and OK-Cancel sets, Abort for Abort-Retry-Ignore, Yes for the
/// Yes/No sets. The console form answers this without asking anyone.
pub fn message_box_default_answer(buttons: i32) -> i32 {
    match buttons & 0x7 {
        2 => 3,     // vbAbortRetryIgnore: Abort
        3 | 4 => 6, // vbYesNoCancel, vbYesNo: Yes
        5 => 4,     // vbRetryCancel: Retry
        _ => 1,     // vbOKOnly, vbOKCancel: OK
    }
}

/// Standard console implementation.
pub struct ConsoleOutput;

impl Output for ConsoleOutput {
    fn write(&mut self, s: &str) {
        print!("{}", s);
        use std::io::Write;
        let _ = std::io::stdout().flush();
    }
    fn read_line(&mut self) -> Option<String> {
        let mut line = String::new();
        match std::io::stdin().read_line(&mut line) {
            Ok(0) => None,
            Ok(_) => Some(line.trim_end_matches(['\r', '\n']).to_string()),
            Err(_) => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Interpreter state
// ---------------------------------------------------------------------------

pub(crate) enum Flow {
    Normal,
    ExitDo,
    ExitFor,
    ExitProc,
    Goto(String),
    /// `Resume Next` — continue after the statement that raised the error.
    ResumeNext,
    /// `Resume` — retry the statement that raised the error.
    ResumeRetry,
    /// `Resume <label>`
    ResumeLabel(String),
    /// `End` statement: stop the program.
    Halt,
    /// `Return`: ends the subroutine (a `GoSub`) that is running it.
    Return(usize),
}

pub(crate) enum ErrMode {
    None,
    ResumeNext,
    Goto(String),
}

pub(crate) struct Frame {
    #[allow(dead_code)]
    name: String,
    module_name: Option<String>,
    is_main: bool,
    locals: NameMap<Rc<RefCell<Variant>>>,
    local_types: NameMap<String>,
    ret_name: Option<String>,
    ret: Variant,
    err_mode: ErrMode,
    /// Index (in the block that trapped the error) of the failing statement.
    err_pos: usize,
    err_number: i32,
    err_desc: String,
    /// Source line of the statement about to execute (debugger support).
    current_line: usize,
    /// The statements `GoSub` finds its labels in: the module's, or the
    /// procedure's own body.
    body: Rc<Vec<Stmt>>,
    /// How many `GoSub`s are running in this frame (a `Return` needs one).
    gosub_depth: usize,
    /// Current class instance for a method/property call (`Me`).
    instance: Option<Rc<RefCell<ClassInstance>>>,
}

impl Frame {
    fn main(body: Rc<Vec<Stmt>>) -> Frame {
        Frame {
            name: String::new(),
            module_name: None,
            is_main: true,
            locals: NameMap::default(),
            local_types: NameMap::default(),
            ret_name: None,
            ret: Variant::Empty,
            err_mode: ErrMode::None,
            err_pos: 0,
            err_number: 0,
            err_desc: String::new(),
            current_line: 0,
            body,
            gosub_depth: 0,
            instance: None,
        }
    }

    fn proc(decl: &ProcDecl, instance: Option<Rc<RefCell<ClassInstance>>>) -> Frame {
        // lowered once: the frame's name and its return name are the same
        let lowered = decl.name.to_lowercase();
        let returns = matches!(decl.kind, ProcKind::Function | ProcKind::PropertyGet);
        Frame {
            name: lowered.clone(),
            module_name: decl.owner_module.clone(),
            is_main: false,
            // sized for the parameters (a zero-parameter call allocates nothing)
            locals: NameMap::with_capacity_and_hasher(decl.params.len(), Default::default()),
            local_types: NameMap::with_capacity_and_hasher(decl.params.len(), Default::default()),
            ret_name: returns.then_some(lowered),
            ret: Variant::Empty,
            err_mode: ErrMode::None,
            err_pos: 0,
            err_number: 0,
            err_desc: String::new(),
            current_line: 0,
            body: decl.body.clone(),
            gosub_depth: 0,
            instance,
        }
    }
}

/// A host object as the program names it: `Label1`, or one element of a
/// control array, `Command1(2)`.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectRef {
    pub name: String,
    pub index: Option<i32>,
}

/// Objects the program can reach by name — a form's controls, so
/// `Label1.Caption = "x"`, `n = List1.ListCount` and `List1.AddItem "a"`
/// read and change the live form. The interpreter asks the host first
/// for every `Name.Member` whose `Name` is not a variable, and keeps its
/// own errors for the names the host doesn't know. A sub-object's member
/// arrives as a dotted property: `Label1.Font.Bold` is `Font.Bold`.
pub trait ObjectHost {
    /// Whether `name` (case-insensitive) is an object of this host.
    fn has_object(&self, name: &str) -> bool;
    /// Read `object.property`; `args` are a parameterised property's
    /// indexes (`List1.List(0)`).
    fn get(&mut self, object: &ObjectRef, property: &str, args: &[Variant]) -> ExecResult<Variant>;
    /// Write `object.property = value`.
    fn set(
        &mut self,
        object: &ObjectRef,
        property: &str,
        args: &[Variant],
        value: Variant,
    ) -> ExecResult<()>;
    /// Call `object.method args` (`List1.AddItem "a"`, `Text1.SetFocus`).
    fn call(&mut self, object: &ObjectRef, method: &str, args: &[Variant]) -> ExecResult<Variant>;
    /// The form whose code is running (so a bare `Label1` means *its*
    /// control). Empty when no form's code is.
    fn context(&self) -> String {
        String::new()
    }
    /// The interpreter entered code that belongs to form `ctx`.
    fn set_context(&mut self, _ctx: &str) {}
    /// The events the program's own statements raised since the last call
    /// (`Text1.Text = "x"` raises `Text1_Change`, as in VB), oldest first.
    /// The interpreter runs their handlers straight after the statement.
    fn take_raised(&mut self) -> Vec<RaisedEvent> {
        Vec::new()
    }
    /// `Unload object` is about to run: the name of the form it unloads, if
    /// that form is loaded, so its `Form_QueryUnload` and `Form_Unload`
    /// handlers can run first (and cancel it). Hosts without forms: `None`.
    fn unloading_form(&self, _object: &ObjectRef) -> Option<String> {
        None
    }
    /// Draw `shape` on `object` (`None`: the form whose code runs), its
    /// coordinates already worked out (a `Step` added to `CurrentX/Y`).
    /// Hosts that can't draw raise 438.
    fn draw(&mut self, _object: Option<&ObjectRef>, _shape: DrawCmd) -> ExecResult<()> {
        Err(VbError {
            number: 438,
            description: "object doesn't support this property or method".into(),
            line: None,
        })
    }
    /// `CurrentX` / `CurrentY` of `object` (`None`: the form), where a
    /// `Step` counts from.
    fn current_point(&self, _object: Option<&ObjectRef>) -> (f32, f32) {
        (0.0, 0.0)
    }
    /// `Print` onto `object` (`None`: the form whose code runs): one item
    /// per printed expression, its text and the separator after it. The
    /// line is ended (and `CurrentX` reset) unless the last item has a
    /// separator. Hosts that can't print raise 438.
    fn print_text(&mut self, _object: Option<&ObjectRef>, _items: &[PrintText]) -> ExecResult<()> {
        Err(VbError {
            number: 438,
            description: "object doesn't support this property or method".into(),
            line: None,
        })
    }
}

/// One item of a `Print` onto an object: the text it printed and the
/// separator (`;` or `,`) that follows it. An item with `None` ends the
/// line; a trailing `Print x;` separator is the last item's.
#[derive(Debug, Clone, PartialEq)]
pub struct PrintText {
    pub text: String,
    pub sep: Option<char>,
}

/// A shape a graphics statement draws, in the drawing's own coordinates
/// (pixels from its top-left). `color` is `None` for the drawing's
/// `ForeColor`.
#[derive(Debug, Clone, PartialEq)]
pub enum DrawCmd {
    Line {
        from: (f32, f32),
        to: (f32, f32),
        color: Option<u32>,
        /// 0 a line, 1 a box, 2 a filled box.
        boxed: u8,
    },
    PSet {
        at: (f32, f32),
        color: Option<u32>,
    },
    Circle {
        center: (f32, f32),
        radius: f32,
        color: Option<u32>,
        /// An arc from `start` to `end` (radians); negative values also
        /// draw the radius to that end (a pie slice), as in VB.
        start: Option<f32>,
        end: Option<f32>,
        /// Height over width (1 a circle).
        aspect: f32,
    },
}

/// An event a host object raised by itself (a property change made by the
/// program), for the interpreter to run.
#[derive(Debug, Clone)]
pub struct RaisedEvent {
    /// The form the control is on (handlers of a project's forms are
    /// called `Form2__Text1_Change` in the combined program).
    pub form: String,
    /// The handler as the form's code names it, e.g. `Text1_Change`.
    pub handler: String,
    pub args: Vec<Variant>,
}

#[cfg(feature = "jit")]
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct WhileCacheKey {
    condition_site: usize,
    body_site: usize,
    names: Vec<String>,
    kinds: Vec<crate::jit_float::NameKind>,
}

#[cfg(feature = "jit")]
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct ProcCacheKey {
    name: String,
    body_site: usize,
    slots: Vec<String>,
}

/// The OxidizedBASIC interpreter.
pub struct Interpreter<'out> {
    /// The folder relative file names (`LoadPicture("logo.png")`) are in:
    /// the project's, when run from the IDE.
    pub base_dir: Option<std::path::PathBuf>,
    /// Optional application directory/name exposed by `App`.
    pub app_identity: Option<(String, String)>,
    pub(crate) decls: Vec<Rc<ProcDecl>>,
    pub(crate) proc_index: NameMap<usize>,
    /// `Declare`d native procedures, by lower-case name.
    /// The opened native libraries that `foreign` procedures call into.
    pub(crate) libraries: crate::foreign::Libraries,

    pub(crate) foreign: std::collections::HashMap<String, oxbasic_ast::ForeignDecl>,
    top_level: Rc<Vec<Stmt>>,
    pub(crate) globals: NameMap<Rc<RefCell<Variant>>>,
    pub(crate) global_types: NameMap<String>,
    pub(crate) constants: NameMap<Variant>,
    /// User-defined `Type`s: each field's name, its declared type, and (for an
    /// array field) its element counts, resolved when the type is declared.
    pub(crate) user_types: NameMap<Vec<TypeField>>,
    classes: HashMap<String, Rc<ClassDecl>>,
    pub(crate) out: &'out mut dyn Output,
    pub(crate) option_explicit: bool,
    /// `Option Compare Text`: string comparisons ignore case.
    pub(crate) option_compare_text: bool,
    /// The type `DefInt`/`DefStr`/... gives an undeclared name by its first
    /// letter (index 0 = `a`), or `None` for the default Variant.
    pub(crate) def_types: [Option<String>; 26],
    /// `Option Base 0|1`: the lowest index of an array declared from now on.
    pub(crate) option_base: i64,
    pub(crate) rng: Cell<u64>,
    pub(crate) depth: usize,
    /// Debugger: source lines with breakpoints (shared with the IDE).
    breakpoints: Option<std::sync::Arc<std::sync::Mutex<std::collections::HashSet<usize>>>>,
    /// Debugger: pause again when execution returns to this call depth.
    step_depth: Option<usize>,
    /// Debugger: called when a breakpoint or step lands.
    debug_hook: Option<DebugHook>,
    /// The objects `Name.Member` resolves against (a form's controls).
    objects: Option<Rc<RefCell<dyn ObjectHost>>>,
    /// `End` ran: the program is over, wherever it was.
    ended: bool,
    /// `DoEvents`: lets the host show what the program drew so far and
    /// hear a Stop; returns `false` to abort the program.
    doevents_hook: Option<Box<dyn FnMut() -> ExecResult<bool>>>,
    /// The objects of the `With` blocks being run, innermost last.
    with_stack: Vec<Expr>,
    /// The files the program has open, by number (`Open ... As #n`).
    pub(crate) files: files::FileTable,
    /// The interpreter-local working folder. `ChDir` changes this without
    /// changing the host process (or any other running BASIC program).
    working_dir: Option<std::path::PathBuf>,
    /// The remaining names from the last `Dir(pattern)` call.
    dir_results: std::collections::VecDeque<String>,
    /// Compiled `While` functions, by loop site (body address) and per-name
    /// kinds, so a loop entered many times compiles once instead of per entry.
    #[cfg(feature = "jit")]
    jit_while_cache: std::collections::HashMap<WhileCacheKey, std::rc::Rc<WhileCompiled>>,
    /// Callback-driven counted-loop controllers, compiled once per step.
    #[cfg(feature = "jit")]
    jit_callback_for: std::collections::HashMap<i64, std::rc::Rc<crate::jit::CallbackFor>>,
    /// One callback-driven controller shared by all While sites.
    #[cfg(feature = "jit")]
    jit_callback_while: Option<Rc<crate::jit::CallbackWhile>>,
    /// One callback-driven controller shared by all `For Each` sites.
    #[cfg(feature = "jit")]
    jit_callback_for_each: Option<Rc<crate::jit::CallbackForEach>>,
    /// Completed native loop executions, excluding callback and partial runs.
    #[cfg(feature = "jit")]
    jit_native_loop_runs: usize,
    /// Completed callback-controller loop invocations.
    #[cfg(feature = "jit")]
    jit_callback_loop_runs: usize,
    /// Cached compiled scalar-Long procedure bodies.
    #[cfg(feature = "jit")]
    jit_procs: std::collections::HashMap<ProcCacheKey, std::rc::Rc<crate::jit::CompiledProc>>,
    /// Number of counted-loop compilations that expanded supported Sub calls.
    #[cfg(feature = "jit")]
    jit_loops_with_inlined_subs: usize,
    /// Number of counted-loop compilations that expanded supported Functions.
    #[cfg(feature = "jit")]
    jit_loops_with_inlined_functions: usize,
}

/// A compiled `While` loop, by the kind of its names. Cached per loop site
/// and kinds, so a loop entered many times compiles once.
#[cfg(feature = "jit")]
enum WhileCompiled {
    Long(crate::jit::Compiled),
    Float(crate::jit_float::FloatWhile),
    Mixed(crate::jit_mixed::MixedWhile),
    /// A mixed `For` loop; its key includes the step, which is a constant of the compile.
    MixedFor(crate::jit_mixed::MixedWhile),
}

#[cfg(feature = "jit")]
struct ForCallbackContext<'a, 'out> {
    interpreter: *mut Interpreter<'out>,
    frame: *mut Frame,
    body: &'a [Stmt],
    counter: &'a str,
    result: Option<ExecResult<Flow>>,
}

#[cfg(feature = "jit")]
struct ForEachCallbackContext<'items, 'body, 'out> {
    interpreter: *mut Interpreter<'out>,
    frame: *mut Frame,
    body: &'body [Stmt],
    variable: &'body str,
    items: &'items [Variant],
    index: usize,
    result: Option<ExecResult<Flow>>,
}

#[cfg(feature = "jit")]
struct WhileCallbackContext<'a, 'out> {
    interpreter: *mut Interpreter<'out>,
    frame: *mut Frame,
    condition: Option<&'a Expr>,
    body: &'a [Stmt],
    test_after: bool,
    until: bool,
    result: Option<ExecResult<Flow>>,
}

#[cfg(feature = "jit")]
pub(crate) unsafe extern "C" fn jit_while_callback(opaque: *mut std::ffi::c_void) -> i64 {
    if opaque.is_null() {
        return 1;
    }
    let context = &mut *(opaque as *mut WhileCallbackContext<'_, '_>);
    let interpreter = &mut *context.interpreter;
    let frame = &mut *context.frame;
    if !context.test_after {
        if let Some(condition) = context.condition {
            let value = match interpreter.eval(condition, frame).and_then(|v| to_bool(&v)) {
                Ok(value) => value,
                Err(error) => {
                    context.result = Some(Err(error));
                    return 1;
                }
            };
            if context.until == value {
                context.result = Some(Ok(Flow::Normal));
                return 1;
            }
        }
    }
    match interpreter.exec_block(context.body, frame) {
        Ok(Flow::Normal) => {
            if context.test_after {
                if let Some(condition) = context.condition {
                    let value = match interpreter.eval(condition, frame).and_then(|v| to_bool(&v)) {
                        Ok(value) => value,
                        Err(error) => {
                            context.result = Some(Err(error));
                            return 1;
                        }
                    };
                    if context.until == value {
                        context.result = Some(Ok(Flow::Normal));
                        return 1;
                    }
                }
            }
            0
        }
        Ok(Flow::ExitDo) => {
            context.result = Some(Ok(Flow::Normal));
            1
        }
        Ok(flow) => {
            context.result = Some(Ok(flow));
            1
        }
        Err(error) => {
            context.result = Some(Err(error));
            1
        }
    }
}

#[cfg(feature = "jit")]
pub(crate) unsafe extern "C" fn jit_for_callback(
    opaque: *mut std::ffi::c_void,
    slots: *mut i64,
) -> i64 {
    if opaque.is_null() || slots.is_null() {
        return 1;
    }
    let context = &mut *(opaque as *mut ForCallbackContext<'_, '_>);
    let interpreter = &mut *context.interpreter;
    let frame = &mut *context.frame;
    let current = *slots;
    if let Err(error) = interpreter.set_var(frame, context.counter, Variant::Long(current)) {
        context.result = Some(Err(error));
        return 1;
    }
    match interpreter.exec_block(context.body, frame) {
        Ok(Flow::Normal) => match interpreter.lookup_rc(frame, context.counter) {
            Some(value) => match to_i64(&value.borrow()) {
                Ok(value) => {
                    *slots = value;
                    0
                }
                Err(error) => {
                    context.result = Some(Err(error));
                    1
                }
            },
            None => {
                context.result = Some(err(13, "missing For counter in callback"));
                1
            }
        },
        Ok(Flow::ExitFor) => {
            context.result = Some(Ok(Flow::Normal));
            1
        }
        Ok(flow) => {
            context.result = Some(Ok(flow));
            1
        }
        Err(error) => {
            context.result = Some(Err(error));
            1
        }
    }
}

#[cfg(feature = "jit")]
pub(crate) unsafe extern "C" fn jit_for_each_callback(opaque: *mut std::ffi::c_void) -> i64 {
    if opaque.is_null() {
        return 1;
    }
    let context = &mut *(opaque as *mut ForEachCallbackContext<'_, '_, '_>);
    let Some(item) = context.items.get(context.index).cloned() else {
        context.result = Some(Ok(Flow::Normal));
        return 1;
    };
    context.index += 1;
    let interpreter = &mut *context.interpreter;
    let frame = &mut *context.frame;
    if let Err(error) = interpreter.set_var(frame, context.variable, item) {
        context.result = Some(Err(error));
        return 1;
    }
    match interpreter.exec_block(context.body, frame) {
        Ok(Flow::Normal) => {
            if context.index >= context.items.len() {
                context.result = Some(Ok(Flow::Normal));
                1
            } else {
                0
            }
        }
        Ok(Flow::ExitFor) => {
            context.result = Some(Ok(Flow::Normal));
            1
        }
        Ok(flow) => {
            context.result = Some(Ok(flow));
            1
        }
        Err(error) => {
            context.result = Some(Err(error));
            1
        }
    }
}

/// Debugger pause notification: where execution stopped and what the
/// variables hold (values rendered as display strings).
#[derive(Clone, Debug)]
pub struct PausedInfo {
    /// 1-based source line of the statement about to execute.
    pub line: usize,
    /// Procedure name ("" for module-level code).
    pub proc: String,
    /// Current call depth (0 = module level).
    pub depth: usize,
    /// Local variables of the current frame: (name, display value).
    pub locals: Vec<(String, String)>,
    /// Module-level (global) variables: (name, display value).
    pub globals: Vec<(String, String)>,
}

/// The debugger's hook: called at each pause with the state, and it answers
/// with what to do next.
pub type DebugHook = Box<dyn FnMut(&PausedInfo) -> DebugAction>;

/// What the debugger tells the interpreter to do after a pause.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugAction {
    /// Run until the next breakpoint.
    Continue,
    /// Execute the current statement, then pause at the next statement
    /// at the same (or shallower) call depth.
    StepOver,
    /// Execute the current statement, then pause at the next statement at
    /// any call depth, so a sub or function called here is entered.
    StepInto,
    /// Stop the program.
    Abort,
}

/// Trappable "execution aborted by the debugger" error number.
pub const DEBUG_ABORT: i32 = 9998;

/// Parse and run a whole program against an output sink.
pub fn run_program(prog: &Program, out: &mut dyn Output) -> ExecResult<()> {
    let mut it = Interpreter::new(prog, out);
    it.run()
}

/// Convenience: parse source and run it.
pub fn run_source(src: &str, out: &mut dyn Output) -> Result<(), String> {
    let prog = oxbasic_parser::parse(src)?;
    run_program(&prog, out).map_err(|e| e.to_string())
}

impl std::fmt::Display for VbError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.line {
            Some(line) => write!(
                f,
                "runtime error {}: {} on line {}",
                self.number, self.description, line
            ),
            None => write!(f, "runtime error {}: {}", self.number, self.description),
        }
    }
}

pub type ExecResult<T> = Result<T, VbError>;

pub(crate) fn err<T>(number: i32, description: &str) -> ExecResult<T> {
    Err(VbError {
        number,
        description: description.to_string(),
        line: None,
    })
}

fn fs_error(path: &str, error: std::io::Error) -> VbError {
    let number = match error.kind() {
        std::io::ErrorKind::NotFound => 53,
        std::io::ErrorKind::AlreadyExists => 58,
        std::io::ErrorKind::PermissionDenied => 70,
        std::io::ErrorKind::DirectoryNotEmpty => 75,
        _ => 75,
    };
    VbError {
        number,
        description: format!("Path/File access error: {path} {error}"),
        line: None,
    }
}

impl<'out> Interpreter<'out> {
    /// Resolve a BASIC path relative to the interpreter-local current folder,
    /// then the project folder supplied by the host, without changing process
    /// state. Absolute paths pass through unchanged.
    fn file_path(&self, path: &str) -> std::path::PathBuf {
        let path = std::path::PathBuf::from(path);
        if path.is_absolute() {
            path
        } else if let Some(dir) = &self.working_dir {
            dir.join(path)
        } else if let Some(dir) = &self.base_dir {
            dir.join(path)
        } else {
            path
        }
    }

    fn current_dir(&self) -> ExecResult<String> {
        let dir = match &self.working_dir {
            Some(dir) => dir.clone(),
            None => match &self.base_dir {
                Some(dir) => dir.clone(),
                None => std::env::current_dir().map_err(|e| fs_error("", e))?,
            },
        };
        Ok(dir.to_string_lossy().into_owned())
    }

    fn change_dir(&mut self, path: &str) -> ExecResult<()> {
        let full = self.file_path(path);
        if !full.is_dir() {
            return err(76, "Path not found");
        }
        self.working_dir = Some(full);
        self.dir_results.clear();
        Ok(())
    }

    fn file_len(&self, path: &str) -> ExecResult<i64> {
        self.file_path(path)
            .metadata()
            .map(|m| m.len() as i64)
            .map_err(|_| err::<i64>(53, &format!("File not found: {path}")).unwrap_err())
    }

    fn file_date_time(&self, path: &str) -> ExecResult<f64> {
        let modified = self
            .file_path(path)
            .metadata()
            .map_err(|_| {
                err::<std::fs::Metadata>(53, &format!("File not found: {path}")).unwrap_err()
            })?
            .modified()
            .map_err(|e| fs_error(path, e))?;
        let seconds = modified
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        to_date(seconds / 86400.0 + 25569.0)
    }

    /// `Dir(pattern [, attributes])` then `Dir()`: enumerate sorted basenames.
    /// Only `vbDirectory` (16) is recognised; the unsupported attribute bits
    /// are ignored on POSIX filesystems as requested.
    fn dir(&mut self, pattern: Option<&str>, attributes: i64) -> ExecResult<String> {
        if let Some(pattern) = pattern {
            let full = self.file_path(pattern);
            let parent = full.parent().unwrap_or_else(|| std::path::Path::new("."));
            let mask = full.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let include_dirs = attributes & 16 != 0;
            let mut names = std::fs::read_dir(parent)
                .map_err(|_| err::<std::fs::ReadDir>(76, "Path not found").unwrap_err())?
                .filter_map(Result::ok)
                .filter_map(|entry| {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    let is_dir = entry.file_type().ok().is_some_and(|ty| ty.is_dir());
                    (pattern_matches(&name, mask) && (!is_dir || include_dirs)).then_some(name)
                })
                .collect::<Vec<_>>();
            names.sort_by_key(|name| name.to_ascii_lowercase());
            self.dir_results = names.into();
        }
        Ok(self.dir_results.pop_front().unwrap_or_default())
    }

    fn file_copy(&self, source: &str, destination: &str) -> ExecResult<()> {
        std::fs::copy(self.file_path(source), self.file_path(destination))
            .map(|_| ())
            .map_err(|e| fs_error(source, e))
    }

    fn rename_file(&self, source: &str, destination: &str) -> ExecResult<()> {
        std::fs::rename(self.file_path(source), self.file_path(destination))
            .map_err(|e| fs_error(source, e))
    }

    fn kill_file(&self, pattern: &str) -> ExecResult<()> {
        let full = self.file_path(pattern);
        let parent = full.parent().unwrap_or_else(|| std::path::Path::new("."));
        let mask = full.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let matches = std::fs::read_dir(parent)
            .map_err(|e| fs_error(pattern, e))?
            .filter_map(Result::ok)
            .filter(|entry| {
                entry.file_type().ok().is_some_and(|ty| ty.is_file())
                    && pattern_matches(&entry.file_name().to_string_lossy(), mask)
            })
            .collect::<Vec<_>>();
        if matches.is_empty() {
            return err(53, &format!("File not found: {pattern}"));
        }
        for entry in matches {
            std::fs::remove_file(entry.path()).map_err(|e| fs_error(pattern, e))?;
        }
        Ok(())
    }

    fn make_dir(&self, path: &str) -> ExecResult<()> {
        std::fs::create_dir(self.file_path(path)).map_err(|e| fs_error(path, e))
    }

    fn remove_dir(&self, path: &str) -> ExecResult<()> {
        std::fs::remove_dir(self.file_path(path)).map_err(|e| fs_error(path, e))
    }

    pub fn new(prog: &Program, out: &'out mut dyn Output) -> Interpreter<'out> {
        let app_identity = out.application_identity();
        let mut it = Interpreter {
            libraries: crate::foreign::Libraries::new(),

            decls: Vec::new(),
            proc_index: NameMap::default(),
            foreign: std::collections::HashMap::new(),
            top_level: Rc::default(),
            globals: NameMap::default(),
            global_types: NameMap::default(),
            constants: builtin_constants(),
            user_types: NameMap::default(),
            classes: HashMap::new(),
            out,
            option_explicit: false,
            option_compare_text: false,
            def_types: Default::default(),
            option_base: 0,
            rng: Cell::new(0x9E3779B97F4A7C15),
            depth: 0,
            breakpoints: None,
            step_depth: None,
            debug_hook: None,
            objects: None,
            ended: false,
            doevents_hook: None,
            with_stack: Vec::new(),
            files: files::FileTable::default(),
            working_dir: None,
            dir_results: std::collections::VecDeque::new(),
            #[cfg(feature = "jit")]
            jit_while_cache: std::collections::HashMap::new(),
            #[cfg(feature = "jit")]
            jit_callback_for: std::collections::HashMap::new(),
            #[cfg(feature = "jit")]
            jit_callback_while: None,
            #[cfg(feature = "jit")]
            jit_callback_for_each: None,
            #[cfg(feature = "jit")]
            jit_native_loop_runs: 0,
            #[cfg(feature = "jit")]
            jit_callback_loop_runs: 0,
            #[cfg(feature = "jit")]
            jit_procs: std::collections::HashMap::new(),
            #[cfg(feature = "jit")]
            jit_loops_with_inlined_subs: 0,
            #[cfg(feature = "jit")]
            jit_loops_with_inlined_functions: 0,
            base_dir: None,
            app_identity,
        };
        it.add_program(prog);
        it
    }

    /// Install the host whose objects (a form's controls) the program's
    /// `Name.Member` reads, writes and calls go to. The caller keeps its
    /// own `Rc` to see what the program changed.
    pub fn set_object_host(&mut self, host: Rc<RefCell<dyn ObjectHost>>) {
        self.objects = Some(host);
    }

    /// Register declarations (also used by the REPL).
    pub fn add_program(&mut self, prog: &Program) {
        // Replacing or reallocating AST nodes invalidates address-based keys.
        #[cfg(feature = "jit")]
        self.jit_while_cache.clear();
        for item in &prog.items {
            match item {
                Item::Proc(p) => {
                    self.register_proc(p.clone());
                }
                Item::Class(class) => {
                    let key = class.name.to_lowercase();
                    if self.classes.contains_key(&key) {
                        continue;
                    }
                    self.register_class(class.clone());
                }
                Item::Stmt(s) => {
                    self.register_declaration(s);
                    Rc::make_mut(&mut self.top_level).push((**s).clone());
                }
                Item::Declare(d) => {
                    self.register_foreign(d.clone());
                }
            }
        }
    }

    /// Record a `Declare`d foreign procedure, so a call to its name runs the
    /// native function instead of a BASIC body.
    fn register_foreign(&mut self, d: oxbasic_ast::ForeignDecl) {
        self.foreign.insert(d.name.to_lowercase(), d);
    }

    /// A `Type` or `Enum` is known from the moment the program is loaded, so
    /// procedures and code above it can use it: the type's fields are kept,
    /// the enum's members become named constants.
    fn register_declaration(&mut self, s: &Stmt) {
        match s {
            Stmt::ClassDecl(class) => self.register_class((**class).clone()),
            Stmt::TypeDecl { name, fields } => {
                // a field's bounds are constant expressions: resolve them now
                let mut resolved = Vec::with_capacity(fields.len());
                for fd in fields {
                    let dims = match &fd.dims {
                        None => None,
                        Some(exprs) => {
                            let mut ds = Vec::new();
                            for e in exprs {
                                let mut f = Frame::main(Rc::new(Vec::new()));
                                let upper =
                                    self.eval(e, &mut f).and_then(|v| to_i64(&v)).unwrap_or(0);
                                ds.push((upper - self.option_base + 1).max(0) as usize);
                            }
                            Some(ds)
                        }
                    };
                    resolved.push(TypeField {
                        name: fd.name.to_lowercase(),
                        dims,
                        ty: fd.ty.clone(),
                    });
                }
                self.user_types.insert(name.to_lowercase(), resolved);
            }
            Stmt::EnumDecl { members, .. } => {
                for (member, value) in members {
                    // the values are constant expressions: evaluate them now
                    let mut f = Frame::main(Rc::new(Vec::new()));
                    if let Ok(v) = self.eval(value, &mut f) {
                        self.constants.insert(member.to_lowercase(), v);
                    }
                }
            }
            Stmt::DefType(ranges) => self.register_def_types(ranges),
            _ => {}
        }
    }

    fn register_class(&mut self, class: ClassDecl) {
        let key = class.name.to_lowercase();
        if self.classes.contains_key(&key) {
            return;
        }
        for member in &class.members {
            self.register_proc(member.clone());
        }
        self.classes.insert(key, Rc::new(class));
    }

    fn register_proc(&mut self, decl: ProcDecl) {
        let key = match decl.owner_class.as_deref() {
            Some(owner) => member_lookup_key(
                owner,
                &decl.name,
                matches!(
                    decl.kind,
                    ProcKind::PropertyGet | ProcKind::PropertyLet | ProcKind::PropertySet
                )
                .then_some(decl.kind),
            ),
            None => proc_key(None, &decl.name),
        };
        if decl.owner_class.is_none() || !self.proc_index.contains_key(&key) {
            self.proc_index.insert(key, self.decls.len());
            self.decls.push(Rc::new(decl));
        } else {
            let idx = self.proc_index[&key];
            self.decls[idx] = Rc::new(decl);
        }
    }

    fn call_instance_decl(
        &mut self,
        index: usize,
        instance: Rc<RefCell<ClassInstance>>,
        values: &[Variant],
    ) -> ExecResult<Variant> {
        if self.depth > 400 {
            return err(28, "out of stack space");
        }
        let decl = self.decls[index].clone();
        if values.len() != decl.params.len() {
            return err(450, &format!("wrong number of arguments for {}", decl.name));
        }
        let mut frame = Frame::proc(&decl, Some(instance.clone()));
        frame.name = format!(
            "{}::{}",
            instance.borrow().class_name,
            decl.name.to_lowercase()
        );
        for (param, value) in decl.params.iter().zip(values) {
            let value = match &param.ty {
                Some(ty) => coerce_typed(value, ty)?,
                None => value.clone(),
            };
            frame
                .locals
                .insert(param.name.to_lowercase(), Rc::new(RefCell::new(value)));
            if let Some(ty) = &param.ty {
                frame
                    .local_types
                    .insert(param.name.to_lowercase(), ty.to_lowercase());
            }
        }
        self.depth += 1;
        let result = self.exec_block(&decl.body, &mut frame);
        self.depth -= 1;
        result?;
        Ok(frame.ret)
    }

    /// The class instance `obj` names, but never a host object: a control or a
    /// control-array element (`Cmd(1)`) is the host's, so it is not evaluated as
    /// a value (which would call a procedure of that name).
    fn class_instance_not_host(
        &mut self,
        obj: &Expr,
        frame: &mut Frame,
    ) -> ExecResult<Option<Rc<RefCell<ClassInstance>>>> {
        if self.object_ref(obj, frame)?.is_some() {
            return Ok(None);
        }
        self.class_instance(obj, frame)
    }

    fn class_instance(
        &mut self,
        expr: &Expr,
        frame: &mut Frame,
    ) -> ExecResult<Option<Rc<RefCell<ClassInstance>>>> {
        // a host control or control-array element is never a class instance
        // `Me` is a class instance only inside a class member. In a form's
        // handler (a host is attached) it is the form, which the host resolves.
        if matches!(expr, Expr::Var(name) if name.eq_ignore_ascii_case("me")) {
            if frame.instance.is_none() && self.objects.is_none() {
                return err(91, "Me is only valid inside a class member");
            }
            return Ok(frame.instance.clone());
        }
        if matches!(expr, Expr::Var(name) if frame.instance.as_ref().is_some_and(|instance| name.eq_ignore_ascii_case(&instance.borrow().class_name)))
        {
            return frame.instance.clone().map(Some).ok_or_else(|| VbError {
                number: 91,
                description: "Me is only valid inside a class member".into(),
                line: None,
            });
        }
        match self.eval(expr, frame)? {
            Variant::Object(instance) => Ok(Some(instance)),
            _ => Ok(None),
        }
    }

    fn class_member_index(
        &self,
        instance: &ClassInstance,
        name: &str,
        kind: Option<ProcKind>,
    ) -> Option<usize> {
        self.proc_index
            .get(&member_lookup_key(&instance.class_name, name, kind))
            .copied()
    }

    fn private_member_accessible(&self, index: usize, caller: &Frame) -> bool {
        let decl = &self.decls[index];
        decl.visibility != ProcVisibility::Private
            || decl.owner_class.as_deref().is_some_and(|owner| {
                caller.instance.as_ref().is_some_and(|instance| {
                    instance.borrow().class_name.eq_ignore_ascii_case(owner)
                })
            })
    }

    fn private_member_error<T>(&self, name: &str) -> ExecResult<T> {
        err(
            438,
            &format!("object doesn't support this property or method: {}", name),
        )
    }

    fn call_property_get(
        &mut self,
        instance: Rc<RefCell<ClassInstance>>,
        name: &str,
        args: Vec<Variant>,
        caller: &Frame,
    ) -> ExecResult<Variant> {
        let class_name = instance.borrow().class_name.clone();
        let get_key = class_member_key(&class_name, name, ProcKind::PropertyGet);
        if let Some(index) = self.proc_index.get(&get_key).copied() {
            if !self.private_member_accessible(index, caller) {
                return self.private_member_error(name);
            }
            return self.call_instance_decl(index, instance, &args);
        }
        if let Some(field) = instance.borrow().fields.get(&name.to_lowercase()) {
            if args.is_empty() {
                return Ok(field.borrow().clone());
            }
        }
        err(
            438,
            &format!("object doesn't support this property: {}", name),
        )
    }

    fn call_class_member_by_name(
        &mut self,
        instance: Rc<RefCell<ClassInstance>>,
        name: &str,
        args: &[Expr],
        caller: &mut Frame,
    ) -> ExecResult<Variant> {
        let class_name = instance.borrow().class_name.clone();
        let field = instance.borrow().fields.get(&name.to_lowercase()).cloned();
        let keys = [
            class_member_key(&class_name, name, ProcKind::PropertyGet),
            proc_key(Some(&class_name), name),
        ];
        let Some(index) = keys
            .iter()
            .find_map(|key| self.proc_index.get(key).copied())
        else {
            if args.is_empty() {
                if let Some(field) = field {
                    return Ok(field.borrow().clone());
                }
            }
            return err(
                438,
                &format!("object doesn't support this property or method: {}", name),
            );
        };
        if !self.private_member_accessible(index, caller) {
            return self.private_member_error(name);
        }
        if self.decls[index].kind == ProcKind::Sub {
            return err(5, "Sub does not return a value");
        }
        let mut values = Vec::with_capacity(args.len());
        for arg in args {
            values.push(self.eval(arg, caller)?);
        }
        self.call_instance_decl(index, instance, &values)
    }

    fn call_class_method(
        &mut self,
        instance: Rc<RefCell<ClassInstance>>,
        name: &str,
        args: &[Expr],
        caller: &mut Frame,
    ) -> ExecResult<Variant> {
        let key = proc_key(Some(&instance.borrow().class_name), name);
        let Some(index) = self.proc_index.get(&key).copied() else {
            return err(
                438,
                &format!("object doesn't support this method: {}", name),
            );
        };
        if !self.private_member_accessible(index, caller) {
            return self.private_member_error(name);
        }
        let mut values = Vec::with_capacity(args.len());
        for arg in args {
            values.push(self.eval(arg, caller)?);
        }
        self.call_instance_decl(index, instance, &values)
    }

    fn call_property_set(
        &mut self,
        instance: Rc<RefCell<ClassInstance>>,
        name: &str,
        mut args: Vec<Variant>,
        value: Variant,
        object_set: bool,
        caller: &mut Frame,
    ) -> ExecResult<()> {
        let key = {
            let class_name = instance.borrow().class_name.clone();
            class_member_key(
                &class_name,
                name,
                if object_set {
                    ProcKind::PropertySet
                } else {
                    ProcKind::PropertyLet
                },
            )
        };
        let index = self.proc_index.get(&key).copied();
        let field = instance.borrow().fields.get(&name.to_lowercase()).cloned();
        if let Some(index) = index {
            if !self.private_member_accessible(index, caller) {
                return self.private_member_error(name);
            }
            args.push(value);
            self.call_instance_decl(index, instance, &args)?;
            return Ok(());
        }
        if args.is_empty() {
            if let Some(field) = field {
                *field.borrow_mut() = value;
                return Ok(());
            }
        }
        err(
            438,
            &format!("object doesn't support this property: {}", name),
        )
    }

    fn assign_object_variable(
        &mut self,
        name: &str,
        value: Variant,
        f: &mut Frame,
    ) -> ExecResult<()> {
        if let Variant::Object(instance) = &value {
            if let Some(expected) = self.declared_type(f, name) {
                if !matches!(expected.to_ascii_lowercase().as_str(), "variant" | "object")
                    && !instance.borrow().class_name.eq_ignore_ascii_case(&expected)
                {
                    return err(13, "type mismatch: object is not the declared class");
                }
            }
        } else if !matches!(value, Variant::Nothing) {
            return err(13, "type mismatch: Set requires an object");
        }
        let cell = self.lookup_rc(f, name).unwrap_or_else(|| {
            let cell = Rc::new(RefCell::new(Variant::Nothing));
            self.bind(f, name.to_lowercase(), cell.clone());
            cell
        });
        *cell.borrow_mut() = value;
        Ok(())
    }

    fn new_class_instance(&mut self, name: &str) -> ExecResult<Variant> {
        let Some(class) = self.classes.get(&name.to_lowercase()).cloned() else {
            return err(
                429,
                &format!("ActiveX component can't create object: {}", name),
            );
        };
        let mut fields = NameMap::default();
        for decl in &class.fields {
            let value = match decl.ty.as_deref() {
                Some(ty) if self.classes.contains_key(&ty.to_lowercase()) => {
                    self.new_class_instance(ty)?
                }
                Some(ty) => default_for_type(Some(ty)),
                None => Variant::Empty,
            };
            fields.insert(decl.name.to_lowercase(), Rc::new(RefCell::new(value)));
        }
        let instance = Rc::new(RefCell::new(ClassInstance {
            class_name: class.name.to_lowercase(),
            fields,
        }));
        if let Some(index) = self
            .proc_index
            .get(&proc_key(Some(&class.name), "Class_Initialize"))
            .copied()
        {
            self.call_instance_decl(index, instance.clone(), &[])?;
        }
        Ok(Variant::Object(instance))
    }

    pub fn run(&mut self) -> ExecResult<()> {
        let stmts = self.top_level.clone();
        let mut f = Frame::main(stmts.clone());
        let result = self.exec_block(&stmts, &mut f);
        // files are closed when the program ends, error or not, so output
        // that was buffered is written
        let closed = self.files.close_all();
        result?;
        closed?;
        Ok(())
    }

    /// Whether the program ran `End`. A caller serving events checks this
    /// after each call: `End` inside a nested `Sub` only unwinds that call,
    /// but the program as a whole is over.
    pub fn has_ended(&self) -> bool {
        self.ended
    }

    /// Number of user procedures whose numeric body has been compiled during
    /// this interpreter's lifetime. Used by runtime tests and JIT diagnostics.
    #[cfg(feature = "jit")]
    pub fn compiled_procedure_count(&self) -> usize {
        self.jit_procs.len()
    }

    /// Number of counted loops that expanded one or more eligible Sub calls.
    #[cfg(feature = "jit")]
    pub fn loops_with_inlined_sub_count(&self) -> usize {
        self.jit_loops_with_inlined_subs
    }

    /// Number of counted loops that expanded one or more eligible Functions.
    #[cfg(feature = "jit")]
    pub fn loops_with_inlined_function_count(&self) -> usize {
        self.jit_loops_with_inlined_functions
    }

    /// Number of completed native loop runs. Interpreter callbacks and loops
    /// that deoptimized partway through are not included.
    #[cfg(feature = "jit")]
    pub fn native_loop_run_count(&self) -> usize {
        self.jit_native_loop_runs
    }

    /// Number of completed callback-controller loop invocations. Their BASIC
    /// conditions and bodies still run through the interpreter.
    #[cfg(feature = "jit")]
    pub fn callback_loop_run_count(&self) -> usize {
        self.jit_callback_loop_runs
    }

    /// Execute one source snippet in the global (main) scope (REPL).
    pub fn repl_line(&mut self, src: &str) -> Result<(), String> {
        #[cfg(feature = "jit")]
        self.jit_while_cache.clear();
        let prog = oxbasic_parser::parse(src)?;
        let stmts: Vec<Stmt> = prog
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Proc(p) => {
                    self.register_proc(p.clone());
                    None
                }
                Item::Class(class) => {
                    self.register_class(class.clone());
                    None
                }
                Item::Declare(d) => {
                    self.register_foreign(d.clone());
                    None
                }
                Item::Stmt(s) => Some((**s).clone()),
            })
            .collect();
        let mut f = Frame::main(Rc::new(stmts.clone()));
        let result = self.exec_block(&stmts, &mut f);
        // This snippet's AST is about to be dropped.
        #[cfg(feature = "jit")]
        self.jit_while_cache.clear();
        result.map(|_| ()).map_err(|e| e.to_string())
    }

    /// Names of every user-defined `Sub`/`Function` (for event wiring).
    pub fn proc_names(&self) -> Vec<String> {
        self.decls.iter().map(|d| d.name.clone()).collect()
    }

    /// Share the breakpoint set with a debugger (e.g. the IDE). The set
    /// holds 1-based source line numbers and may be mutated while running.
    pub fn set_breakpoints(
        &mut self,
        breakpoints: std::sync::Arc<std::sync::Mutex<std::collections::HashSet<usize>>>,
    ) {
        self.breakpoints = Some(breakpoints);
    }

    /// Install the debugger pause hook. It is called whenever a
    /// breakpoint or a pending step lands, and decides how to proceed.
    /// Installing the hook also breaks at the first statement
    /// ("break on start").
    pub fn set_debug_hook(&mut self, hook: Box<dyn FnMut(&PausedInfo) -> DebugAction>) {
        self.debug_hook = Some(hook);
        self.step_depth = Some(0);
    }

    /// Install what `DoEvents` does: the host shows what the program has
    /// drawn so far and answers whether to go on (`false` aborts, as a
    /// Stop does). Without one, `DoEvents` does nothing.
    pub fn set_doevents_hook(&mut self, hook: Box<dyn FnMut() -> ExecResult<bool>>) {
        self.doevents_hook = Some(hook);
    }

    /// `DoEvents`: run the host's hook, if any.
    pub(crate) fn do_events(&mut self) -> ExecResult<()> {
        if let Some(hook) = self.doevents_hook.as_mut() {
            if !hook()? {
                return err(DEBUG_ABORT, "execution aborted by the debugger");
            }
        }
        self.run_raised_events()?;
        Ok(())
    }

    /// Debugger: called before each statement; blocks inside the hook.
    fn debug_check(&mut self, f: &mut Frame) -> ExecResult<()> {
        if self.debug_hook.is_none() {
            return Ok(());
        }
        let at_breakpoint = self
            .breakpoints
            .as_ref()
            .map(|b| {
                b.lock()
                    .map(|b| b.contains(&f.current_line))
                    .unwrap_or(false)
            })
            .unwrap_or(false);
        let step_due = match self.step_depth {
            Some(d) => self.depth <= d,
            None => false,
        };
        if !at_breakpoint && !step_due {
            return Ok(());
        }
        let info = PausedInfo {
            line: f.current_line,
            proc: f.name.clone(),
            depth: self.depth,
            locals: f
                .locals
                .iter()
                .map(|(k, v)| (k.clone(), debug_repr(&v.borrow())))
                .collect(),
            globals: self
                .globals
                .iter()
                .map(|(k, v)| (k.clone(), debug_repr(&v.borrow())))
                .collect(),
        };
        let action = (self.debug_hook.as_mut().unwrap())(&info);
        match action {
            DebugAction::Continue => self.step_depth = None,
            DebugAction::StepOver => self.step_depth = Some(self.depth),
            // a pause is due whatever the depth: `depth <= usize::MAX` always
            DebugAction::StepInto => self.step_depth = Some(usize::MAX),
            DebugAction::Abort => return err(DEBUG_ABORT, "execution aborted by the debugger"),
        }
        Ok(())
    }

    /// Invoke a BASIC `Sub`/`Function` by name with evaluated argument
    /// values — the Phase 2 UI event bridge (spec §5.1:
    /// `runtime.evaluate_sub("Command1_Click", vec![])`).
    ///
    /// Parameters are bound by value (ByVal semantics). Returns the
    /// function value, or `Empty` for a `Sub`.
    pub fn evaluate_sub(&mut self, name: &str, args: &[Variant]) -> ExecResult<Variant> {
        if name.contains("::") {
            return err(
                35,
                "class members can only be invoked through an object instance",
            );
        }
        self.invoke(name, args).map(|(ret, _)| ret)
    }

    /// The parameter count of procedure `name`, if the program has it.
    pub fn param_count(&self, name: &str) -> Option<usize> {
        if name.contains("::") {
            return None;
        }
        let idx = *self.proc_index.get(&name.to_lowercase())?;
        Some(self.decls[idx].params.len())
    }

    /// Raise an event: call handler `name` with the event's arguments, as
    /// VB passes them — by reference, so a handler that sets `KeyAscii = 0`
    /// or `Cancel = True` changes the caller's value. Returns the arguments
    /// as the handler left them. A handler declaring fewer parameters than
    /// the event has gets the leading ones (a placeholder written before
    /// `Index` was added still runs).
    pub fn call_event(&mut self, name: &str, args: &[Variant]) -> ExecResult<Vec<Variant>> {
        let n = self.param_count(name).unwrap_or(args.len()).min(args.len());
        let (_, finals) = self.invoke(name, &args[..n])?;
        let mut out = args.to_vec();
        for (slot, v) in out.iter_mut().zip(finals) {
            *slot = v;
        }
        Ok(out)
    }

    /// Run the handlers of the events the host's objects raised by
    /// themselves (a property the program set), straight after the
    /// statement that set it, as VB raises `Text1_Change` inside the
    /// assignment. Handlers the program doesn't have are skipped.
    pub fn run_raised_events(&mut self) -> ExecResult<()> {
        let Some(host) = self.objects.clone() else {
            return Ok(());
        };
        // an event's handler may raise more; VB has no limit but a stack
        // overflow, so guard against a handler that sets its own property
        if self.depth > 400 {
            return err(28, "out of stack space");
        }
        loop {
            let raised = host.borrow_mut().take_raised();
            if raised.is_empty() {
                return Ok(());
            }
            for ev in raised {
                let Some(name) = self.handler_name(&ev.form, &ev.handler) else {
                    continue;
                };
                self.call_event(&name, &ev.args)?;
            }
        }
    }

    /// The program's procedure for `form`'s `handler`: `Form2__Text1_Change`
    /// in a project's combined program, else `Text1_Change`.
    pub fn handler_name(&self, form: &str, handler: &str) -> Option<String> {
        let combined = format!("{}__{}", form, handler).to_lowercase();
        let bare = handler.to_lowercase();
        [combined, bare]
            .into_iter()
            .find(|n| self.proc_index.contains_key(n))
            .map(|n| self.decls[self.proc_index[&n]].name.clone())
    }

    /// Ask form `form` whether it may close, as VB does before unloading
    /// it: `Form_QueryUnload(Cancel, UnloadMode)` then `Form_Unload(Cancel)`;
    /// either handler setting `Cancel` to a non-zero value keeps the form.
    /// `mode` is VB's `UnloadMode` (0 = the user closed the window, 1 =
    /// `Unload` from code). Returns whether the form may go.
    pub fn confirm_unload(&mut self, form: &str, mode: i16) -> ExecResult<bool> {
        let cancelled = |v: &Variant| v.as_f64().map(|n| n != 0.0).unwrap_or(false);
        if let Some(h) = self.handler_name(form, "Form_QueryUnload") {
            let out = self.call_event(
                &h,
                &[Variant::Integer(0), Variant::Integer(i32::from(mode))],
            )?;
            if cancelled(&out[0]) {
                return Ok(false);
            }
        }
        if let Some(h) = self.handler_name(form, "Form_Unload") {
            let out = self.call_event(&h, &[Variant::Integer(0)])?;
            if cancelled(&out[0]) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// `Unload object` from code: its form's unload handlers decide.
    fn query_unload(&mut self, object: &ObjectRef) -> ExecResult<bool> {
        let form = match &self.objects {
            Some(host) => host.borrow().unloading_form(object),
            None => None,
        };
        match form {
            Some(form) => self.confirm_unload(&form, 1),
            None => Ok(true),
        }
    }

    /// Call procedure `name` with evaluated `args`; returns its value and
    /// each parameter's final value (for ByRef write-back).
    fn invoke(&mut self, name: &str, args: &[Variant]) -> ExecResult<(Variant, Vec<Variant>)> {
        let ln = name.to_lowercase();
        let idx = match self.proc_index.get(&ln) {
            Some(&i) if self.decls[i].owner_class.is_none() => i,
            Some(_) => {
                return err(
                    35,
                    &format!("class member requires an object instance: {}", name),
                )
            }
            None => return err(35, &format!("Sub or Function not defined: {}", name)),
        };
        if self.depth > 400 {
            return err(28, "out of stack space");
        }
        let decl = self.decls[idx].clone();
        let mut callee = Frame::proc(&decl, None);
        let nparams = decl.params.len();
        let has_param_array = decl.params.iter().any(|p| p.param_array);
        if args.len() > nparams && !has_param_array {
            return err(450, &format!("wrong number of arguments for {}", name));
        }
        for (i, p) in decl.params.iter().enumerate() {
            if p.param_array {
                let start = i.min(args.len());
                let items: Vec<Variant> = args[start..].to_vec();
                let n = items.len();
                self.bind(
                    &mut callee,
                    p.name.to_lowercase(),
                    Rc::new(RefCell::new(Variant::Array(Rc::new(RefCell::new(
                        VbArray {
                            dims: vec![n],
                            data: items,
                            lower: 0,
                        },
                    ))))),
                );
                break;
            }
            if i >= args.len() {
                if !p.optional {
                    return err(449, &format!("argument not optional: {}", p.name));
                }
                let v = match &p.default {
                    Some(d) => {
                        // defaults are constant expressions; evaluate in a
                        // scratch main frame
                        let mut scratch = Frame::main(Rc::new(Vec::new()));
                        self.eval(d, &mut scratch)?
                    }
                    None => Variant::Empty,
                };
                self.bind(&mut callee, p.name.to_lowercase(), Rc::new(RefCell::new(v)));
                continue;
            }
            let v = match &p.ty {
                Some(t) => coerce_typed(&args[i], t)?,
                None => args[i].clone(),
            };
            self.bind(&mut callee, p.name.to_lowercase(), Rc::new(RefCell::new(v)));
        }
        self.depth += 1;
        let body = decl.body.clone();
        let prev = self.enter_context(&decl.name);
        let flow = self.exec_block(&body, &mut callee);
        self.leave_context(prev);
        self.depth -= 1;
        flow?;
        let finals = decl
            .params
            .iter()
            .take(args.len())
            .map(|p| {
                callee
                    .locals
                    .get(&p.name.to_lowercase())
                    .map(|v| v.borrow().clone())
                    .unwrap_or(Variant::Empty)
            })
            .collect();
        Ok((callee.ret, finals))
    }

    /// A procedure named `Form2__Command1_Click` belongs to form `Form2`:
    /// tell the host, so a bare `Label1` in it means that form's control.
    /// Returns the form that was running, to restore on leaving.
    fn enter_context(&mut self, proc_name: &str) -> Option<String> {
        let host = self.objects.as_ref()?;
        let (form, _) = proc_name.split_once("__")?;
        let prev = host.borrow().context();
        host.borrow_mut().set_context(form);
        Some(prev)
    }

    fn leave_context(&mut self, prev: Option<String>) {
        if let (Some(prev), Some(host)) = (prev, &self.objects) {
            host.borrow_mut().set_context(&prev);
        }
    }

    // -- scope helpers ------------------------------------------------------

    fn lookup_rc(&self, f: &Frame, name: &str) -> Option<Rc<RefCell<Variant>>> {
        let ln = Lowered::new(name);
        if !f.is_main {
            if let Some(rc) = f.locals.get(ln.as_str()) {
                return Some(rc.clone());
            }
            if let Some(instance) = &f.instance {
                if let Some(rc) = instance.borrow().fields.get(ln.as_str()) {
                    return Some(rc.clone());
                }
            }
        }
        self.globals.get(ln.as_str()).cloned()
    }

    fn declared_type(&self, f: &Frame, name: &str) -> Option<String> {
        self.declared_type_owned(f, Lowered::new(name).as_str())
    }

    fn declared_type_owned(&self, f: &Frame, ln: &str) -> Option<String> {
        if !f.is_main {
            if let Some(t) = f.local_types.get(ln) {
                return Some(t.clone());
            }
            if let Some(instance) = &f.instance {
                if let Some(class) = self.classes.get(&instance.borrow().class_name) {
                    if let Some(field) = class
                        .fields
                        .iter()
                        .find(|field| field.name.eq_ignore_ascii_case(ln))
                    {
                        return field.ty.clone();
                    }
                }
            }
        }
        self.global_types.get(ln).cloned()
    }

    fn set_var(&mut self, f: &mut Frame, name: &str, value: Variant) -> ExecResult<()> {
        let lowered = Lowered::new(name);
        let ln = lowered.as_str();
        // The common case, an existing variable, is one lookup: its declared
        // type (if any) is read from the same frame in the same pass.
        if let Some(rc) = self.lookup_rc(f, ln) {
            let value = match self.declared_type_owned(f, ln) {
                // a class variable holds a reference, which only Set may change
                Some(t) if self.classes.contains_key(&t.to_lowercase()) => {
                    return err(13, "object assignment requires Set");
                }
                Some(t) => coerce_typed(&value, &t)?,
                None => value,
            };
            *rc.borrow_mut() = value;
            return Ok(());
        }
        if let Some(instance) = f.instance.clone() {
            let index = {
                let instance = instance.borrow();
                self.class_member_index(
                    &instance,
                    name,
                    Some(if value.is_object() {
                        ProcKind::PropertySet
                    } else {
                        ProcKind::PropertyLet
                    }),
                )
            };
            if let Some(index) = index {
                self.call_instance_decl(index, instance, &[value])?;
                return Ok(());
            }
        }
        if self.option_explicit {
            return err(500, &format!("Variable not defined: {}", name));
        }
        let value = match self.implicit_type(name) {
            Some(t) => coerce_typed(&value, &t)?,
            None => value,
        };
        let rc = Rc::new(RefCell::new(value));
        self.bind(f, ln.to_string(), rc);
        Ok(())
    }

    fn coerce_object_variable(&self, value: &Variant, class_name: &str) -> ExecResult<Variant> {
        match value {
            Variant::Object(instance)
                if matches!(
                    class_name.to_ascii_lowercase().as_str(),
                    "object" | "variant"
                ) || instance
                    .borrow()
                    .class_name
                    .eq_ignore_ascii_case(class_name) =>
            {
                Ok(value.clone())
            }
            Variant::Nothing
                if matches!(
                    class_name.to_ascii_lowercase().as_str(),
                    "object" | "variant"
                ) =>
            {
                Ok(value.clone())
            }
            Variant::Object(_) => err(13, "type mismatch: object is not the declared class"),
            _ => err(13, "type mismatch: Set requires an object"),
        }
    }

    /// Bind `name` to `cell` in frame `f`, or in the globals for the main module.
    fn bind(&mut self, f: &mut Frame, name: String, cell: Rc<RefCell<Variant>>) {
        if f.is_main {
            self.globals.insert(name, cell);
        } else {
            f.locals.insert(name, cell);
        }
    }

    /// The `DefInt`-style type of an undeclared `name`, from its first letter.
    fn implicit_type(&self, name: &str) -> Option<String> {
        let first = name.chars().next()?.to_ascii_lowercase();
        if !first.is_ascii_lowercase() {
            return None;
        }
        self.def_types[(first as u8 - b'a') as usize].clone()
    }

    /// `DefInt A-C, X`: records each range's type for undeclared names.
    fn register_def_types(&mut self, ranges: &[(String, char, char)]) {
        for (ty, first, last) in ranges {
            for c in *first..=*last {
                if c.is_ascii_lowercase() {
                    self.def_types[(c as u8 - b'a') as usize] = Some(ty.clone());
                }
            }
        }
    }

    /// The starting value of a variable declared `As ty`: a record for a
    /// user-defined `Type`, else the scalar default for the built-in type.
    /// The VB binary bytes of a user `Type` value, its fields in order. A
    /// field that is itself a user `Type` is laid out the same way, recursively.
    fn record_bytes(&self, r: &Record) -> ExecResult<Vec<u8>> {
        let Some(fields) = self.user_types.get(&r.ty.to_lowercase()) else {
            return err(5, "Invalid procedure call");
        };
        let mut out = Vec::new();
        for fd in fields {
            let Some((_, v)) = r
                .fields
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(&fd.name))
            else {
                return err(9, "record field missing");
            };
            let ty_name = fd.ty.clone().unwrap_or_default();
            match v {
                Variant::Record(inner)
                    if self.user_types.contains_key(&inner.ty.to_lowercase()) =>
                {
                    out.extend(self.record_bytes(inner)?);
                }
                _ => {
                    let Some(ty) = crate::vbtypes::file_type_of(&ty_name) else {
                        return err(5, "Type of a record field is not supported in a file");
                    };
                    out.extend(encode_value(&ty, v)?);
                }
            }
        }
        Ok(out)
    }

    /// Decode a user `Type` value of `ty_name`'s layout from `bytes` at `*at`,
    /// keeping the record's own type. Nested `Type` fields decode recursively.
    fn record_from_bytes(&self, ty_name: &str, bytes: &[u8], at: &mut usize) -> ExecResult<Record> {
        let Some(fields) = self.user_types.get(&ty_name.to_lowercase()) else {
            return err(5, "Invalid procedure call");
        };
        let mut out = Vec::with_capacity(fields.len());
        for fd in fields {
            let ty_name_field = fd.ty.clone().unwrap_or_default();
            let v = if self.user_types.contains_key(&ty_name_field.to_lowercase()) {
                Variant::Record(self.record_from_bytes(&ty_name_field, bytes, at)?)
            } else {
                let Some(ty) = crate::vbtypes::file_type_of(&ty_name_field) else {
                    return err(5, "Type of a record field is not supported in a file");
                };
                decode_value(&ty, bytes, at)?
            };
            out.push((fd.name.clone(), v));
        }
        Ok(Record {
            ty: ty_name.to_string(),
            fields: out,
        })
    }

    fn default_value(&self, ty: Option<&str>) -> ExecResult<Variant> {
        let Some(t) = ty else {
            return Ok(Variant::Empty);
        };
        if self.classes.contains_key(&t.to_lowercase()) {
            return Ok(Variant::Nothing);
        }
        let Some(fields) = self.user_types.get(&t.to_lowercase()) else {
            return Ok(default_for_type(Some(t)));
        };
        let mut out = Vec::with_capacity(fields.len());
        for fd in fields {
            let value = match &fd.dims {
                // an array field: a fixed array of the field's type
                Some(ds) => {
                    let n: usize = ds.iter().product();
                    let def = self.default_value(fd.ty.as_deref())?;
                    Variant::Array(Rc::new(RefCell::new(VbArray {
                        dims: ds.clone(),
                        data: (0..n).map(|_| def.clone()).collect(),
                        lower: self.option_base,
                    })))
                }
                None => self.default_value(fd.ty.as_deref())?,
            };
            out.push((fd.name.clone(), value));
        }
        Ok(Variant::Record(Record {
            ty: t.to_lowercase(),
            fields: out,
        }))
    }

    /// `obj` names a variable (or array element) holding a user-defined record.
    fn is_record_place(&mut self, obj: &Expr, f: &mut Frame) -> bool {
        self.with_record(obj, f, |_| ()).is_ok()
    }

    /// Run `op` on the record `obj` names, a variable or an array element
    /// (`pts(2)`), changing it in place. Errors if `obj` names no record.
    fn with_record<T>(
        &mut self,
        obj: &Expr,
        f: &mut Frame,
        op: impl FnOnce(&mut Record) -> T,
    ) -> ExecResult<T> {
        let not_record = || err(13, "type mismatch: not a user-defined record");
        match obj {
            Expr::Var(name) => {
                let Some(rc) = self.lookup_rc(f, name) else {
                    return not_record();
                };
                let mut borrowed = rc.borrow_mut();
                match &mut *borrowed {
                    Variant::Record(r) => Ok(op(r)),
                    _ => not_record(),
                }
            }
            Expr::Call { name, args } if args.len() == 1 => {
                let Some(rc) = self.lookup_rc(f, name) else {
                    return not_record();
                };
                let ix = to_i64(&self.eval(&args[0], f)?)?;
                let mut borrowed = rc.borrow_mut();
                let Variant::Array(arr) = &mut *borrowed else {
                    return not_record();
                };
                let mut arr = arr.borrow_mut();
                let at = arr.index_1d(ix)?;
                match &mut arr.data[at] {
                    Variant::Record(r) => Ok(op(r)),
                    _ => not_record(),
                }
            }
            // a record inside a record: `o.I` in `o.I.N`. The outer record is
            // reached from its variable, then its fields are walked in turn.
            Expr::Member { obj: inner, name } => {
                let mut chain = vec![name.clone()];
                let mut base = inner.as_ref();
                while let Expr::Member { obj, name } = base {
                    chain.push(name.clone());
                    base = obj.as_ref();
                }
                chain.reverse();
                let Expr::Var(var) = base else {
                    return not_record();
                };
                let Some(rc) = self.lookup_rc(f, var) else {
                    return not_record();
                };
                let mut borrowed = rc.borrow_mut();
                let Variant::Record(root) = &mut *borrowed else {
                    return not_record();
                };
                let mut cur: &mut Record = root;
                for step in &chain {
                    match cur
                        .fields
                        .iter_mut()
                        .find(|(n, _)| n.eq_ignore_ascii_case(step))
                    {
                        Some((_, Variant::Record(r))) => cur = r,
                        _ => return not_record(),
                    }
                }
                Ok(op(cur))
            }
            _ => not_record(),
        }
    }

    /// `obj.name` read from a record: `None` unless `obj` names a record.
    fn record_field_value(
        &mut self,
        obj: &Expr,
        name: &str,
        f: &mut Frame,
    ) -> ExecResult<Option<Variant>> {
        if !self.is_record_place(obj, f) {
            return Ok(None);
        }
        self.with_record(obj, f, |r| {
            match r.fields.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
                Some((_, v)) => Ok(Some(v.clone())),
                None => err(
                    438,
                    &format!("object doesn't support this property: {}", name),
                ),
            }
        })?
    }

    /// `obj.name = v` into a record, changed in place. The value takes the
    /// field's declared type (a `String * n` field is cut or padded to n).
    fn record_field_store(
        &mut self,
        obj: &Expr,
        name: &str,
        v: Variant,
        f: &mut Frame,
    ) -> ExecResult<()> {
        let declared = self.with_record(obj, f, |r| r.ty.clone())?;
        let v = match self
            .user_types
            .get(&declared.to_lowercase())
            .and_then(|fields| {
                fields
                    .iter()
                    .find(|fd| fd.name.eq_ignore_ascii_case(name))
                    .and_then(|fd| fd.ty.clone())
            }) {
            Some(t) if !t.is_empty() => coerce_typed(&v, &t)?,
            _ => v,
        };
        self.with_record(obj, f, |r| {
            match r
                .fields
                .iter_mut()
                .find(|(n, _)| n.eq_ignore_ascii_case(name))
            {
                Some((_, slot)) => {
                    *slot = v;
                    Ok(())
                }
                None => err(
                    438,
                    &format!("object doesn't support this property: {}", name),
                ),
            }
        })?
    }

    fn declare_var(
        &mut self,
        f: &mut Frame,
        name: &str,
        dims: Option<Vec<usize>>,
        ty: &Option<String>,
    ) -> ExecResult<()> {
        let ln = name.to_lowercase();
        let value = match dims {
            Some(ds) => {
                let n: usize = ds.iter().product();
                // an array of records holds one record per element
                let def = self.default_value(ty.as_deref())?;
                let data = (0..n).map(|_| def.clone()).collect();
                Variant::Array(Rc::new(RefCell::new(VbArray {
                    dims: ds,
                    data,
                    lower: self.option_base,
                })))
            }
            None => self.default_value(ty.as_deref())?,
        };
        let rc = Rc::new(RefCell::new(value));
        self.bind(f, ln.clone(), rc);
        if f.is_main {
            if let Some(t) = ty {
                self.global_types.insert(ln, t.to_lowercase());
            }
        } else if let Some(t) = ty {
            f.local_types.insert(ln, t.to_lowercase());
        }
        Ok(())
    }
}

/// Whether `name` is one of the runtime's built-in constants (`vbCrLf`,
/// `vbCritical`...), which a program may use without declaring them.
pub fn is_builtin_constant(name: &str) -> bool {
    builtin_constants().contains_key(&name.to_lowercase())
}

fn builtin_constants() -> NameMap<Variant> {
    let mut c = NameMap::default();
    let mut ins = |k: &str, v: Variant| {
        c.insert(k.to_string(), v);
    };
    ins("vbcrlf", Variant::String("\r\n".into()));
    ins("vbcr", Variant::String("\r".into()));
    ins("vblf", Variant::String("\n".into()));
    ins("vbnewline", Variant::String("\r\n".into()));
    ins("vbtab", Variant::String("\t".into()));
    ins("vbnullstring", Variant::String(String::new()));
    ins("vbnullchar", Variant::String("\0".into()));
    ins("vbbinarycompare", Variant::Long(0));
    ins("vbtextcompare", Variant::Long(1));
    ins("vbusecompareoption", Variant::Long(-1));
    ins("vbpropercase", Variant::Long(3));
    ins("vbuppercase", Variant::Long(1));
    ins("vblowercase", Variant::Long(2));
    ins("vbunicode", Variant::Long(64));
    ins("vbfromunicode", Variant::Long(128));
    ins("vbokonly", Variant::Long(0));
    ins("vbokcancel", Variant::Long(1));
    ins("vbyesno", Variant::Long(4));
    ins("vbyesnocancel", Variant::Long(3));
    ins("vbquestion", Variant::Long(32));
    ins("vbinformation", Variant::Long(64));
    ins("vbexclamation", Variant::Long(48));
    ins("vbcritical", Variant::Long(16));
    ins("vbtrue", Variant::Boolean(true));
    ins("vbfalse", Variant::Boolean(false));
    // CheckBox.Value
    ins("vbunchecked", Variant::Long(0));
    ins("vbchecked", Variant::Long(1));
    ins("vbgrayed", Variant::Long(2));
    // colours, as RGB() makes them (&H00BBGGRR)
    ins("vbblack", Variant::Long(0x000000));
    ins("vbred", Variant::Long(0x0000FF));
    ins("vbgreen", Variant::Long(0x00FF00));
    ins("vbyellow", Variant::Long(0x00FFFF));
    ins("vbblue", Variant::Long(0xFF0000));
    ins("vbmagenta", Variant::Long(0xFF00FF));
    ins("vbcyan", Variant::Long(0xFFFF00));
    ins("vbwhite", Variant::Long(0xFFFFFF));
    // system colours: &H80000000 + the Windows COLOR_* index
    for (i, name) in [
        "vbscrollbars",
        "vbdesktop",
        "vbactivetitlebar",
        "vbinactivetitlebar",
        "vbmenubar",
        "vbwindowbackground",
        "vbwindowframe",
        "vbmenutext",
        "vbwindowtext",
        "vbtitlebartext",
        "vbactiveborder",
        "vbinactiveborder",
        "vbapplicationworkspace",
        "vbhighlight",
        "vbhighlighttext",
        "vbbuttonface",
        "vbbuttonshadow",
        "vbgraytext",
        "vbbuttontext",
        "vbinactivecaptiontext",
        "vb3dhighlight",
        "vb3ddkshadow",
        "vb3dlight",
        "vbinfotext",
        "vbinfobackground",
    ]
    .iter()
    .enumerate()
    {
        ins(
            name,
            Variant::Long(i64::from((0x8000_0000u32 + i as u32) as i32)),
        );
    }
    ins("vb3dface", Variant::Long(i64::from(0x8000_000Fu32 as i32)));
    ins(
        "vb3dshadow",
        Variant::Long(i64::from(0x8000_0010u32 as i32)),
    );
    // MousePointer
    for (n, name) in [
        (0, "vbdefault"),
        (1, "vbarrow"),
        (2, "vbcrosshair"),
        (3, "vbibeam"),
        (5, "vbsizepointer"),
        (6, "vbsizenesw"),
        (7, "vbsizens"),
        (8, "vbsizenwse"),
        (9, "vbsizewe"),
        (10, "vbuparrow"),
        (11, "vbhourglass"),
        (12, "vbnodrop"),
        (13, "vbarrowhourglass"),
        (14, "vbarrowquestion"),
        (15, "vbsizeall"),
        (99, "vbcustom"),
    ] {
        ins(name, Variant::Integer(n));
    }
    // ZOrder, ScrollBars, MultiSelect
    ins("vbbringtofront", Variant::Integer(0));
    ins("vbsendtoback", Variant::Integer(1));
    ins("vbsbnone", Variant::Integer(0));
    ins("vbhorizontal", Variant::Integer(1));
    ins("vbvertical", Variant::Integer(2));
    ins("vbboth", Variant::Integer(3));
    ins("vbmultiselectnone", Variant::Integer(0));
    ins("vbmultiselectsimple", Variant::Integer(1));
    ins("vbmultiselectextended", Variant::Integer(2));
    c
}

// ---------------------------------------------------------------------------
// Statement execution
// ---------------------------------------------------------------------------

impl<'out> Interpreter<'out> {
    /// Execute a statement block. Handles labels, `GoTo`, error trapping
    /// (`On Error GoTo <label>` / `Resume Next`) and `Resume`.
    pub(crate) fn exec_block(&mut self, stmts: &[Stmt], f: &mut Frame) -> ExecResult<Flow> {
        self.exec_block_from(stmts, 0, f)
    }

    /// Run `stmts` from index `start`. Labels and error positions are absolute
    /// indices into `stmts`, so a resumed run sees the same body as a whole run.
    pub(crate) fn exec_block_from(
        &mut self,
        stmts: &[Stmt],
        start: usize,
        f: &mut Frame,
    ) -> ExecResult<Flow> {
        // The label table is built only when a GoTo or error handler needs it,
        // not on every run of the block (a loop body runs many times).
        let mut labels: Option<HashMap<String, usize>> = None;
        let find_label =
            |labels: &mut Option<HashMap<String, usize>>, name: &str| -> Option<usize> {
                let map = labels.get_or_insert_with(|| {
                    let mut m = HashMap::new();
                    for (i, s) in stmts.iter().enumerate() {
                        if let Stmt::Label(l) = s {
                            m.entry(l.to_lowercase()).or_insert(i);
                        }
                    }
                    m
                });
                map.get(&name.to_lowercase()).copied()
            };
        let mut i = start;
        while i < stmts.len() {
            if let Stmt::Label(_) = &stmts[i] {
                i += 1;
                continue;
            }
            if let Stmt::LineMarker(l) = &stmts[i] {
                f.current_line = *l;
                i += 1;
                continue;
            }
            // Debugger: pause on breakpoints / pending steps.
            self.debug_check(f)?;
            match self.exec_stmt(&stmts[i], f) {
                Ok(flow) => match flow {
                    Flow::Normal => {
                        // `End` inside a called Sub unwinds every caller too
                        if self.ended {
                            return Ok(Flow::Halt);
                        }
                    }
                    Flow::ExitDo | Flow::ExitFor | Flow::ExitProc | Flow::Halt => return Ok(flow),
                    Flow::Return(at) => return Ok(Flow::Return(at)),
                    Flow::Goto(l) => match find_label(&mut labels, &l) {
                        Some(j) => {
                            i = j;
                            continue;
                        }
                        None => return Ok(Flow::Goto(l)),
                    },
                    Flow::ResumeNext => {
                        i = f.err_pos + 1;
                        f.err_number = 0;
                        f.err_desc.clear();
                        continue;
                    }
                    Flow::ResumeRetry => {
                        i = f.err_pos;
                        f.err_number = 0;
                        f.err_desc.clear();
                        continue;
                    }
                    Flow::ResumeLabel(l) => return Ok(Flow::Goto(l)),
                },
                Err(e) => {
                    f.err_pos = i;
                    f.err_number = e.number;
                    f.err_desc = e.description.clone();
                    match &f.err_mode {
                        ErrMode::ResumeNext => {
                            i += 1;
                            continue;
                        }
                        ErrMode::Goto(l) => match find_label(&mut labels, l) {
                            Some(j) => {
                                i = j;
                                continue;
                            }
                            None => return Ok(Flow::Goto(l.clone())),
                        },
                        ErrMode::None => {
                            // the line of the statement that failed: the innermost
                            // one, so an error from a called Sub keeps its own line
                            let mut e = e;
                            if e.line.is_none() {
                                e.line = Some(f.current_line);
                            }
                            return Err(e);
                        }
                    }
                }
            }
            i += 1;
        }
        Ok(Flow::Normal)
    }

    fn exec_stmt(&mut self, s: &Stmt, f: &mut Frame) -> ExecResult<Flow> {
        match s {
            Stmt::LineMarker(_) => Ok(Flow::Normal),
            // `Type` and `Enum` were registered when the program was loaded
            Stmt::TypeDecl { .. } | Stmt::EnumDecl { .. } => Ok(Flow::Normal),
            Stmt::ClassDecl(class) => {
                self.register_class((**class).clone());
                Ok(Flow::Normal)
            }
            Stmt::Label(_) => Ok(Flow::Normal),
            Stmt::OptionExplicit => {
                self.option_explicit = true;
                Ok(Flow::Normal)
            }
            Stmt::OptionBase(base) => {
                self.option_base = *base;
                Ok(Flow::Normal)
            }
            Stmt::OptionCompareText(text) => {
                self.option_compare_text = *text;
                Ok(Flow::Normal)
            }
            // `DefInt A-Z` etc.: undeclared names starting with those letters
            Stmt::DefType(ranges) => {
                self.register_def_types(ranges);
                Ok(Flow::Normal)
            }
            // `Erase a`: a fixed array keeps its size with each element reset to
            // its default; a dynamic array is emptied (back to no elements).
            Stmt::Erase(targets) => {
                for t in targets {
                    let (Expr::Var(name) | Expr::Call { name, .. }) = t else {
                        return err(13, "type mismatch: Erase needs an array");
                    };
                    let Some(rc) = self.lookup_rc(f, name) else {
                        return err(9, "subscript out of range");
                    };
                    let mut borrowed = rc.borrow_mut();
                    let Variant::Array(arr) = &mut *borrowed else {
                        return err(13, "type mismatch: Erase needs an array");
                    };
                    let mut arr = arr.borrow_mut();
                    if arr.dims.is_empty() {
                        arr.data.clear();
                    } else {
                        for v in arr.data.iter_mut() {
                            *v = match v {
                                Variant::String(_) => Variant::String(String::new()),
                                Variant::Boolean(_) => Variant::Boolean(false),
                                Variant::Empty | Variant::Null | Variant::Nothing => Variant::Empty,
                                Variant::Array(_) => Variant::Empty,
                                _ => Variant::Long(0),
                            };
                        }
                    }
                }
                Ok(Flow::Normal)
            }
            // `ReDim a(n)`: a dynamic array is resized to n+1 elements. With
            // `Preserve` the existing elements are kept (up to the new size).
            Stmt::ReDim { preserve, vars } => {
                for d in vars {
                    let Some(exprs) = &d.dims else {
                        return err(9, "ReDim needs bounds");
                    };
                    let mut ds = Vec::new();
                    for e in exprs {
                        let upper = to_i64(&self.eval(e, f)?)?;
                        if upper < self.option_base {
                            return err(9, "array dimension must be >= the lower bound");
                        }
                        ds.push((upper - self.option_base + 1) as usize);
                    }
                    if ds.len() != 1 {
                        return err(9, "ReDim supports one dimension");
                    }
                    let Some(rc) = self.lookup_rc(f, &d.name) else {
                        // not yet declared: ReDim creates it
                        let arr = VbArray {
                            dims: vec![],
                            data: vec![Variant::Empty; ds[0]],
                            lower: self.option_base,
                        };
                        let rc = Rc::new(RefCell::new(Variant::Array(Rc::new(RefCell::new(arr)))));
                        let ln = d.name.to_lowercase();
                        self.bind(f, ln, rc);
                        continue;
                    };
                    let mut borrowed = rc.borrow_mut();
                    let Variant::Array(arr) = &mut *borrowed else {
                        return err(13, "type mismatch: ReDim needs an array");
                    };
                    let mut arr = arr.borrow_mut();
                    if !arr.dims.is_empty() {
                        return err(10, "This array is fixed or temporarily locked");
                    }
                    let keep = if *preserve {
                        arr.data.len().min(ds[0])
                    } else {
                        0
                    };
                    let mut data: Vec<Variant> = arr.data.drain(..keep).collect();
                    data.resize(ds[0], Variant::Empty);
                    arr.data = data;
                }
                Ok(Flow::Normal)
            }
            // `Mid(s, start [, length]) = text`: overwrites characters of a string
            // in place, from `start` (1-based), for at most `length` characters
            // (and never past the end of the string).
            Stmt::MidAssign {
                target,
                start,
                length,
                value,
            } => {
                let s = self.eval(target, f)?.as_string()?;
                let start = to_i64(&self.eval(start, f)?)?;
                if start < 1 {
                    return err(5, "invalid procedure call: Mid start < 1");
                }
                let text = self.eval(value, f)?.as_string()?;
                let mut chars: Vec<char> = s.chars().collect();
                let from = (start - 1) as usize;
                if from >= chars.len() {
                    return Ok(Flow::Normal);
                }
                let max = match length {
                    Some(l) => to_i64(&self.eval(l, f)?)?.max(0) as usize,
                    None => usize::MAX,
                };
                let count = max.min(text.chars().count()).min(chars.len() - from);
                for (i, c) in text.chars().take(count).enumerate() {
                    chars[from + i] = c;
                }
                let result: String = chars.into_iter().collect();
                self.assign(target, Variant::String(result), f)?;
                Ok(Flow::Normal)
            }
            Stmt::End => {
                self.ended = true;
                Ok(Flow::Halt)
            }
            Stmt::Dim(decls) => {
                for d in decls {
                    let dims = match &d.dims {
                        None => None,
                        Some(exprs) => {
                            let mut ds = Vec::new();
                            for e in exprs {
                                let v = self.eval(e, f)?;
                                let upper = to_i64(&v)?;
                                // `Dim a(10)` spans 0..10 (1..10 under Option Base 1)
                                if upper < self.option_base {
                                    return err(9, "array dimension must be >= the lower bound");
                                }
                                ds.push((upper - self.option_base + 1) as usize);
                            }
                            Some(ds)
                        }
                    };
                    self.declare_var(f, &d.name, dims, &d.ty)?;
                }
                Ok(Flow::Normal)
            }
            Stmt::Const(decls) => {
                for d in decls {
                    let v = self.eval(&d.value, f)?;
                    self.declare_var(f, &d.name, None, &None)?;
                    self.set_var(f, &d.name, v)?;
                }
                Ok(Flow::Normal)
            }
            Stmt::Assign { target, value } => {
                let v = match self.object_value(target, value, f)? {
                    Some(v) => v,
                    None => self.eval(value, f)?,
                };
                self.assign_property(target, v, false, f)?;
                Ok(Flow::Normal)
            }
            Stmt::SetAssign { target, value } => {
                // `Set Option1.Container = Frame1`: a host object as its name
                let v = match self.object_value(target, value, f)? {
                    Some(v) => v,
                    None => self.eval(value, f)?,
                };
                self.assign_property(target, v, true, f)?;
                Ok(Flow::Normal)
            }
            Stmt::If { arms, else_body } => {
                for arm in arms {
                    if to_bool(&self.eval(&arm.cond, f)?)? {
                        return self.exec_block(&arm.body, f);
                    }
                }
                match else_body {
                    Some(b) => self.exec_block(b, f),
                    None => Ok(Flow::Normal),
                }
            }
            Stmt::Select {
                expr,
                arms,
                else_body,
            } => {
                let subject = self.eval(expr, f)?;
                for arm in arms {
                    let mut hit = false;
                    for item in &arm.items {
                        hit = self.case_matches(&subject, item, f)?;
                        if hit {
                            break;
                        }
                    }
                    if hit {
                        return self.exec_block(&arm.body, f);
                    }
                }
                match else_body {
                    Some(b) => self.exec_block(b, f),
                    None => Ok(Flow::Normal),
                }
            }
            Stmt::Exit(kind) => Ok(match kind {
                ExitKind::Do => Flow::ExitDo,
                ExitKind::For => Flow::ExitFor,
                ExitKind::Sub | ExitKind::Function | ExitKind::Property => Flow::ExitProc,
            }),
            Stmt::GoTo(l) => Ok(Flow::Goto(l.clone())),
            // `GoSub label` runs the code from `label` in the frame's body, up
            // to the matching `Return`, then continues after the GoSub. It is a
            // call, so it works from inside a loop or an If, as in VB.
            Stmt::GoSub(l) => {
                let body = f.body.clone();
                let start = body
                    .iter()
                    .position(|s| matches!(s, Stmt::Label(x) if x.eq_ignore_ascii_case(l)));
                let Some(start) = start else {
                    return err(35, &format!("Label {} not defined", l));
                };
                f.gosub_depth += 1;
                let flow = self.exec_block(&body[start..], f);
                f.gosub_depth -= 1;
                match flow? {
                    // a Return ends the subroutine and resumes the caller
                    Flow::Return(_) | Flow::Normal => Ok(Flow::Normal),
                    // anything else (End, an error goto, a GoTo out) carries on
                    // to the caller unchanged
                    other => Ok(other),
                }
            }
            // `Return` ends the subroutine it is in: the GoSub that called it
            // sees Flow::Return and carries on after itself. With no GoSub
            // running in this frame there is nothing to return to.
            Stmt::Return => {
                if f.gosub_depth == 0 {
                    return err(3, "Return without GoSub");
                }
                Ok(Flow::Return(0))
            }

            // Stop: a debugger pause at the next statement. Outside the IDE
            // there is no debugger and nothing happens, as in VB.
            Stmt::Stop => {
                if self.debug_hook.is_some() {
                    self.step_depth = Some(self.depth);
                }
                Ok(Flow::Normal)
            }
            Stmt::OnError(mode) => {
                f.err_mode = match mode {
                    OnErrorMode::GoTo(l) => ErrMode::Goto(l.clone()),
                    OnErrorMode::GoToZero => ErrMode::None,
                    OnErrorMode::ResumeNext => ErrMode::ResumeNext,
                };
                Ok(Flow::Normal)
            }
            Stmt::Resume(kind) => Ok(match kind {
                ResumeKind::Retry => Flow::ResumeRetry,
                ResumeKind::Next => Flow::ResumeNext,
                ResumeKind::Label(l) => Flow::ResumeLabel(l.clone()),
            }),
            Stmt::Print {
                target,
                items,
                trailing_sep,
            } => {
                match target {
                    // the console, as `Print` always was
                    None => self.exec_print(items, *trailing_sep, f)?,
                    // `Picture1.Print "text"`: the items laid out as `Print`
                    // lays them, drawn on the object by the host
                    Some(t) => {
                        let host = self.objects.clone().ok_or_else(|| VbError {
                            number: 438,
                            description: "object doesn't support this property or method".into(),
                            line: None,
                        })?;
                        let object = self.object_for(t, f)?;
                        let mut texts = Vec::with_capacity(items.len());
                        for item in items {
                            let v = self.eval(&item.expr, f)?;
                            texts.push(PrintText {
                                text: print_repr(&v)?,
                                sep: item.sep,
                            });
                        }
                        // a trailing separator is the last item's: the line
                        // goes on where it ended
                        if *trailing_sep {
                            if let Some(last) = texts.last_mut() {
                                if last.sep.is_none() {
                                    last.sep = Some(';');
                                }
                            }
                        }
                        host.borrow_mut().print_text(object.as_ref(), &texts)?;
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::OpenFile {
                path,
                mode,
                number,
                record_len,
            } => {
                let name = self.eval(path, f)?.as_string()?;
                let n = to_i64(&self.eval(number, f)?)?;
                let len = match record_len {
                    Some(e) => Some(to_i64(&self.eval(e, f)?)?),
                    None => None,
                };
                let full = self.file_path(&name);
                self.files.open(n, &name, &full, *mode, len)?;
                Ok(Flow::Normal)
            }
            Stmt::ResetFiles => {
                self.files.close_all()?;
                Ok(Flow::Normal)
            }
            Stmt::FileCopy {
                source,
                destination,
            } => {
                let source = self.eval(source, f)?.as_string()?;
                let destination = self.eval(destination, f)?.as_string()?;
                self.file_copy(&source, &destination)?;
                Ok(Flow::Normal)
            }
            Stmt::RenameFile {
                source,
                destination,
            } => {
                let source = self.eval(source, f)?.as_string()?;
                let destination = self.eval(destination, f)?.as_string()?;
                self.rename_file(&source, &destination)?;
                Ok(Flow::Normal)
            }
            Stmt::KillFile(path) => {
                let path = self.eval(path, f)?.as_string()?;
                self.kill_file(&path)?;
                Ok(Flow::Normal)
            }
            Stmt::MakeDir(path) => {
                let path = self.eval(path, f)?.as_string()?;
                self.make_dir(&path)?;
                Ok(Flow::Normal)
            }
            Stmt::RemoveDir(path) => {
                let path = self.eval(path, f)?.as_string()?;
                self.remove_dir(&path)?;
                Ok(Flow::Normal)
            }
            Stmt::ChangeDir(path) => {
                let path = self.eval(path, f)?.as_string()?;
                self.change_dir(&path)?;
                Ok(Flow::Normal)
            }
            Stmt::FileSeek { number, pos } => {
                let n = to_i64(&self.eval(number, f)?)?;
                let p = to_i64(&self.eval(pos, f)?)?;
                self.files.seek(n, p)?;
                Ok(Flow::Normal)
            }
            Stmt::FileGet {
                number,
                pos,
                target,
            } => {
                let n = to_i64(&self.eval(number, f)?)?;
                let recnum = match pos {
                    Some(e) => Some(to_i64(&self.eval(e, f)?)?),
                    None => None,
                };
                let current = self.eval(target, f)?;
                // a binary Get reads the bytes the variable takes; a random one
                // reads a whole record
                // a binary Get reads the bytes the variable takes; a random one
                // reads a whole record, whatever its strings hold
                let size = if self.files.is_binary(n) {
                    match &current {
                        Variant::Record(r) => Some(self.record_bytes(r)?.len()),
                        Variant::String(s) => match target {
                            // a fixed-length string reads its declared size
                            Expr::Var(name) => match self
                                .declared_type(f, name)
                                .as_deref()
                                .and_then(crate::vbtypes::file_type_of)
                            {
                                Some(FileType::FixedString(n)) => Some(n),
                                _ => Some(s.len()),
                            },
                            _ => Some(s.len()),
                        },
                        Variant::Integer(_) => Some(2),
                        Variant::Long(_) | Variant::Single(_) => Some(4),
                        Variant::Double(_) | Variant::Currency(_) | Variant::Date(_) => Some(8),
                        Variant::Boolean(_) => Some(2),
                        _ => None,
                    }
                } else {
                    None
                };
                let bytes = self.files.get_record(n, recnum, size)?;
                let value = match current {
                    // a user Type: decode each field in order into the record
                    Variant::Record(r) => {
                        let mut at = 0usize;
                        Variant::Record(self.record_from_bytes(&r.ty, &bytes, &mut at)?)
                    }
                    // a scalar: decoded as the variable's own type
                    other => {
                        let ty = match &other {
                            Variant::Short(_) => FileType::Short,
                            Variant::Integer(_) => FileType::Integer,
                            Variant::Long(_) => FileType::Long,
                            Variant::Single(_) => FileType::Single,
                            Variant::Double(_) => FileType::Double,
                            Variant::Currency(_) => FileType::Currency,
                            Variant::Date(_) => FileType::Date,
                            Variant::Boolean(_) => FileType::Boolean,
                            // a fixed-length string is its declared size, not length-prefixed
                            Variant::String(_) => match size {
                                Some(n) if matches!(target, Expr::Var(nm) if matches!(self.declared_type(f, nm).as_deref().and_then(crate::vbtypes::file_type_of), Some(FileType::FixedString(_)))) => {
                                    FileType::FixedString(n)
                                }
                                _ => FileType::String,
                            },
                            _ => FileType::String,
                        };
                        let mut at = 0usize;
                        decode_value(&ty, &bytes, &mut at)?
                    }
                };
                self.assign(target, value, f)?;
                Ok(Flow::Normal)
            }
            Stmt::FilePut { number, pos, value } => {
                let n = to_i64(&self.eval(number, f)?)?;
                let recnum = match pos {
                    Some(e) => Some(to_i64(&self.eval(e, f)?)?),
                    None => None,
                };
                let bytes = match self.eval(value, f)? {
                    // a user Type: its fields in order, in VB's layout
                    Variant::Record(r) => self.record_bytes(&r)?,
                    // a scalar: its own VB type; a fixed-length string variable
                    // writes its declared size, with no length prefix
                    other => {
                        let ty = match &other {
                            Variant::Short(_) => FileType::Short,
                            Variant::Integer(_) => FileType::Integer,
                            Variant::Long(_) => FileType::Long,
                            Variant::Single(_) => FileType::Single,
                            Variant::Double(_) => FileType::Double,
                            Variant::Currency(_) => FileType::Currency,
                            Variant::Date(_) => FileType::Date,
                            Variant::Boolean(_) => FileType::Boolean,
                            Variant::String(_) => match value {
                                Expr::Var(nm) => match self
                                    .declared_type(f, nm)
                                    .as_deref()
                                    .and_then(crate::vbtypes::file_type_of)
                                {
                                    Some(FileType::FixedString(n)) => FileType::FixedString(n),
                                    _ => FileType::String,
                                },
                                _ => FileType::String,
                            },
                            _ => FileType::String,
                        };
                        encode_value(&ty, &other)?
                    }
                };
                self.files.put_record(n, recnum, &bytes)?;
                Ok(Flow::Normal)
            }

            Stmt::LockFile { number, range } => {
                let n = to_i64(&self.eval(number, f)?)?;
                let range = self.lock_range(range, f)?;
                self.files.lock(n, range)?;
                Ok(Flow::Normal)
            }
            Stmt::UnlockFile { number, range } => {
                let n = to_i64(&self.eval(number, f)?)?;
                let range = self.lock_range(range, f)?;
                self.files.unlock(n, range)?;
                Ok(Flow::Normal)
            }
            Stmt::CloseFile(numbers) => {
                if numbers.is_empty() {
                    self.files.close_all()?;
                } else {
                    for e in numbers {
                        let n = to_i64(&self.eval(e, f)?)?;
                        self.files.close(n)?;
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::LineInputFile { number, target } => {
                let n = to_i64(&self.eval(number, f)?)?;
                let line = self.files.read_line(n)?;
                self.assign(target, Variant::String(line), f)?;
                Ok(Flow::Normal)
            }
            Stmt::InputFile { number, targets } => {
                let n = to_i64(&self.eval(number, f)?)?;
                // VB's Input # reads comma-separated fields; a line may hold
                // several values, and a value may be quoted
                for target in targets {
                    let v = self.next_input_value(n)?;
                    self.assign(target, v, f)?;
                }
                Ok(Flow::Normal)
            }
            Stmt::PrintFile {
                number,
                items,
                trailing_sep,
                write,
            } => {
                let n = to_i64(&self.eval(number, f)?)?;
                let text = self.file_text(items, *trailing_sep, *write, f)?;
                self.files.write_line(n, &text)?;
                Ok(Flow::Normal)
            }
            Stmt::Graphics { target, shape } => {
                self.exec_graphics(target.as_ref(), shape, f)?;
                Ok(Flow::Normal)
            }
            Stmt::Call { target, args, .. } => {
                self.exec_call(target, args, f)?;
                Ok(Flow::Normal)
            }
            _ => self.exec_loop_stmt(s, f),
        }
    }

    fn case_matches(
        &mut self,
        subject: &Variant,
        item: &CaseItem,
        f: &mut Frame,
    ) -> ExecResult<bool> {
        match item {
            CaseItem::Value(e) => {
                let v = self.eval(e, f)?;
                values_eq(subject, &v, self.option_compare_text)
            }
            CaseItem::Range(lo, hi) => {
                let l = self.eval(lo, f)?;
                let h = self.eval(hi, f)?;
                let t = self.option_compare_text;
                Ok(
                    compare(subject, &l, BinaryOp::Ge, t)?
                        && compare(subject, &h, BinaryOp::Le, t)?,
                )
            }
            CaseItem::Is(op, e) => {
                let v = self.eval(e, f)?;
                compare(subject, &v, *op, self.option_compare_text)
            }
        }
    }
}
/// Without the JIT, `While` and `Do` loops always run in the interpreter.
#[cfg(not(feature = "jit"))]
impl<'out> Interpreter<'out> {
    fn try_compiled_for_each_native(
        &mut self,
        _variable: &str,
        _array_name: &str,
        _items: &[Variant],
        _body: &[Stmt],
        _f: &mut Frame,
    ) -> Option<ExecResult<Flow>> {
        None
    }

    fn try_compiled_for_each_callback(
        &mut self,
        _variable: &str,
        _items: &[Variant],
        _body: &[Stmt],
        _f: &mut Frame,
    ) -> Option<ExecResult<Flow>> {
        None
    }

    fn try_compiled_do_callback(
        &mut self,
        _cond: Option<&Expr>,
        _body: &[Stmt],
        _f: &mut Frame,
        _test_after: bool,
        _until: bool,
    ) -> Option<ExecResult<Flow>> {
        None
    }

    fn try_compiled_while(
        &mut self,
        _cond: &Expr,
        _body: &[Stmt],
        _f: &mut Frame,
    ) -> Option<ExecResult<Flow>> {
        None
    }
}

/// Without the JIT, `Double` `For` loops always run in the interpreter.
#[cfg(not(feature = "jit"))]
impl<'out> Interpreter<'out> {
    fn try_compiled_float_for(
        &mut self,
        _var: &str,
        _start: f64,
        _end: f64,
        _step: f64,
        _body: &[Stmt],
        _f: &mut Frame,
    ) -> Option<ExecResult<Flow>> {
        None
    }
}

/// The names a `While` loop touches: its condition's names, then its body's.
#[cfg(feature = "jit")]
fn while_names(cond: &Expr, body: &[Stmt]) -> Vec<String> {
    let mut names = body_names(body, "");
    names.retain(|n| !n.is_empty());
    let mut from_cond = Vec::new();
    fn expr(e: &Expr, names: &mut Vec<String>) {
        match e {
            Expr::Var(n) => {
                let ln = n.to_lowercase();
                if !names.contains(&ln) {
                    names.push(ln);
                }
            }
            Expr::Binary { lhs, rhs, .. } => {
                expr(lhs, names);
                expr(rhs, names);
            }
            Expr::Unary { expr: inner, .. } => expr(inner, names),
            Expr::Call { args, .. } => {
                for arg in args {
                    expr(arg, names);
                }
            }
            _ => {}
        }
    }
    expr(cond, &mut from_cond);
    for n in from_cond {
        if !names.contains(&n) {
            names.insert(0, n);
        }
    }
    names
}
/// The `Double` `For` hook: the counter and every name the body touches are
/// declared `Double` (or hold one now). It runs the compiled loop, or returns
/// `None` and leaves the interpreter to run it, with the same frame and
/// debugger rules as the other hooks.
#[cfg(feature = "jit")]
impl<'out> Interpreter<'out> {
    fn try_compiled_float_for(
        &mut self,
        var: &str,
        start: f64,
        end: f64,
        step: f64,
        body: &[Stmt],
        f: &mut Frame,
    ) -> Option<ExecResult<Flow>> {
        if let Some(v) = std::env::var_os("OXB_JIT") {
            let v = v.to_string_lossy().to_ascii_lowercase();
            if matches!(v.as_str(), "0" | "off" | "false" | "no") {
                return None;
            }
        }
        if !matches!(f.err_mode, ErrMode::None) || self.debugger_active() || f.instance.is_some() {
            return None;
        }
        self.try_compiled_float_for_uncached(var, start, end, step, body, f)
    }

    /// The `Double` `For` attempt itself.
    fn try_compiled_float_for_uncached(
        &mut self,
        var: &str,
        start: f64,
        end: f64,
        step: f64,
        body: &[Stmt],
        f: &mut Frame,
    ) -> Option<ExecResult<Flow>> {
        if let Some(v) = std::env::var_os("OXB_JIT") {
            let v = v.to_string_lossy().to_ascii_lowercase();
            if matches!(v.as_str(), "0" | "off" | "false" | "no") {
                return None;
            }
        }
        let names = body_names(body, var);
        self.jit_check_bindings(f, &names, &[])?;
        // every name must be a Double: declared, or currently a Double
        for n in &names {
            let declared = self.declared_type(f, n).map(|t| t.to_lowercase());
            let is_double = match declared {
                Some(t) => t == "double",
                // The first pass assigns the counter before the body reads it.
                None if n.eq_ignore_ascii_case(var) => {
                    self.lookup_rc(f, n).is_some()
                        || (!self.option_explicit && self.implicit_type(n).is_none())
                }
                None => self
                    .lookup_rc(f, n)
                    .is_some_and(|rc| matches!(*rc.borrow(), Variant::Double(_))),
            };
            if !is_double {
                return None;
            }
        }

        let compiled = crate::jit_float::compile_float_for(
            &names,
            &vec![crate::jit_float::NameKind::Double; names.len()],
            var,
            step,
            body,
        )?;
        let mut vals: Vec<f64> = Vec::with_capacity(names.len() + 1);
        for n in &names {
            if n.eq_ignore_ascii_case(var) {
                vals.push(start);
                continue;
            }
            let rc = self.lookup_rc(f, n)?;
            let current = rc.borrow().clone();
            vals.push(match current {
                Variant::Double(x) => x,
                _ => return None,
            });
        }
        vals.push(end);
        // the resume slot: the compiled loop writes the refused pass's counter here
        vals.push(0.0);
        match compiled.run_for(&mut vals) {
            Ok(()) => {
                for (n, v) in names.iter().zip(vals.iter()) {
                    self.set_var(f, n, Variant::Double(*v)).ok()?;
                }
                self.jit_native_loop_runs += 1;
                Some(Ok(Flow::Normal))
            }
            Err(resume) => {
                // The compiled loop refused partway. `vals` holds the state at
                // the start of the refused pass; store it, then let the
                // interpreter run the rest of the range from that counter value.
                for (n, v) in names.iter().zip(vals.iter()) {
                    self.set_var(f, n, Variant::Double(*v)).ok()?;
                }
                Some(self.run_float_for(var, resume, end, step, body, f))
            }
        }
    }
}

/// The `While` hook: the `Long` or `Double` form, chosen by the names' declared
/// kinds, with the same frame and debugger rules as the `For` hook.
#[cfg(feature = "jit")]
impl<'out> Interpreter<'out> {
    /// A float `While` whose `Long` names are all read-only (never assigned in
    /// the body). Each such name is read as an `f64`, which is exact only for a
    /// whole number within +/-2^53, so any other value makes this refuse.
    /// Assigned names must all be `Double`.
    fn try_compiled_while_float_readonly(
        &mut self,
        cond: &Expr,
        body: &[Stmt],
        f: &mut Frame,
        names: &[String],
        assigned: &[String],
    ) -> Option<ExecResult<Flow>> {
        let mut kinds = Vec::with_capacity(names.len());
        let mut vals: Vec<f64> = Vec::with_capacity(names.len());
        for n in names {
            let rc = self.lookup_rc(f, n)?;
            let current = rc.borrow().clone();
            let read_only = !assigned.contains(n);
            match current {
                Variant::Double(x) => {
                    kinds.push(crate::jit_float::NameKind::Double);
                    vals.push(x);
                }
                Variant::Long(x) if read_only => {
                    if x.unsigned_abs() >= (1u64 << 53) {
                        return None;
                    }
                    kinds.push(crate::jit_float::NameKind::Double);
                    vals.push(x as f64);
                }
                _ => return None,
            }
        }
        let compiled = crate::jit_float::compile_float_while(names, &kinds, cond, body)?;
        if !compiled.run(&mut vals) {
            return None;
        }
        for (n, v) in names.iter().zip(vals.iter()) {
            if assigned.contains(n) {
                self.set_var(f, n, Variant::Double(*v)).ok()?;
            }
        }
        Some(Ok(Flow::Normal))
    }
}

#[cfg(feature = "jit")]
impl<'out> Interpreter<'out> {
    /// Native slots are independent; ByRef aliases and shared array data
    /// need the interpreter's shared storage instead.
    fn jit_check_bindings(
        &self,
        f: &Frame,
        names: &[String],
        arrays: &[crate::jit::ArraySpec],
    ) -> Option<()> {
        let mut cells = std::collections::HashSet::new();
        let mut array_data = std::collections::HashSet::new();
        for n in names.iter().chain(arrays.iter().map(|a| &a.name)) {
            if n == "me" || f.ret_name.as_ref() == Some(n) {
                return None;
            }
            if let Some(cell) = self.lookup_rc(f, n) {
                if !cells.insert(Rc::as_ptr(&cell)) {
                    return None;
                }
                if let Variant::Array(data) = &*cell.borrow() {
                    if !array_data.insert(Rc::as_ptr(data)) {
                        return None;
                    }
                }
            }
        }
        Some(())
    }

    /// Whether the debugger can pause execution at this depth: a hook is
    /// attached and either a breakpoint is set or a step is pending for this
    /// depth or shallower. A hook alone does not pause (the IDE's Run button
    /// attaches one and immediately continues). A step pending at a shallower
    /// depth cannot fire inside this frame — `Some(0)` is the break-on-start
    /// that Run mode skips, stale once the module level has run, and a loop
    /// deeper in a Sub must not refuse for it. The check runs again at each
    /// loop entry, so a breakpoint set mid-run takes effect at the next entry.
    fn debugger_active(&self) -> bool {
        if self.debug_hook.is_none() {
            return false;
        }
        if self.step_depth.is_some_and(|d| self.depth <= d) {
            return true;
        }
        self.breakpoints
            .as_ref()
            .is_some_and(|b| b.lock().map(|b| !b.is_empty()).unwrap_or(false))
    }

    /// The compiled function for a `While` site, compiled once per (site,
    /// A `For` loop whose names mix `Long` and `Double`, compiled with the
    /// mixed emitters. The counter must be a `Long` and the names declared
    /// (an undeclared name must hold a `Long` now). Returns `None` to leave
    /// the loop to the interpreter, with nothing changed.
    fn try_compiled_mixed_for(
        &mut self,
        var: &str,
        start: i64,
        end: i64,
        step: i64,
        body: &[Stmt],
        f: &mut Frame,
    ) -> Option<ExecResult<Flow>> {
        if self.debugger_active() || step == 0 {
            return None;
        }
        let names: Vec<String> = body_names(body, var);
        let declared = |n: &str| self.declared_type(f, n).map(|t| t.to_lowercase());
        let holds_long = |n: &str| {
            self.lookup_rc(f, n)
                .is_some_and(|rc| is_integral(&rc.borrow()))
        };
        let kinds: Vec<crate::jit_float::NameKind> = names
            .iter()
            .map(|n| match declared(n).as_deref() {
                Some("double") => Some(crate::jit_float::NameKind::Double),
                Some("long") => Some(crate::jit_float::NameKind::Long),
                None if n.eq_ignore_ascii_case(var) || holds_long(n) => {
                    Some(crate::jit_float::NameKind::Long)
                }
                _ => None,
            })
            .collect::<Option<_>>()?;
        if !kinds.contains(&crate::jit_float::NameKind::Double) {
            return None;
        }
        let ci = names.iter().position(|x| x.eq_ignore_ascii_case(var))?;
        if kinds[ci] != crate::jit_float::NameKind::Long {
            return None;
        }
        let prefix_len = crate::jit::pause_index(body).unwrap_or(body.len());
        if prefix_len != body.len() {
            return None;
        }
        // a `For` has no condition: the body is the site, and the step is part
        // of the key, since it is a constant of the compiled code
        let mut key_names = names.clone();
        key_names.push(format!("step:{step}"));
        let arrays = self.for_array_specs(body, f)?;
        self.jit_check_bindings(f, &names, &arrays)?;
        for a in &arrays {
            key_names.push(format!(
                "array:{}:{:?}:{:?}:{}",
                a.name, a.lower, a.dims, a.len
            ));
        }
        let compiled = self.jit_while_compiled(None, body, &key_names, &kinds, || {
            crate::jit_mixed::compile_mixed_for(&names, &kinds, var, step, body, &arrays)
                .map(WhileCompiled::MixedFor)
        })?;
        let WhileCompiled::MixedFor(compiled) = &*compiled else {
            return None;
        };
        let mut slots: Vec<u64> = Vec::with_capacity(names.len() + 1);
        for (n, k) in names.iter().zip(kinds.iter()) {
            if n.eq_ignore_ascii_case(var) {
                slots.push(start as u64);
                continue;
            }
            let rc = self.lookup_rc(f, n)?;
            let current = rc.borrow().clone();
            slots.push(match (k, current) {
                (crate::jit_float::NameKind::Long, v) => to_i64(&v).ok()? as u64,
                (_, Variant::Double(x)) => x.to_bits(),
                _ => return None,
            });
        }
        slots.push(end as u64);
        // the flat element region, one slot per element, then the written-mask
        for spec in &arrays {
            let rc = self.lookup_rc(f, &spec.name)?;
            let borrowed = rc.borrow();
            let Variant::Array(arr) = &*borrowed else {
                return None;
            };
            let a = arr.borrow();
            for el in a.data.iter() {
                if !is_integral(el) {
                    return None;
                }
                slots.push(to_i64(el).ok()? as u64);
            }
        }
        let total_elems: i64 = arrays.iter().map(|s| s.len).sum();
        let mask_words = ((total_elems + 63) / 64) as usize;
        slots.resize(slots.len() + mask_words, 0);
        if !compiled.run(&mut slots) {
            return None;
        }
        for ((n, k), v) in names.iter().zip(kinds.iter()).zip(slots.iter()) {
            let value = match k {
                crate::jit_float::NameKind::Long => Variant::Long(*v as i64),
                crate::jit_float::NameKind::Double => Variant::Double(f64::from_bits(*v)),
            };
            self.set_var(f, n, value).ok()?;
        }
        self.write_back_mixed_arrays(f, &arrays, &slots, names.len() + 1)?;
        self.jit_native_loop_runs += 1;
        Some(Ok(Flow::Normal))
    }

    /// kinds): the kinds are part of the key, so a name whose type reads
    /// differently in another frame gets its own function, never a wrong one.
    fn jit_while_compiled(
        &mut self,
        cond: Option<&Expr>,
        body: &[Stmt],
        names: &[String],
        kinds: &[crate::jit_float::NameKind],
        make: impl FnOnce() -> Option<WhileCompiled>,
    ) -> Option<std::rc::Rc<WhileCompiled>> {
        // Empty slices have a shared dangling pointer, so include both AST
        // addresses and the ordered variable mapping in the cache identity.
        let key = WhileCacheKey {
            condition_site: cond.map_or(0, |cond| cond as *const Expr as usize),
            body_site: body.as_ptr() as usize,
            names: names.to_vec(),
            kinds: kinds.to_vec(),
        };
        if let Some(c) = self.jit_while_cache.get(&key) {
            return Some(c.clone());
        }
        let c = std::rc::Rc::new(make()?);
        self.jit_while_cache.insert(key, c.clone());
        Some(c)
    }

    /// The 1-D arrays a compiled `For` prefix reads and writes. Each
    /// one-argument call in the prefix must name one of them: a procedure or
    /// host-object name is a call the compiled path cannot run, and a variable
    /// that is not an array is not in the subset. The array must be undeclared
    /// or declared `Long` (another element type would coerce on store), and
    /// 1-D.
    fn for_array_specs(&self, body: &[Stmt], f: &Frame) -> Option<Vec<crate::jit::ArraySpec>> {
        fn collect_expr(
            it: &Interpreter,
            f: &Frame,
            e: &Expr,
            specs: &mut Vec<crate::jit::ArraySpec>,
        ) -> Option<()> {
            match e {
                Expr::Call { name, args } => {
                    let ln = name.to_lowercase();
                    if crate::stdlib::is_builtin(&ln) {
                        for a in args {
                            collect_expr(it, f, a, specs)?;
                        }
                        return Some(());
                    }
                    if !specs.iter().any(|s| s.name == ln) {
                        if it.proc_index.contains_key(&ln) || it.is_host_object(name, f) {
                            // a function call or a control index: not compiled
                            return None;
                        }
                        let rc = it.lookup_rc(f, name)?;
                        let borrowed = rc.borrow();
                        let Variant::Array(arr) = &*borrowed else {
                            return None;
                        };
                        let a = arr.borrow();
                        match it.declared_type(f, name).as_deref() {
                            None | Some("long") => {}
                            _ => return None,
                        }
                        // the bounds of each dimension, as the interpreter indexes
                        // them. A dynamic array (no dims) is one dimension over its data.
                        let (lower, dims) = if a.dims.is_empty() {
                            (vec![a.lower], vec![a.data.len() as i64])
                        } else {
                            (
                                vec![a.lower; a.dims.len()],
                                a.dims.iter().map(|&d| d as i64).collect(),
                            )
                        };
                        specs.push(crate::jit::ArraySpec {
                            name: ln,
                            lower,
                            dims,
                            len: a.data.len() as i64,
                        });
                    }
                    for a in args {
                        collect_expr(it, f, a, specs)?;
                    }
                    Some(())
                }
                Expr::Unary { expr, .. } => collect_expr(it, f, expr, specs),
                Expr::Binary { lhs, rhs, .. } => {
                    collect_expr(it, f, lhs, specs)?;
                    collect_expr(it, f, rhs, specs)
                }
                _ => Some(()),
            }
        }
        fn collect_stmt(
            it: &Interpreter,
            f: &Frame,
            s: &Stmt,
            specs: &mut Vec<crate::jit::ArraySpec>,
        ) -> Option<()> {
            match s {
                Stmt::Assign { target, value } => {
                    collect_expr(it, f, target, specs)?;
                    collect_expr(it, f, value, specs)
                }
                Stmt::If { arms, else_body } => {
                    for arm in arms {
                        collect_expr(it, f, &arm.cond, specs)?;
                        for s in &arm.body {
                            collect_stmt(it, f, s, specs)?;
                        }
                    }
                    if let Some(eb) = else_body {
                        for s in eb {
                            collect_stmt(it, f, s, specs)?;
                        }
                    }
                    Some(())
                }
                // a nested `For`: its bounds and body may read or store arrays
                Stmt::For {
                    start,
                    end,
                    step,
                    body,
                    ..
                } => {
                    collect_expr(it, f, start, specs)?;
                    collect_expr(it, f, end, specs)?;
                    if let Some(st) = step {
                        collect_expr(it, f, st, specs)?;
                    }
                    for s in body {
                        collect_stmt(it, f, s, specs)?;
                    }
                    Some(())
                }
                _ => Some(()),
            }
        }
        let mut specs = Vec::new();
        for s in body {
            collect_stmt(self, f, s, &mut specs)?;
        }
        Some(specs)
    }
    /// Write back the array elements a mixed compiled `For` marked as written.
    /// `slots` is the loop's whole buffer: the scalars and the end, then the
    /// elements, then the written-mask. Elements are `i64` bit patterns, as the
    /// compiled code stores them, and an unmarked element keeps its variant.
    fn write_back_mixed_arrays(
        &self,
        f: &mut Frame,
        arrays: &[crate::jit::ArraySpec],
        slots: &[u64],
        scalar_slots: usize,
    ) -> Option<()> {
        let total: i64 = arrays.iter().map(|a| a.len).sum();
        let mask_base = scalar_slots as i64 + total;
        let mut base = scalar_slots as i64;
        for spec in arrays {
            let rc = self.lookup_rc(f, &spec.name)?;
            let mut borrowed = rc.borrow_mut();
            let Variant::Array(arr) = &mut *borrowed else {
                return None;
            };
            let mut a = arr.borrow_mut();
            for j in 0..spec.len {
                let slot = base + j;
                let element_slot = slot - scalar_slots as i64;
                let word = slots[(mask_base + (element_slot >> 6)) as usize];
                if word & (1u64 << (element_slot & 63)) != 0 {
                    a.data[j as usize] = Variant::Long(slots[slot as usize] as i64);
                }
            }
            base += spec.len;
        }
        Some(())
    }

    /// Write the array elements the compiled loop marked as written back to
    /// their arrays, as `Long`s. `vals` is the loop's whole buffer; the flat
    /// element region starts at `scalar_slots`, the mask after the elements.
    /// An element the loop never stored keeps its exact variant, as the
    /// interpreter leaves it.
    fn write_back_for_arrays(
        &self,
        f: &mut Frame,
        arrays: &[crate::jit::ArraySpec],
        vals: &[i64],
        scalar_slots: usize,
    ) -> Option<()> {
        let total: i64 = arrays.iter().map(|a| a.len).sum();
        let mask_base = scalar_slots as i64 + total;
        let mut base = scalar_slots as i64;
        for spec in arrays {
            let rc = self.lookup_rc(f, &spec.name)?;
            let mut borrowed = rc.borrow_mut();
            let Variant::Array(arr) = &mut *borrowed else {
                return None;
            };
            let mut a = arr.borrow_mut();
            for j in 0..spec.len {
                let slot = base + j;
                let element_slot = slot - scalar_slots as i64;
                let word = vals[(mask_base + (element_slot >> 6)) as usize];
                if word & (1i64 << (element_slot & 63)) != 0 {
                    a.data[j as usize] = Variant::Long(vals[slot as usize]);
                }
            }
            base += spec.len;
        }
        Some(())
    }

    /// Compile and invoke the conservative scalar-Long procedure subset using
    /// the active procedure frame. Return None to fall back without mutating it.
    fn try_compiled_numeric_procedure(
        &mut self,
        decl: &ProcDecl,
        frame: &mut Frame,
    ) -> Option<ExecResult<Flow>> {
        let return_name = match decl.kind {
            ProcKind::Sub => None,
            ProcKind::Function
                if decl
                    .ret_type
                    .as_deref()
                    .is_some_and(|ty| ty.eq_ignore_ascii_case("long")) =>
            {
                Some(decl.name.to_ascii_lowercase())
            }
            _ => return None,
        };
        if decl.owner_class.is_some()
            || self.debugger_active()
            || !matches!(frame.err_mode, ErrMode::None)
            || decl.params.iter().any(|param| {
                param.optional
                    || param.param_array
                    || !param
                        .ty
                        .as_deref()
                        .is_some_and(|ty| ty.eq_ignore_ascii_case("long"))
            })
            || std::env::var_os("OXB_JIT").is_some_and(|value| {
                matches!(
                    value.to_string_lossy().to_ascii_lowercase().as_str(),
                    "0" | "off" | "false" | "no"
                )
            })
        {
            return None;
        }

        fn contains_dim_or_call(stmts: &[Stmt]) -> bool {
            stmts.iter().any(|stmt| match stmt {
                Stmt::Dim(_) | Stmt::Call { .. } | Stmt::SetAssign { .. } => true,
                Stmt::If { arms, else_body } => {
                    arms.iter().any(|arm| contains_dim_or_call(&arm.body))
                        || else_body
                            .as_ref()
                            .is_some_and(|body| contains_dim_or_call(body))
                }
                Stmt::Select {
                    arms, else_body, ..
                } => {
                    arms.iter().any(|arm| contains_dim_or_call(&arm.body))
                        || else_body
                            .as_ref()
                            .is_some_and(|body| contains_dim_or_call(body))
                }
                Stmt::For { body, .. }
                | Stmt::While { body, .. }
                | Stmt::DoWhile { body, .. }
                | Stmt::DoLoop { body, .. } => contains_dim_or_call(body),
                _ => false,
            })
        }
        if contains_dim_or_call(&decl.body) {
            return None;
        }

        // Include parameters, locals and referenced module globals, in that
        // order, with case-insensitive de-duplication matching BASIC lookup.
        let mut names = decl
            .params
            .iter()
            .map(|param| param.name.to_ascii_lowercase())
            .collect::<Vec<_>>();
        let mut seen = names
            .iter()
            .cloned()
            .collect::<std::collections::HashSet<_>>();
        if let Some(return_name) = &return_name {
            if !seen.insert(return_name.clone()) {
                return None;
            }
            names.push(return_name.clone());
        }
        for name in body_names(&decl.body, "") {
            if name.is_empty() || !seen.insert(name.clone()) {
                continue;
            }
            names.push(name);
        }
        if names.is_empty() {
            return None;
        }
        for name in &names {
            if return_name.as_deref() == Some(name.as_str()) {
                continue;
            }
            let ty = if frame.local_types.contains_key(name) {
                frame.local_types.get(name).cloned()
            } else {
                self.global_types.get(name).cloned()
            };
            if !ty.is_some_and(|ty| ty.eq_ignore_ascii_case("long"))
                || self.lookup_rc(frame, name).is_none()
            {
                return None;
            }
        }

        // Distinct ByRef parameters can alias the same caller cell. The
        // compiled slot buffer cannot represent that relationship, so keep
        // those calls on the interpreter path rather than splitting aliases.
        let mut cells = Vec::with_capacity(names.len());
        for name in &names {
            if return_name.as_deref() == Some(name.as_str()) {
                continue;
            }
            let cell = self.lookup_rc(frame, name)?;
            if cells.iter().any(|prior| Rc::ptr_eq(prior, &cell)) {
                return None;
            }
            cells.push(cell);
        }

        let key = ProcCacheKey {
            name: decl.name.to_ascii_lowercase(),
            body_site: decl.body.as_ptr() as usize,
            slots: names.clone(),
        };
        if !self.jit_procs.contains_key(&key) {
            let compiled = crate::jit::compile_proc(&names, &decl.body)?;
            self.jit_procs.insert(key.clone(), Rc::new(compiled));
            if std::env::var_os("OXB_JIT_TRACE").is_some() {
                let kind = if return_name.is_some() {
                    "Function"
                } else {
                    "Sub"
                };
                eprintln!("OXB_JIT compiled {kind} {} over {names:?}", decl.name);
            }
        }
        let compiled = self.jit_procs.get(&key)?.clone();
        let mut slots = Vec::with_capacity(names.len());
        for name in &names {
            if return_name.as_deref() == Some(name.as_str()) {
                slots.push(0);
                continue;
            }
            let cell = self.lookup_rc(frame, name)?;
            let value = cell.borrow().clone();
            if !is_integral(&value) {
                return None;
            }
            slots.push(to_i64(&value).ok()?);
        }
        match compiled.run(&mut slots) {
            crate::jit::Outcome::Done => {
                for (name, value) in names.iter().zip(slots) {
                    if return_name.as_deref() == Some(name.as_str()) {
                        frame.ret = Variant::Long(value);
                    } else {
                        self.set_var(frame, name, Variant::Long(value)).ok()?;
                    }
                }
                Some(Ok(Flow::Normal))
            }
            _ => None,
        }
    }

    /// Try to run a `While` loop compiled. Returns `None` when the interpreter
    /// must run it instead; nothing is changed in that case.
    fn try_compiled_while(
        &mut self,
        cond: &Expr,
        body: &[Stmt],
        f: &mut Frame,
    ) -> Option<ExecResult<Flow>> {
        if let Some(v) = std::env::var_os("OXB_JIT") {
            let v = v.to_string_lossy().to_ascii_lowercase();
            if matches!(v.as_str(), "0" | "off" | "false" | "no") {
                return None;
            }
        }
        if !matches!(f.err_mode, ErrMode::None) || self.debugger_active() {
            return None;
        }
        if let Some(result) = self.try_compiled_while_uncached(cond, body, f) {
            self.jit_native_loop_runs += 1;
            Some(result)
        } else {
            self.try_compiled_while_callback(Some(cond), body, f, false, false)
        }
    }

    /// The `While` attempt itself: name collection, kind dispatch, and the
    /// compiled run.
    fn try_compiled_while_uncached(
        &mut self,
        cond: &Expr,
        body: &[Stmt],
        f: &mut Frame,
    ) -> Option<ExecResult<Flow>> {
        if let Some(v) = std::env::var_os("OXB_JIT") {
            let v = v.to_string_lossy().to_ascii_lowercase();
            if matches!(v.as_str(), "0" | "off" | "false" | "no") {
                return None;
            }
        }
        if !matches!(f.err_mode, ErrMode::None) {
            return None;
        }
        let names = while_names(cond, body);
        if f.instance.is_some() {
            return None;
        }
        self.jit_check_bindings(f, &names, &[])?;
        let debugger = self.debugger_active();
        if debugger {
            return None;
        }
        let declared = |n: &str| self.declared_type(f, n).map(|t| t.to_lowercase());
        let holds_long = |n: &str| {
            self.lookup_rc(f, n)
                .is_some_and(|rc| is_integral(&rc.borrow()))
        };
        let kind = crate::jit::while_kind(&names, &declared, &holds_long, debugger);
        if std::env::var_os("OXB_JIT_TRACE").is_some() {
            eprintln!("OXB_JIT while {names:?} kind {kind:?}");
        }
        if debugger {
            return None;
        }
        // A `Long` name the body never assigns is read-only. It is passed to the
        // float compiler as an `f64`, which is exact only inside +/-2^53, so the
        // hook refuses unless it is a whole number there.
        let assigned = assigned_names(body);
        let read_only_long: Vec<String> = names
            .iter()
            .filter(|n| !assigned.contains(n))
            .filter(|n| {
                self.declared_type(f, n)
                    .is_some_and(|t| t.eq_ignore_ascii_case("long"))
                    || (self.declared_type(f, n).is_none()
                        && self
                            .lookup_rc(f, n)
                            .is_some_and(|rc| is_integral(&rc.borrow())))
            })
            .cloned()
            .collect();
        if !read_only_long.is_empty() && kind.is_none() {
            return self.try_compiled_while_float_readonly(cond, body, f, &names, &assigned);
        }
        let Some(kind) = kind else {
            return None;
        };
        match kind {
            crate::jit::WhileKind::Long => {
                let kinds = vec![crate::jit_float::NameKind::Long; names.len()];
                // per name, whether it is declared `Long`: a boolean-shaped
                // assignment value needs a declared target to coerce to 1/0
                let declared: Vec<bool> = names
                    .iter()
                    .map(|n| declared(n).as_deref() == Some("long"))
                    .collect();
                let compiled = self.jit_while_compiled(Some(cond), body, &names, &kinds, || {
                    crate::jit::compile_while(&names, cond, body, &declared)
                        .map(WhileCompiled::Long)
                })?;
                let WhileCompiled::Long(compiled) = &*compiled else {
                    return None;
                };
                let logical = crate::jit::uses_logical_ops(Some(cond), body);
                let mut vals: Vec<i64> = Vec::with_capacity(names.len());
                for n in &names {
                    let rc = self.lookup_rc(f, n)?;
                    let current = rc.borrow().clone();
                    if !is_integral(&current) {
                        return None;
                    }
                    // a Boolean operand would take the interpreter's logical
                    // path where the compiled code assumed the bitwise one
                    if logical && matches!(current, Variant::Boolean(_)) {
                        return None;
                    }
                    vals.push(to_i64(&current).ok()?);
                }
                match compiled.run(&mut vals) {
                    crate::jit::Outcome::Done => {
                        for (n, v) in names.iter().zip(vals.iter()) {
                            self.set_var(f, n, Variant::Long(*v)).ok()?;
                        }
                        Some(Ok(Flow::Normal))
                    }
                    _ => None,
                }
            }
            crate::jit::WhileKind::Mixed => {
                // one kind per name, mirroring `while_kind`'s per-name rule
                let kinds: Vec<crate::jit_float::NameKind> = names
                    .iter()
                    .map(|n| match declared(n) {
                        Some(t) if t.eq_ignore_ascii_case("double") => {
                            crate::jit_float::NameKind::Double
                        }
                        _ => crate::jit_float::NameKind::Long,
                    })
                    .collect();
                let compiled = self.jit_while_compiled(Some(cond), body, &names, &kinds, || {
                    crate::jit_mixed::compile_mixed_while(&names, &kinds, cond, body)
                        .map(WhileCompiled::Mixed)
                })?;
                let WhileCompiled::Mixed(compiled) = &*compiled else {
                    return None;
                };
                let mut slots: Vec<u64> = Vec::with_capacity(names.len());
                for (n, k) in names.iter().zip(kinds.iter()) {
                    let rc = self.lookup_rc(f, n)?;
                    let current = rc.borrow().clone();
                    slots.push(match (k, current) {
                        (crate::jit_float::NameKind::Long, v) => to_i64(&v).ok()? as u64,
                        (_, Variant::Double(x)) => x.to_bits(),
                        _ => return None,
                    });
                }
                if !compiled.run(&mut slots) {
                    return None;
                }
                for ((n, k), v) in names.iter().zip(kinds.iter()).zip(slots.iter()) {
                    let value = match k {
                        crate::jit_float::NameKind::Long => Variant::Long(*v as i64),
                        crate::jit_float::NameKind::Double => Variant::Double(f64::from_bits(*v)),
                    };
                    self.set_var(f, n, value).ok()?;
                }
                Some(Ok(Flow::Normal))
            }
            crate::jit::WhileKind::Double => {
                let kinds = vec![crate::jit_float::NameKind::Double; names.len()];
                let compiled = self.jit_while_compiled(Some(cond), body, &names, &kinds, || {
                    crate::jit_float::compile_float_while(&names, &kinds, cond, body)
                        .map(WhileCompiled::Float)
                })?;
                let WhileCompiled::Float(compiled) = &*compiled else {
                    return None;
                };
                let mut vals: Vec<f64> = Vec::with_capacity(names.len());
                for n in &names {
                    let rc = self.lookup_rc(f, n)?;
                    let current = rc.borrow().clone();
                    vals.push(match current {
                        Variant::Double(x) => x,
                        _ => return None,
                    });
                }
                if !compiled.run(&mut vals) {
                    return None;
                }
                for (n, v) in names.iter().zip(vals.iter()) {
                    self.set_var(f, n, Variant::Double(*v)).ok()?;
                }
                Some(Ok(Flow::Normal))
            }
        }
    }

    /// Run a `While` with non-numeric names using a native loop controller and
    /// an interpreter callback for each condition/body pass. Values stay in the
    /// current frame, so Strings, Arrays and other Variants retain normal BASIC
    /// semantics.
    fn try_compiled_while_callback(
        &mut self,
        cond: Option<&Expr>,
        body: &[Stmt],
        f: &mut Frame,
        test_after: bool,
        until: bool,
    ) -> Option<ExecResult<Flow>> {
        if self.jit_callback_while.is_none() {
            self.jit_callback_while = Some(Rc::new(crate::jit::compile_while_callback()?));
        }
        let compiled = self.jit_callback_while.as_ref()?.clone();
        let mut context = WhileCallbackContext {
            interpreter: self,
            frame: f,
            condition: cond,
            body,
            test_after,
            until,
            result: None,
        };
        let status = compiled.run((&mut context as *mut WhileCallbackContext<'_, 'out>).cast());
        match status {
            0 | 1 => {
                let result = context.result;
                if result.is_some() {
                    self.jit_callback_loop_runs += 1;
                }
                result
            }
            _ => None,
        }
    }

    fn try_compiled_for_each_callback(
        &mut self,
        variable: &str,
        items: &[Variant],
        body: &[Stmt],
        f: &mut Frame,
    ) -> Option<ExecResult<Flow>> {
        if let Some(value) = std::env::var_os("OXB_JIT") {
            if matches!(
                value.to_string_lossy().to_ascii_lowercase().as_str(),
                "0" | "off" | "false" | "no"
            ) {
                return None;
            }
        }
        if !matches!(f.err_mode, ErrMode::None) || self.debugger_active() {
            return None;
        }
        if self.jit_callback_for_each.is_none() {
            self.jit_callback_for_each = Some(Rc::new(crate::jit::compile_for_each_callback()?));
        }
        let compiled = self.jit_callback_for_each.as_ref()?.clone();
        let mut context = ForEachCallbackContext {
            interpreter: self,
            frame: f,
            body,
            variable,
            items,
            index: 0,
            result: None,
        };
        let status = compiled.run(
            (&mut context as *mut ForEachCallbackContext<'_, '_, 'out>).cast(),
        );
        match status {
            0 | 1 => {
                let result = context.result;
                if result.is_some() {
                    self.jit_callback_loop_runs += 1;
                }
                result
            }
            _ => None,
        }
    }

    /// Compile a narrow `For Each` case by lowering it to the existing numeric
    /// array-loop compiler. The source must be a nonempty Long array and the
    /// loop variable a declared Long; the body must not call out or mutate the
    /// source array, so the compiler's entry snapshot is equivalent to the
    /// interpreter's `items` snapshot.
    fn try_compiled_for_each_native(
        &mut self,
        variable: &str,
        array_name: &str,
        items: &[Variant],
        body: &[Stmt],
        f: &mut Frame,
    ) -> Option<ExecResult<Flow>> {
        if variable.eq_ignore_ascii_case(array_name)
            || !matches!(self.declared_type(f, variable).as_deref(), Some("long"))
            || !matches!(self.declared_type(f, array_name).as_deref(), Some("long"))
            || contains_builtin_call(body)
            || for_each_body_calls_or_writes_array(body, array_name)
        {
            return None;
        }
        let cell = self.lookup_rc(f, array_name)?;
        let borrowed = cell.borrow();
        let Variant::Array(array) = &*borrowed else {
            return None;
        };
        let array = array.borrow();
        if items.is_empty() {
            return None;
        }
        if array.data.len() != items.len() || !items.iter().all(is_integral) {
            return None;
        }
        // The interpreter visits the array's flat data in row-major order.
        // Iterate a zero-based ordinal, then recover each dimension's index
        // from that ordinal for the numeric array reader.
        let dims = if array.dims.is_empty() {
            vec![i64::try_from(array.data.len()).ok()?]
        } else {
            array
                .dims
                .iter()
                .map(|&dim| i64::try_from(dim).ok())
                .collect::<Option<Vec<_>>>()?
        };
        if dims.iter().any(|&dim| dim <= 0)
            || dims
                .iter()
                .try_fold(1_i64, |len, &dim| len.checked_mul(dim))?
                != i64::try_from(items.len()).ok()?
        {
            return None;
        }
        let lower = i64::from(array.lower);
        let last = i64::try_from(items.len()).ok()?.checked_sub(1)?;
        drop(array);
        drop(borrowed);

        let mut stride = 1_i64;
        let mut strides = vec![1_i64; dims.len()];
        for index in (0..dims.len()).rev() {
            strides[index] = stride;
            stride = stride.checked_mul(dims[index])?;
        }
        let ordinal = Expr::Var(variable.to_string());
        let indices = dims
            .iter()
            .zip(strides)
            .map(|(&dim, stride)| {
                let quotient = Expr::Binary {
                    op: BinaryOp::IntDiv,
                    lhs: Box::new(ordinal.clone()),
                    rhs: Box::new(Expr::Lit(Lit::Int(stride))),
                };
                let coordinate = Expr::Binary {
                    op: BinaryOp::Mod,
                    lhs: Box::new(quotient),
                    rhs: Box::new(Expr::Lit(Lit::Int(dim))),
                };
                Expr::Binary {
                    op: BinaryOp::Add,
                    lhs: Box::new(coordinate),
                    rhs: Box::new(Expr::Lit(Lit::Int(lower))),
                }
            })
            .collect();
        let mut lowered = Vec::with_capacity(body.len() + 1);
        lowered.push(Stmt::Assign {
            target: Expr::Var(variable.to_string()),
            value: Expr::Call {
                name: array_name.to_string(),
                args: indices,
            },
        });
        lowered.extend_from_slice(body);
        self.try_compiled_for(variable, 0, last, 1, &lowered, f)
    }

    fn try_compiled_do_callback(
        &mut self,
        cond: Option<&Expr>,
        body: &[Stmt],
        f: &mut Frame,
        test_after: bool,
        until: bool,
    ) -> Option<ExecResult<Flow>> {
        if let Some(v) = std::env::var_os("OXB_JIT") {
            let v = v.to_string_lossy().to_ascii_lowercase();
            if matches!(v.as_str(), "0" | "off" | "false" | "no") {
                return None;
            }
        }
        if !matches!(f.err_mode, ErrMode::None) || self.debugger_active() {
            return None;
        }
        self.try_compiled_while_callback(cond, body, f, test_after, until)
    }
}

/// Without the JIT, `For` loops always run in the interpreter.
#[cfg(not(feature = "jit"))]
impl<'out> Interpreter<'out> {
    fn try_compiled_for(
        &mut self,
        _var: &str,
        _start: i64,
        _end: i64,
        _step: i64,
        _body: &[Stmt],
        _f: &mut Frame,
    ) -> Option<ExecResult<Flow>> {
        None
    }
}

/// The lower-case names a `For` body touches, with the counter first.
#[cfg(feature = "jit")]
/// The names a loop body assigns, lower case (plain `Var` targets, including
/// those inside `If` arms).
fn assigned_names(body: &[Stmt]) -> Vec<String> {
    fn walk(stmts: &[Stmt], out: &mut Vec<String>) {
        for s in stmts {
            match s {
                Stmt::Assign {
                    target: Expr::Var(n),
                    ..
                } => {
                    let ln = n.to_lowercase();
                    if !out.contains(&ln) {
                        out.push(ln);
                    }
                }
                Stmt::If { arms, else_body } => {
                    for arm in arms {
                        walk(&arm.body, out);
                    }
                    if let Some(eb) = else_body {
                        walk(eb, out);
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(body, &mut out);
    out
}

#[cfg(feature = "jit")]
fn body_names(body: &[Stmt], counter: &str) -> Vec<String> {
    let mut names = vec![counter.to_lowercase()];
    fn add(names: &mut Vec<String>, n: &str) {
        let ln = n.to_lowercase();
        if !names.contains(&ln) {
            names.push(ln);
        }
    }
    fn expr(e: &Expr, names: &mut Vec<String>) {
        match e {
            Expr::Var(n) => add(names, n),
            Expr::Binary { lhs, rhs, .. } => {
                expr(lhs, names);
                expr(rhs, names);
            }
            // an array index (`squares(i)`) or a call's argument: the names
            // the loop reads. The called name itself is not a variable.
            Expr::Call { args, .. } => {
                for a in args {
                    expr(a, names);
                }
            }
            Expr::Unary { expr: inner, .. } => expr(inner, names),
            _ => {}
        }
    }
    fn walk(stmts: &[Stmt], names: &mut Vec<String>) {
        for s in stmts {
            match s {
                Stmt::Assign { target, value } => {
                    if let Expr::Var(n) = target {
                        add(names, n);
                    } else {
                        // an array-element target: the index expression's names
                        expr(target, names);
                    }
                    expr(value, names);
                }
                Stmt::If { arms, else_body } => {
                    for arm in arms {
                        expr(&arm.cond, names);
                        walk(&arm.body, names);
                    }
                    if let Some(eb) = else_body {
                        walk(eb, names);
                    }
                }
                Stmt::Select {
                    expr: subject,
                    arms,
                    else_body,
                } => {
                    expr(subject, names);
                    for arm in arms {
                        for item in &arm.items {
                            match item {
                                CaseItem::Value(e) => expr(e, names),
                                CaseItem::Range(lo, hi) => {
                                    expr(lo, names);
                                    expr(hi, names);
                                }
                                CaseItem::Is(_, e) => expr(e, names),
                            }
                        }
                        walk(&arm.body, names);
                    }
                    if let Some(eb) = else_body {
                        walk(eb, names);
                    }
                }
                // a nested `For`: its counter and bounds, then its body, are
                // names the outer compiled loop touches
                Stmt::For {
                    var,
                    start,
                    end,
                    step,
                    body,
                } => {
                    add(names, var);
                    expr(start, names);
                    expr(end, names);
                    if let Some(st) = step {
                        expr(st, names);
                    }
                    walk(body, names);
                }
                _ => {}
            }
        }
    }
    walk(body, &mut names);
    names
}

#[cfg(feature = "jit")]
fn for_each_body_calls_or_writes_array(body: &[Stmt], array_name: &str) -> bool {
    fn expr_has_call(e: &Expr, array_name: &str) -> bool {
        match e {
            Expr::Call { name, args } => {
                !name.eq_ignore_ascii_case(array_name)
                    || args.iter().any(|arg| expr_has_call(arg, array_name))
            }
            Expr::Unary { expr, .. } => expr_has_call(expr, array_name),
            Expr::Binary { lhs, rhs, .. } => {
                expr_has_call(lhs, array_name) || expr_has_call(rhs, array_name)
            }
            Expr::Member { obj, .. } => expr_has_call(obj, array_name),
            Expr::MethodCall { .. } => true,
            _ => false,
        }
    }

    fn statements_have_call_or_write(stmts: &[Stmt], array_name: &str) -> bool {
        stmts.iter().any(|stmt| match stmt {
            Stmt::Assign { target, value } => {
                matches!(target, Expr::Var(name) if name.eq_ignore_ascii_case(array_name))
                    || matches!(target, Expr::Call { name, .. } if name.eq_ignore_ascii_case(array_name))
                    || expr_has_call(target, array_name)
                    || expr_has_call(value, array_name)
            }
            Stmt::If { arms, else_body } => {
                arms.iter().any(|arm| {
                    expr_has_call(&arm.cond, array_name)
                        || statements_have_call_or_write(&arm.body, array_name)
                }) || else_body
                    .as_ref()
                    .is_some_and(|body| statements_have_call_or_write(body, array_name))
            }
            Stmt::Select {
                expr,
                arms,
                else_body,
            } => {
                expr_has_call(expr, array_name)
                    || arms.iter().any(|arm| {
                        arm.items.iter().any(|item| match item {
                            CaseItem::Value(expr) | CaseItem::Is(_, expr) => {
                                expr_has_call(expr, array_name)
                            }
                            CaseItem::Range(lo, hi) => {
                                expr_has_call(lo, array_name) || expr_has_call(hi, array_name)
                            }
                        }) || statements_have_call_or_write(&arm.body, array_name)
                    })
                    || else_body
                        .as_ref()
                        .is_some_and(|body| statements_have_call_or_write(body, array_name))
            }
            Stmt::For {
                start,
                end,
                step,
                body,
                ..
            } => {
                expr_has_call(start, array_name)
                    || expr_has_call(end, array_name)
                    || step.as_ref().is_some_and(|step| expr_has_call(step, array_name))
                    || statements_have_call_or_write(body, array_name)
            }
            Stmt::LineMarker(_) | Stmt::Exit(ExitKind::For) => false,
            // Calls, output, I/O, and all other effects may mutate the source
            // array through aliases, so they are outside this native subset.
            _ => true,
        })
    }

    statements_have_call_or_write(body, array_name)
}

#[cfg(feature = "jit")]
fn rewrite_inline_expr(expr: &Expr, params: &std::collections::HashMap<String, String>) -> Expr {
    match expr {
        Expr::Var(name) => params
            .get(&name.to_ascii_lowercase())
            .map(|name| Expr::Var(name.clone()))
            .unwrap_or_else(|| expr.clone()),
        Expr::Unary { op, expr } => Expr::Unary {
            op: *op,
            expr: Box::new(rewrite_inline_expr(expr, params)),
        },
        Expr::Binary { op, lhs, rhs } => Expr::Binary {
            op: *op,
            lhs: Box::new(rewrite_inline_expr(lhs, params)),
            rhs: Box::new(rewrite_inline_expr(rhs, params)),
        },
        _ => expr.clone(),
    }
}

#[cfg(feature = "jit")]
fn fresh_inline_temp(
    label: &str,
    used_names: &mut std::collections::HashSet<String>,
    temps: &mut std::collections::HashSet<String>,
    next_temp: &mut usize,
) -> String {
    loop {
        let candidate = format!("__oxb_inline_{}_{}", *next_temp, label);
        *next_temp += 1;
        let lowered = candidate.to_ascii_lowercase();
        if used_names.insert(lowered.clone()) {
            temps.insert(lowered.clone());
            return lowered;
        }
    }
}

#[cfg(feature = "jit")]
impl<'out> Interpreter<'out> {
    /// Lower supported Long Function expressions into assignments and return
    /// the generated result slot. Unsupported calls are left for fallback.
    fn inline_numeric_function_expr(
        &self,
        expr: &Expr,
        substitutions: &std::collections::HashMap<String, String>,
        frame: &Frame,
        temps: &mut std::collections::HashSet<String>,
        used_names: &mut std::collections::HashSet<String>,
        stack: &mut Vec<String>,
        next_temp: &mut usize,
        expanded_call: &mut bool,
    ) -> Option<(Vec<Stmt>, Expr)> {
        match expr {
            Expr::Unary { op, expr } => {
                let (prelude, expr) = self.inline_numeric_function_expr(
                    expr,
                    substitutions,
                    frame,
                    temps,
                    used_names,
                    stack,
                    next_temp,
                    expanded_call,
                )?;
                Some((
                    prelude,
                    Expr::Unary {
                        op: *op,
                        expr: Box::new(expr),
                    },
                ))
            }
            Expr::Binary { op, lhs, rhs } => {
                let (mut prelude, lhs) = self.inline_numeric_function_expr(
                    lhs,
                    substitutions,
                    frame,
                    temps,
                    used_names,
                    stack,
                    next_temp,
                    expanded_call,
                )?;
                let (rhs_prelude, rhs) = self.inline_numeric_function_expr(
                    rhs,
                    substitutions,
                    frame,
                    temps,
                    used_names,
                    stack,
                    next_temp,
                    expanded_call,
                )?;
                let lhs = if rhs_prelude.is_empty() {
                    lhs
                } else {
                    let snapshot = fresh_inline_temp("lhs", used_names, temps, next_temp);
                    prelude.push(Stmt::Assign {
                        target: Expr::Var(snapshot.clone()),
                        value: lhs,
                    });
                    Expr::Var(snapshot)
                };
                prelude.extend(rhs_prelude);
                Some((
                    prelude,
                    Expr::Binary {
                        op: *op,
                        lhs: Box::new(lhs),
                        rhs: Box::new(rhs),
                    },
                ))
            }
            Expr::Call { name, args } => {
                let key = name.to_ascii_lowercase();
                let Some(index) = self.proc_index.get(&key).copied() else {
                    return None;
                };
                let decl = &self.decls[index];
                if decl.owner_class.is_some()
                    || !self.procedure_accessible_from_frame(decl, frame)
                    || decl.kind != ProcKind::Function
                    || !decl
                        .ret_type
                        .as_deref()
                        .is_some_and(|ty| ty.eq_ignore_ascii_case("long"))
                    || decl.params.len() != args.len()
                    || decl.params.iter().any(|param| {
                        param.optional
                            || param.param_array
                            || !param
                                .ty
                                .as_deref()
                                .is_some_and(|ty| ty.eq_ignore_ascii_case("long"))
                    })
                    || stack.iter().any(|active| active == &key)
                {
                    return None;
                }
                *expanded_call = true;

                let mut prelude = Vec::new();
                let mut param_map = std::collections::HashMap::new();
                for (param, arg) in decl.params.iter().zip(args) {
                    let (before, arg) = self.inline_numeric_function_expr(
                        arg,
                        substitutions,
                        frame,
                        temps,
                        used_names,
                        stack,
                        next_temp,
                        expanded_call,
                    )?;
                    prelude.extend(before);
                    if param.by_ref {
                        let Expr::Var(actual) = &arg else {
                            return None;
                        };
                        let actual = actual.to_ascii_lowercase();
                        if !temps.contains(&actual) {
                            let ty = if frame.local_types.contains_key(&actual) {
                                frame.local_types.get(&actual)
                            } else {
                                self.global_types.get(&actual)
                            };
                            if !ty.is_some_and(|ty| ty.eq_ignore_ascii_case("long"))
                                || self.lookup_rc(frame, &actual).is_none()
                            {
                                return None;
                            }
                        }
                        param_map.insert(param.name.to_ascii_lowercase(), actual.clone());
                    } else {
                        match &arg {
                            Expr::Lit(Lit::Int(_)) => {}
                            Expr::Var(actual) if temps.contains(&actual.to_ascii_lowercase()) => {}
                            Expr::Var(actual) => {
                                let actual = actual.to_ascii_lowercase();
                                let ty = if frame.local_types.contains_key(&actual) {
                                    frame.local_types.get(&actual)
                                } else {
                                    self.global_types.get(&actual)
                                };
                                if !ty.is_some_and(|ty| ty.eq_ignore_ascii_case("long"))
                                    || self.lookup_rc(frame, &actual).is_none()
                                {
                                    return None;
                                }
                            }
                            _ => return None,
                        }
                        let temp = fresh_inline_temp(&param.name, used_names, temps, next_temp);
                        param_map.insert(param.name.to_ascii_lowercase(), temp.clone());
                        prelude.push(Stmt::Assign {
                            target: Expr::Var(temp.clone()),
                            value: arg,
                        });
                    }
                }
                let result = fresh_inline_temp("result", used_names, temps, next_temp);
                param_map.insert(key.clone(), result.clone());
                prelude.push(Stmt::Assign {
                    target: Expr::Var(result.clone()),
                    value: Expr::Lit(Lit::Int(0)),
                });
                let mut nested_stack = stack.clone();
                nested_stack.push(key.clone());
                let (body_stmts, wrote_result) = self.inline_function_body_stmts(
                    &decl.body,
                    &param_map,
                    &key,
                    frame,
                    temps,
                    used_names,
                    &mut nested_stack,
                    next_temp,
                    expanded_call,
                )?;
                prelude.extend(body_stmts);
                if !wrote_result {
                    return None;
                }
                Some((prelude, Expr::Var(result)))
            }
            _ => Some((Vec::new(), rewrite_inline_expr(expr, substitutions))),
        }
    }

    /// Inline the statements of a supported Function body: an assignment (to a
    /// parameter, a `Long` global, or the function's result slot), or an `If`
    /// over such statements. Returns the rewritten statements and whether the
    /// function's result slot was written anywhere in the body.
    #[allow(clippy::too_many_arguments)]
    fn inline_function_body_stmts(
        &self,
        stmts: &[Stmt],
        param_map: &std::collections::HashMap<String, String>,
        key: &str,
        frame: &Frame,
        temps: &mut std::collections::HashSet<String>,
        used_names: &mut std::collections::HashSet<String>,
        stack: &mut Vec<String>,
        next_temp: &mut usize,
        expanded_call: &mut bool,
    ) -> Option<(Vec<Stmt>, bool)> {
        let mut result = Vec::new();
        let mut wrote_result = false;
        for stmt in stmts {
            match stmt {
                Stmt::LineMarker(_) => {}
                Stmt::Assign {
                    target: Expr::Var(target),
                    value,
                } => {
                    let lowered_target = target.to_ascii_lowercase();
                    let target_name = if let Some(mapped) = param_map.get(&lowered_target) {
                        mapped.clone()
                    } else {
                        if frame.locals.contains_key(&lowered_target)
                            || frame.local_types.contains_key(&lowered_target)
                            || !self
                                .global_types
                                .get(&lowered_target)
                                .is_some_and(|ty| ty.eq_ignore_ascii_case("long"))
                            || self.lookup_rc(frame, &lowered_target).is_none()
                        {
                            return None;
                        }
                        lowered_target.clone()
                    };
                    if lowered_target == key {
                        wrote_result = true;
                    }
                    let (value_prelude, rewritten_value) = self.inline_numeric_function_expr(
                        value,
                        param_map,
                        frame,
                        temps,
                        used_names,
                        stack,
                        next_temp,
                        expanded_call,
                    )?;
                    result.extend(value_prelude);
                    result.push(Stmt::Assign {
                        target: Expr::Var(target_name),
                        value: rewritten_value,
                    });
                }
                Stmt::If {
                    arms: source_arms,
                    else_body,
                } => {
                    let mut arms: Vec<oxbasic_ast::IfArm> =
                        Vec::with_capacity(source_arms.len());
                    for arm in source_arms {
                        let (cond_prelude, cond) = self.inline_numeric_function_expr(
                            &arm.cond,
                            param_map,
                            frame,
                            temps,
                            used_names,
                            stack,
                            next_temp,
                            expanded_call,
                        )?;
                        result.extend(cond_prelude);
                        let (body, wrote) = self.inline_function_body_stmts(
                            &arm.body,
                            param_map,
                            key,
                            frame,
                            temps,
                            used_names,
                            stack,
                            next_temp,
                            expanded_call,
                        )?;
                        wrote_result |= wrote;
                        arms.push(oxbasic_ast::IfArm { cond, body });
                    }
                    let else_body = match else_body {
                        Some(body) => {
                            let (body, wrote) = self.inline_function_body_stmts(
                                body,
                                param_map,
                                key,
                                frame,
                                temps,
                                used_names,
                                stack,
                                next_temp,
                                expanded_call,
                            )?;
                            wrote_result |= wrote;
                            Some(body)
                        }
                        None => None,
                    };
                    result.push(Stmt::If { arms, else_body });
                }
                // a `Sub` call inside the Function body: expanded with the same
                // eligibility rules as a call in the loop body, with the
                // Function's parameters substituted first
                Stmt::Call {
                    target: Expr::Var(name),
                    args,
                    ..
                } => {
                    let expanded = self.inline_expand_sub_call(
                        name,
                        args,
                        param_map,
                        frame,
                        temps,
                        used_names,
                        stack,
                        next_temp,
                        expanded_call,
                    )?;
                    result.extend(expanded);
                }
                _ => return None,
            }
        }
        Some((result, wrote_result))
    }

    /// Expand a loop's Sub calls into the surrounding AST so the numeric loop
    /// compiler emits their bodies directly into the loop machine code.
    /// Expand one eligible global `Sub` call into assignments over the caller's
    /// slots: `ByVal` arguments are captured into fresh temps, `ByRef`
    /// arguments must be simple scalar `Long` variables. The Sub's body is
    /// rewritten through `rewrite_and_expand` with its parameters substituted.
    /// Shared by the loop-body expander and by inlined Function bodies.
    #[allow(clippy::too_many_arguments)]
    fn inline_expand_sub_call(
        &self,
        name: &str,
        args: &[Expr],
        substitutions: &std::collections::HashMap<String, String>,
        frame: &Frame,
        temps: &mut std::collections::HashSet<String>,
        used_names: &mut std::collections::HashSet<String>,
        stack: &mut Vec<String>,
        next_temp: &mut usize,
        expanded_call: &mut bool,
    ) -> Option<Vec<Stmt>> {
        let key = name.to_ascii_lowercase();
        let index = *self.proc_index.get(&key)?;
        let decl = &self.decls[index];
        if decl.owner_class.is_some()
            || !self.procedure_accessible_from_frame(decl, frame)
            || decl.kind != ProcKind::Sub
            || decl.params.len() != args.len()
            || decl.params.iter().any(|param| {
                param.optional
                    || param.param_array
                    || !param
                        .ty
                        .as_deref()
                        .is_some_and(|ty| ty.eq_ignore_ascii_case("long"))
            })
            || stack.iter().any(|item| item == &key)
        {
            return None;
        }
        *expanded_call = true;

        let mut result = Vec::with_capacity(args.len());
        let mut param_map = std::collections::HashMap::new();
        for (param, arg) in decl.params.iter().zip(args) {
            let arg = rewrite_inline_expr(arg, substitutions);
            if param.by_ref {
                if let Expr::Var(name) = &arg {
                    let lowered = name.to_ascii_lowercase();
                    let ty = if frame.local_types.contains_key(&lowered) {
                        frame.local_types.get(&lowered)
                    } else {
                        self.global_types.get(&lowered)
                    };
                    if !temps.contains(&lowered)
                        && (!ty.is_some_and(|ty| ty.eq_ignore_ascii_case("long"))
                            || self.lookup_rc(frame, name).is_none())
                    {
                        return None;
                    }
                    param_map.insert(param.name.to_ascii_lowercase(), lowered);
                    continue;
                }
            }
            match &arg {
                Expr::Lit(Lit::Int(_)) => {}
                Expr::Var(name) if temps.contains(&name.to_ascii_lowercase()) => {}
                Expr::Var(name) => {
                    let lowered = name.to_ascii_lowercase();
                    let ty = if frame.local_types.contains_key(&lowered) {
                        frame.local_types.get(&lowered)
                    } else {
                        self.global_types.get(&lowered)
                    };
                    if !ty.is_some_and(|ty| ty.eq_ignore_ascii_case("long"))
                        || self.lookup_rc(frame, name).is_none()
                    {
                        return None;
                    }
                }
                _ => return None,
            }

            let temp = loop {
                let candidate = format!("__oxb_inline_{}_{}", *next_temp, param.name);
                *next_temp += 1;
                let lowered = candidate.to_ascii_lowercase();
                if used_names.insert(lowered.clone()) {
                    break lowered;
                }
            };
            temps.insert(temp.clone());
            param_map.insert(param.name.to_ascii_lowercase(), temp.clone());
            result.push(Stmt::Assign {
                target: Expr::Var(temp),
                value: arg,
            });
        }

        let mut nested_stack = stack.clone();
        nested_stack.push(key);
        let rewritten = Self::rewrite_and_expand(
            self,
            &decl.body,
            &param_map,
            frame,
            temps,
            used_names,
            &mut nested_stack,
            next_temp,
            expanded_call,
        )?;
        for name in body_names(&rewritten, "") {
            if name.is_empty() || temps.contains(&name) {
                continue;
            }
            if frame.locals.contains_key(&name)
                || frame.local_types.contains_key(&name)
                || !self
                    .global_types
                    .get(&name)
                    .is_some_and(|ty| ty.eq_ignore_ascii_case("long"))
                || self.lookup_rc(frame, &name).is_none()
            {
                return None;
            }
        }
        result.extend(rewritten);
        Some(result)
    }

    fn inline_numeric_sub_calls(
        &self,
        body: &[Stmt],
        frame: &Frame,
    ) -> Option<(Vec<Stmt>, std::collections::HashSet<String>)> {
        let mut used_names = body_names(body, "")
            .into_iter()
            .map(|name| name.to_ascii_lowercase())
            .collect::<std::collections::HashSet<_>>();
        used_names.extend(frame.locals.keys().map(|name| name.to_ascii_lowercase()));
        used_names.extend(
            self.global_types
                .keys()
                .map(|name| name.to_ascii_lowercase()),
        );
        let mut temps = std::collections::HashSet::new();
        let mut next_temp = 0;
        let mut expanded_call = false;
        let expanded = Self::rewrite_and_expand(
            self,
            body,
            &std::collections::HashMap::new(),
            frame,
            &mut temps,
            &mut used_names,
            &mut Vec::new(),
            &mut next_temp,
            &mut expanded_call,
        )?;
        expanded_call.then_some((expanded, temps))
    }

    /// Rewrite a statement list for native compilation, expanding eligible Sub
    /// calls (`inline_expand_sub_call`) and Function expressions. An associated
    /// function taking the interpreter explicitly, so inlined Function bodies
    /// can expand Sub calls through the same code.
    fn rewrite_and_expand(
        interpreter: &Interpreter<'_>,
        body: &[Stmt],
        substitutions: &std::collections::HashMap<String, String>,
        frame: &Frame,
        temps: &mut std::collections::HashSet<String>,
        used_names: &mut std::collections::HashSet<String>,
        stack: &mut Vec<String>,
        next_temp: &mut usize,
        expanded_call: &mut bool,
    ) -> Option<Vec<Stmt>> {
        let mut result = Vec::new();
        for stmt in body {
            match stmt {
                Stmt::Call {
                    target: Expr::Var(name),
                    args,
                    ..
                } => {
                    result.extend(interpreter.inline_expand_sub_call(
                        name,
                        args,
                        substitutions,
                        frame,
                        temps,
                        used_names,
                        stack,
                        next_temp,
                        expanded_call,
                    )?);
                }
                    Stmt::Assign { target, value } => {
                        let Expr::Var(target_name) = target else {
                            return None;
                        };
                        let (prelude, value) = interpreter.inline_numeric_function_expr(
                            value,
                            substitutions,
                            frame,
                            temps,
                            used_names,
                            stack,
                            next_temp,
                            expanded_call,
                        )?;
                        result.extend(prelude);
                        result.push(Stmt::Assign {
                            target: rewrite_inline_expr(
                                &Expr::Var(target_name.clone()),
                                substitutions,
                            ),
                            value,
                        });
                    }
                    Stmt::If {
                        arms: source_arms,
                        else_body,
                    } => {
                        let mut arms: Vec<oxbasic_ast::IfArm> =
                            Vec::with_capacity(source_arms.len());
                        for arm in source_arms {
                            let (prelude, cond) = interpreter.inline_numeric_function_expr(
                                &arm.cond,
                                substitutions,
                                frame,
                                temps,
                                used_names,
                                stack,
                                next_temp,
                                expanded_call,
                            )?;
                            result.extend(prelude);
                            arms.push(oxbasic_ast::IfArm {
                                cond,
                                body: Self::rewrite_and_expand(
                                    interpreter,
                                    &arm.body,
                                    substitutions,
                                    frame,
                                    temps,
                                    used_names,
                                    stack,
                                    next_temp,
                                    expanded_call,
                                )?,
                            });
                        }
                        let else_body = match else_body {
                            Some(body) => Some(Self::rewrite_and_expand(
                                interpreter,
                                body,
                                substitutions,
                                frame,
                                temps,
                                used_names,
                                stack,
                                next_temp,
                                expanded_call,
                            )?),
                            None => None,
                        };
                        result.push(Stmt::If { arms, else_body });
                    }
                    Stmt::LineMarker(_) => result.push(stmt.clone()),
                    _ => return None,
                }
            }
            Some(result)
        }
    }

#[cfg(feature = "jit")]
fn contains_builtin_call(body: &[Stmt]) -> bool {
    fn expr(e: &Expr) -> bool {
        match e {
            Expr::Call { name, args } => crate::stdlib::is_builtin(name) || args.iter().any(expr),
            Expr::Unary { expr: inner, .. } => expr(inner),
            Expr::Binary { lhs, rhs, .. } => expr(lhs) || expr(rhs),
            Expr::Member { obj, .. } => expr(obj),
            Expr::MethodCall { obj, args, .. } => expr(obj) || args.iter().any(expr),
            _ => false,
        }
    }
    fn stmts(body: &[Stmt]) -> bool {
        body.iter().any(|stmt| match stmt {
            Stmt::Assign { target, value } | Stmt::SetAssign { target, value } => {
                expr(target) || expr(value)
            }
            Stmt::MidAssign { .. } => true,
            Stmt::If { arms, else_body } => {
                arms.iter().any(|arm| expr(&arm.cond) || stmts(&arm.body))
                    || else_body.as_ref().is_some_and(|b| stmts(b))
            }
            Stmt::Select {
                expr: subject,
                arms,
                else_body,
            } => {
                expr(subject)
                    || arms.iter().any(|arm| {
                        arm.items.iter().any(|item| match item {
                            CaseItem::Value(e) | CaseItem::Is(_, e) => expr(e),
                            CaseItem::Range(a, b) => expr(a) || expr(b),
                        }) || stmts(&arm.body)
                    })
                    || else_body.as_ref().is_some_and(|b| stmts(b))
            }
            Stmt::For {
                start,
                end,
                step,
                body,
                ..
            } => expr(start) || expr(end) || step.as_ref().is_some_and(expr) || stmts(body),
            Stmt::While { cond, body } | Stmt::DoWhile { cond, body, .. } => {
                expr(cond) || stmts(body)
            }
            Stmt::DoLoop { body, cond } => {
                stmts(body) || cond.as_ref().is_some_and(|(e, _)| expr(e))
            }
            Stmt::Call { target, args, .. } => expr(target) || args.iter().any(expr),
            Stmt::Print { items, .. } | Stmt::PrintFile { items, .. } => {
                items.iter().any(|item| expr(&item.expr))
            }
            Stmt::OpenFile { .. }
            | Stmt::ResetFiles
            | Stmt::FileCopy { .. }
            | Stmt::RenameFile { .. }
            | Stmt::KillFile(_)
            | Stmt::MakeDir(_)
            | Stmt::RemoveDir(_)
            | Stmt::ChangeDir(_)
            | Stmt::FileGet { .. }
            | Stmt::FilePut { .. }
            | Stmt::FileSeek { .. }
            | Stmt::CloseFile(_)
            | Stmt::LockFile { .. }
            | Stmt::UnlockFile { .. }
            | Stmt::InputFile { .. }
            | Stmt::LineInputFile { .. } => true,
            _ => false,
        })
    }
    stmts(body)
}

#[cfg(feature = "jit")]
impl<'out> Interpreter<'out> {
    /// Try to run a `For` loop compiled. Returns `None` when the interpreter
    /// must run it instead; nothing is changed in that case. Eligibility is
    /// checked on every entry: values, array shapes and bounds can change.
    fn try_compiled_for(
        &mut self,
        var: &str,
        start: i64,
        end: i64,
        step: i64,
        body: &[Stmt],
        f: &mut Frame,
    ) -> Option<ExecResult<Flow>> {
        if let Some(v) = std::env::var_os("OXB_JIT") {
            let v = v.to_string_lossy().to_ascii_lowercase();
            if matches!(v.as_str(), "0" | "off" | "false" | "no") {
                return None;
            }
        }
        if !matches!(f.err_mode, ErrMode::None) || self.debugger_active() {
            return None;
        }
        self.try_compiled_for_uncached(var, start, end, step, body, f)
    }

    /// The integral `For` attempt itself.
    fn try_compiled_for_uncached(
        &mut self,
        var: &str,
        start: i64,
        end: i64,
        step: i64,
        body: &[Stmt],
        f: &mut Frame,
    ) -> Option<ExecResult<Flow>> {
        // `OXB_JIT=0` (or `off`, `false`, `no`) turns the compiled path off
        // at runtime; the JIT is on by default.
        if let Some(v) = std::env::var_os("OXB_JIT") {
            let v = v.to_string_lossy().to_ascii_lowercase();
            if matches!(v.as_str(), "0" | "off" | "false" | "no") {
                return None;
            }
        }
        // An `On Error` handler in this frame must see every error the
        // statements raise, so the loop runs in the interpreter.
        if !matches!(f.err_mode, ErrMode::None) {
            return None;
        }
        if f.instance.is_some() || var.eq_ignore_ascii_case("me") {
            return None;
        }
        if self.lookup_rc(f, var).is_none()
            && (self.option_explicit || self.implicit_type(var).is_some())
        {
            return None;
        }
        if let Some(r) = self.try_compiled_mixed_for(var, start, end, step, body, f) {
            return Some(r);
        }
        // Prefer the native mixed numeric emitter first: it supports the math
        // built-ins used by numeric loops (e.g. Sin/Cos in WarpFlag). The
        // callback is the semantics-preserving fallback for built-ins whose
        // values cannot be represented in the native numeric slot layout.
        if contains_builtin_call(body)
            && matches!(
                self.declared_type(f, var).as_deref(),
                Some(t) if t.eq_ignore_ascii_case("long")
            )
        {
            if !self.jit_callback_for.contains_key(&step) {
                let compiled = crate::jit::compile_for_callback(step)?;
                self.jit_callback_for.insert(step, Rc::new(compiled));
            }
            if let Some(compiled) = self.jit_callback_for.get(&step).cloned() {
                let mut slots = [start, end];
                let mut context = ForCallbackContext {
                    interpreter: self,
                    frame: f,
                    body,
                    counter: var,
                    result: None,
                };
                let status = compiled.run(
                    &mut slots,
                    (&mut context as *mut ForCallbackContext<'_, 'out>).cast(),
                );
                return match status {
                    0 => Some(Ok(Flow::Normal)),
                    1 => context.result,
                    2 => Some(err(6, "Overflow")),
                    _ => None,
                };
            }
        }
        let mut has_inlined_functions = false;
        let mut function_temps = std::collections::HashSet::new();
        let mut used_function_names = body_names(body, "")
            .into_iter()
            .map(|name| name.to_ascii_lowercase())
            .collect::<std::collections::HashSet<_>>();
        used_function_names.extend(f.locals.keys().map(|name| name.to_ascii_lowercase()));
        used_function_names.extend(
            self.global_types
                .keys()
                .map(|name| name.to_ascii_lowercase()),
        );
        let mut next_function_temp = 0;
        let function_substitutions = std::collections::HashMap::new();
        let mut function_stack = Vec::new();
        let function_lowered = (|| {
            let mut lowered_body = Vec::with_capacity(body.len());
            for stmt in body {
                match stmt {
                    Stmt::Assign { target, value } => {
                        let (prelude, value) = self.inline_numeric_function_expr(
                            value,
                            &function_substitutions,
                            f,
                            &mut function_temps,
                            &mut used_function_names,
                            &mut function_stack,
                            &mut next_function_temp,
                            &mut has_inlined_functions,
                        )?;
                        lowered_body.extend(prelude);
                        lowered_body.push(Stmt::Assign {
                            target: target.clone(),
                            value,
                        });
                    }
                    _ => lowered_body.push(stmt.clone()),
                }
            }
            Some(lowered_body)
        })();
        let function_lowered_ok = function_lowered.is_some();
        let body_with_functions = function_lowered.unwrap_or_else(|| body.to_vec());
        if !function_lowered_ok {
            has_inlined_functions = false;
            function_temps.clear();
        }
        let inlined = self.inline_numeric_sub_calls(&body_with_functions, f);
        let has_inlined_subs = inlined.is_some();
        let (compile_body, mut inline_temps) =
            inlined.unwrap_or_else(|| (body_with_functions, std::collections::HashSet::new()));
        inline_temps.extend(function_temps);
        let compile_body = compile_body.as_slice();
        let names: Vec<String> = body_names(compile_body, var);
        let integer_counter = self
            .declared_type(f, var)
            .is_some_and(|t| t.eq_ignore_ascii_case("integer"));
        if integer_counter
            && (!compile_body.iter().all(|stmt| match stmt {
                Stmt::LineMarker(_) => true,
                Stmt::Assign {
                    target: Expr::Var(name),
                    ..
                } => !name.eq_ignore_ascii_case(var),
                _ => false,
            }) || names.iter().any(|name| {
                !name.eq_ignore_ascii_case(var)
                    && self
                        .declared_type(f, name)
                        .is_none_or(|t| !t.eq_ignore_ascii_case("long"))
            }))
        {
            return None;
        }
        let declared = |n: &str| {
            if n.eq_ignore_ascii_case(var) && integer_counter {
                Some("long".to_string())
            } else if inline_temps.contains(&n.to_ascii_lowercase()) {
                Some("long".to_string())
            } else {
                self.declared_type(f, n).map(|t| t.to_lowercase())
            }
        };
        let holds_long = |n: &str| {
            inline_temps.contains(&n.to_ascii_lowercase())
                || self
                    .lookup_rc(f, n)
                    .is_some_and(|rc| is_integral(&rc.borrow()))
        };
        let debugger = self.debugger_active();
        let trace = std::env::var_os("OXB_JIT_TRACE").is_some();

        if !crate::jit::may_compile(&names, var, &declared, &holds_long, f.is_main, debugger) {
            if trace {
                eprintln!("OXB_JIT refused: may_compile (names {names:?})");
            }
            return None;
        }
        let t0 = std::time::Instant::now();
        // per name, whether it is declared `Long`: a boolean-shaped assignment
        // value needs a declared target to coerce to 1/0
        let declared_names: Vec<bool> = names
            .iter()
            .map(|n| declared(n).as_deref() == Some("long"))
            .collect();
        // the arrays the compiled prefix reads and writes; a `Sub` call ends
        // the prefix, and the interpreter tail may call anything
        let prefix_len = crate::jit::pause_index(compile_body).unwrap_or(compile_body.len());
        let arrays = self.for_array_specs(&compile_body[..prefix_len], f)?;
        self.jit_check_bindings(f, &names, &arrays)?;
        let compiled_loop = if integer_counter {
            crate::jit::compile_integer_for(
                &names,
                var,
                step,
                compile_body,
                &declared_names,
                &arrays,
            )
        } else {
            crate::jit::compile_for(&names, var, step, compile_body, &declared_names, &arrays)
        };
        let Some(compiled) = compiled_loop else {
            if trace {
                eprintln!("OXB_JIT refused: compile_for (names {names:?})");
            }
            return None;
        };
        if has_inlined_subs {
            self.jit_loops_with_inlined_subs += 1;
            if trace {
                eprintln!("OXB_JIT inlined supported Sub calls into counted loop");
            }
        }
        if has_inlined_functions {
            self.jit_loops_with_inlined_functions += 1;
            if trace {
                eprintln!("OXB_JIT inlined supported Function calls into counted loop");
            }
        }
        if trace {
            eprintln!("OXB_JIT compiled loop over {names:?} in {:?}", t0.elapsed());
        }
        let logical = crate::jit::uses_logical_ops(None, compile_body);
        let mut vals: Vec<i64> = Vec::with_capacity(names.len() + 1);
        for n in &names {
            if n.eq_ignore_ascii_case(var) {
                // the loop defines the counter; its start is set below
                vals.push(start);
                continue;
            }
            if inline_temps.contains(n) {
                vals.push(0);
                continue;
            }
            let rc = self.lookup_rc(f, n)?;
            let current = rc.borrow().clone();
            if !is_integral(&current) {
                return None;
            }
            // a Boolean operand would take the interpreter's logical path
            // where the compiled code assumed the bitwise one
            if logical && matches!(current, Variant::Boolean(_)) {
                return None;
            }
            vals.push(to_i64(&current).ok()?);
        }
        let ci = names.iter().position(|x| x.eq_ignore_ascii_case(var))?;
        vals[ci] = start;
        vals.push(end);
        // the flat array region: one slot per element, then the written-mask
        for spec in &arrays {
            let rc = self.lookup_rc(f, &spec.name)?;
            let borrowed = rc.borrow();
            let Variant::Array(arr) = &*borrowed else {
                return None;
            };
            let a = arr.borrow();
            for el in a.data.iter() {
                if !is_integral(el) {
                    return None;
                }
                vals.push(to_i64(el).ok()?);
            }
        }
        let total_elems: i64 = arrays.iter().map(|s| s.len).sum();
        let mask_words = ((total_elems + 63) / 64) as usize;
        vals.resize(vals.len() + mask_words, 0);
        let t1 = std::time::Instant::now();
        let outcome = compiled.run(&mut vals);
        if trace {
            eprintln!("OXB_JIT ran in {:?} -> {outcome:?}", t1.elapsed());
        }
        match outcome {
            crate::jit::Outcome::Done => {
                for (n, v) in names.iter().zip(vals.iter()) {
                    if inline_temps.contains(n) {
                        continue;
                    }
                    let value = if integer_counter && n.eq_ignore_ascii_case(var) {
                        Variant::Integer((*v).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
                    } else {
                        Variant::Long(*v)
                    };
                    self.set_var(f, n, value).ok()?;
                }
                self.write_back_for_arrays(f, &arrays, &vals, names.len() + 1);
                self.jit_native_loop_runs += 1;
                Some(Ok(Flow::Normal))
            }
            crate::jit::Outcome::Paused => {
                // The pass reached a `Sub` call. Store the variables and this
                // pass's counter, then run the rest of the pass in the
                // interpreter, from the call on.
                for (n, v) in names.iter().zip(vals.iter()) {
                    if inline_temps.contains(n) {
                        continue;
                    }
                    self.set_var(f, n, Variant::Long(*v)).ok()?;
                }
                self.write_back_for_arrays(f, &arrays, &vals, names.len() + 1);
                let pause = crate::jit::pause_index(body)?;
                match self.exec_block_from(body, pause, f) {
                    Ok(Flow::Normal) => {}
                    Ok(Flow::ExitFor) => return Some(Ok(Flow::Normal)),
                    other => return Some(other),
                }
                // The pass is over: step the counter with the interpreter's
                // checked add, then run the rest of the range in the interpreter.
                let this_pass = vals[names.iter().position(|x| x.eq_ignore_ascii_case(var))?];
                let next = match this_pass.checked_add(step) {
                    Some(n) => n,
                    None => return Some(err(6, "Overflow")),
                };
                Some(self.run_counted_for(var, next, end, step, body, f))
            }
            crate::jit::Outcome::Refused => None,
        }
    }
}
/// The interpreter's `Double` counted `For` loop, from `from` to `end` by
/// `step`. Shared by the `For` statement and by a compiled float loop that
/// refused partway, so the rest of the range runs exactly as the interpreter
/// runs it.
impl<'out> Interpreter<'out> {
    fn run_float_for(
        &mut self,
        var: &str,
        from: f64,
        end: f64,
        step: f64,
        body: &[Stmt],
        f: &mut Frame,
    ) -> ExecResult<Flow> {
        let mut i = from;
        while (step >= 0.0 && i <= end) || (step < 0.0 && i >= end) {
            self.set_var(f, var, Variant::Double(i))?;
            match self.exec_block(body, f)? {
                Flow::Normal => {}
                Flow::ExitFor => break,
                flow => return Ok(flow),
            }
            i += step;
        }
        Ok(Flow::Normal)
    }
}

/// The interpreter's counted `For` loop over an integral counter, from `first`
/// to `e` by `step`. Shared by the `For` statement and the tail of a compiled
/// pass that paused for a `Sub` call.
impl<'out> Interpreter<'out> {
    fn run_counted_for(
        &mut self,
        var: &str,
        first: i64,
        e: i64,
        step: i64,
        body: &[Stmt],
        f: &mut Frame,
    ) -> ExecResult<Flow> {
        let mut i = first;
        loop {
            if (step >= 0 && i > e) || (step < 0 && i < e) {
                break;
            }
            self.set_var(f, var, Variant::Long(i))?;
            match self.exec_block(body, f)? {
                Flow::Normal => {}
                Flow::ExitFor => break,
                flow => return Ok(flow),
            }
            match i.checked_add(step) {
                Some(next) => i = next,
                None => return err(6, "Overflow"),
            }
        }
        Ok(Flow::Normal)
    }
}

/// Loop statements, split out to keep `exec_stmt` manageable.
impl<'out> Interpreter<'out> {
    fn exec_loop_stmt(&mut self, s: &Stmt, f: &mut Frame) -> ExecResult<Flow> {
        match s {
            Stmt::For {
                var,
                start,
                end,
                step,
                body,
            } => {
                let sv = self.eval(start, f)?;
                let ev = self.eval(end, f)?;
                let stv = match step {
                    Some(e) => self.eval(e, f)?,
                    None => Variant::Long(1),
                };
                let s0 = to_f64(&sv)?;
                let e0 = to_f64(&ev)?;
                let st = to_f64(&stv)?;
                if st == 0.0 {
                    return err(92, "For loop step cannot be zero");
                }
                let integral = is_integral(&sv) && is_integral(&ev) && is_integral(&stv);
                if integral {
                    // An integer counter counts in i64, exactly: a float counter
                    // stalls once it passes 2^53. Stepping past the Long range is
                    // an Overflow, as in QBasic.
                    let first = to_i64(&sv)?;
                    let e = to_i64(&ev)?;
                    let step = to_i64(&stv)?;
                    if (step > 0 && first > e) || (step < 0 && first < e) {
                        return Ok(Flow::Normal);
                    }
                    if let Some(result) = self.try_compiled_for(var, first, e, step, body, f) {
                        return result;
                    }
                    return self.run_counted_for(var, first, e, step, body, f);
                }
                if !((st > 0.0 && s0 <= e0) || (st < 0.0 && s0 >= e0)) {
                    return Ok(Flow::Normal);
                }
                if let Some(result) = self.try_compiled_float_for(var, s0, e0, st, body, f) {
                    return result;
                }
                let mut i = s0;
                while (st >= 0.0 && i <= e0) || (st < 0.0 && i >= e0) {
                    let iv = if integral {
                        Variant::Long(i as i64)
                    } else {
                        Variant::Double(i)
                    };
                    self.set_var(f, var, iv)?;
                    match self.exec_block(body, f)? {
                        Flow::Normal => {}
                        Flow::ExitFor => break,
                        flow => return Ok(flow),
                    }
                    i += st;
                }
                Ok(Flow::Normal)
            }
            Stmt::ForEach { var, coll, body } => {
                let cv = self.eval(coll, f)?;
                let items: Vec<Variant> = match &cv {
                    Variant::Array(a) => a.borrow().data.clone(),
                    _ => return err(92, "For Each requires an array or collection"),
                };
                if let Expr::Var(array_name) = coll {
                    if let Some(result) = self.try_compiled_for_each_native(
                        var,
                        array_name,
                        &items,
                        body,
                        f,
                    ) {
                        return result;
                    }
                }
                if let Some(result) =
                    self.try_compiled_for_each_callback(var, &items, body, f)
                {
                    return result;
                }
                for item in items {
                    self.set_var(f, var, item)?;
                    match self.exec_block(body, f)? {
                        Flow::Normal => {}
                        Flow::ExitFor => break,
                        flow => return Ok(flow),
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::DoWhile { cond, body, until } => {
                if let Some(result) =
                    self.try_compiled_do_callback(Some(cond), body, f, false, *until)
                {
                    return result;
                }
                loop {
                    let c = to_bool(&self.eval(cond, f)?)?;
                    if *until == c {
                        break;
                    }
                    match self.exec_block(body, f)? {
                        Flow::Normal => {}
                        Flow::ExitDo => break,
                        flow => return Ok(flow),
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::DoLoop { body, cond } => {
                if let Some((condition, until)) = cond {
                    if let Some(result) =
                        self.try_compiled_do_callback(Some(condition), body, f, true, *until)
                    {
                        return result;
                    }
                } else if let Some(result) =
                    self.try_compiled_do_callback(None, body, f, true, false)
                {
                    return result;
                }
                loop {
                    match self.exec_block(body, f)? {
                        Flow::Normal => {}
                        Flow::ExitDo => break,
                        flow => return Ok(flow),
                    }
                    if let Some((c, until)) = cond {
                        let v = to_bool(&self.eval(c, f)?)?;
                        if *until == v {
                            break;
                        }
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::While { cond, body } => {
                if let Some(result) = self.try_compiled_while(cond, body, f) {
                    return result;
                }
                loop {
                    if !to_bool(&self.eval(cond, f)?)? {
                        break;
                    }
                    match self.exec_block(body, f)? {
                        Flow::Normal => {}
                        Flow::ExitDo => break,
                        flow => return Ok(flow),
                    }
                }
                Ok(Flow::Normal)
            }
            // `With obj ... End With`: `.Member` inside means a member of obj.
            // The object is pushed for the body and popped however it ends.
            Stmt::With { obj, body } => {
                self.with_stack.push(obj.clone());
                let result = self.exec_block(body, f);
                self.with_stack.pop();
                result
            }
            _ => err(5, "internal: unhandled statement"),
        }
    }
}

// ---------------------------------------------------------------------------
// Assignment, Print, Calls
// ---------------------------------------------------------------------------

impl<'out> Interpreter<'out> {
    fn assign(&mut self, target: &Expr, v: Variant, f: &mut Frame) -> ExecResult<()> {
        self.assign_property(target, v, false, f)
    }

    fn assign_property(
        &mut self,
        target: &Expr,
        v: Variant,
        object_set: bool,
        f: &mut Frame,
    ) -> ExecResult<()> {
        // `.Caption = x` inside a With block: a member of the With object
        if let Expr::WithRef(name) = target {
            let member = self.resolve_with(name)?;
            return self.assign_property(&member, v, object_set, f);
        }
        match target {
            Expr::Var(name) => {
                if name.eq_ignore_ascii_case("me") {
                    return err(424, "Me cannot be reassigned");
                }
                if let Some(ret_name) = &f.ret_name {
                    if ret_name.eq_ignore_ascii_case(name) {
                        f.ret = v;
                        return Ok(());
                    }
                }
                if let Some(instance) = f.instance.clone() {
                    let accessor = {
                        let instance_ref = instance.borrow();
                        self.class_member_index(
                            &instance_ref,
                            name,
                            Some(if object_set {
                                ProcKind::PropertySet
                            } else {
                                ProcKind::PropertyLet
                            }),
                        )
                    };
                    if let Some(index) = accessor {
                        if !self.private_member_accessible(index, f) {
                            return self.private_member_error(name);
                        }
                        self.call_instance_decl(index, instance, &[v])?;
                        return Ok(());
                    }
                }
                if object_set {
                    return self.assign_object_variable(name, v, f);
                }
                if matches!(v, Variant::Object(_) | Variant::Nothing)
                    || self
                        .declared_type(f, name)
                        .is_some_and(|ty| self.classes.contains_key(&ty.to_lowercase()))
                {
                    return err(13, "object assignment requires Set");
                }
                self.set_var(f, name, v)
            }
            Expr::Call { name, args } => {
                let accessor = f.instance.as_ref().and_then(|instance| {
                    let instance_ref = instance.borrow();
                    self.class_member_index(
                        &instance_ref,
                        name,
                        Some(if object_set {
                            ProcKind::PropertySet
                        } else {
                            ProcKind::PropertyLet
                        }),
                    )
                    .map(|index| (instance.clone(), index))
                });
                if let Some((instance, index)) = accessor {
                    if !self.private_member_accessible(index, f) {
                        return self.private_member_error(name);
                    }
                    let mut values = Vec::with_capacity(args.len() + 1);
                    for arg in args {
                        values.push(self.eval(arg, f)?);
                    }
                    values.push(v);
                    self.call_instance_decl(index, instance, &values)?;
                    return Ok(());
                }
                if f.instance.is_some()
                    && self
                        .class_member_index(
                            &f.instance.as_ref().expect("checked above").borrow(),
                            name,
                            Some(if object_set {
                                ProcKind::PropertySet
                            } else {
                                ProcKind::PropertyLet
                            }),
                        )
                        .is_some()
                {
                    return err(450, "wrong number of arguments for property assignment");
                }
                if self.lookup_rc(f, name).is_some()
                    && self
                        .declared_type(f, name)
                        .is_some_and(|ty| self.classes.contains_key(&ty.to_lowercase()))
                {
                    if object_set {
                        return self.assign_object_variable(name, v, f);
                    }
                    return err(13, "object assignment requires Set");
                }
                if object_set {
                    return self.assign_object_variable(name, v, f);
                }
                self.assign_array_element(name, args, v, f)
            }
            Expr::Member { obj, name } => {
                if self.is_record_place(obj, f) {
                    return self.record_field_store(obj, name, v, f);
                }
                let assigned_value = if object_set {
                    // a host property (`Set Option2.Container = Frame1`) takes the
                    // host object's name; only a class property needs an object
                    match v {
                        Variant::Object(value) => Variant::Object(value),
                        other if self.object_ref(obj, f)?.is_some() => other,
                        _ => return err(13, "type mismatch: Set requires an object"),
                    }
                } else {
                    v
                };
                if let Some(instance) = self.class_instance_not_host(obj, f)? {
                    let field = instance.borrow().fields.get(&name.to_lowercase()).cloned();
                    if let Some(field) = field {
                        let ty = self.class_field_type(&instance.borrow(), name);
                        let new_value = if object_set {
                            let Some(ty) = ty else {
                                return err(
                                    438,
                                    "Property Set requires an object-typed class field",
                                );
                            };
                            self.coerce_object_variable(&assigned_value, &ty)?
                        } else {
                            match ty {
                                Some(ty) if self.classes.contains_key(&ty.to_lowercase()) => {
                                    self.coerce_object_variable(&assigned_value, &ty)?
                                }
                                Some(ty) => coerce_typed(&assigned_value, &ty)?,
                                None => assigned_value,
                            }
                        };
                        *field.borrow_mut() = new_value;
                        return Ok(());
                    }
                    let is_object = assigned_value.is_object();
                    return self.call_property_set(
                        instance,
                        name,
                        vec![],
                        assigned_value,
                        is_object,
                        f,
                    );
                }
                match self.object_ref(obj, f)? {
                    Some((object, prefix)) => {
                        let host = self.objects.clone().expect("object_ref needs a host");
                        let property = format!("{}{}", prefix, name);
                        host.borrow_mut()
                            .set(&object, &property, &[], assigned_value)?;
                        self.run_raised_events()
                    }
                    None => match self.no_form_bound(&obj_name(obj), f) {
                        Some(e) => Err(e),
                        None => err(13, "type mismatch: cannot assign to this expression"),
                    },
                }
            }
            Expr::MethodCall { obj, name, args } => {
                if self.is_record_place(obj, f) {
                    let mut idxs = Vec::with_capacity(args.len());
                    for arg in args {
                        idxs.push(to_i64(&self.eval(arg, f)?)?);
                    }
                    return self.with_record(obj, f, |r| {
                        let Some((_, Variant::Array(arr))) =
                            r.fields.iter().find(|(n, _)| n.eq_ignore_ascii_case(name))
                        else {
                            return err(
                                438,
                                &format!("object doesn't support this property: {}", name),
                            );
                        };
                        let mut arr = arr.borrow_mut();
                        let flat = arr.flat_index(&idxs)?;
                        arr.data[flat] = v;
                        Ok(())
                    })?;
                }
                if let Some(instance) = self.class_instance_not_host(obj, f)? {
                    let accessor = {
                        let instance_ref = instance.borrow();
                        self.class_member_index(
                            &instance_ref,
                            name,
                            Some(if object_set {
                                ProcKind::PropertySet
                            } else {
                                ProcKind::PropertyLet
                            }),
                        )
                    };
                    if let Some(index) = accessor {
                        if !self.private_member_accessible(index, f) {
                            return self.private_member_error(name);
                        }
                    }
                    let mut indices = Vec::with_capacity(args.len());
                    for arg in args {
                        indices.push(self.eval(arg, f)?);
                    }
                    return self.call_property_set(instance, name, indices, v, object_set, f);
                }
                match self.object_ref(obj, f)? {
                    Some((object, prefix)) => {
                        let mut indices = Vec::with_capacity(args.len());
                        for arg in args {
                            indices.push(self.eval(arg, f)?);
                        }
                        let host = self.objects.clone().expect("object_ref needs a host");
                        let property = format!("{}{}", prefix, name);
                        host.borrow_mut().set(&object, &property, &indices, v)?;
                        self.run_raised_events()
                    }
                    None => err(13, "type mismatch: cannot assign to this expression"),
                }
            }
            _ => err(13, "type mismatch: cannot assign to this expression"),
        }
    }

    fn assign_array_element(
        &mut self,
        name: &str,
        args: &[Expr],
        v: Variant,
        f: &mut Frame,
    ) -> ExecResult<()> {
        let mut idxs = Vec::with_capacity(args.len());
        for arg in args {
            idxs.push(to_i64(&self.eval(arg, f)?)?);
        }
        let rc = match self.lookup_rc(f, name) {
            Some(rc) => rc,
            None => {
                if self.option_explicit {
                    return err(500, &format!("Variable not defined: {}", name));
                }
                let rc = Rc::new(RefCell::new(Variant::Array(Rc::new(RefCell::new(
                    VbArray {
                        dims: vec![],
                        data: vec![],
                        lower: self.option_base,
                    },
                )))));
                self.bind(f, name.to_lowercase(), rc.clone());
                rc
            }
        };
        let ty = self.declared_type(f, name);
        let value = match ty {
            Some(ty) => coerce_typed(&v, &ty)?,
            None => v,
        };
        let mut borrowed = rc.borrow_mut();
        let Variant::Array(arr) = &mut *borrowed else {
            return err(13, "type mismatch: not an array");
        };
        let mut arr = arr.borrow_mut();
        if arr.dims.is_empty() {
            if idxs.len() != 1 {
                return err(9, "dynamic arrays take exactly one subscript");
            }
            let ix = idxs[0] - arr.lower;
            if ix < 0 {
                return err(9, "subscript out of range");
            }
            while arr.data.len() <= ix as usize {
                arr.data.push(Variant::Empty);
            }
            arr.data[ix as usize] = value;
        } else {
            let flat = arr.flat_index(&idxs)?;
            arr.data[flat] = value;
        }
        Ok(())
    }

    fn class_field_type(&self, instance: &ClassInstance, name: &str) -> Option<String> {
        self.classes
            .get(&instance.class_name)?
            .fields
            .iter()
            .find(|field| field.name.eq_ignore_ascii_case(name))?
            .ty
            .clone()
    }

    /// For an assignment to a host property that holds an object
    /// (`Container`), a value naming a host object (`Frame1`, `Frame1(2)`)
    /// is passed as that object's name: VB's `Set Text1.Container = Frame1`.
    /// `None` for every other assignment, which evaluates its value.
    fn object_value(
        &mut self,
        target: &Expr,
        value: &Expr,
        f: &mut Frame,
    ) -> ExecResult<Option<Variant>> {
        let to_host = matches!(target, Expr::Member { obj, name }
            if name.eq_ignore_ascii_case("container") && self.object_ref(obj, f)?.is_some());
        if !to_host {
            return Ok(None);
        }
        Ok(match self.object_ref_expr(value, f)? {
            Some(ObjectRef {
                name,
                index: Some(i),
            }) => Some(Variant::String(format!("{}({})", name, i))),
            Some(ObjectRef { name, index: None }) => Some(Variant::String(name)),
            None => None,
        })
    }

    /// `value` itself as a host object (`Frame1`, `Cmd(2)`), if it is one.
    fn object_ref_expr(&mut self, value: &Expr, f: &mut Frame) -> ExecResult<Option<ObjectRef>> {
        Ok(match value {
            Expr::Var(_) | Expr::Call { .. } => self.object_ref(value, f)?.map(|(o, _)| o),
            _ => None,
        })
    }

    /// The error for `Name.Member` where `Name` is neither declared nor a host
    /// object, and no form is bound: a control of a form, which only the IDE or
    /// `oxbasic play` can provide. It says so, instead of a generic object error.
    /// `None` when a form is bound or `name` is a variable.
    fn no_form_bound(&self, name: &str, f: &Frame) -> Option<VbError> {
        if self.objects.is_some() || self.lookup_rc(f, name).is_some() {
            return None;
        }
        Some(VbError {
            number: 424,
            description: format!(
                "object required: '{}' is a form control, and oxbasic run has no form (use oxbasic play or the IDE)",
                name
            ),
            line: None,
        })
    }

    /// Whether `name` is a host object the program can reach: the host
    /// knows it, and no variable of that name hides it.
    fn is_host_object(&self, name: &str, f: &Frame) -> bool {
        match &self.objects {
            Some(host) => self.lookup_rc(f, name).is_none() && host.borrow().has_object(name),
            None => false,
        }
    }

    /// Resolve `obj`, the part before a `.Member`, to a host object and the
    /// property prefix of a sub-object: `Label1` -> (`Label1`, ""),
    /// `Command1(i)` -> (`Command1` element `i`, ""), `Label1.Font` ->
    /// (`Label1`, "Font."). `None` when `obj` is not a host object.
    /// `.name` inside a `With` block: the member `name` of the innermost With
    /// object. Outside any `With` block it is an error, as in VB.
    fn resolve_with(&self, name: &str) -> ExecResult<Expr> {
        match self.with_stack.last() {
            Some(obj) => Ok(Expr::Member {
                obj: Box::new(obj.clone()),
                name: name.to_string(),
            }),
            None => err(
                91,
                "a leading '.' needs a With block (Object variable or With block variable not set)",
            ),
        }
    }

    fn object_ref(&mut self, obj: &Expr, f: &mut Frame) -> ExecResult<Option<(ObjectRef, String)>> {
        match obj {
            // `.Label1` with a With block is `Label1.Caption`'s object part
            Expr::WithRef(base) => {
                let resolved = self.resolve_with(base)?;
                self.object_ref(&resolved, f)
            }
            Expr::Var(base) if self.is_host_object(base, f) => Ok(Some((
                ObjectRef {
                    name: base.clone(),
                    index: None,
                },
                String::new(),
            ))),
            // a control array element (a procedure of that name wins)
            Expr::Call { name, args }
                if args.len() == 1
                    && !self.proc_index.contains_key(&name.to_lowercase())
                    && self.is_host_object(name, f) =>
            {
                let index = to_i32(&self.eval(&args[0], f)?)?;
                Ok(Some((
                    ObjectRef {
                        name: name.clone(),
                        index: Some(index),
                    },
                    String::new(),
                )))
            }
            Expr::Member { obj: inner, name } => Ok(self
                .object_ref(inner, f)?
                .map(|(object, prefix)| (object, format!("{}{}.", prefix, name)))),
            _ => Ok(None),
        }
    }

    /// The object a drawing or printing statement targets: the named
    /// control (`Picture1`, `Pic(2)`, or `Form2.Picture1` once the host has
    /// stripped the form), or `None` for the form whose code runs.
    fn object_for(&mut self, target: &Expr, f: &mut Frame) -> ExecResult<Option<ObjectRef>> {
        match self.object_ref(target, f)? {
            Some((o, prefix)) if prefix.is_empty() => Ok(Some(o)),
            // `Form2.Picture1`: the form's control, named by its path
            Some((o, prefix)) => Ok(Some(ObjectRef {
                name: format!("{}.{}", o.name, prefix.trim_end_matches('.')),
                index: o.index,
            })),
            None => err(424, "object required"),
        }
    }

    /// `Line`, `PSet` or `Circle` on `target` (the form whose code runs when
    /// `None`): its coordinates and colour worked out, then handed to the
    /// host. A `Step` point counts from `CurrentX`/`CurrentY`.
    fn exec_graphics(
        &mut self,
        target: Option<&Expr>,
        shape: &Graphic,
        f: &mut Frame,
    ) -> ExecResult<()> {
        let Some(host) = self.objects.clone() else {
            return err(438, "object doesn't support this property or method");
        };
        let object = match target {
            Some(t) => self.object_for(t, f)?,
            None => None,
        };
        let here = host.borrow().current_point(object.as_ref());
        let num = |me: &mut Self, e: &Expr, f: &mut Frame| -> ExecResult<f32> {
            Ok(to_f64(&me.eval(e, f)?)? as f32)
        };
        let point = |me: &mut Self,
                     p: &GPoint,
                     from: (f32, f32),
                     f: &mut Frame|
         -> ExecResult<(f32, f32)> {
            let (x, y) = (num(me, &p.x, f)?, num(me, &p.y, f)?);
            Ok(if p.step {
                (from.0 + x, from.1 + y)
            } else {
                (x, y)
            })
        };
        let color = |me: &mut Self, c: &Option<Expr>, f: &mut Frame| -> ExecResult<Option<i64>> {
            match c {
                Some(e) => Ok(Some(to_i64(&me.eval(e, f)?)?)),
                None => Ok(None),
            }
        };
        // colours arrive as VB Longs; the host makes them its own
        let cmd = match shape {
            Graphic::Line {
                from,
                to,
                color: c,
                boxed,
            } => {
                let a = match from {
                    Some(p) => point(self, p, here, f)?,
                    None => here,
                };
                let b = point(self, to, a, f)?;
                DrawCmd::Line {
                    from: a,
                    to: b,
                    color: color(self, c, f)?.map(|v| v as u32),
                    boxed: *boxed,
                }
            }
            Graphic::PSet { at, color: c } => DrawCmd::PSet {
                at: point(self, at, here, f)?,
                color: color(self, c, f)?.map(|v| v as u32),
            },
            Graphic::Circle {
                center,
                radius,
                color: c,
                start,
                end,
                aspect,
            } => {
                let center = point(self, center, here, f)?;
                let radius = num(self, radius, f)?;
                let opt =
                    |me: &mut Self, e: &Option<Expr>, f: &mut Frame| -> ExecResult<Option<f32>> {
                        match e {
                            Some(e) => Ok(Some(num(me, e, f)?)),
                            None => Ok(None),
                        }
                    };
                DrawCmd::Circle {
                    center,
                    radius,
                    color: color(self, c, f)?.map(|v| v as u32),
                    start: opt(self, start, f)?,
                    end: opt(self, end, f)?,
                    aspect: opt(self, aspect, f)?.unwrap_or(1.0),
                }
            }
        };
        let result = host.borrow_mut().draw(object.as_ref(), cmd);
        result
    }

    /// The next value of an `Input #n` read: fields are comma-separated on a
    /// line, a quoted field has its quotes removed, and a line's fields are
    /// used up before the next line is read (error 62 at the end).
    fn next_input_value(&mut self, n: i64) -> ExecResult<Variant> {
        let field = self.files.next_field(n)?;
        Ok(match field {
            Field::Text(s) => Variant::String(s),
            Field::Number(s) => match s.parse::<f64>() {
                Ok(x) => Variant::Double(x),
                Err(_) => Variant::String(s),
            },
        })
    }

    /// The text `Print #n` or `Write #n` writes for `items`: as `Print`
    /// lays them out, or, for `Write`, strings quoted and items comma-separated.
    fn file_text(
        &mut self,
        items: &[PrintItem],
        trailing_sep: bool,
        write: bool,
        f: &mut Frame,
    ) -> ExecResult<String> {
        if !write {
            // the same layout as `Print`, minus the screen's column stops
            let mut line = String::new();
            for item in items {
                let v = self.eval(&item.expr, f)?;
                line.push_str(&to_string(&v)?);
                if item.sep == Some(',') {
                    line.push(',');
                }
            }
            return Ok(line);
        }
        let mut parts: Vec<String> = Vec::new();
        for item in items {
            let v = self.eval(&item.expr, f)?;
            parts.push(match v {
                Variant::String(s) => format!("\"{}\"", s),
                other => to_string(&other)?,
            });
        }
        let _ = trailing_sep;
        Ok(parts.join(","))
    }

    fn exec_print(
        &mut self,
        items: &[PrintItem],
        trailing_sep: bool,
        f: &mut Frame,
    ) -> ExecResult<()> {
        let mut line = String::new();
        for item in items {
            let v = self.eval(&item.expr, f)?;
            line.push_str(&print_repr(&v)?);
            match item.sep {
                Some(';') => {}
                Some(',') => {
                    while !line.len().is_multiple_of(14) {
                        line.push(' ');
                    }
                }
                _ => {}
            }
        }
        if !trailing_sep {
            line.push('\n');
        }
        self.out.write(&line);
        Ok(())
    }

    fn exec_call(&mut self, target: &Expr, args: &[Expr], f: &mut Frame) -> ExecResult<()> {
        match target {
            Expr::Member { obj, name } => {
                if let Expr::Var(object) = obj.as_ref() {
                    if self.lookup_rc(f, object).is_none()
                        && self.runtime_object_member(object, name)?.is_some()
                    {
                        return err(438, "object doesn't support this method");
                    }
                }
                if let Some(instance) = self.class_instance_not_host(obj, f)? {
                    self.call_class_method(instance, name, args, f)?;
                } else {
                    self.call_member(obj, name, args, f)?;
                }
            }
            Expr::Var(name) => {
                // `Unload Me` / `Load Form2`: the argument names an object,
                // it isn't a value
                let lower = name.to_ascii_lowercase();
                if (lower == "unload" || lower == "load") && args.len() == 1 {
                    // `Load Cmd(3)` / `Unload Cmd(3)`: a new or removed
                    // element of control array `Cmd`
                    if let Expr::Call {
                        name: array,
                        args: idx,
                    } = &args[0]
                    {
                        if idx.len() == 1
                            && !self.proc_index.contains_key(&array.to_lowercase())
                            && self.is_host_object(array, f)
                        {
                            let n = to_i32(&self.eval(&idx[0], f)?)?;
                            let host = self.objects.clone().expect("is_host_object needs a host");
                            let object = ObjectRef {
                                name: array.clone(),
                                index: Some(n),
                            };
                            let method = if lower == "unload" { "Unload" } else { "Load" };
                            let result = host.borrow_mut().call(&object, method, &[]);
                            result?;
                            return self.run_raised_events();
                        }
                    }
                    if let Expr::Var(target) = &args[0] {
                        if self.is_host_object(target, f) {
                            let host = self.objects.clone().expect("is_host_object needs a host");
                            let object = ObjectRef {
                                name: target.clone(),
                                index: None,
                            };
                            if lower == "unload" && !self.query_unload(&object)? {
                                return Ok(()); // a handler set Cancel
                            }
                            let method = if lower == "unload" { "Unload" } else { "Load" };
                            let result = host.borrow_mut().call(&object, method, &[]);
                            result?;
                            return self.run_raised_events();
                        }
                    }
                }
                self.call_proc(name, args, f)?;
            }
            other => {
                self.eval(other, f)?;
            }
        }
        Ok(())
    }

    /// `obj.Member` / `obj.Method(args)`: a host object's property or
    /// method (a form control), or the `Err` object (`Err.Number`,
    /// `Err.Description`, `Err.Clear`, `Err.Raise`).
    fn call_member(
        &mut self,
        obj: &Expr,
        name: &str,
        args: &[Expr],
        f: &mut Frame,
    ) -> ExecResult<Variant> {
        if let Some(instance) = self.class_instance_not_host(obj, f)? {
            return self.call_class_member_by_name(instance, name, args, f);
        }
        // `b.Vals(1)` on a record whose field is an array: read the element
        if !args.is_empty() && self.is_record_place(obj, f) {
            let mut idxs = Vec::with_capacity(args.len());
            for a in args {
                idxs.push(to_i64(&self.eval(a, f)?)?);
            }
            return self.with_record(obj, f, |r| {
                match r.fields.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
                    Some((_, Variant::Array(arr))) => {
                        let arr = arr.borrow();
                        let flat = arr.flat_index(&idxs)?;
                        Ok(arr.data[flat].clone())
                    }
                    _ => err(
                        438,
                        &format!("object doesn't support this property: {}", name),
                    ),
                }
            })?;
        }
        // `.Refresh` inside a With block: a call on the With object
        if let Expr::WithRef(base) = obj {
            let with_obj = self.resolve_with(base)?;
            return self.call_member(&with_obj, name, args, f);
        }
        if let Some((object, prefix)) = self.object_ref(obj, f)? {
            let mut values = Vec::with_capacity(args.len());
            for a in args {
                values.push(self.eval(a, f)?);
            }
            let host = self.objects.clone().expect("object_ref needs a host");
            // a method (`AddItem`, `SetFocus`) or a parameterised property
            // (`List(0)`) — the host decides which
            let method = format!("{}{}", prefix, name);
            let result = host.borrow_mut().call(&object, &method, &values);
            let value = result?;
            self.run_raised_events()?;
            return Ok(value);
        }
        if let Expr::Var(base) = obj {
            if base.eq_ignore_ascii_case("err") {
                match name.to_ascii_lowercase().as_str() {
                    "clear" => {
                        f.err_number = 0;
                        f.err_desc.clear();
                        return Ok(Variant::Empty);
                    }
                    "raise" => {
                        let n = match args.first() {
                            Some(e) => to_i32(&self.eval(e, f)?)?,
                            None => 5,
                        };
                        let d = match args.get(1) {
                            Some(e) => to_string(&self.eval(e, f)?)?,
                            None => format!("application-defined error {}", n),
                        };
                        return err(n, &d);
                    }
                    "number" => return Ok(Variant::Long(i64::from(f.err_number))),
                    "description" => return Ok(Variant::String(f.err_desc.clone())),
                    "source" => return Ok(Variant::String("OxidizedBASIC".into())),
                    _ => return err(438, "object doesn't support this property or method"),
                }
            }
        }
        match self.no_form_bound(&obj_name(obj), f) {
            Some(e) => Err(e),
            None => err(
                424,
                "object required (COM/class objects arrive in a later phase)",
            ),
        }
    }
}

/// The plain name of `obj` when it is a bare name (`Label1` in `Label1.Caption`),
/// else an empty string, which no form control can have.
fn obj_name(obj: &Expr) -> String {
    match obj {
        Expr::Var(name) => name.clone(),
        _ => String::new(),
    }
}

impl<'out> Interpreter<'out> {
    /// Call a `Declare`d native procedure. Arguments are passed by value and
    /// must be scalar `Long` or `Double`; a failure to open the library, find
    /// the symbol, or use the declared types is a BASIC error.
    fn call_foreign(
        &mut self,
        decl: &oxbasic_ast::ForeignDecl,
        arg_exprs: &[Expr],
        f: &mut Frame,
    ) -> ExecResult<Variant> {
        let mut args = Vec::with_capacity(arg_exprs.len());
        for e in arg_exprs {
            let v = self.eval(e, f)?;
            match crate::foreign::to_scalar(&v) {
                Some(s) => args.push(s),
                None => {
                    return err(
                        13,
                        "type mismatch: a foreign argument must be a number or a String",
                    )
                }
            }
        }
        let (result, finals) = match self.libraries.call(decl, &args) {
            Ok(r) => r,
            Err(e) => return err(48, &e.to_string()),
        };
        // a ByRef argument that names a variable receives the value C left in it
        for ((p, e), v) in decl.params.iter().zip(arg_exprs.iter()).zip(finals) {
            if p.by_ref {
                if let Expr::Var(name) = e {
                    self.set_var(f, name, crate::foreign::from_scalar(v))?;
                }
            }
        }
        Ok(crate::foreign::from_scalar(result))
    }

    /// Call a user procedure or builtin. Returns the function value.
    pub(crate) fn call_proc(
        &mut self,
        name: &str,
        arg_exprs: &[Expr],
        f: &mut Frame,
    ) -> ExecResult<Variant> {
        // the lookup key is lowercased on the stack for a short name, not on the heap
        let lowered = Lowered::new(name);
        let ln = lowered.as_str();
        if let Some(decl) = self.foreign.get(ln).cloned() {
            return self.call_foreign(&decl, arg_exprs, f);
        }

        if let Some(&idx) = self.proc_index.get(ln) {
            if self.depth > 400 {
                return err(28, "out of stack space");
            }
            let decl = self.decls[idx].clone();
            if !self.procedure_accessible_from_frame(&decl, f) {
                return err(35, &format!("Sub or Function not defined: {}", name));
            }
            let mut callee = Frame::proc(&decl, None);
            let nparams = decl.params.len();
            let nargs = arg_exprs.len();
            if nargs > nparams && !decl.params.iter().any(|p| p.param_array) {
                return err(450, &format!("wrong number of arguments for {}", name));
            }
            for (i, p) in decl.params.iter().enumerate() {
                if p.param_array {
                    let mut items = Vec::new();
                    for e in &arg_exprs[i.min(nargs)..] {
                        items.push(self.eval(e, f)?);
                    }
                    self.bind(
                        &mut callee,
                        p.name.to_lowercase(),
                        Rc::new(RefCell::new(Variant::Array(Rc::new(RefCell::new(
                            VbArray {
                                dims: vec![items.len()],
                                data: items,
                                lower: 0,
                            },
                        ))))),
                    );
                    break;
                }
                if i >= nargs {
                    if !p.optional {
                        return err(449, &format!("argument not optional: {}", p.name));
                    }
                    let v = match &p.default {
                        Some(d) => self.eval(d, f)?,
                        None => Variant::Empty,
                    };
                    callee
                        .locals
                        .insert(p.name.to_lowercase(), Rc::new(RefCell::new(v)));
                    if let Some(t) = &p.ty {
                        callee
                            .local_types
                            .insert(p.name.to_lowercase(), t.to_lowercase());
                    }
                    continue;
                }
                let arg = &arg_exprs[i];
                let shared = if p.by_ref {
                    if let Expr::Var(vn) = arg {
                        match self.lookup_rc(f, vn.as_str()) {
                            Some(rc) => Some(rc),
                            None => {
                                if self.option_explicit {
                                    return err(500, &format!("Variable not defined: {}", vn));
                                }
                                let rc = Rc::new(RefCell::new(Variant::Empty));
                                let l = vn.to_lowercase();
                                self.bind(f, l, rc.clone());
                                Some(rc)
                            }
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };
                match shared {
                    Some(rc) => {
                        self.bind(&mut callee, p.name.to_lowercase(), rc);
                    }
                    None => {
                        let v = self.eval(arg, f)?;
                        let v = match &p.ty {
                            Some(t) => coerce_typed(&v, t)?,
                            None => v,
                        };
                        callee
                            .locals
                            .insert(p.name.to_lowercase(), Rc::new(RefCell::new(v)));
                    }
                }
                if let Some(t) = &p.ty {
                    callee
                        .local_types
                        .insert(p.name.to_lowercase(), t.to_lowercase());
                }
            }
            self.depth += 1;
            let body = decl.body.clone();
            let prev = self.enter_context(&decl.name);
            let flow = {
                #[cfg(feature = "jit")]
                {
                    self.try_compiled_numeric_procedure(&decl, &mut callee)
                        .unwrap_or_else(|| self.exec_block(&body, &mut callee))
                }
                #[cfg(not(feature = "jit"))]
                {
                    self.exec_block(&body, &mut callee)
                }
            };
            self.leave_context(prev);
            self.depth -= 1;
            flow?;
            Ok(callee.ret)
        } else {
            // builtin function
            let mut vals = Vec::new();
            for e in arg_exprs {
                vals.push(self.eval(e, f)?);
            }
            self.builtin(ln, &vals, f)
        }
    }
}

impl<'out> Interpreter<'out> {
    fn procedure_accessible_from_frame(&self, decl: &ProcDecl, caller: &Frame) -> bool {
        decl.owner_class.is_some()
            || decl.visibility != ProcVisibility::Private
            || decl.owner_module.is_none()
            || decl
                .owner_module
                .as_deref()
                .zip(caller.module_name.as_deref())
                .is_some_and(|(owner, caller)| owner.eq_ignore_ascii_case(caller))
    }
}

// ---------------------------------------------------------------------------
// Expression evaluation
// ---------------------------------------------------------------------------

impl<'out> Interpreter<'out> {
    pub(crate) fn eval(&mut self, e: &Expr, f: &mut Frame) -> ExecResult<Variant> {
        match e {
            Expr::Lit(l) => Ok(match l {
                Lit::Int(v) => Variant::Long(*v),
                Lit::Double(v) => Variant::Double(*v),
                Lit::Str(s) => Variant::String(s.clone()),
                Lit::Bool(b) => Variant::Boolean(*b),
                Lit::Empty => Variant::Empty,
                Lit::Null => Variant::Null,
                Lit::Nothing => Variant::Nothing,
            }),
            Expr::New(class) => self.new_class_instance(class),
            Expr::Var(name) => self.eval_var(name, f),
            // `.Caption` inside a With block: read the member of the With object
            Expr::WithRef(name) => {
                let member = self.resolve_with(name)?;
                self.eval(&member, f)
            }
            Expr::Call { name, args } => {
                if name.eq_ignore_ascii_case("me") {
                    let instance = f.instance.clone().ok_or_else(|| VbError {
                        number: 91,
                        description: "Me is only valid inside a class member".into(),
                        line: None,
                    })?;
                    let mut values = Vec::with_capacity(args.len());
                    for arg in args {
                        values.push(self.eval(arg, f)?);
                    }
                    return self.call_property_get(instance, "Item", values, f);
                }
                let default_instance = f.instance.as_ref().and_then(|instance| {
                    name.eq_ignore_ascii_case(&instance.borrow().class_name)
                        .then(|| instance.clone())
                });
                if let Some(instance) = default_instance {
                    let mut values = Vec::with_capacity(args.len());
                    for arg in args {
                        values.push(self.eval(arg, f)?);
                    }
                    return self.call_property_get(instance, "Item", values, f);
                }
                // A call name is also a possible object variable (`box.Item(1)`).
                // Do not evaluate an unbound name here: it may be a builtin or a
                // user procedure, and with Option Explicit that speculative lookup
                // would raise before normal call dispatch gets a chance to handle it.
                if self.lookup_rc(f, name).is_some() {
                    if let Some(instance) = self.class_instance(&Expr::Var(name.clone()), f)? {
                        let mut values = Vec::with_capacity(args.len());
                        for arg in args {
                            values.push(self.eval(arg, f)?);
                        }
                        return self.call_property_get(instance, name, values, f);
                    }
                }
                // Array element read or procedure call.
                let ln = name.to_lowercase();
                if !self.proc_index.contains_key(&ln)
                    && !stdlib::is_builtin(&ln)
                    && !args.is_empty()
                {
                    if let Some(rc) = self.lookup_rc(f, name) {
                        let borrowed = rc.borrow();
                        if let Variant::Array(arr) = &*borrowed {
                            let mut idxs = Vec::with_capacity(args.len());
                            for a in args {
                                idxs.push(to_i64(&self.eval(a, f)?)?);
                            }
                            let arr = arr.borrow();
                            if arr.dims.is_empty() {
                                return Ok(arr.data[arr.index_1d(idxs[0])?].clone());
                            }
                            let flat = arr.flat_index(&idxs)?;
                            return Ok(arr.data[flat].clone());
                        }
                    }
                }
                self.call_proc(name, args, f)
            }
            Expr::Member { obj, name } => {
                if let Expr::Var(object) = obj.as_ref() {
                    if self.lookup_rc(f, object).is_none() {
                        if let Some(value) = self.runtime_object_member(object, name)? {
                            return Ok(value);
                        }
                    }
                }
                if let Some(instance) = self.class_instance_not_host(obj, f)? {
                    return self.call_property_get(instance, name, vec![], f);
                }
                // a field of a user-defined Type (`p.X`), read from its record
                if let Some(v) = self.record_field_value(obj, name, f)? {
                    return Ok(v);
                }
                // a host object's property read (`x = Label1.Caption`)
                if let Some((object, prefix)) = self.object_ref(obj, f)? {
                    let host = self.objects.clone().expect("object_ref needs a host");
                    let property = format!("{}{}", prefix, name);
                    let result = host.borrow_mut().get(&object, &property, &[]);
                    return result;
                }
                self.call_member(obj, name, &[], f)
            }
            Expr::MethodCall { obj, name, args } => {
                if let Some(instance) = self.class_instance_not_host(obj, f)? {
                    let method_index = {
                        let borrowed = instance.borrow();
                        self.class_member_index(&borrowed, name, None)
                    };
                    if let Some(index) = method_index {
                        if !self.private_member_accessible(index, f) {
                            return self.private_member_error(name);
                        }
                        let decl = self.decls[index].clone();
                        if decl.kind == ProcKind::Sub {
                            self.call_class_method(instance.clone(), name, args, f)?;
                            Ok(Variant::Empty)
                        } else {
                            self.call_class_member_by_name(instance.clone(), name, args, f)
                        }
                    } else {
                        self.call_class_member_by_name(instance, name, args, f)
                    }
                } else {
                    self.call_member(obj, name, args, f)
                }
            }
            Expr::Unary { op, expr } => {
                let v = self.eval(expr, f)?;
                match op {
                    UnaryOp::Neg => match &v {
                        // the most negative value has no positive twin of its
                        // type: it widens, as a sum that overflows does
                        Variant::Integer(x) => Ok(match x.checked_neg() {
                            Some(n) => Variant::Integer(n),
                            None => Variant::Long(-i64::from(*x)),
                        }),
                        Variant::Long(x) => Ok(match x.checked_neg() {
                            Some(n) => Variant::Long(n),
                            None => return err(6, "Overflow"),
                        }),
                        Variant::Single(x) => Ok(Variant::Single(-x)),
                        Variant::Double(x) => Ok(Variant::Double(-x)),
                        Variant::Currency(x) => Ok(Variant::Currency(-x)),
                        other => Ok(Variant::Double(-to_f64(other)?)),
                    },
                    UnaryOp::Not => match &v {
                        Variant::Boolean(b) => Ok(Variant::Boolean(!b)),
                        other => Ok(Variant::Long(!to_i64(other)?)),
                    },
                }
            }
            Expr::Binary { op, lhs, rhs } => {
                let l = self.eval(lhs, f)?;
                let r = self.eval(rhs, f)?;
                binary_op(op, &l, &r, self.option_compare_text)
            }
        }
    }

    /// The record range of a `Lock`/`Unlock` (`from` alone locks one record;
    /// `from To to` a span), as the table stores it. `None` is the whole file.
    fn lock_range(
        &mut self,
        range: &Option<(oxbasic_ast::Expr, Option<oxbasic_ast::Expr>)>,
        f: &mut Frame,
    ) -> ExecResult<Option<(u64, u64)>> {
        let Some((from, to)) = range else {
            return Ok(None);
        };
        let a = to_i64(&self.eval(from, f)?)?.max(1) as u64;
        let b = match to {
            Some(e) => to_i64(&self.eval(e, f)?)?.max(1) as u64,
            None => a,
        };
        Ok(Some((a.min(b), a.max(b))))
    }

    fn eval_var(&mut self, name: &str, f: &mut Frame) -> ExecResult<Variant> {
        let lowered = Lowered::new(name);
        let ln = lowered.as_str();
        if ln == "me" {
            return f
                .instance
                .clone()
                .map(Variant::Object)
                .ok_or_else(|| VbError {
                    number: 91,
                    description: "Me is only valid inside a class member".into(),
                    line: None,
                });
        }
        if let Some(rc) = self.lookup_rc(f, ln) {
            return Ok(rc.borrow().clone());
        }
        if let Some(instance) = &f.instance {
            if ln == instance.borrow().class_name {
                return Ok(Variant::Object(instance.clone()));
            }
        }
        if let Some(c) = self.constants.get(ln) {
            return Ok(c.clone());
        }
        if let Some(rn) = &f.ret_name {
            if *rn == ln {
                return Ok(f.ret.clone());
            }
        }
        if let Some(instance) = f.instance.clone() {
            let getter = {
                let instance_ref = instance.borrow();
                self.class_member_index(&instance_ref, name, Some(ProcKind::PropertyGet))
            };
            if let Some(index) = getter {
                return self.call_instance_decl(index, instance, &[]);
            }
        }
        // `Timer` with no parentheses is the function (a variable of that
        // name, looked up above, takes precedence)
        if ln == "timer" {
            return self.builtin("timer", &[], f);
        }
        if matches!(ln, "date" | "time" | "now") {
            return self.builtin(ln, &[], f);
        }
        // These functions take no arguments, so BASIC also calls them without
        // parentheses.
        if matches!(ln, "freefile" | "curdir") {
            return self.builtin(ln, &[], f);
        }
        // `Err` is the built-in error object (`Err.Number`), always defined, so
        // it is not a variable that `Option Explicit` could report as missing.
        // Its members are read by `call_member`; this value is only reached as
        // the object part of such a read.
        if ln == "err" {
            return Ok(Variant::Empty);
        }
        if self.option_explicit {
            return err(500, &format!("Variable not defined: {}", name));
        }
        Ok(Variant::Empty)
    }
}

// ---------------------------------------------------------------------------
impl<'out> Interpreter<'out> {
    /// Runtime-owned objects, before the host resolves form controls.
    fn runtime_object_member(&self, object: &str, property: &str) -> ExecResult<Option<Variant>> {
        let property = property.to_ascii_lowercase();
        match object.to_ascii_lowercase().as_str() {
            "screen" => {
                let (width, height, twips_x, twips_y) = self.out.screen_metrics();
                Ok(match property.as_str() {
                    "width" => Some(Variant::Double(width * twips_x)),
                    "height" => Some(Variant::Double(height * twips_y)),
                    "twipsperpixelx" => Some(Variant::Double(twips_x)),
                    "twipsperpixely" => Some(Variant::Double(twips_y)),
                    _ => None,
                })
            }
            "app" => {
                let executable = std::env::current_exe().ok();
                let version: Vec<u32> = env!("CARGO_PKG_VERSION")
                    .split('.')
                    .map(|part| part.parse().unwrap_or(0))
                    .collect();
                Ok(match property.as_str() {
                    "path" => Some(Variant::String(
                        self.app_identity
                            .as_ref()
                            .map(|(path, _)| path.clone())
                            .or_else(|| {
                                executable.as_ref().and_then(|path| {
                                    path.parent().map(|parent| parent.to_string_lossy().into_owned())
                                })
                            })
                            .unwrap_or_default(),
                    )),
                    "exename" => Some(Variant::String(
                        self.app_identity
                            .as_ref()
                            .map(|(_, name)| name.clone())
                            .or_else(|| {
                                executable.as_ref().and_then(|path| {
                                    path.file_stem().map(|name| name.to_string_lossy().into_owned())
                                })
                            })
                            .unwrap_or_default(),
                    )),
                    "major" => Some(Variant::Integer(version.first().copied().unwrap_or(0) as i32)),
                    "minor" => Some(Variant::Integer(version.get(1).copied().unwrap_or(0) as i32)),
                    "revision" => Some(Variant::Integer(version.get(2).copied().unwrap_or(0) as i32)),
                    _ => None,
                })
            }
            _ => Ok(None),
        }
    }
}

// Variant coercions
// ---------------------------------------------------------------------------

pub(crate) fn to_f64(v: &Variant) -> ExecResult<f64> {
    match v {
        Variant::Boolean(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Variant::Short(x) => Ok(f64::from(*x)),
        Variant::Integer(x) => Ok(*x as f64),
        Variant::Long(x) => Ok(*x as f64),
        Variant::Single(x) => Ok(*x as f64),
        Variant::Double(x) => Ok(*x),
        Variant::Currency(x) => Ok(*x),
        Variant::Date(x) => Ok(*x),
        Variant::Empty => Ok(0.0),
        Variant::String(s) => match s.trim().parse::<f64>() {
            Ok(x) => Ok(x),
            Err(_) => err(13, &format!("type mismatch: \"{}\" is not numeric", s)),
        },
        Variant::Null => err(94, "invalid use of Null"),
        Variant::Object(_) => err(91, "object variable or With block variable not set"),
        Variant::Nothing | Variant::Array(_) | Variant::JsonObject(_) | Variant::Record(_) => {
            err(13, "type mismatch")
        }
    }
}

pub(crate) fn to_i64(v: &Variant) -> ExecResult<i64> {
    match v {
        Variant::Integer(x) => Ok(*x as i64),
        Variant::Long(x) => Ok(*x),
        Variant::Boolean(b) => Ok(if *b { 1 } else { 0 }),
        Variant::Empty => Ok(0),
        other => Ok(to_f64(other)?.round() as i64),
    }
}

pub(crate) fn to_i32(v: &Variant) -> ExecResult<i32> {
    let n = to_i64(v)?;
    Ok(n.clamp(i32::MIN as i64, i32::MAX as i64) as i32)
}

/// A whole number held as a `Long` (64-bit): the `i64` range.
pub(crate) fn to_long(v: &Variant) -> ExecResult<i64> {
    to_i64(v)
}

pub(crate) fn to_bool(v: &Variant) -> ExecResult<bool> {
    match v {
        Variant::Boolean(b) => Ok(*b),
        Variant::Empty => Ok(false),
        Variant::Null => err(94, "invalid use of Null"),
        Variant::String(s) => {
            let t = s.trim();
            if t.eq_ignore_ascii_case("true") {
                Ok(true)
            } else if t.eq_ignore_ascii_case("false") {
                Ok(false)
            } else {
                Ok(to_f64(v)? != 0.0)
            }
        }
        other => Ok(to_f64(other)? != 0.0),
    }
}

/// Format a number the way VB `CStr` does (1.0 -> "1").
pub(crate) fn fmt_num(x: f64) -> String {
    if x == x.trunc() && x.abs() < 1e15 {
        format!("{}", x as i64)
    } else {
        format!("{}", x)
    }
}

pub(crate) fn to_string(v: &Variant) -> ExecResult<String> {
    match v {
        Variant::String(s) => Ok(s.clone()),
        Variant::Boolean(b) => Ok(if *b { "True".into() } else { "False".into() }),
        Variant::Empty => Ok(String::new()),
        Variant::Null => err(94, "invalid use of Null"),
        Variant::Short(x) => Ok(x.to_string()),
        Variant::Integer(x) => Ok(x.to_string()),
        Variant::Long(x) => Ok(x.to_string()),
        Variant::Single(x) => Ok(fmt_num(*x as f64)),
        Variant::Double(x) => Ok(fmt_num(*x)),
        Variant::Currency(x) => Ok(fmt_num(*x)),
        Variant::Date(d) => Ok(format_date(*d)),
        Variant::Nothing => Ok("Nothing".into()),
        Variant::Array(_) => err(13, "type mismatch: cannot convert array to string"),
        Variant::JsonObject(_) => err(13, "type mismatch: cannot convert JSON object to string"),
        Variant::Record(_) => err(13, "type mismatch: cannot convert a user type to string"),
        Variant::Object(_) => err(13, "type mismatch: cannot convert object to string"),
    }
}

/// `Print` representation (VB console spacing for numbers).
pub(crate) fn print_repr(v: &Variant) -> ExecResult<String> {
    match v {
        Variant::String(s) => Ok(s.clone()),
        Variant::Null => Ok("Null".into()),
        Variant::Short(x) => Ok(format!(" {} ", x)),
        Variant::Integer(x) => Ok(format!(" {} ", x)),
        Variant::Long(x) => Ok(format!(" {} ", x)),
        Variant::Single(x) => Ok(format!(" {} ", fmt_num(*x as f64))),
        Variant::Double(x) => Ok(format!(" {} ", fmt_num(*x))),
        Variant::Currency(x) => Ok(format!(" {} ", fmt_num(*x))),
        Variant::Date(d) => Ok(format!(" {} ", format_date(*d))),
        Variant::Boolean(b) => Ok(if *b { "True".into() } else { "False".into() }),
        Variant::Empty => Ok(String::new()),
        Variant::Nothing => Ok("Nothing".into()),
        Variant::Array(_) => err(13, "type mismatch: cannot print array"),
        Variant::JsonObject(_) => err(13, "type mismatch: cannot print JSON object"),
        Variant::Record(_) => err(13, "type mismatch: cannot print a user type"),
        Variant::Object(_) => err(13, "type mismatch: cannot print object"),
    }
}

fn is_integral(v: &Variant) -> bool {
    matches!(
        v,
        Variant::Integer(_) | Variant::Long(_) | Variant::Boolean(_) | Variant::Empty
    )
}

/// Compact debugger display of a value (for watch panes).
pub(crate) fn debug_repr(v: &Variant) -> String {
    match v {
        Variant::Empty => "Empty".into(),
        Variant::Null => "Null".into(),
        Variant::Nothing => "Nothing".into(),
        Variant::Boolean(b) => if *b { "True" } else { "False" }.into(),
        Variant::Short(x) => x.to_string(),
        Variant::Integer(x) => x.to_string(),
        Variant::Long(x) => x.to_string(),
        Variant::Single(x) => fmt_num(*x as f64),
        Variant::Double(x) => fmt_num(*x),
        Variant::Currency(x) => fmt_num(*x),
        Variant::Date(d) => format_date(*d),
        Variant::String(s) => format!("\"{}\"", s),
        Variant::Array(a) => format!("[{} items]", a.borrow().data.len()),
        Variant::JsonObject(o) => format!("{{{} properties}}", o.borrow().len()),
        Variant::Record(r) => format!("{{{}}}", r.ty),
        Variant::Object(o) => format!("<{} instance>", o.borrow().class_name),
    }
}

fn default_for_type(ty: Option<&str>) -> Variant {
    match ty {
        // a fixed-length string starts as its size in spaces, as VB's does
        Some(t) if t.to_ascii_lowercase().starts_with("string*") => {
            let n = t.to_ascii_lowercase()["string*".len()..]
                .trim()
                .parse::<usize>()
                .unwrap_or(0);
            Variant::String(" ".repeat(n))
        }
        Some(t) if t.to_ascii_lowercase().contains("string") => Variant::String(String::new()),
        Some(t) if t.to_ascii_lowercase().contains("boolean") => Variant::Boolean(false),
        Some(t) if t.to_ascii_lowercase().contains("date") => Variant::Date(0.0),
        // a numeric variable starts at zero, as VB's does (not Empty, which prints blank)
        Some(t) if t.to_ascii_lowercase().contains("short") => Variant::Short(0),
        Some(t) if t.to_ascii_lowercase().contains("integer") => Variant::Integer(0),
        Some(t) if t.to_ascii_lowercase().contains("long") => Variant::Long(0),
        Some(t) if t.to_ascii_lowercase().contains("single") => Variant::Single(0.0),
        Some(t) if t.to_ascii_lowercase().contains("double") => Variant::Double(0.0),
        Some(t) if t.to_ascii_lowercase().contains("currency") => Variant::Currency(0.0),
        _ => Variant::Empty,
    }
}

/// Coerce a value to a declared `Dim x As <Type>` type on assignment.
/// A `Currency` value: `x` rounded to four decimal places (VB holds it as a
/// whole number of ten-thousandths), or an overflow outside its range of
/// +/-922,337,203,685,477.5808.
pub(crate) fn to_currency(x: f64) -> ExecResult<f64> {
    // VB holds a Currency as a signed 64-bit whole number of ten-thousandths, so
    // the range is that of an i64 divided by 10,000. The test is on the scaled
    // value: an f64 cannot hold 922337203685477.5807 itself (its nearest is
    // 922337203685477.625), but that rounds to the largest valid count.
    let scaled = (x * 10_000.0).round();
    // 2^63 itself is allowed: it is what the largest Currency scales to in f64,
    // which cannot tell it from the next ten-thousandth
    if !scaled.is_finite()
        || scaled > 9_223_372_036_854_775_808.0
        || scaled < -9_223_372_036_854_775_808.0
    {
        return err(6, "overflow");
    }
    Ok(scaled / 10_000.0)
}

pub(crate) fn coerce_typed(v: &Variant, ty: &str) -> ExecResult<Variant> {
    // declared types are stored lowercase (`declare_var`); a qualified
    // `Module.Type` counts by its last part
    let t = match ty.rfind('.') {
        Some(i) => &ty[i + 1..],
        None => ty,
    };
    match v {
        Variant::Object(instance) => {
            if matches!(t.to_ascii_lowercase().as_str(), "object" | "variant")
                || instance.borrow().class_name.eq_ignore_ascii_case(t)
            {
                return Ok(v.clone());
            }
            return err(13, "type mismatch: object is not the declared class");
        }
        Variant::Nothing if matches!(t.to_ascii_lowercase().as_str(), "object" | "variant") => {
            return Ok(v.clone());
        }
        _ => {}
    }
    // the common case, a value already of the declared type, is a copy
    match (t, v) {
        ("double", Variant::Double(_))
        | ("long", Variant::Long(_))
        | ("integer", Variant::Integer(_))
        | ("short", Variant::Short(_))
        | ("single", Variant::Single(_))
        | ("boolean", Variant::Boolean(_)) => return Ok(v.clone()),
        _ => {}
    }
    let owned;
    let t = if t.bytes().any(|b| b.is_ascii_uppercase()) {
        owned = t.to_ascii_lowercase();
        owned.as_str()
    } else {
        t
    };
    Ok(match t {
        "integer" => Variant::Integer(to_i32(v)?),
        // a Short holds 16 bits: a stored value wraps to its low 16 bits, as the
        // old Integer did
        "short" => Variant::Short(to_i32(v)? as i16),
        "long" => Variant::Long(to_long(v)?),
        "variant" => v.clone(),
        "object" => match v {
            Variant::Object(_) | Variant::Nothing => v.clone(),
            _ => err(13, "type mismatch: object required")?,
        },
        // a Byte holds 0 to 255; anything else is an overflow, as in VB
        "byte" => {
            let n = to_i32(v)?;
            if !(0..=255).contains(&n) {
                return err(6, "overflow");
            }
            Variant::Long(i64::from(n))
        }
        "single" => Variant::Single(to_f64(v)? as f32),
        "double" => Variant::Double(to_f64(v)?),
        "currency" => Variant::Currency(to_currency(to_f64(v)?)?),
        "boolean" => Variant::Boolean(to_bool(v)?),
        "string" => Variant::String(to_string(v)?),
        // a fixed-length string takes exactly its declared size: cut or padded
        // with spaces, as VB does on assignment
        t if t.starts_with("string*") => match t["string*".len()..].trim().parse::<usize>() {
            Ok(n) => {
                let s = to_string(v)?;
                let mut out: String = s.chars().take(n).collect();
                let have = out.chars().count();
                for _ in have..n {
                    out.push(' ');
                }
                Variant::String(out)
            }
            Err(_) => Variant::String(to_string(v)?),
        },
        "date" => Variant::Date(to_date(to_f64(v)?)?),
        _ => v.clone(), // variant / object / unknown
    })
}

// ---------------------------------------------------------------------------
// Operators
// ---------------------------------------------------------------------------

fn values_eq(l: &Variant, r: &Variant, text: bool) -> ExecResult<bool> {
    compare(l, r, BinaryOp::Eq, text)
}

/// Compare two values. With `text` (Option Compare Text), strings compare
/// without regard to case; otherwise they compare by character code.
fn compare(l: &Variant, r: &Variant, op: BinaryOp, text: bool) -> ExecResult<bool> {
    if let (Variant::Object(a), Variant::Object(b)) = (l, r) {
        let ordering = Rc::ptr_eq(a, b);
        return Ok(match op {
            BinaryOp::Eq => ordering,
            BinaryOp::Ne => !ordering,
            _ => return err(13, "type mismatch in object comparison"),
        });
    }
    let fold = |s: &str| -> String {
        if text {
            s.to_lowercase()
        } else {
            s.to_string()
        }
    };
    let ord: std::cmp::Ordering = match (l, r) {
        (Variant::String(a), Variant::String(b)) => fold(a).cmp(&fold(b)),
        (Variant::Empty, Variant::String(b)) => "".cmp(fold(b).as_str()),
        (Variant::String(a), Variant::Empty) => fold(a).as_str().cmp(""),
        _ => {
            let a = to_f64(l)?;
            let b = to_f64(r)?;
            a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal)
        }
    };
    Ok(match op {
        BinaryOp::Eq => ord == std::cmp::Ordering::Equal,
        BinaryOp::Ne => ord != std::cmp::Ordering::Equal,
        BinaryOp::Lt => ord == std::cmp::Ordering::Less,
        BinaryOp::Gt => ord == std::cmp::Ordering::Greater,
        BinaryOp::Le => ord != std::cmp::Ordering::Greater,
        BinaryOp::Ge => ord != std::cmp::Ordering::Less,
        _ => false,
    })
}

/// `a op b` for two numbers when the answer is a plain `Double` or a
/// comparison; `None` for the operators that need the general rules
/// (integer division, `Mod`, `And`, `Pow`, a zero divisor...).
#[inline]
fn fast_f64(op: &BinaryOp, a: f64, b: f64) -> Option<Variant> {
    use BinaryOp::*;
    Some(match op {
        // as the general code: a result that is a whole number small enough
        // for a Long becomes a Long (`numeric`)
        Add => numeric(a + b),
        Sub => numeric(a - b),
        Mul => numeric(a * b),
        Div if b != 0.0 => Variant::Double(a / b),
        Lt => Variant::Boolean(a < b),
        Gt => Variant::Boolean(a > b),
        Le => Variant::Boolean(a <= b),
        Ge => Variant::Boolean(a >= b),
        Eq => Variant::Boolean(a == b),
        Ne => Variant::Boolean(a != b),
        _ => return None,
    })
}

fn numeric(x: f64) -> Variant {
    // a whole number that f64 holds exactly becomes a Long (64-bit)
    if x == x.trunc() && x.abs() < 9_007_199_254_740_992.0 {
        Variant::Long(x as i64)
    } else {
        Variant::Double(x)
    }
}

fn binary_op(op: &BinaryOp, l: &Variant, r: &Variant, text: bool) -> ExecResult<Variant> {
    use BinaryOp::*;
    // The hot cases of a numeric loop, with no coercion to go through:
    // Double with Double (or Long), Long with Long. Anything else, or any
    // overflow, falls through to the general code below, so results are the
    // same as before.
    match (l, r) {
        (Variant::Double(a), Variant::Double(b)) => {
            if let Some(v) = fast_f64(op, *a, *b) {
                return Ok(v);
            }
        }
        (Variant::Double(a), Variant::Long(b)) => {
            if let Some(v) = fast_f64(op, *a, *b as f64) {
                return Ok(v);
            }
        }
        (Variant::Long(a), Variant::Double(b)) => {
            if let Some(v) = fast_f64(op, *a as f64, *b) {
                return Ok(v);
            }
        }
        (Variant::Long(a), Variant::Long(b)) => {
            let (a, b) = (*a, *b);
            // checked: an overflowing result leaves the fast path, and the general
            // rule below widens it to a Double as the docs describe
            let long = |x: Option<i64>| x.map(Variant::Long);
            let fast = match op {
                Add => long(a.checked_add(b)),
                Sub => long(a.checked_sub(b)),
                Mul => long(a.checked_mul(b)),
                Lt => Some(Variant::Boolean(a < b)),
                Gt => Some(Variant::Boolean(a > b)),
                Le => Some(Variant::Boolean(a <= b)),
                Ge => Some(Variant::Boolean(a >= b)),
                Eq => Some(Variant::Boolean(a == b)),
                Ne => Some(Variant::Boolean(a != b)),
                Mod if b != 0 => long(a.checked_rem(b)),
                _ => None,
            };
            if let Some(v) = fast {
                return Ok(v);
            }
        }
        (Variant::Boolean(a), Variant::Boolean(b)) => match op {
            And => return Ok(Variant::Boolean(*a && *b)),
            Or => return Ok(Variant::Boolean(*a || *b)),
            _ => {}
        },
        _ => {}
    }
    match op {
        Eq | Ne | Lt | Gt | Le | Ge => Ok(Variant::Boolean(compare(l, r, *op, text)?)),
        Concat => Ok(Variant::String(format!(
            "{}{}",
            to_string(l)?,
            to_string(r)?
        ))),
        Add => {
            if let (Variant::String(a), Variant::String(b)) = (l, r) {
                return Ok(Variant::String(format!("{}{}", a, b)));
            }
            if matches!(l, Variant::Date(_)) || matches!(r, Variant::Date(_)) {
                return Ok(Variant::Date(to_f64(l)? + to_f64(r)?));
            }
            if is_integral(l) && is_integral(r) {
                let a = to_i64(l)?;
                let b = to_i64(r)?;
                match a.checked_add(b) {
                    Some(x) => Ok(Variant::Long(x)),
                    None => err(6, "Overflow"),
                }
            } else {
                Ok(numeric(to_f64(l)? + to_f64(r)?))
            }
        }
        Sub => {
            if matches!(l, Variant::Date(_)) || matches!(r, Variant::Date(_)) {
                return Ok(Variant::Date(to_f64(l)? - to_f64(r)?));
            }
            if is_integral(l) && is_integral(r) {
                let (a, b) = (to_i64(l)?, to_i64(r)?);
                match a.checked_sub(b) {
                    Some(x) => Ok(Variant::Long(x)),
                    None => err(6, "Overflow"),
                }
            } else {
                Ok(numeric(to_f64(l)? - to_f64(r)?))
            }
        }
        Mul => {
            if is_integral(l) && is_integral(r) {
                let a = to_i64(l)?;
                let b = to_i64(r)?;
                match a.checked_mul(b) {
                    Some(x) => Ok(Variant::Long(x)),
                    None => err(6, "Overflow"),
                }
            } else {
                Ok(numeric(to_f64(l)? * to_f64(r)?))
            }
        }
        Div => {
            let d = to_f64(r)?;
            if d == 0.0 {
                return err(11, "division by zero");
            }
            Ok(Variant::Double(to_f64(l)? / d))
        }
        IntDiv => {
            let b = to_i64(r)?;
            if b == 0 {
                return err(11, "division by zero");
            }
            Ok(Variant::Long(to_i64(l)? / b))
        }
        Mod => {
            let b = to_i64(r)?;
            if b == 0 {
                return err(11, "division by zero");
            }
            Ok(Variant::Long(to_i64(l)? % b))
        }
        Pow => Ok(numeric(to_f64(l)?.powf(to_f64(r)?))),
        And | Or | Xor | Eqv | Imp => {
            if matches!(l, Variant::Boolean(_)) && matches!(r, Variant::Boolean(_)) {
                let a = to_bool(l)?;
                let b = to_bool(r)?;
                return Ok(Variant::Boolean(match op {
                    And => a && b,
                    Or => a || b,
                    Xor => a ^ b,
                    Eqv => a == b,
                    Imp => !a || b,
                    _ => false,
                }));
            }
            let a = to_i64(l)?;
            let b = to_i64(r)?;
            Ok(Variant::Long(match op {
                And => a & b,
                Or => a | b,
                Xor => a ^ b,
                Eqv => !(a ^ b),
                Imp => !a | b,
                _ => 0,
            }))
        }
    }
}

// ---------------------------------------------------------------------------
// Date helpers (VB serial dates: day 0 = 1899-12-30)
// ---------------------------------------------------------------------------

pub(crate) fn now_serial() -> f64 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    secs / 86400.0 + 25569.0
}

/// The VB serial of the Unix day `unix_days` (days since 1970-01-01), 25569 of
/// them after VB's epoch 1899-12-30.
const UNIX_TO_VB_DAYS: i64 = 25_569;

/// The first and last day VB can hold in a `Date`: 100-01-01 and 9999-12-31, as
/// serial days.
pub(crate) const DATE_MIN: f64 = -657_434.0;
pub(crate) const DATE_MAX: f64 = 2_958_466.0;

/// `x` as a `Date` serial, or an overflow outside VB's range of years 100 to 9999.
pub(crate) fn to_date(x: f64) -> ExecResult<f64> {
    if x.is_nan() || x < DATE_MIN || x >= DATE_MAX {
        return err(6, "overflow");
    }
    Ok(x)
}

/// Howard Hinnant's civil-from-days algorithm, on a VB serial day (day 0 =
/// 1899-12-30): returns (year, month, day). A day outside VB's range is held to
/// its edge, so a stray huge `Date` cannot overflow the arithmetic.
pub(crate) fn civil_from_days(serial_days: i64) -> (i64, u32, u32) {
    let serial_days = serial_days.clamp(DATE_MIN as i64, DATE_MAX as i64 - 1);
    let z = serial_days - UNIX_TO_VB_DAYS + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub(crate) fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = if m > 2 { m - 3 } else { m + 9 } as u64;
    let doy = (153 * mp + 2) / 5 + d as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468 + UNIX_TO_VB_DAYS
}

pub(crate) fn format_date(serial: f64) -> String {
    let days = serial.floor() as i64;
    let frac = serial - days as f64;
    let (y, m, d) = civil_from_days(days);
    let secs = (frac * 86400.0).round() as u64;
    let (hh, mm, ss) = (secs / 3600, (secs % 3600) / 60, secs % 60);
    if hh == 0 && mm == 0 && ss == 0 {
        format!("{:04}-{:02}-{:02}", y, m, d)
    } else {
        format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", y, m, d, hh, mm, ss)
    }
}
