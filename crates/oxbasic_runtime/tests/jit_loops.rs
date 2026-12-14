use oxbasic_runtime::{run_source, DebugAction, Interpreter, Output, PausedInfo};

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

fn out(src: &str) -> String {
    run(src).split_whitespace().collect::<Vec<_>>().join(" ")
}

static JIT_MODE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct RestoreJitEnv(Option<std::ffi::OsString>);

impl Drop for RestoreJitEnv {
    fn drop(&mut self) {
        match self.0.take() {
            Some(value) => unsafe { std::env::set_var("OXB_JIT", value) },
            None => unsafe { std::env::remove_var("OXB_JIT") },
        }
    }
}

fn run_both_modes(src: &str) -> (String, String) {
    let _guard = JIT_MODE_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let _restore = RestoreJitEnv(std::env::var_os("OXB_JIT"));
    unsafe { std::env::set_var("OXB_JIT", "1") };
    let jit = out(src);
    unsafe { std::env::set_var("OXB_JIT", "0") };
    let interpreted = out(src);
    (jit, interpreted)
}

#[cfg(feature = "jit")]
fn assert_native_runs(src: &str, expected_output: &str, expected_runs: usize) {
    let _guard = JIT_MODE_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let _restore = RestoreJitEnv(std::env::var_os("OXB_JIT"));
    let program = oxbasic_parser::parse(src).expect("parses");
    for (mode, count) in [("1", expected_runs), ("0", 0)] {
        unsafe { std::env::set_var("OXB_JIT", mode) };
        let mut output = Buf(String::new());
        let mut interpreter = Interpreter::new(&program, &mut output);
        interpreter.run().expect("program runs");
        assert_eq!(interpreter.native_loop_run_count(), count, "JIT={mode}");
        drop(interpreter);
        assert_eq!(
            output.0.split_whitespace().collect::<Vec<_>>().join(" "),
            expected_output
        );
    }
}

#[cfg(feature = "jit")]
fn assert_compiled_procedures(src: &str, expected_output: &str, expected_procedures: usize) {
    let _guard = JIT_MODE_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let _restore = RestoreJitEnv(std::env::var_os("OXB_JIT"));
    let program = oxbasic_parser::parse(src).expect("parses");
    for (mode, expected_count) in [("1", expected_procedures), ("0", 0)] {
        unsafe { std::env::set_var("OXB_JIT", mode) };
        let mut output = Buf(String::new());
        let mut interpreter = Interpreter::new(&program, &mut output);
        interpreter.run().expect("program runs");
        assert_eq!(
            interpreter.compiled_procedure_count(),
            expected_count,
            "JIT={mode}"
        );
        drop(interpreter);
        assert_eq!(
            output.0.split_whitespace().collect::<Vec<_>>().join(" "),
            expected_output,
            "JIT={mode}"
        );
    }
}

#[cfg(feature = "jit")]
#[test]
fn native_double_for_path_matches_interpreter_and_is_selected() {
    assert_native_runs(
        r#"
Dim i As Double, total As Double
total = 0.1
For i = 0.25 To 1.0 Step 0.25
  total = total + i / 2.0
Next i
Print total
Print i
"#,
        "1.35 1",
        1,
    );
}

#[cfg(feature = "jit")]
#[test]
fn native_double_while_path_matches_interpreter_and_is_selected() {
    assert_native_runs(
        r#"
Dim x As Double
x = 0.3
While x < 10.0
  x = x * 1.5 + 0.25
Wend
Print x
"#,
        "13.16875",
        1,
    );
}

#[cfg(feature = "jit")]
#[test]
fn native_mixed_while_path_matches_interpreter_and_is_selected() {
    assert_native_runs(
        r#"
Dim i As Long, x As Double
i = 0
x = 0.5
While i < 4 And x < 10.0
  i = i + 1
  x = x * 1.5 + 0.25
Wend
Print i
Print x
"#,
        "4 4.5625",
        1,
    );
}

#[cfg(feature = "jit")]
#[test]
fn native_mixed_for_with_array_matches_interpreter_and_is_selected() {
    assert_native_runs(
        r#"
Dim i As Long, total As Double, values(3) As Long
total = 0.0
For i = 0 To 3
  values(i) = i
  total = total + values(i) * 0.5
Next i
Print total
Print values(3)
"#,
        "3 3",
        1,
    );
}

#[cfg(feature = "jit")]
#[test]
fn standalone_numeric_sub_and_function_compile_end_to_end() {
    assert_compiled_procedures(
        r#"
Option Explicit
Dim total As Long, calls As Long, answer As Long
Sub AddTo(ByVal n As Long)
  total = total + n
  calls = calls + 1
End Sub
Function Scale(ByVal n As Long) As Long
  Scale = n * 3 + 1
End Function
AddTo 7
answer = Scale(4)
Print total
Print calls
Print answer
"#,
        "7 1 13",
        2,
    );
}

#[cfg(feature = "jit")]
#[test]
fn counted_loop_retries_after_a_variant_changes_type() {
    assert_native_runs(
        r#"
Dim pass As Long, i As Long, value
value = "1"
For pass = 1 To 2
  For i = 1 To 3
    value = value - 1
  Next i
  Print value
Next pass
"#,
        "-2 -5",
        1,
    );
}

#[cfg(feature = "jit")]
#[test]
fn fractional_loop_in_a_sub_can_introduce_its_own_counter() {
    assert_native_runs(
        r#"
Sub Measure()
  Dim last As Double
  For sample = 0.5 To 1.5 Step 0.25
    last = sample / 2
  Next sample
  Print last
End Sub
Measure
"#,
        "0.75",
        1,
    );
}

#[cfg(feature = "jit")]
#[test]
fn mixed_for_accepts_an_implicit_counter_and_skips_empty_ranges() {
    assert_native_runs(
        r#"
Dim total As Double
For i = 1 To 4
  total = total + i / 2
Next i
For i = 20 To 10
  total = total + i / 2
Next i
Print total
Print i
"#,
        "5 4",
        1,
    );
}

#[cfg(feature = "jit")]
#[test]
fn explicitly_declared_integer_loop_variables_stay_interpreted() {
    // Native scalar slots are Long (i64), not the separately coerced Integer
    // type. Both an Integer counter and an Integer body variable must fall back.
    assert_native_runs(
        r#"
Dim i As Integer, smallTotal As Integer
Dim j As Long, integerTotal As Integer
For i = 1 To 5
  smallTotal = smallTotal + i
Next i
For j = 1 To 5
  integerTotal = integerTotal + j
Next j
Print smallTotal
Print integerTotal
Print i
Print j
"#,
        "15 15 5 5",
        0,
    );
}

#[cfg(feature = "jit")]
#[test]
fn large_32_bit_integer_counter_uses_jit() {
    // Integer is signed 32-bit here. Run 3,001 iterations close to its maximum,
    // and verify the native path preserves its declared type on write-back.
    assert_native_runs(
        r#"
Dim i As Integer, total As Long
For i = 2147479000 To 2147482000
  total = total + 1
Next i
Print total
Print i
Print TypeName(i)
"#,
        "3001 2147482000 Integer",
        1,
    );
}

#[cfg(feature = "jit")]
#[test]
fn integer_counter_values_clamp_and_keep_stepping_in_the_jit() {
    let src = r#"
Dim i As Integer, total As Long
For i = 2147483646 To 2147483648
  total = total + i - 2147483645
Next i
Print total
Print i
Print TypeName(i)
"#;
    assert_native_runs(src, "5 2147483647 Integer", 1);
}

#[cfg(feature = "jit")]
#[test]
fn while_collects_condition_only_names_below_not() {
    assert_native_runs(
        r#"
Dim limit As Long, i As Long
limit = 4
While Not (i >= limit)
  i = i + 1
Wend
Print i
"#,
        "4",
        1,
    );
}

#[cfg(feature = "jit")]
#[test]
fn aliased_byref_loop_slots_stay_interpreted() {
    assert_native_runs(
        r#"
Dim value As Long
Sub Accumulate(ByRef a As Long, ByRef b As Long)
  Dim i As Long
  For i = 1 To 3
    a = b + 1
  Next i
End Sub
Accumulate value, value
Print value
"#,
        "3",
        0,
    );
}

