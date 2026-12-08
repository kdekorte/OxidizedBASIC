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

#[test]
fn a_mixed_three_argument_call_passes_each_class_in_order() {
    let lib = library();
    let src = format!(
        "Declare Function Mix3 (ByVal a As Long, ByVal x As Double, ByVal b As Long) As Double Lib \"{}\" Alias \"bas_mix3\"\nPrint Mix3(3, 2.5, 4)\n",
        lib.display()
    );
    assert_eq!(run(&src).trim(), "11.5");
}

#[test]
fn a_call_with_six_integers_and_eight_doubles_is_passed_in_full() {
    let lib = library();
    let src = format!(
        "Declare Function Sum14 (ByVal a As Long, ByVal b As Long, ByVal c As Long, ByVal d As Long, ByVal e As Long, ByVal f As Long, ByVal x0 As Double, ByVal x1 As Double, ByVal x2 As Double, ByVal x3 As Double, ByVal x4 As Double, ByVal x5 As Double, ByVal x6 As Double, ByVal x7 As Double) As Double Lib \"{}\" Alias \"bas_sum14\"\nPrint Sum14(1, 2, 3, 4, 5, 6, 0.5, 1, 1.5, 2, 2.5, 3, 3.5, 4)\n",
        lib.display()
    );
    assert_eq!(run(&src).trim(), "39");
}

#[test]
fn integer_arguments_beyond_six_are_passed_on_the_stack() {
    let lib = library();
    let src = format!(
        "Declare Function Sum8 (ByVal a As Long, ByVal b As Long, ByVal c As Long, ByVal d As Long, ByVal e As Long, ByVal f As Long, ByVal g As Long, ByVal h As Long) As Long Lib \"{}\" Alias \"bas_sum8\"\nPrint Sum8(1, 2, 3, 4, 5, 6, 7, 8)\n",
        lib.display()
    );
    assert_eq!(run(&src).trim(), "36");
}

#[test]
fn a_call_mixing_long_double_and_string_by_value_and_by_ref_is_correct() {
    let lib = library();
    let src = format!(
        "Declare Function MixAll (ByVal a As Long, ByVal x As Double, ByVal s As String, ByRef ri As Long, ByRef rd As Double, ByRef rs As String) As Double Lib \"{}\" Alias \"bas_mixall\"\nDim ri As Long, rd As Double, rs As String\nri = 0\nrd = 0\nrs = \"abc\"\nPrint MixAll(4, 1.5, \"unused\", ri, rd, rs)\nPrint ri\nPrint rd\nPrint rs\n",
        lib.display()
    );
    assert_eq!(
        run(&src).split_whitespace().collect::<Vec<_>>(),
        ["5.5", "40", "3", "Zbc"]
    );
}


#[test]
fn a_byref_argument_on_the_stack_is_written_back() {
    let lib = library();
    let src = format!(
        "Declare Function SumTo (ByVal a As Long, ByVal b As Long, ByVal c As Long, ByVal d As Long, ByVal e As Long, ByVal f As Long, ByVal g As Long, ByRef out As Long) As Long Lib \"{}\" Alias \"bas_sumto\"\nDim r As Long\nr = 0\nSumTo 1, 2, 3, 4, 5, 6, 7, r\nPrint r\n",
        lib.display()
    );
    assert_eq!(run(&src).trim(), "28");
}

#[test]
fn a_ninth_double_argument_is_refused_with_a_clear_error() {
    // a stack-passed Double is not supported: the call is refused, not wrong
    let lib = library();
    let src = format!(
        "Declare Function Sum9 (ByVal x0 As Double, ByVal x1 As Double, ByVal x2 As Double, ByVal x3 As Double, ByVal x4 As Double, ByVal x5 As Double, ByVal x6 As Double, ByVal x7 As Double, ByVal x8 As Double) As Double Lib \"{}\" Alias \"bas_sum9d\"\nPrint Sum9(1, 1, 1, 1, 1, 1, 1, 1, 0.5)\n",
        lib.display()
    );
    let out = run(&src);
    assert!(out.contains("ERR") && out.contains("ninth"), "{out}");
}


#[test]
fn more_than_sixteen_stack_words_is_refused_with_a_clear_error() {
    let lib = library();
    let params: Vec<String> = (0..23).map(|i| format!("ByVal p{i} As Long")).collect();
    let args: Vec<String> = (0..23).map(|i| i.to_string()).collect();
    let src = format!(
        "Declare Function Many ({}) As Long Lib \"{}\" Alias \"bas_sum8\"\nPrint Many({})\n",
        params.join(", "),
        lib.display(),
        args.join(", ")
    );
    let out = run(&src);
    assert!(out.contains("ERR") && out.contains("stack"), "{out}");
}
