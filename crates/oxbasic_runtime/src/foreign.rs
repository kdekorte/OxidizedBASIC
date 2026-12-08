//! Calls into native shared libraries declared with `Declare Sub|Function ...
//! Lib "file" [Alias "name"]`. The library is opened with `libloading`, the
//! symbol is looked up by name, and the call uses the C ABI.
//!
//! Supported parameter types:
//! - `ByVal` `Long` (C `int64_t`) and `Double` (C `double`), passed by value.
//! - `ByRef` `Long` and `Double`: C receives a pointer to a copy of the value,
//!   and the copy is written back to the caller's variable after the call.
//! - `String`, `ByVal` or `ByRef`: C receives a NUL-terminated `char*`. A
//!   `ByRef` string gets a writable buffer of the value's length plus a
//!   terminator, and the bytes C leaves in it are read back into the variable.
//!   C cannot grow the buffer, so it must not write past the length it was
//!   given.
//!
//! The BASIC declaration is the only contract. Nothing can check at run time
//! that the library's real signature matches it, so a wrong declaration can
//! crash the process, as in VB6.

use std::collections::HashMap;


use oxbasic_ast::{ForeignDecl, ProcKind};

use crate::Variant;

/// A value passed to or returned from a foreign procedure.
#[derive(Clone, Debug, PartialEq)]
pub enum Scalar {
    Long(i64),
    Double(f64),
    Text(String),
}

/// Why a foreign call could not run.
#[derive(Debug, PartialEq)]
pub enum ForeignError {
    /// The library file could not be opened.
    Library(String),
    /// The library does not export the symbol.
    Symbol(String),
    /// A parameter or return type is outside the supported scalar subset.
    Unsupported(String),
}

impl std::fmt::Display for ForeignError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ForeignError::Library(m) | ForeignError::Symbol(m) | ForeignError::Unsupported(m) => {
                write!(f, "{m}")
            }
        }
    }
}

/// Opened libraries, kept for the interpreter's lifetime so a symbol's
/// address stays valid across calls.
#[derive(Default)]
pub struct Libraries {
    open: HashMap<String, libloading::Library>,
}

impl Libraries {
    pub fn new() -> Self {
        Self::default()
    }

    /// Call `decl` with `args`. A `Sub` returns `Scalar::Long(0)`.
    /// Call `decl` with `args`. Returns the result (a `Sub` gives `Long(0)`)
    /// and the final value of each argument, so a `ByRef` argument can be
    /// written back to the caller's variable.
    pub fn call(
        &mut self,
        decl: &ForeignDecl,
        args: &[Scalar],
    ) -> Result<(Scalar, Vec<Scalar>), ForeignError> {
        let ret_long = match (decl.kind, decl.ret_type.as_deref()) {
            (ProcKind::Sub, None) => false,
            (ProcKind::Sub, Some(_)) => {
                return Err(ForeignError::Unsupported(
                    "a Sub cannot have a return type".into(),
                ))
            }
            (_, Some(t)) if t.eq_ignore_ascii_case("long") => true,
            (_, Some(t)) if t.eq_ignore_ascii_case("double") => false,
            (_, other) => {
                return Err(ForeignError::Unsupported(format!(
                    "a foreign procedure cannot return {}",
                    other.unwrap_or("nothing")
                )))
            }
        };
        for p in &decl.params {
            if p.param_array || p.optional {
                return Err(ForeignError::Unsupported(format!(
                    "parameter {} must be ByVal or ByRef, not an array or Optional",
                    p.name
                )));
            }
        }
        let symbol = decl.alias.as_deref().unwrap_or(&decl.name);
        let lib = self.library(&decl.lib)?;
        let name = format!("{symbol}\0");
        // SAFETY: the symbol is read as a raw address; its real type is fixed
        // by the call below, from the declaration (trusted, as in VB6).
        let ptr: *const () = unsafe {
            let sym: libloading::Symbol<*const ()> = lib
                .get(name.as_bytes())
                .map_err(|e| ForeignError::Symbol(format!("{symbol}: {e}")))?;
            *sym
        };
        invoke(ptr, decl, args, ret_long)
    }

    fn library(&mut self, path: &str) -> Result<&libloading::Library, ForeignError> {
        if !self.open.contains_key(path) {
            // SAFETY: opening a library runs its initialisers; the program
            // chose the library by name in its own declaration.
            let lib = unsafe { libloading::Library::new(path) }
                .map_err(|e| ForeignError::Library(format!("cannot open {path}: {e}")))?;
            self.open.insert(path.to_string(), lib);
        }
        Ok(&self.open[path])
    }
}