#[test]
fn string_builtins_run_in_jit_controlled_for_loops() {
    let src = r#"
Dim i As Long, s As String, n As Long, parts, picked
s = "  "
n = 0
For i = 1 To 2000
  s = s & Left$("abca", i Mod 3 + 1)
  If InStr(1, s, "c", vbBinaryCompare) > 0 Then n = n + 1
  s = Replace(s, "aa", "A", 1, 1, vbTextCompare)
  If StrComp(UCase$("a"), LCase$("A"), vbBinaryCompare) > 0 Then n = n + 1
  Mid$(s, 1, 1) = Chr$(Asc("Z"))
Next i
parts = Split("Apple,pear,APRICOT", ",")
picked = Filter(parts, "ap", True, vbTextCompare)
Print Len(Trim$(s))
Print n
Print Join(picked, "|")
Print StrConv(Left$("mixed Case", 5), vbUpperCase)
Print Format$(3, "Fixed")
Print StrComp("a", "b")
Print Space$(2) & String$(3, "*")
Print StrReverse$("abc")
Print CStr(Val("12.5 apples")) & Str(2)
"#;
    let (jit, interpreted) = run_both_modes(src);
    assert_eq!(jit, interpreted);
    assert!(
        !jit.contains("ERR"),
        "JIT: {jit}; interpreter: {interpreted}"
    );
}

#[test]
fn string_builtins_run_in_jit_controlled_for_loops_inside_subs() {
    let src = r#"
Sub BuildText()
  Dim i As Long, s As String
  s = ""
  For i = 1 To 1200
    s = s & Chr$(64 + i Mod 26 + 1)
  Next i
  Print Left$(s, 3)
  Print Right$(s, 3)
  Print Len(s)
End Sub
BuildText
"#;
    let (jit, interpreted) = run_both_modes(src);
    assert_eq!(jit, interpreted);
    assert!(!jit.contains("ERR"), "{jit}");
}

#[test]
fn callback_for_advances_its_private_counter_after_the_body_changes_the_visible_one() {
    let src = r#"
Dim i As Long, s As String
s = ""
For i = 1 To 5
  s = s & Chr$(64 + i)
  i = 100
Next i
Print s
Print i
"#;
    let (jit, interpreted) = run_both_modes(src);
    assert_eq!(jit, interpreted);
    assert_eq!(jit, "ABCDE 100");
}

#[cfg(feature = "jit")]
#[test]
fn eligible_numeric_sub_calls_are_inlined_into_the_loop() {
    let src = "Option Explicit\nDim total As Long, calls As Long, i As Long\nSub AddTo(n As Long)\n  total = total + n\n  calls = calls + 1\nEnd Sub\nSub AddTwice(n As Long)\n  total = total + n * 2\nEnd Sub\ntotal = 0\ncalls = 0\nFor i = 1 To 10\n  AddTo i\n  AddTwice i\nNext i\nPrint total\nPrint calls\n";
    let _guard = JIT_MODE_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let _restore = RestoreJitEnv(std::env::var_os("OXB_JIT"));
    unsafe { std::env::set_var("OXB_JIT", "1") };
    let program = oxbasic_parser::parse(src).expect("parses");
    let mut output = Buf(String::new());
    let mut interpreter = Interpreter::new(&program, &mut output);
    interpreter.run().expect("program runs");
    let compiled_count = interpreter.compiled_procedure_count();
    let inline_count = interpreter.loops_with_inlined_sub_count();
    let native_count = interpreter.native_loop_run_count();
    drop(interpreter);
    assert_eq!(
        output.0.split_whitespace().collect::<Vec<_>>().join(" "),
        "165 10"
    );
    // The loop contains direct native expansions, so these calls do not build
    // separate procedure frames or populate the standalone procedure cache.
    assert_eq!(compiled_count, 0);
    assert_eq!(inline_count, 1);
    assert_eq!(native_count, 1);
}

#[cfg(feature = "jit")]
#[test]
fn inlined_byref_sub_updates_the_callers_loop_slot() {
    let src = "Option Explicit\nDim i As Long, total As Long\nSub Increment(ByRef value As Long)\n  value = value + 1\nEnd Sub\ntotal = 0\nFor i = 1 To 50\n  Increment total\nNext i\nPrint total\n";
    let (jit, interpreted) = run_both_modes(src);
    assert_eq!(jit, interpreted);
    assert_eq!(jit, "50");

    let _guard = JIT_MODE_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let _restore = RestoreJitEnv(std::env::var_os("OXB_JIT"));
    unsafe { std::env::set_var("OXB_JIT", "1") };
    let program = oxbasic_parser::parse(src).expect("parses");
    let mut output = Buf(String::new());
    let mut interpreter = Interpreter::new(&program, &mut output);
    interpreter.run().expect("program runs");
    let inline_count = interpreter.loops_with_inlined_sub_count();
    let native_count = interpreter.native_loop_run_count();
    drop(interpreter);
    assert_eq!(inline_count, 1);
    assert_eq!(native_count, 1);
}

#[cfg(feature = "jit")]
#[test]
fn long_function_body_returns_correctly_when_inlined_in_loop_expression() {
    let src = "Option Explicit\nDim i As Long, total As Long\nFunction Scale(n As Long) As Long\n  Scale = n * 3 + 1\nEnd Function\ntotal = 0\nFor i = 1 To 100\n  total = total + Scale(i)\nNext i\nPrint total\n";
    let (jit, interpreted) = run_both_modes(src);
    assert_eq!(jit, interpreted);
    assert_eq!(jit, "15250");

    let _guard = JIT_MODE_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let _restore = RestoreJitEnv(std::env::var_os("OXB_JIT"));
    unsafe { std::env::set_var("OXB_JIT", "1") };
    let program = oxbasic_parser::parse(src).expect("parses");
    let mut output = Buf(String::new());
    let mut interpreter = Interpreter::new(&program, &mut output);
    interpreter.run().expect("program runs");
    let compiled_count = interpreter.compiled_procedure_count();
    let native_count = interpreter.native_loop_run_count();
    drop(interpreter);
    assert_eq!(
        output.0.split_whitespace().collect::<Vec<_>>().join(" "),
        jit
    );
    assert_eq!(compiled_count, 0);
    assert_eq!(native_count, 1);
}

#[cfg(feature = "jit")]
#[test]
fn eligible_long_function_calls_are_inlined_into_the_loop() {
    let src = "Option Explicit\nDim i As Long, total As Long\nFunction Scale(n As Long) As Long\n  Scale = n * 3 + 1\nEnd Function\ntotal = 0\nFor i = 1 To 100\n  total = total + Scale(i)\nNext i\nPrint total\n";
    let (jit, interpreted) = run_both_modes(src);
    assert_eq!(jit, interpreted);
    assert_eq!(jit, "15250");

    let _guard = JIT_MODE_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let _restore = RestoreJitEnv(std::env::var_os("OXB_JIT"));
    unsafe { std::env::set_var("OXB_JIT", "1") };
    let program = oxbasic_parser::parse(src).expect("parses");
    let mut output = Buf(String::new());
    let mut interpreter = Interpreter::new(&program, &mut output);
    interpreter.run().expect("program runs");
    let compiled_procedures = interpreter.compiled_procedure_count();
    let inlined_loops = interpreter.loops_with_inlined_function_count();
    drop(interpreter);
    assert_eq!(
        output.0.split_whitespace().collect::<Vec<_>>().join(" "),
        "15250"
    );
    assert_eq!(compiled_procedures, 0);
    assert_eq!(inlined_loops, 1);
}

#[test]
fn inlined_function_arguments_keep_left_to_right_value_snapshots() {
    let src = "Option Explicit\nDim i As Long, value As Long, total As Long\nFunction Bump() As Long\n  value = value + 1\n  Bump = value\nEnd Function\nFunction ReadValue() As Long\n  ReadValue = value\nEnd Function\nvalue = 0\ntotal = 0\nFor i = 1 To 10\n  total = Bump() + ReadValue()\nNext i\nPrint total\nPrint value\n";
    let (jit, interpreted) = run_both_modes(src);
    assert_eq!(jit, interpreted);
    assert_eq!(jit, "20 10");
}

