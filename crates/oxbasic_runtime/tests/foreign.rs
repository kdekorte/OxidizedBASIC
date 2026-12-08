//! Calls into a native shared library declared with `Declare ... Lib`.
//! The library is built from examples/foreign/mathlib.c with `clang`, so these
//! tests run only on macOS, where that toolchain is present.

#![cfg(target_os = "macos")]

use oxbasic_runtime::{run_source, Output};
use std::path::PathBuf;
use std::process::Command;

struct Buf(String);
impl Output for Buf {
    fn write(&mut self, s: &str) {
        self.0.push_str(s);
    }
}

fn run(src: &str) -> String {
    let mut b = Buf(String::new());
    run_source(src, &mut b).unwrap_or_else(|e| b.0.push_str(&format!("ERR {e}")));
    b.0
}

/// Build the example library once into a temporary folder; return its path.
/// Tests run in parallel, so the library is built under a lock and reused.
fn library() -> PathBuf {
    static BUILT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    BUILT
        .get_or_init(|| {
            let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
            let src = root.join("examples/foreign/mathlib.c");
            let out = std::env::temp_dir().join(format!("oxb_mathlib_{}.dylib", std::process::id()));
            let _ = std::fs::remove_file(&out);
            let status = Command::new("clang")
                .args(["-dynamiclib", "-o"])
                .arg(&out)
                .arg(&src)
                .status()
                .expect("clang is available");
            assert!(status.success(), "building the test library failed");
            out
        })
        .clone()
}

#[test]
fn a_declared_long_function_is_called_in_the_library() {
    let lib = library();
    let src = format!(
        "Declare Function Add (ByVal a As Long, ByVal b As Long) As Long Lib \"{}\" Alias \"bas_add\"\nPrint Add(2, 40)\n",
        lib.display()
    );
    assert_eq!(run(&src).trim(), "42");
}

#[test]
fn a_declared_double_function_converts_a_long_argument() {
    let lib = library();
    let src = format!(
        "Declare Function Scale (ByVal x As Double, ByVal factor As Double) As Double Lib \"{}\" Alias \"bas_scale\"\nPrint Scale(1.5, 4)\n",
        lib.display()
    );
    assert_eq!(run(&src).trim(), "6");
}

#[test]
fn a_missing_library_is_a_basic_error_not_a_crash() {
    let out = run("Declare Function Nope (ByVal a As Long) As Long Lib \"/no/such/lib.dylib\"\nPrint Nope(1)\n");
    assert!(out.contains("ERR") && out.contains("cannot open"), "{out}");
}

#[test]
fn a_byref_long_is_written_back_to_the_caller() {
    let lib = library();
    let src = format!(
        "Declare Function Bump (ByRef a As Long, ByVal b As Long) As Long Lib \"{}\" Alias \"bas_bump\"\nDim n As Long\nn = 10\nPrint Bump(n, 5)\nPrint n\n",
        lib.display()
    );
    assert_eq!(run(&src).split_whitespace().collect::<Vec<_>>(), ["10", "15"]);
}

#[test]
fn a_byref_double_is_written_back_to_the_caller() {
    let lib = library();
    let src = format!(
        "Declare Function Halve (ByRef x As Double) As Long Lib \"{}\" Alias \"bas_halve\"\nDim d As Double\nd = 9\nHalve d\nPrint d\n",
        lib.display()
    );
    assert_eq!(run(&src).trim(), "4.5");
}

#[test]
fn a_byval_string_reaches_the_library_intact() {
    let lib = library();
    let src = format!(
        "Declare Function Slen (ByVal s As String) As Long Lib \"{}\" Alias \"bas_len\"\nPrint Slen(\"hello\")\n",
        lib.display()
    );
    assert_eq!(run(&src).trim(), "5");
}

#[test]
fn a_byref_string_is_written_back_to_the_caller() {
    let lib = library();
    let src = format!(
        "Declare Function Upper (ByRef s As String) As Long Lib \"{}\" Alias \"bas_upper\"\nDim t As String\nt = \"abc def\"\nUpper t\nPrint t\n",
        lib.display()
    );
    assert_eq!(run(&src).trim(), "ABC DEF");
}