/// One argument as it crosses into C: an integer-class word (a value, or a
/// pointer), or a float-class `f64`.
#[derive(Clone, Copy)]
enum Arg {
    Word(i64),
    Float(f64),
}

/// Where an argument's final value is read back from after the call.
enum Slot {
    /// A `ByVal` value, or a `Double`/`Long` `ByRef` copy, held in `cell`.
    Num { ptr_cell: Box<i64>, is_double: bool, by_ref: bool },
    /// A `ByVal` `Double`, passed in a float register, with the value given.
    FloatVal(f64),
    /// A string buffer; `buf` is the NUL-terminated bytes C may write.
    Text { buf: Vec<u8> },
}

/// Call the C function at `ptr` with `args`, typed by the declaration.
fn invoke(
    ptr: *const (),
    decl: &ForeignDecl,
    args: &[Scalar],
    ret_long: bool,
) -> Result<(Scalar, Vec<Scalar>), ForeignError> {
    if decl.params.len() != args.len() {
        return Err(ForeignError::Unsupported(format!(
            "{} takes {} arguments, got {}",
            decl.name,
            decl.params.len(),
            args.len()
        )));
    }
    let mut words: Vec<Arg> = Vec::with_capacity(args.len());
    let mut slots: Vec<Slot> = Vec::with_capacity(args.len());
    for (p, a) in decl.params.iter().zip(args.iter()) {
        let by_ref = p.by_ref;
        let ty = p.ty.as_deref().unwrap_or("");
        let is_double = ty.eq_ignore_ascii_case("double");
        let is_string = ty.eq_ignore_ascii_case("string");
        match (a, is_double, is_string) {
            (Scalar::Text(s), _, true) => {
                let mut buf = s.clone().into_bytes();
                buf.push(0);
                words.push(Arg::Word(buf.as_ptr() as i64));
                slots.push(Slot::Text { buf });
            }
            (Scalar::Long(v), false, false) if by_ref => {
                let cell = Box::new(*v);
                words.push(Arg::Word(&*cell as *const i64 as i64));
                slots.push(Slot::Num { ptr_cell: cell, is_double: false, by_ref: true });
            }
            (Scalar::Double(v), true, false) if by_ref => {
                let cell = Box::new(v.to_bits() as i64);
                words.push(Arg::Word(&*cell as *const i64 as i64));
                slots.push(Slot::Num { ptr_cell: cell, is_double: true, by_ref: true });
            }
            (Scalar::Long(v), false, false) => {
                words.push(Arg::Word(*v));
                slots.push(Slot::Num { ptr_cell: Box::new(0), is_double: false, by_ref: false });
            }
            (Scalar::Double(v), true, false) => {
                words.push(Arg::Float(*v));
                slots.push(Slot::FloatVal(*v));
            }
            // a Long passed to a Double parameter converts, as VB6 does
            (Scalar::Long(v), true, false) => {
                words.push(Arg::Float(*v as f64));
                slots.push(Slot::FloatVal(*v as f64));
            }
            _ => {
                return Err(ForeignError::Unsupported(format!(
                    "an argument of {} does not match its declared type",
                    decl.name
                )))
            }
        }
    }
    // SAFETY: `ptr` is a symbol of the declared library; the call uses the
    // declared shape. A mismatch with the real function is undefined behaviour,
    // which the declaration takes responsibility for. Pointers passed in
    // `words` point into `slots`, which outlives the call.
    let ret = unsafe { call_shape(ptr, &words, ret_long)? };
    // read back what C left in each argument
    let mut finals = Vec::with_capacity(slots.len());
    for slot in slots.iter() {
        finals.push(match slot {
            Slot::Num { ptr_cell, is_double, by_ref: true } => {
                let raw = **ptr_cell;
                if *is_double {
                    Scalar::Double(f64::from_bits(raw as u64))
                } else {
                    Scalar::Long(raw)
                }
            }
            Slot::Num { ptr_cell, is_double, .. } => {
                if *is_double {
                    Scalar::Double(f64::from_bits(**ptr_cell as u64))
                } else {
                    Scalar::Long(**ptr_cell)
                }
            }
            // a ByVal value cannot change in the caller, so its final value is
            // the one it was passed with
            Slot::FloatVal(v) => Scalar::Double(*v),
            Slot::Text { buf } => {
                let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
                Scalar::Text(String::from_utf8_lossy(&buf[..end]).into_owned())
            }
        });
    }
    Ok((ret, finals))
}