#[cfg(feature = "jit")]
#[test]
fn inlined_function_preserves_global_side_effects_and_compiled_selection() {
    let src = "Option Explicit\nDim i As Long, hits As Long, total As Long\nFunction Tally(n As Long) As Long\n  hits = hits + 1\n  Tally = n Mod 4\nEnd Function\nhits = 0\ntotal = 0\nFor i = 1 To 100\n  total = total + Tally(i)\nNext i\nPrint total\nPrint hits\n";
    let (jit, interpreted) = run_both_modes(src);
    assert_eq!(jit, interpreted);
    assert_eq!(jit, "150 100");

    let _guard = JIT_MODE_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let _restore = RestoreJitEnv(std::env::var_os("OXB_JIT"));
    unsafe { std::env::set_var("OXB_JIT", "1") };
    let program = oxbasic_parser::parse(src).expect("parses");
    let mut output = Buf(String::new());
    let mut interpreter = Interpreter::new(&program, &mut output);
    interpreter.run().expect("program runs");
    let inline_count = interpreter.loops_with_inlined_function_count();
    let compiled_procedures = interpreter.compiled_procedure_count();
    let native_count = interpreter.native_loop_run_count();
    drop(interpreter);
    assert_eq!(inline_count, 1);
    assert_eq!(compiled_procedures, 0);
    assert_eq!(native_count, 1);
}

#[cfg(feature = "jit")]
#[test]
fn a_long_function_with_an_if_body_is_inlined_into_the_loop() {
    let src = "Option Explicit\nDim i As Long, total As Long, evens As Long\nFunction Classify(n As Long) As Long\n  If n Mod 2 = 0 Then\n    Classify = n \\ 2\n    evens = evens + 1\n  Else\n    Classify = -n\n  End If\nEnd Function\ntotal = 0\nevens = 0\nFor i = 1 To 100\n  total = total + Classify(i)\nNext i\nPrint total\nPrint evens\n";
    let (jit, interpreted) = run_both_modes(src);
    assert_eq!(jit, interpreted);

    let _guard = JIT_MODE_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let _restore = RestoreJitEnv(std::env::var_os("OXB_JIT"));
    unsafe { std::env::set_var("OXB_JIT", "1") };
    let program = oxbasic_parser::parse(src).expect("parses");
    let mut output = Buf(String::new());
    let mut interpreter = Interpreter::new(&program, &mut output);
    interpreter.run().expect("program runs");
    let inline_count = interpreter.loops_with_inlined_function_count();
    let compiled_procedures = interpreter.compiled_procedure_count();
    let native_count = interpreter.native_loop_run_count();
    drop(interpreter);
    assert_eq!(
        output.0.split_whitespace().collect::<Vec<_>>().join(" "),
        jit
    );
    assert_eq!(inline_count, 1, "the If-bodied Function is inlined");
    assert_eq!(compiled_procedures, 0);
    assert_eq!(native_count, 1);
}

#[cfg(feature = "jit")]
#[test]
fn a_long_function_with_a_nested_if_body_is_inlined_and_matches() {
    // nested Ifs, an ElseIf arm, and a call inside the loop's own If: the
    // expansion keeps the interpreter's answers in both modes
    let src = "Option Explicit\nDim i As Long, total As Long, hits As Long\nFunction Grade(n As Long) As Long\n  If n > 50 Then\n    If n > 80 Then\n      Grade = 3\n    Else\n      Grade = 2\n    End If\n  ElseIf n > 20 Then\n    Grade = 1\n  Else\n    Grade = 0\n  End If\n  hits = hits + 1\nEnd Function\ntotal = 0\nhits = 0\nFor i = 1 To 100\n  If i Mod 3 = 0 Then\n    total = total + Grade(i)\n  End If\nNext i\nPrint total\nPrint hits\n";
    let (jit, interpreted) = run_both_modes(src);
    assert_eq!(jit, interpreted);
    assert!(!jit.is_empty());
}

#[cfg(feature = "jit")]
#[test]
fn a_sub_call_inside_an_inlined_function_body_is_expanded() {
    // the Function's body calls a Sub that updates a global and a ByRef
    // argument: both expand into the loop's native code
    let src = "Option Explicit\nDim i As Long, total As Long, hits As Long, acc As Long\nSub Bump(counter As Long, ByRef value As Long)\n  hits = hits + 1\n  value = value + counter\nEnd Sub\nFunction Combine(n As Long) As Long\n  acc = n\n  Bump n, acc\n  Combine = acc * 2\nEnd Function\ntotal = 0\nhits = 0\nFor i = 1 To 100\n  total = total + Combine(i)\nNext i\nPrint total\nPrint hits\n";
    let (jit, interpreted) = run_both_modes(src);
    assert_eq!(jit, interpreted);

    let _guard = JIT_MODE_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let _restore = RestoreJitEnv(std::env::var_os("OXB_JIT"));
    unsafe { std::env::set_var("OXB_JIT", "1") };
    let program = oxbasic_parser::parse(src).expect("parses");
    let mut output = Buf(String::new());
    let mut interpreter = Interpreter::new(&program, &mut output);
    interpreter.run().expect("program runs");
    let inline_count = interpreter.loops_with_inlined_function_count();
    let compiled_procedures = interpreter.compiled_procedure_count();
    let native_count = interpreter.native_loop_run_count();
    drop(interpreter);
    assert_eq!(
        output.0.split_whitespace().collect::<Vec<_>>().join(" "),
        jit
    );
    assert_eq!(inline_count, 1, "the Sub-calling Function is inlined");
    assert_eq!(compiled_procedures, 0);
    assert_eq!(native_count, 1);
}

#[test]
fn double_function_body_stays_interpreted() {
    let src = "Dim i As Long, total As Double\nFunction Half(n As Long) As Double\n  Half = n / 2\nEnd Function\ntotal = 0.0\nFor i = 1 To 8\n  total = total + Half(i)\nNext i\nPrint total\n";
    let (jit, interpreted) = run_both_modes(src);
    assert_eq!(jit, interpreted);
    assert_eq!(jit, "18");
}

#[test]
fn aliased_byref_parameters_fall_back_to_the_interpreter() {
    let src = "Option Explicit\nDim value As Long\nSub AddBoth(ByRef left As Long, ByRef right As Long)\n  left = left + 1\n  right = right + 1\nEnd Sub\nvalue = 0\nAddBoth value, value\nPrint value\n";
    let (jit, interpreted) = run_both_modes(src);
    assert_eq!(jit, interpreted);
    assert_eq!(jit, "2");

    #[cfg(feature = "jit")]
    {
        let _guard = JIT_MODE_LOCK
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let _restore = RestoreJitEnv(std::env::var_os("OXB_JIT"));
        unsafe { std::env::set_var("OXB_JIT", "1") };
        let program = oxbasic_parser::parse(src).expect("parses");
        let mut output = Buf(String::new());
        let mut interpreter = Interpreter::new(&program, &mut output);
        interpreter.run().expect("program runs");
        assert_eq!(interpreter.compiled_procedure_count(), 0);
    }
}

#[test]
fn non_numeric_while_uses_jit_controller_with_string_condition_and_body() {
    let src = r#"
Dim text As String, count As Long
text = ""
count = 0
While text <> "done"
  text = text & Chr$(Asc("a") + count)
  count = count + 1
  If count = 4 Then text = "done"
Wend
Print text
Print count
"#;
    let (jit, interpreted) = run_both_modes(src);
    assert_eq!(jit, interpreted);
    assert_eq!(jit, "done 4");
}

#[test]
fn non_numeric_while_callback_runs_inside_a_sub() {
    let src = r#"
Dim output As String
Sub BuildText()
  Dim text As String, count As Long
  text = ""
  count = 0
  While Len(text) < 6
    text = text & UCase$(Chr$(Asc("a") + count))
    count = count + 1
  Wend
  output = text
End Sub
BuildText
Print output
"#;
    let (jit, interpreted) = run_both_modes(src);
    assert_eq!(jit, interpreted);
    assert_eq!(jit, "ABCDEF");
}

