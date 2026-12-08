//! Characterization tests for how variables resolve: a procedure's locals
//! shadow globals, the main module writes globals, ByRef aliases the caller's
//! variable, and a procedure's locals do not leak out. These pin the current
//! behaviour so a change to how frames store variables cannot silently change
//! which variable a statement reads or writes.

use oxbasic_runtime::{run_source, Output};

struct Buf(String);

impl Output for Buf {
    fn write(&mut self, s: &str) {
        self.0.push_str(s);
    }
}

fn run(src: &str) -> String {
    let mut buf = Buf(String::new());
    run_source(src, &mut buf).expect("run failed");
    buf.0
}

#[test]
fn a_procedure_local_shadows_a_global_of_the_same_name() {
    let src = "Dim x As Long\nx = 1\nSub Show()\n  Dim x As Long\n  x = 5\n  Print x\nEnd Sub\nShow\nPrint x\n";
    assert_eq!(run(src), " 5 \n 1 \n");
}

#[test]
fn the_main_module_writes_globals_visible_to_procedures() {
    let src = "Dim total As Long\ntotal = 7\nSub Show()\n  Print total\nEnd Sub\nShow\n";
    assert_eq!(run(src), " 7 \n");
}

#[test]
fn a_procedure_assignment_to_an_undeclared_name_stays_local() {
    let src = "Sub Set1()\n  q = 3\nEnd Sub\nSet1\nPrint q\n";
    // q was never declared outside: the procedure's q is gone when it returns,
    // so the main module's q is empty (a Print of it has no leading space)
    assert_eq!(run(src), "\n");
}

#[test]
fn byref_aliases_the_callers_variable() {
    let src =
        "Dim n As Long\nn = 1\nSub Bump(ByRef v As Long)\n  v = v + 10\nEnd Sub\nBump n\nPrint n\n";
    assert_eq!(run(src), " 11 \n");
}

#[test]
fn byval_does_not_change_the_callers_variable() {
    let src =
        "Dim n As Long\nn = 1\nSub Bump(ByVal v As Long)\n  v = v + 10\nEnd Sub\nBump n\nPrint n\n";
    assert_eq!(run(src), " 1 \n");
}

#[test]
fn a_function_returns_through_its_own_name() {
    let src = "Function Twice(n As Long) As Long\n  Twice = n * 2\nEnd Function\nPrint Twice(21)\n";
    assert_eq!(run(src), " 42 \n");
}

#[test]
fn a_gosub_shares_its_procedures_locals() {
    let src = "Sub Work()\n  Dim k As Long\n  k = 2\n  GoSub Add\n  Print k\n  Exit Sub\nAdd:\n  k = k + 40\n  Return\nEnd Sub\nWork\n";
    assert_eq!(run(src), " 42 \n");
}

#[test]
fn recursion_gives_each_call_its_own_locals() {
    let src = "Function Fact(n As Long) As Long\n  If n <= 1 Then\n    Fact = 1\n  Else\n    Fact = n * Fact(n - 1)\n  End If\nEnd Function\nPrint Fact(5)\n";
    assert_eq!(run(src), " 120 \n");
}

#[test]
fn a_local_array_is_separate_from_a_global_of_the_same_name() {
    let src = "Dim a(2) As Long\na(0) = 9\nSub Show()\n  Dim a(2) As Long\n  a(0) = 1\n  Print a(0)\nEnd Sub\nShow\nPrint a(0)\n";
    assert_eq!(run(src), " 1 \n 9 \n");
}

#[test]
fn a_procedure_is_found_whatever_the_case_of_its_call_and_name() {
    // a mixed-case call and declaration, then the same name in other cases
    let src = "Function Tally(n As Long) As Long\n  Tally = n + 1\nEnd Function\nPrint TALLY(1); tally(2); TaLLy(3)\n";
    assert_eq!(run(src), " 2  3  4 \n");
}

#[test]
fn a_procedure_name_longer_than_the_stack_buffer_still_resolves() {
    // 40 characters: past the 32-byte buffer the lookup key is kept on
    let name = "ANameLongerThanTheThirtyTwoByteStackBufferXX";
    let src = format!(
        "Function {name}() As Long\n  {name} = 7\nEnd Function\nPrint {}()\n",
        name.to_lowercase()
    );
    assert_eq!(run(&src), " 7 \n");
}