/// Make the C call with the arguments in `words`, typed by the result kind.
///
/// The C ABI passes integer-class arguments (values, pointers) and `Double`s in
/// separate register files, each filled in order. So one signature with six
/// integer slots and eight floating-point slots carries any mix of up to six
/// integer-class and eight `Double` arguments: each class fills its own slots in
/// order, and unused slots are zero, which the callee ignores. Arguments beyond
/// those counts would go on the stack and are refused.
///
/// # Safety
/// `ptr` must be a function whose real signature takes its first parameters of
/// these classes, in this order; the declaration is trusted.
unsafe fn call_shape(
    ptr: *const (),
    words: &[Arg],
    ret_long: bool,
) -> Result<Scalar, ForeignError> {
    // The first six integers and eight doubles go in registers. Any further
    // argument goes on the stack, in declared order, as 8-byte words. Stack
    // words are passed as extra integer arguments after the register ones:
    // on arm64 and x86-64, the callee reads them from the stack, and the
    // caller pops them, so unused words are harmless.
    const STACK_WORDS: usize = 16;
    let mut ints = [0i64; 6];
    let mut flts = [0f64; 8];
    let mut stack = [0i64; STACK_WORDS];
    let (mut ni, mut nf, mut ns) = (0usize, 0usize, 0usize);
    for w in words {
        match w {
            Arg::Word(v) => {
                if ni < 6 {
                    ints[ni] = *v;
                    ni += 1;
                } else {
                    if ns == STACK_WORDS {
                        return Err(too_many());
                    }
                    stack[ns] = *v;
                    ns += 1;
                }
            }
            Arg::Float(v) => {
                if nf < 8 {
                    flts[nf] = *v;
                    nf += 1;
                } else {
                    // a Double past the eighth would need a stack slot the
                    // callee reads as a float, which this call shape cannot
                    // place correctly, so it is refused
                    return Err(ForeignError::Unsupported(
                        "a foreign call takes at most eight Double arguments in registers; a ninth is not supported".into(),
                    ));
                }
            }
        }
    }
    type SigLong = unsafe extern "C" fn(
        i64, i64, i64, i64, i64, i64,
        f64, f64, f64, f64, f64, f64, f64, f64,
        i64, i64, i64, i64, i64, i64, i64, i64,
        i64, i64, i64, i64, i64, i64, i64, i64,
    ) -> i64;
    type SigDouble = unsafe extern "C" fn(
        i64, i64, i64, i64, i64, i64,
        f64, f64, f64, f64, f64, f64, f64, f64,
        i64, i64, i64, i64, i64, i64, i64, i64,
        i64, i64, i64, i64, i64, i64, i64, i64,
    ) -> f64;
    let [i0, i1, i2, i3, i4, i5] = ints;
    let [f0, f1, f2, f3, f4, f5, f6, f7] = flts;
    let s = stack;
    Ok(if ret_long {
        let f: SigLong = std::mem::transmute::<*const (), SigLong>(ptr);
        Scalar::Long(f(
            i0, i1, i2, i3, i4, i5, f0, f1, f2, f3, f4, f5, f6, f7,
            s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
            s[8], s[9], s[10], s[11], s[12], s[13], s[14], s[15],
        ))
    } else {
        let f: SigDouble = std::mem::transmute::<*const (), SigDouble>(ptr);
        Scalar::Double(f(
            i0, i1, i2, i3, i4, i5, f0, f1, f2, f3, f4, f5, f6, f7,
            s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
            s[8], s[9], s[10], s[11], s[12], s[13], s[14], s[15],
        ))
    })
}

/// The error for a call whose arguments would not fit in the registers and the stack words.
fn too_many() -> ForeignError {
    ForeignError::Unsupported(
        "a foreign call takes at most 16 arguments beyond the registers, passed on the stack".into(),
    )
}

/// A BASIC value as a foreign argument. Numbers and strings are supported.
pub fn to_scalar(v: &Variant) -> Option<Scalar> {
    match v {
        Variant::Long(x) => Some(Scalar::Long(*x)),
        Variant::Double(x) => Some(Scalar::Double(*x)),
        Variant::String(s) => Some(Scalar::Text(s.clone())),
        _ => None,
    }
}

/// A scalar result as a BASIC value.
pub fn from_scalar(s: Scalar) -> Variant {
    match s {
        Scalar::Long(x) => Variant::Long(x),
        Scalar::Double(x) => Variant::Double(x),
        Scalar::Text(t) => Variant::String(t),
    }
}