#[cfg(feature = "jit")]
#[test]
fn do_loop_forms_use_callback_controller_and_match_interpreter() {
    let src = r#"
Dim count As Long, text As String
count = 0
Do While count < 2
  count = count + 1
Loop
Print count

count = 0
Do Until count >= 2
  count = count + 1
Loop
Print count

count = 0
Do
  count = count + 1
Loop While count < 2
Print count

count = 0
Do
  count = count + 1
Loop Until count >= 2
Print count

text = ""
Do
  text = text & "x"
  If Len(text) = 3 Then Exit Do
Loop
Print text
"#;
    let _guard = JIT_MODE_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let _restore = RestoreJitEnv(std::env::var_os("OXB_JIT"));
    let program = oxbasic_parser::parse(src).expect("parses");
    let mut outputs = Vec::new();
    for (mode, expected_callbacks) in [("1", 5), ("0", 0)] {
        unsafe { std::env::set_var("OXB_JIT", mode) };
        let mut output = Buf(String::new());
        let mut interpreter = Interpreter::new(&program, &mut output);
        interpreter.run().expect("program runs");
        assert_eq!(
            interpreter.callback_loop_run_count(),
            expected_callbacks,
            "JIT={mode}"
        );
        assert_eq!(
            interpreter.native_loop_run_count(),
            0,
            "Do uses callback path"
        );
        drop(interpreter);
        outputs.push(output.0.split_whitespace().collect::<Vec<_>>().join(" "));
    }
    assert_eq!(outputs[0], outputs[1]);
    assert_eq!(outputs[0], "2 2 2 2 xxx");
}

#[cfg(feature = "jit")]
#[test]
fn for_each_array_uses_callback_controller_and_matches_interpreter() {
    let src = r#"
Dim items, value, total As Long
items = Array(1, 2, 3)
total = 0
For Each value In items
  total = total + value
  items(0) = 99
Next value
Print total
Print items(0)

items = Array("red", "green", "blue")
For Each value In items
  Print value
  If value = "green" Then Exit For
Next value
Print value

items = Array()
For Each value In items
  Print "unexpected"
Next value
Print "done"
"#;
    let _guard = JIT_MODE_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let _restore = RestoreJitEnv(std::env::var_os("OXB_JIT"));
    let program = oxbasic_parser::parse(src).expect("parses");
    let mut outputs = Vec::new();
    for (mode, expected_callbacks) in [("1", 3), ("0", 0)] {
        unsafe { std::env::set_var("OXB_JIT", mode) };
        let mut output = Buf(String::new());
        let mut interpreter = Interpreter::new(&program, &mut output);
        interpreter.run().expect("program runs");
        assert_eq!(
            interpreter.callback_loop_run_count(),
            expected_callbacks,
            "JIT={mode}"
        );
        drop(interpreter);
        outputs.push(output.0.split_whitespace().collect::<Vec<_>>().join(" "));
    }
    assert_eq!(outputs[0], outputs[1]);
    assert_eq!(outputs[0], "6 99 red green green done");
}

#[cfg(feature = "jit")]
#[test]
fn numeric_long_for_each_array_uses_native_loop_and_matches_interpreter() {
    let src = r#"
Option Base 1
Dim values(3) As Long, value As Long, total As Long
values(1) = 4
values(2) = 5
values(3) = 6
total = 0
For Each value In values
  total = total + value
Next value
Print total
Print value
"#;
    let _guard = JIT_MODE_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let _restore = RestoreJitEnv(std::env::var_os("OXB_JIT"));
    let program = oxbasic_parser::parse(src).expect("parses");
    let mut outputs = Vec::new();
    for (mode, expected_native, expected_callbacks) in [("1", 1, 0), ("0", 0, 0)] {
        unsafe { std::env::set_var("OXB_JIT", mode) };
        let mut output = Buf(String::new());
        let mut interpreter = Interpreter::new(&program, &mut output);
        interpreter.run().expect("program runs");
        assert_eq!(
            interpreter.native_loop_run_count(),
            expected_native,
            "JIT={mode}"
        );
        assert_eq!(
            interpreter.callback_loop_run_count(),
            expected_callbacks,
            "JIT={mode}"
        );
        drop(interpreter);
        outputs.push(output.0.split_whitespace().collect::<Vec<_>>().join(" "));
    }
    assert_eq!(outputs[0], outputs[1]);
    assert_eq!(outputs[0], "15 6");
}

#[cfg(feature = "jit")]
#[test]
fn numeric_long_for_each_multidimensional_array_uses_native_loop_and_matches_interpreter() {
    let src = r#"
Option Base 1
Dim matrix(2, 2, 2) As Long, value As Long, total As Long
matrix(1, 1, 1) = 1
matrix(1, 1, 2) = 2
matrix(1, 2, 1) = 3
matrix(1, 2, 2) = 4
matrix(2, 1, 1) = 5
matrix(2, 1, 2) = 6
matrix(2, 2, 1) = 7
matrix(2, 2, 2) = 8
total = 0
For Each value In matrix
  total = total * 10 + value
Next value
Print total
Print value
"#;
    let _guard = JIT_MODE_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let _restore = RestoreJitEnv(std::env::var_os("OXB_JIT"));
    let program = oxbasic_parser::parse(src).expect("parses");
    let mut outputs = Vec::new();
    for (mode, expected_native) in [("1", 1), ("0", 0)] {
        unsafe { std::env::set_var("OXB_JIT", mode) };
        let mut output = Buf(String::new());
        let mut interpreter = Interpreter::new(&program, &mut output);
        interpreter.run().expect("program runs");
        assert_eq!(
            interpreter.native_loop_run_count(),
            expected_native,
            "JIT={mode}"
        );
        assert_eq!(interpreter.callback_loop_run_count(), 0, "JIT={mode}");
        drop(interpreter);
        outputs.push(output.0.split_whitespace().collect::<Vec<_>>().join(" "));
    }
    assert_eq!(outputs[0], outputs[1]);
    assert_eq!(outputs[0], "12345678 8");
}

#[cfg(feature = "jit")]
#[test]
fn numeric_long_for_each_exit_for_matches_interpreter() {
    let src = r#"
Dim values(2) As Long, value As Long, total As Long, i As Long
values(0) = 4
values(1) = 5
values(2) = 6
For Each value In values
  total = total + 1
  If value = 4 Then Exit For
Next value
Print value
Print total

For Each value In values
  total = total + 1
  If value = 5 Then Exit For
Next value
Print value
Print total

For Each value In values
  total = total + 1
  If value = 6 Then Exit For
Next value
Print value
Print total

total = 0
For Each value In values
  For i = 1 To 3
    Exit For
  Next i
  total = total + 1
Next value
Print total
Print value

For Each value In values
  If value = 4 Then
    Exit For
  Else
    Exit For
  End If
Next value
Print value

For Each value In values
  Select Case value
    Case 4
      Exit For
    Case Else
      Exit For
  End Select
Next value
Print value
"#;
    let _guard = JIT_MODE_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let _restore = RestoreJitEnv(std::env::var_os("OXB_JIT"));
    let program = oxbasic_parser::parse(src).expect("parses");
    let mut outputs = Vec::new();
    for (mode, expected_native) in [("1", 6), ("0", 0)] {
        unsafe { std::env::set_var("OXB_JIT", mode) };
        let mut output = Buf(String::new());
        let mut interpreter = Interpreter::new(&program, &mut output);
        interpreter.run().expect("program runs");
        assert_eq!(
            interpreter.native_loop_run_count(),
            expected_native,
            "JIT={mode}"
        );
        assert_eq!(
            interpreter.callback_loop_run_count(),
            0,
            "native Exit For shouldn't use callbacks, JIT={mode}"
        );
        drop(interpreter);
        outputs.push(output.0.split_whitespace().collect::<Vec<_>>().join(" "));
    }
    assert_eq!(outputs[0], outputs[1]);
    assert_eq!(outputs[0], "4 1 5 3 6 6 3 6 4 4");
}

#[cfg(feature = "jit")]
#[test]
fn for_each_callback_propagates_errors_and_respects_on_error_fallback() {
    let _guard = JIT_MODE_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let _restore = RestoreJitEnv(std::env::var_os("OXB_JIT"));

    let error_src = r#"
Dim items, value As Long
items = Array(1, 2, 3)
For Each value In items
  Print Asc("")
Next value
"#;
    let error_program = oxbasic_parser::parse(error_src).expect("parses");
    let mut error_outputs = Vec::new();
    for (mode, expected_callbacks) in [("1", 1), ("0", 0)] {
        unsafe { std::env::set_var("OXB_JIT", mode) };
        let mut output = Buf(String::new());
        let mut interpreter = Interpreter::new(&error_program, &mut output);
        assert!(interpreter.run().is_err(), "JIT={mode}");
        assert_eq!(
            interpreter.callback_loop_run_count(),
            expected_callbacks,
            "JIT={mode}"
        );
        drop(interpreter);
        error_outputs.push(output.0);
    }
    assert_eq!(error_outputs[0], error_outputs[1]);

    let trapped_src = r#"
Dim items, value As Long
items = Array(1, 2, 3)
On Error Resume Next
For Each value In items
  Print Asc("")
Next value
Print Err.Number
"#;
    let trapped_program = oxbasic_parser::parse(trapped_src).expect("parses");
    for (mode, expected_callbacks) in [("1", 0), ("0", 0)] {
        unsafe { std::env::set_var("OXB_JIT", mode) };
        let mut output = Buf(String::new());
        let mut interpreter = Interpreter::new(&trapped_program, &mut output);
        interpreter.run().expect("handled runtime error");
        assert_eq!(
            interpreter.callback_loop_run_count(),
            expected_callbacks,
            "error trapping falls back, JIT={mode}"
        );
        drop(interpreter);
        assert_eq!(output.0, " 5 \n", "JIT={mode}");
    }
}

