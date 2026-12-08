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
/// Only shapes with up to two arguments are called. This is a scope choice for
/// this version: the C platform allows more, but each count needs its own
/// signature here. Each argument is an integer-class word (a value, a pointer
/// to a `ByRef` copy, or a string's `char*`) or a `Double` in a float register.
///
/// # Safety
/// `ptr` must be a function whose real signature is the one this call casts to.
unsafe fn call_shape(
    ptr: *const (),
    words: &[Arg],
    ret_long: bool,
) -> Result<Scalar, ForeignError> {
    use Arg::{Float, Word};
    macro_rules! fp {
        ($t:ty) => {
            std::mem::transmute::<*const (), $t>(ptr)
        };
    }
    let unsupported = || {
        ForeignError::Unsupported(
            "this version supports up to two arguments per foreign call".into(),
        )
    };
    Ok(match (words, ret_long) {
        ([], true) => Scalar::Long(fp!(extern "C" fn() -> i64)()),
        ([], false) => Scalar::Double(fp!(extern "C" fn() -> f64)()),
        ([Word(a)], true) => Scalar::Long(fp!(extern "C" fn(i64) -> i64)(*a)),
        ([Word(a)], false) => Scalar::Double(fp!(extern "C" fn(i64) -> f64)(*a)),
        ([Float(a)], true) => Scalar::Long(fp!(extern "C" fn(f64) -> i64)(*a)),
        ([Float(a)], false) => Scalar::Double(fp!(extern "C" fn(f64) -> f64)(*a)),
        ([Word(a), Word(b)], true) => {
            Scalar::Long(fp!(extern "C" fn(i64, i64) -> i64)(*a, *b))
        }
        ([Word(a), Word(b)], false) => {
            Scalar::Double(fp!(extern "C" fn(i64, i64) -> f64)(*a, *b))
        }
        ([Float(a), Float(b)], true) => {
            Scalar::Long(fp!(extern "C" fn(f64, f64) -> i64)(*a, *b))
        }
        ([Float(a), Float(b)], false) => {
            Scalar::Double(fp!(extern "C" fn(f64, f64) -> f64)(*a, *b))
        }
        _ => return Err(unsupported()),
    })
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