#[test]
fn non_numeric_while_callback_propagates_interpreter_errors() {
    let src = "Dim text As String\ntext = \"x\"\nWhile text <> \"done\"\n  Print Asc(\"\")\n  text = \"done\"\nWend\n";
    let (jit, interpreted) = run_both_modes(src);
    assert_eq!(jit, interpreted);
    assert!(jit.contains("runtime error 5"), "{jit}");
}

#[test]
fn callback_while_runs_array_builtins_and_user_functions() {
    let src = r#"
Dim items, i As Long, joined As String
Function HasMore(n As Long) As Boolean
  HasMore = n <= UBound(items)
End Function
items = Array("red", "green", "blue")
i = 0
joined = ""
While HasMore(i)
  joined = joined & items(i)
  i = i + 1
Wend
Print joined
"#;
    let (jit, interpreted) = run_both_modes(src);
    assert_eq!(jit, interpreted);
    assert_eq!(jit, "redgreenblue");
}

#[test]
fn callback_while_runs_json_builtins_with_jit_and_interpreter() {
    let src = r#"
Dim data, items, i As Long, total As Long
data = JsonParse("{""items"":[{""value"":2},{""value"":3}]}")
items = JsonGet(data, "items")
i = 0
total = 0
While i < JsonLength(items)
  total = total + JsonGet(JsonAt(items, i), "value")
  i = i + 1
Wend
Print total
i = 0
total = 0
For i = 0 To JsonLength(items) - 1
  total = total + JsonGet(JsonAt(items, i), "value")
Next i
Print total
Print JsonStringify(data)
"#;
    let (jit, interpreted) = run_both_modes(src);
    assert_eq!(jit, interpreted);
    assert_eq!(jit, "5 5 {\"items\":[{\"value\":2},{\"value\":3}]}");
}

#[test]
fn file_io_in_a_counted_loop_inside_a_sub_matches_jit_and_interpreter() {
    let path = std::env::temp_dir().join(format!("oxbasic-jit-files-{}.txt", std::process::id()));
    let path = path.to_string_lossy().replace('"', "\"\"");
    let src = format!(
        "Sub SaveRows()\n\
           Dim i As Long\n\
           Open \"{path}\" For Output As #1\n\
           For i = 1 To 4\n\
             Print #1, i\n\
           Next i\n\
           Close #1\n\
         End Sub\n\
         SaveRows\n\
         Open \"{path}\" For Input As #2\n\
         Dim total As Long, line As String\n\
         For i = 1 To 4\n\
           Line Input #2, line\n\
           total = total + Val(line)\n\
         Next i\n\
         Close #2\n\
         Kill \"{path}\"\n\
         Print total\n"
    );
    let (jit, interpreted) = run_both_modes(&src);
    assert_eq!(jit, interpreted);
    assert_eq!(jit, "10");
}

#[test]
fn callback_while_preserves_exit_do_and_nested_while_flow() {
    let src = r#"
Dim text As String, outer As Long, inner As Long
text = ""
outer = 0
While True
  outer = outer + 1
  inner = 0
  While inner < 2
    text = text & "x"
    inner = inner + 1
  Wend
  If outer = 3 Then Exit Do
Wend
Print text
Print outer
"#;
    let (jit, interpreted) = run_both_modes(src);
    assert_eq!(jit, interpreted);
    assert_eq!(jit, "xxxxxx 3");
}

/// Long loops, which the JIT compiles, must print what they print with the
/// loop made too short to compile and the total scaled up by running it in
/// pieces: each pair of programs reaches the same totals.
#[test]
fn long_compiled_loops_give_the_same_totals_as_short_interpreted_ones() {
    // 5000 trips: compiled. The same sum built from 50 loops of 100 trips (each
    // below the threshold, so interpreted).
    let compiled = run("For i = 1 To 5000\n  s = s + i Mod 7 - i \\ 3\nNext i\nPrint s\nPrint i\n");
    let pieces = run(
        "For k = 0 To 49\n  For i = k * 100 + 1 To k * 100 + 100\n    s = s + i Mod 7 - i \\ 3\n  Next i\nNext k\nPrint s\nPrint i\n",
    );
    assert_eq!(compiled, pieces);
    assert!(!compiled.contains("ERR"), "{compiled}");
}

#[test]
fn a_compiled_loop_leaves_the_counter_and_other_variables_as_the_interpreter_does() {
    let out = run("a = 3\nFor i = 10 To 5000 Step 7\n  a = a + 1\nNext i\nPrint a\nPrint i\n");
    assert_eq!(out, " 716 \n 4994 \n");
}

#[test]
fn an_overflowing_long_loop_still_gives_the_interpreters_answer() {
    // the interpreter promotes past Long; compiled code must hand the loop back
    let out = run("s = 2000000000\nFor i = 1 To 3000\n  s = s + 1000000\nNext i\nPrint s\n");
    assert_eq!(out, " 5000000000 \n");
}

#[test]
fn a_loop_that_prints_or_calls_runs_in_the_interpreter() {
    let out = run("For i = 1 To 2000\n  If i = 2000 Then Print i\nNext i\n");
    assert_eq!(out, " 2000 \n");
}

#[test]
fn a_zero_step_is_still_the_interpreters_error() {
    let out = run("z = 0\nFor i = 1 To 5000 Step z\nNext i\n");
    assert!(out.starts_with("ERR"), "{out}");
}

#[test]
fn select_case_value_and_else_arms_match_interpreter() {
    let src = "Dim i As Long, r As Long, t As Long\nt = 0\nFor i = 1 To 9\n  Select Case i Mod 3\n    Case 0\n      r = 100\n    Case 1\n      r = 201\n    Case Else\n      r = r + i\n  End Select\n  t = t + r\nNext i\nPrint r\nPrint t\n";
    let (jit, interpreted) = run_both_modes(src);
    assert_eq!(jit, interpreted);
    assert_eq!(jit, "100 1521");
}

#[test]
fn select_case_value_lists_ranges_and_is_match_interpreter() {
    let src = "Dim i As Long, a As Long, b As Long, c As Long\nFor i = 1 To 12\n  Select Case i\n    Case 1, 2\n      a = a + 1\n    Case 3 To 5\n      b = b + 1\n    Case Is > 10\n      c = c + 1\n  End Select\nNext i\nPrint a\nPrint b\nPrint c\n";
    let (jit, interpreted) = run_both_modes(src);
    assert_eq!(jit, interpreted);
    assert_eq!(jit, "2 3 2");
}

#[test]
fn select_case_only_assignment_is_written_back() {
    let src = "Dim i As Long, only_in_case As Long\nFor i = 1 To 5\n  Select Case i\n    Case Is >= 3\n      only_in_case = only_in_case + i\n  End Select\nNext i\nPrint only_in_case\n";
    let (jit, interpreted) = run_both_modes(src);
    assert_eq!(jit, interpreted);
    assert_eq!(jit, "12");
}

#[test]
fn a_compiled_sum_prints_the_interpreters_total() {
    let src = "Dim i As Long, t As Long\nt = 0\nFor i = 1 To 100\n  t = t + i\nNext i\nPrint t\nPrint i\n";
    assert_eq!(out(src), "5050 100");
}

#[test]
fn a_compiled_negative_step_keeps_the_last_counter_value() {
    let src = "Dim i As Long, t As Long\nt = 0\nFor i = 5 To 1 Step -1\n  t = t + i\nNext i\nPrint t\nPrint i\n";
    assert_eq!(out(src), "15 1");
}

#[test]
fn a_compiled_loop_past_2_to_the_53_is_exact() {
    let src = "Dim k As Long, n As Long\nn = 0\nFor k = 9007199254740990 To 9007199254740996\n  n = n + 1\nNext k\nPrint n\nPrint k\n";
    assert_eq!(out(src), "7 9007199254740996");
}

#[test]
fn a_while_with_a_read_only_long_limit_matches_the_interpreter() {
    // `lim` is a Long the body never assigns: it is read as an f64 by the
    // compiled float loop. The same program with the JIT off is the reference.
    let src = "Dim x As Double, lim As Long\nlim = 50\nx = 0.5\nWhile x < lim\n  x = x * 1.5 + 0.25\nWend\nPrint x\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn a_sub_call_that_changes_a_global_is_seen_by_the_rest_of_the_pass() {
    let src = "Dim total As Long, i As Long\ntotal = 0\nSub Bump(n As Long)\n  total = total + n\nEnd Sub\nFor i = 1 To 3\n  total = total + i\n  Bump i\n  total = total + 100\nNext i\nPrint total\n";
    // pass 1: 0+1=1, Bump 1 -> 2, +100 -> 102
    // pass 2: 102+2=104, Bump 2 -> 106, +100 -> 206
    // pass 3: 206+3=209, Bump 3 -> 212, +100 -> 312
    assert_eq!(out(src), "312");
}

#[test]
fn exit_for_after_a_sub_call_leaves_the_counter_at_its_pass() {
    let src = "Dim i As Long\nSub Note(n As Long)\n  Print n\nEnd Sub\nFor i = 1 To 10\n  Note i\n  If i = 3 Then Exit For\nNext i\nPrint i\n";
    assert_eq!(out(src), "1 2 3 3");
}

#[test]
fn the_counter_after_a_paused_loop_is_its_last_pass_value() {
    let src = "Dim i As Long\nSub Nothing1(n As Long)\nEnd Sub\nFor i = 2 To 6 Step 2\n  Nothing1 i\nNext i\nPrint i\n";
    assert_eq!(out(src), "6");
}

#[test]
fn a_mixed_long_and_double_while_matches_the_interpreter() {
    let src = "Dim maxiter As Long, k As Long\nDim zr As Double, zi As Double, ci As Double\nmaxiter = 64\nci = 0.35\nzr = 0.0\nzi = 0.0\nk = 0\nWhile (zr * zr + zi * zi <= 4.0) And (k < maxiter)\n  zi = 2.0 * zr * zi + ci\n  zr = zr * zr - zi * zi\n  k = k + 1\nWend\nPrint k\nPrint zr\nPrint zi\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn a_mixed_while_stores_whole_doubles_as_doubles() {
    let src = "Dim d As Double, k As Long\nd = 1.0\nk = 0\nWhile k < 4\n  d = d * 2.0\n  k = k + 1\nWend\nPrint d\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn a_while_inside_a_sub_matches_the_interpreter() {
    let src = "Dim r As Long\nSub CountUp(n As Long)\n  Dim k As Long\n  k = 0\n  While k < n\n    k = k + 3\n  Wend\n  r = r + k\nEnd Sub\nr = 0\nCountUp 7\nCountUp 10\nPrint r\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
    assert_eq!(compiled, "21");
}

#[test]
fn a_mixed_while_inside_a_sub_matches_the_interpreter() {
    let src = "Dim outk As Long\nSub Escape(ci As Double)\n  Dim k As Long, maxiter As Long\n  Dim zr As Double, zi As Double\n  maxiter = 64\n  zr = 0.0\n  zi = 0.0\n  k = 0\n  While (zr * zr + zi * zi <= 4.0) And (k < maxiter)\n    zi = 2.0 * zr * zi + ci\n    zr = zr * zr - zi * zi\n    k = k + 1\n  Wend\n  outk = outk + k\nEnd Sub\noutk = 0\nEscape 0.35\nEscape -0.75\nPrint outk\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn a_while_with_a_breakpoint_set_pauses_and_still_matches() {
    use std::collections::HashSet;
    use std::sync::{Arc, Mutex};
    let src = "Dim n As Long, k As Long\nn = 0\nk = 0\nWhile n < 5\n  n = n + 1\n  k = k + 10\nWend\nPrint n\nPrint k\n";
    let prog = oxbasic_parser::parse(src).expect("parses");
    let mut b = Buf(String::new());
    let mut it = Interpreter::new(&prog, &mut b);
    let bps: Arc<Mutex<HashSet<usize>>> = Arc::new(Mutex::new(HashSet::from([5])));
    it.set_breakpoints(bps);
    let pauses = Arc::new(Mutex::new(0));
    let counted = pauses.clone();
    it.set_debug_hook(Box::new(move |_info: &PausedInfo| {
        *counted.lock().unwrap() += 1;
        DebugAction::Continue
    }));
    it.run().expect("the program runs");
    assert_eq!(b.0.split_whitespace().collect::<Vec<_>>().join(" "), "5 50");
    assert!(
        *pauses.lock().unwrap() >= 1,
        "the breakpoint paused execution"
    );
}

#[test]
fn a_comparison_assigned_to_an_undeclared_name_matches() {
    let src = "Dim i As Long, v\nv = 0\nFor i = 1 To 3\n  v = (i < 2)\nNext i\nPrint v\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
    assert_eq!(compiled, "False");
}

#[test]
fn logical_and_bitwise_values_match_the_interpreter() {
    let src = "Dim i As Long, a As Long, b As Long, r As Long\na = 12\nb = 10\nr = 0\nFor i = 1 To 4\n  r = a And b\n  r = r Or 3\n  r = r Xor 6\n  r = Not r\n  r = -r\nNext i\nPrint r\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn every_logical_operator_in_an_if_guard_matches() {
    let src = "Dim i As Long, n As Long\nn = 0\nFor i = 1 To 12\n  If (i Mod 3 = 0) And (i Mod 4 = 0) Then n = n + 1\n  If (i < 3) Or (i > 9) Then n = n + 10\n  If (i < 6) Xor (i Mod 2 = 0) Then n = n + 100\n  If (i > 5) Eqv (i Mod 2 = 1) Then n = n + 1000\n  If (i < 2) Imp (i < 10) Then n = n + 10000\n  If Not (i Mod 5 = 0) Then n = n + 100000\nNext i\nPrint n\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn a_long_while_condition_with_and_and_not_matches() {
    let src = "Dim a As Long, b As Long\na = 0\nb = 10\nWhile (a < 20) And Not (b = 0)\n  a = a + 3\n  b = b - 1\nWend\nPrint a\nPrint b\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn a_float_while_condition_with_xor_and_not_matches() {
    let src = "Dim x As Double, y As Double\nx = 0.5\ny = 4.0\nWhile Not (x > 10.0) Xor (y < 0.0)\n  x = x * 1.7\n  y = y - 0.9\nWend\nPrint x\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn a_mixed_while_condition_with_not_matches() {
    let src = "Dim maxiter As Long, k As Long\nDim zr As Double, zi As Double, ci As Double\nmaxiter = 64\nci = 0.35\nzr = 0.0\nzi = 0.0\nk = 0\nWhile Not ((zr * zr + zi * zi > 4.0) Or (k >= maxiter))\n  zi = 2.0 * zr * zi + ci\n  zr = zr * zr - zi * zi\n  k = k + 1\nWend\nPrint k\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn an_array_element_store_matches_the_interpreter() {
    let src = "Dim squares(9) As Long\nDim i As Long\nFor i = 0 To 9\n  squares(i) = i * i\nNext i\nFor i = 0 To 9\n  Print squares(i);\nNext\nPrint \"\"\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
    assert_eq!(compiled, "0 1 4 9 16 25 36 49 64 81");
}

#[test]
fn an_array_read_in_the_loop_matches_the_interpreter() {
    let src = "Dim a(9) As Long\nDim i As Long, total As Long\nFor i = 0 To 9\n  a(i) = i + 1\nNext i\ntotal = 0\nFor i = 0 To 9\n  a(i) = a(i) + a(9 - i)\n  total = total + a(i)\nNext i\nPrint total\nPrint a(0)\nPrint a(9)\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn an_out_of_bounds_array_index_raises_error_9() {
    let src = "Dim a(9) As Long\nDim i As Long\nFor i = 0 To 10\n  a(i) = i\nNext i\nPrint a(0)\n";
    // The run ends in error 9 in both modes: compare the public error output.
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
    assert!(
        compiled.contains("subscript out of range"),
        "error 9: {compiled}"
    );
}

#[test]
fn an_untouched_array_element_keeps_its_variant() {
    let src = "Dim v(4)\nDim i As Long\nFor i = 0 To 1\n  v(i) = i + 1\nNext i\nPrint v(0)\nPrint v(1)\nPrint v(2)\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn a_sub_call_after_an_array_store_sees_it() {
    let src = "Dim a(3) As Long\nDim i As Long, total As Long\nSub Bump(n As Long)\n  total = total + a(n)\nEnd Sub\nFor i = 0 To 3\n  a(i) = i * 10\n  Bump i\nNext i\nPrint total\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn a_two_dimensional_array_in_a_loop_matches_the_interpreter() {
    let src = "Dim m(3, 4) As Long\nDim i As Long, j As Long, total As Long\nFor i = 0 To 3\n  For j = 0 To 4\n    m(i, j) = i * 10 + j\n  Next j\nNext i\ntotal = 0\nFor i = 0 To 3\n  total = total + m(i, 4) - m(i, 0)\nNext i\nPrint total\nPrint m(2, 3)\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
    assert_eq!(compiled, "16 23");
}

#[test]
fn a_two_dimensional_array_store_and_read_match_the_interpreter() {
    let src = "Dim g(2, 3) As Long\nDim i As Long, j As Long, t As Long\nFor i = 0 To 2\n  For j = 0 To 3\n    g(i, j) = i * 10 + j\n  Next j\nNext i\nt = 0\nFor i = 0 To 2\n  t = t + g(i, 3) - g(i, 0)\nNext i\nPrint t\nPrint g(1, 2)\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
    assert_eq!(compiled, "9 12");
}

#[test]
fn a_two_dimensional_array_with_option_base_1_matches_the_interpreter() {
    let src = "Option Base 1\nDim m(3, 2) As Long\nDim i As Long, j As Long, s As Long\nFor i = 1 To 3\n  For j = 1 To 2\n    m(i, j) = i * j\n  Next j\nNext i\ns = 0\nFor i = 1 To 3\n  s = s + m(i, 2) * m(i, 1)\nNext i\nPrint s\nPrint m(3, 2)\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
    // s = (1*2)(1) + (2*2)(2) + (3*2)(3) = 2 + 8 + 18
    assert_eq!(compiled, "28 6");
}

#[test]
fn a_two_dimensional_index_out_of_range_raises_error_9_in_both_modes() {
    // the column index runs past its bound while the row is in range
    let src = "Dim g(2, 2) As Long\nDim i As Long\nFor i = 0 To 5\n  g(1, i) = i\nNext i\nPrint g(1, 0)\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
    assert!(
        compiled.contains("subscript out of range"),
        "error 9: {compiled}"
    );
}

#[test]
fn an_untouched_two_dimensional_element_keeps_its_variant() {
    let src = "Dim v(2, 2)\nDim i As Long\nFor i = 0 To 1\n  v(i, i) = i + 1\nNext i\nPrint v(0, 0)\nPrint v(1, 1)\nPrint v(2, 2)\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn a_one_dimensional_array_still_matches_after_the_change() {
    let src =
        "Dim a(4) As Long\nDim i As Long\nFor i = 0 To 4\n  a(i) = i * 3\nNext i\nPrint a(4)\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
    assert_eq!(compiled, "12");
}

#[test]
fn a_nested_loop_sum_matches_the_interpreter() {
    let src = "Dim i As Long, j As Long, t As Long\nt = 0\nFor i = 1 To 40\n  For j = 1 To 30\n    t = t + i * j\n  Next j\nNext i\nPrint t\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
    // (1+..+40)(1+..+30) = 820 * 465
    assert_eq!(compiled, "381300");
}

#[test]
fn nested_loops_keep_both_counters_as_the_interpreter_leaves_them() {
    let src = "Dim i As Long, j As Long, t As Long\nt = 0\nFor i = 1 To 4\n  For j = 1 To 3\n    t = t + 1\n  Next j\nNext i\nPrint i\nPrint j\nPrint t\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
    // i keeps its last pass value (4); j its last value (3); t = 4 * 3
    assert_eq!(compiled, "4 3 12");
}

#[test]
fn a_nested_loop_with_a_negative_inner_step_matches_the_interpreter() {
    let src = "Dim i As Long, j As Long, t As Long\nt = 0\nFor i = 1 To 3\n  For j = 5 To 1 Step -2\n    t = t + i * j\n  Next j\nNext i\nPrint t\nPrint j\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn an_inner_loop_with_no_passes_leaves_its_counter_alone() {
    // the inner loop runs 0 times when the outer counter is past its end
    let src = "Dim i As Long, j As Long, t As Long\nj = 77\nt = 0\nFor i = 1 To 3\n  For j = i To 0\n    t = t + 1\n  Next j\nNext i\nPrint t\nPrint j\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
    assert_eq!(compiled, "0 77");
}

#[test]
fn a_nested_loop_over_a_two_dimensional_array_matches_the_interpreter() {
    let src = "Dim g(4, 4) As Long\nDim i As Long, j As Long, t As Long\nFor i = 0 To 4\n  For j = 0 To 4\n    g(i, j) = i * 5 + j\n  Next j\nNext i\nt = 0\nFor i = 0 To 4\n  For j = 0 To 4\n    t = t + g(j, i)\n  Next j\nNext i\nPrint t\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
    assert_eq!(compiled, "300");
}

#[test]
fn a_nested_inner_overflow_refuses_and_matches_the_interpreter() {
    // the inner counter steps past the Long range on the last pass
    let src = "Dim i As Long, j As Long, t As Long\nt = 0\nFor i = 1 To 2\n  For j = 9223372036854775806 To 9223372036854775807\n    t = t + 1\n  Next j\nNext i\nPrint t\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn a_nested_loop_with_a_variable_positive_step_matches_the_interpreter() {
    let src = "Dim i As Long, j As Long, s As Long, t As Long\ns = 3\nt = 0\nFor i = 1 To 4\n  For j = 1 To 20 Step s\n    t = t + j\n  Next j\nNext i\nPrint t\nPrint j\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn a_nested_loop_with_a_variable_negative_step_matches_the_interpreter() {
    let src = "Dim i As Long, j As Long, s As Long, t As Long\ns = -2\nt = 0\nFor i = 1 To 3\n  For j = 9 To 1 Step s\n    t = t + i * j\n  Next j\nNext i\nPrint t\nPrint j\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn an_inner_step_that_changes_between_outer_passes_matches_the_interpreter() {
    // the step is read on each entry to the inner loop, so it changes per pass
    let src = "Dim i As Long, j As Long, s As Long, t As Long\nt = 0\nFor i = 1 To 4\n  s = i\n  For j = 1 To 12 Step s\n    t = t + j\n  Next j\nNext i\nPrint t\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn a_zero_variable_inner_step_is_the_interpreters_error() {
    // a zero step raises the interpreter's error 92, in both modes
    let src = "Dim i As Long, j As Long, s As Long, t As Long\ns = 0\nt = 0\nFor i = 1 To 2\n  For j = 1 To 5 Step s\n    t = t + 1\n  Next j\nNext i\nPrint t\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
    assert!(
        compiled.starts_with("ERR") || compiled.contains("zero"),
        "{compiled}"
    );
}

#[test]
fn a_mixed_for_loop_sums_doubles_and_matches_the_interpreter() {
    let src = "Dim i As Long, t As Double\nt = 0.0\nFor i = 1 To 5000\n  t = t + i * 0.5\nNext i\nPrint t\nPrint i\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn a_mixed_for_loop_using_int_matches_the_interpreter() {
    // Int floors, so negative fractions go down (-2.5 becomes -3), as the
    // interpreter's floor does; the compiled loop must agree on every pass
    let src = "Dim i As Long, d As Double, t As Double\nt = 0.0\nFor i = -40 To 40\n  d = i * 0.37 - 4.2\n  t = t + Int(d)\nNext i\nPrint t\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn a_mixed_for_loop_with_a_negative_step_matches_the_interpreter() {
    let src = "Dim i As Long, d As Double\nd = 1.0\nFor i = 3000 To 1 Step -1\n  d = d * 1.0001 + 0.5\nNext i\nPrint d\nPrint i\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn mixed_for_loops_using_sin_cos_tan_atn_exp_log_match_the_interpreter() {
    // each math function in a compiled loop must print what the interpreter prints
    let src = "Dim i As Long, t As Double\nt = 0.0\nFor i = 1 To 3000\n  t = t + Sin(i * 0.01) + Cos(i * 0.02) + Tan(i * 0.001) + Atn(i * 0.5) + Exp(i * 0.0001) + Log(i)\nNext i\nPrint t\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn a_mixed_for_loop_log_of_zero_refuses_and_the_interpreter_raises_its_error() {
    // Log of zero is outside the function's domain: the compiled run refuses,
    // and the interpreter raises the same error in both modes
    let src =
        "Dim i As Long, t As Double\nt = 0.0\nFor i = 0 To 3\n  t = t + Log(i)\nNext i\nPrint t\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[cfg(feature = "jit")]
#[test]
fn arithmetic_operators_in_the_native_for_subsets_are_covered() {
    // The Long subset covers unary negation, +, -, *, \\, and Mod. The mixed
    // subset covers / while retaining the interpreter's Double result type.
    assert_native_runs(
        r#"
Dim i As Long, total As Long, product As Long, quotient As Long, remainder As Long
Dim fraction As Double
For i = 1 To 5
  total = total + i + (-i)
  product = i * 3 - i
  quotient = i \ 2
  remainder = i Mod 3
Next i
For i = 1 To 5
  fraction = (i * 0.5) / 3
Next i
Print total
Print product
Print quotient
Print remainder
Print fraction
"#,
        "0 10 2 2 0.8333333333333334",
        2,
    );
}

#[cfg(feature = "jit")]
#[test]
fn exponentiation_in_a_long_for_body_compiles_natively() {
    // `^` with whole results below 2^53 stays `Long`, so the all-`Long` loop
    // compiles and gives the interpreter's answer
    assert_native_runs(
        r#"
Dim i As Long, total As Long
For i = 1 To 5
  total = total + i ^ 2
Next i
Print total
"#,
        "55",
        1,
    );
}

#[cfg(feature = "jit")]
#[test]
fn exponentiation_whose_result_is_not_a_long_falls_back_to_the_interpreter() {
    // `2 ^ -1` is 0.5: the interpreter's `Pow` makes a `Double`, so the
    // compiled `Long` run refuses that pass and the interpreter answers
    let src = "Dim i As Long, p As Long\np = 0\nFor i = 1 To 4\n  p = 2 ^ -1\nNext i\nPrint p\n";
    let (jit, interpreted) = run_both_modes(src);
    assert_eq!(jit, interpreted);
}

#[cfg(feature = "jit")]
#[test]
fn a_long_while_loop_with_exponentiation_compiles_natively() {
    assert_native_runs(
        r#"
Dim k As Long, p As Long
k = 0
p = 2
While k < 5
  p = p ^ 2
  k = k + 1
Wend
Print p
"#,
        "4294967296",
        1,
    );
}

#[cfg(feature = "jit")]
#[test]
fn exponentiation_in_a_mixed_for_body_compiles_natively() {
    // `^` in a `Double` expression compiles to a native `powf` call, the same
    // operation the interpreter's `Pow` uses
    assert_native_runs(
        r#"
Dim i As Long, t As Double
t = 0.0
For i = 1 To 12
  t = t + i ^ 2
Next i
Print t
"#,
        "650",
        1,
    );
}

#[cfg(feature = "jit")]
#[test]
fn exponentiation_with_a_fractional_exponent_compiles_natively() {
    assert_native_runs(
        r#"
Dim i As Long, t As Double
t = 0.0
For i = 1 To 8
  t = 2.0 ^ (i / 4.0)
Next i
Print t
"#,
        "4",
        1,
    );
}

#[cfg(feature = "jit")]
#[test]
fn exponentiation_in_a_mixed_while_body_compiles_natively() {
    assert_native_runs(
        r#"
Dim k As Long, x As Double
k = 0
x = 1.5
While k < 6
  x = x ^ 1.5 + 0.125
  k = k + 1
Wend
Print x
"#,
        "234.99507294320108",
        1,
    );
}

#[cfg(feature = "jit")]
#[test]
fn exponentiation_in_a_mixed_loop_matches_the_interpreter() {
    // fractional and negative exponents, a Double base, and `^` nested in the
    // arithmetic: the compiled and interpreted runs print the same values
    let src = "Dim i As Long, a As Double, b As Double\na = 0.0\nb = 0.0\nFor i = -4 To 8\n  a = a + 2.0 ^ (i / 2.0)\n  b = b + (-1.5) ^ i\nNext i\nPrint a\nPrint b\n";
    let (jit, interpreted) = run_both_modes(src);
    assert_eq!(jit, interpreted);
    assert!(!jit.is_empty());
}

#[test]
fn a_mixed_for_loop_inside_a_sub_matches_the_interpreter() {
    // the loop runs in a Sub's frame: the same answer as the interpreter, in both modes
    let src = "Dim total As Double\nSub Work()\n  Dim i As Long, t As Double\n  t = 0.0\n  For i = 1 To 3000\n    t = t + Sin(i * 0.01) + i * 0.5\n  Next i\n  total = t\nEnd Sub\nWork\nPrint total\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn a_mixed_for_loop_with_an_if_matches_the_interpreter() {
    // an If inside a mixed loop, with a Double accumulator and a Long test
    let src = "Dim i As Long, t As Double, u As Double\nt = 0.0\nu = 0.0\nFor i = 1 To 3000\n  If i Mod 3 = 0 Then\n    t = t + i * 0.5\n  Else\n    u = u + 1.25\n  End If\nNext i\nPrint t\nPrint u\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn a_mixed_for_loop_with_an_if_inside_a_sub_matches_the_interpreter() {
    let src = "Dim total As Double\nSub Work()\n  Dim i As Long, t As Double\n  t = 0.0\n  For i = 1 To 3000\n    If Sin(i * 0.01) > 0.0 Then t = t + i * 0.5\n  Next i\n  total = t\nEnd Sub\nWork\nPrint total\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn a_mixed_for_loop_with_mod_and_intdiv_matches_the_interpreter() {
    // Mod takes the sign of the dividend and \ truncates toward zero, on negative
    // operands too, as the interpreter does
    let src = "Dim i As Long, t As Double, m As Long, q As Long\nt = 0.0\nm = 0\nq = 0\nFor i = -40 To 40\n  m = i Mod 7\n  q = i \\ 3\n  t = t + m * 0.5 + q\nNext i\nPrint t\nPrint m\nPrint q\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn a_mixed_for_loop_with_rgb_matches_the_interpreter() {
    // RGB packs three 0-255 channels; the compiled loop must give the same sum
    let src = "Dim i As Long, s As Double, c As Long\ns = 0.0\nFor i = 0 To 255\n  c = RGB(i, 255 - i, i Mod 100)\n  s = s + c\nNext i\nPrint s\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn a_mixed_for_loop_with_an_out_of_range_rgb_channel_raises_the_same_error() {
    // a channel past 255 is the interpreter's error 5, in both modes
    let src = "Dim i As Long, s As Double, c As Long\ns = 0.0\nFor i = 250 To 260\n  c = RGB(i, 0, 0)\n  s = s + c\nNext i\nPrint s\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
}

#[test]
fn a_mixed_for_reading_and_writing_an_array_matches_the_interpreter() {
    let src = "Dim a(69) As Long, i As Long, t As Double\nt = 0.0\nFor i = 0 To 69\n  a(i) = i\n  t = t + a(i) * 0.5\nNext i\nPrint t\nPrint a(69)\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
    assert_eq!(compiled, "1207.5 69");
}

#[test]
fn a_mixed_for_array_out_of_bounds_matches_interpreter_error() {
    let src = "Dim a(4) As Long, i As Long, t As Double\nt = 0.0\nFor i = 0 To 5\n  t = t + a(i) * 0.5\nNext i\nPrint t\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
    assert!(compiled.contains("subscript out of range"), "{compiled}");
}

#[test]
fn large_array_mask_writeback_is_bounded() {
    let src = "Dim a(215999) As Long, i As Long\nFor i = 0 To 215999\n  a(i) = i\nNext i\nPrint a(215999)\n";
    let (compiled, interpreted) = run_both_modes(src);
    assert_eq!(compiled, interpreted);
    assert_eq!(compiled, "215999");
}
