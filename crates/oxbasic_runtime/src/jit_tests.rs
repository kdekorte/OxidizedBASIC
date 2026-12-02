//! The JIT against the interpreter: every program runs both ways (JIT on and
//! off) and must print exactly the same, and the loops meant to be compiled
//! must have been.

use crate::{Interpreter, Output};

struct Buf(String);
impl Output for Buf {
    fn write(&mut self, s: &str) {
        self.0.push_str(s);
    }
}

/// The output of `src` (or its error) and how many loops ran compiled.
fn run(src: &str, jit: bool) -> (String, usize) {
    let prog = oxbasic_parser::parse(src).expect("parses");
    let mut buf = Buf(String::new());
    let runs;
    {
        let mut it = Interpreter::new(&prog, &mut buf);
        it.set_jit(jit);
        let result = it.run();
        runs = it.jit_loops_run();
        if let Err(e) = result {
            return (format!("ERROR {e}"), runs);
        }
    }
    (buf.0, runs)
}

/// Run `src` both ways; the output must match. Returns the compiled-loop count.
fn same(src: &str) -> usize {
    let (off, off_runs) = run(src, false);
    let (on, on_runs) = run(src, true);
    assert_eq!(off_runs, 0, "off: nothing compiled");
    assert_eq!(off, on, "JIT on and off differ for:\n{src}");
    on_runs
}

#[test]
fn a_for_loop_over_longs_matches() {
    let n = same("Dim s As Long\ns = 0\nFor i = 1 To 5000\n  s = s + i Mod 7 - i \\ 3\nNext i\nPrint s\nPrint i\n");
    assert_eq!(n, 1);
}

#[test]
fn the_mandelbrot_escape_loop_over_doubles_matches_and_is_compiled() {
    let src = "Dim zr As Double, zi As Double, zr2 As Double, zi2 As Double\n\
               Dim cr As Double, ci As Double, k As Long, total As Long, y As Long, x As Long\n\
               ci = 0.3\n\
               For y = 0 To 40\n\
                 For x = 0 To 60\n\
                   cr = -2.0 + x * 0.045\n\
                   zr = 0.0: zi = 0.0: zr2 = 0.0: zi2 = 0.0\n\
                   k = 0\n\
                   While (zr2 + zi2 <= 4.0) And (k < 128)\n\
                     zi = 2.0 * zr * zi + ci\n\
                     zr = zr2 - zi2 + cr\n\
                     zr2 = zr * zr\n\
                     zi2 = zi * zi\n\
                     k = k + 1\n\
                   Wend\n\
                   total = total + k\n\
                 Next x\n\
               Next y\n\
               Print total\n";
    assert!(same(src) > 0, "a loop was compiled");
}

#[test]
fn a_while_loop_that_runs_long_is_taken_over_part_way() {
    let n = same("Dim x As Double, n As Long\nx = 0.0\nn = 0\nWhile x < 5000.5\n  x = x + 1.0\n  n = n + 1\nWend\nPrint x\nPrint n\n");
    assert_eq!(n, 1);
}

#[test]
fn do_loops_with_either_test_match() {
    for src in [
        "Dim a As Double, n As Long\na = 1.0\nDo While a < 100000.0\n  a = a * 1.001\n  n = n + 1\nLoop\nPrint n\nPrint a\n",
        "Dim a As Double, n As Long\na = 1.0\nDo Until a >= 100000.0\n  a = a * 1.001\n  n = n + 1\nLoop\nPrint n\nPrint a\n",
        "Dim a As Double, n As Long\na = 1.0\nDo\n  a = a * 1.001\n  n = n + 1\nLoop While a < 100000.0\nPrint n\nPrint a\n",
        "Dim a As Double, n As Long\na = 1.0\nDo\n  a = a * 1.001\n  n = n + 1\nLoop Until a >= 100000.0\nPrint n\nPrint a\n",
    ] {
        assert_eq!(same(src), 1, "{src}");
    }
}

#[test]
fn doubles_assigned_to_a_long_are_rounded_as_the_interpreter_does() {
    same("Dim n As Long, x As Double\nx = 0.0\nFor i = 1 To 3000\n  x = x + 0.5\n  n = x\nNext i\nPrint n\nPrint x\n");
    same("Dim n As Long, x As Double\nx = -0.5\nFor i = 1 To 3000\n  x = x - 1.5\n  n = x\nNext i\nPrint n\n");
}

#[test]
fn undeclared_variables_keep_the_type_of_what_is_assigned() {
    same("s = 0\nFor i = 1 To 4000\n  s = s + 0.5\nNext i\nPrint s\nPrint TypeName(s)\n");
    same("s = 0\nFor i = 1 To 4000\n  s = s + 1\nNext i\nPrint s\nPrint TypeName(s)\n");
    // a Double that comes back to a whole number is a Long again
    same("s = 0.5\nFor i = 1 To 4000\n  s = s + 0.5\nNext i\nPrint s\nPrint TypeName(s)\n");
}

#[test]
fn a_for_loop_with_a_fractional_step_and_a_double_counter_matches() {
    same("Dim t As Double\nFor x = 0 To 1000 Step 0.25\n  t = t + x\nNext x\nPrint t\nPrint x\n");
    same("Dim t As Double\nFor x = 1000 To 0 Step -0.5\n  t = t + x\nNext x\nPrint t\nPrint x\n");
}

#[test]
fn division_and_comparisons_match() {
    same("Dim a As Double, c As Long\nFor i = 1 To 3000\n  a = a + 1 / i\n  If a > 5 And i Mod 2 = 0 Then c = c + 1\nNext i\nPrint a\nPrint c\n");
}

#[test]
fn what_the_interpreter_refuses_is_left_to_it() {
    // a zero divisor, a zero step and a Long overflow
    same("Dim d As Double\nFor i = 1 To 3000\n  d = 1 / (i - 2000)\nNext i\nPrint d\n");
    same("z = 0\nFor i = 1 To 3000 Step z\nNext i\nPrint i\n");
    same("Dim s As Long\ns = 2000000000\nFor i = 1 To 3000\n  s = s + 1000000\nNext i\nPrint s\n");
}

#[test]
fn a_loop_with_a_call_or_output_stays_in_the_interpreter() {
    let n = same("Function F(x)\n  F = x + 1\nEnd Function\nc = 0\nFor i = 1 To 3000\n  c = F(c)\nNext i\nPrint c\n");
    assert_eq!(n, 0);
    let n = same("For i = 1 To 3000\n  If i = 3000 Then Print i\nNext i\n");
    assert_eq!(n, 1, "the numeric Print branch compiles with its loop");
}

#[test]
fn a_loop_in_a_sub_and_one_entered_often_match() {
    same("Dim n As Long\nSub Work()\n  For k = 1 To 4000\n    n = n + k\n  Next k\nEnd Sub\nWork\nWork\nPrint n\nPrint k\n");
    let n = same("Dim t As Long, j As Long\nFor i = 1 To 200\n  For j = 1 To 40\n    t = t + i * j\n  Next j\nNext i\nPrint t\nPrint j\n");
    assert!(n > 0);
}

#[test]
fn integer_variables_wrap_and_widen_as_the_interpreter_does() {
    // an Integer sum is a Long, and storing it back cuts it to 16 bits
    let n = same("Dim i As Integer, t As Long\ni = 32000\nFor k = 1 To 3000\n  i = i + 1\n  t = t + i\nNext k\nPrint i\nPrint t\n");
    assert_eq!(n, 1);
    same("Dim i As Integer\nFor k = 1 To 3000\n  i = k * 7\nNext k\nPrint i\n");
    same("Dim i As Integer, j As Integer\nj = 7\nFor k = 1 To 3000\n  i = k \\ j + k Mod j\nNext k\nPrint i\n");
    same("Dim i As Integer, d As Double\nd = 2.5\nFor k = 1 To 3000\n  i = d\n  d = d + 1\nNext k\nPrint i\n");
}

#[test]
fn negating_an_integer_or_single_keeps_its_type() {
    same("Dim i As Integer, s As Single\ni = 5\ns = 1.5\nFor k = 1 To 3000\n  i = -i\n  s = -s\nNext k\nPrint i\nPrint s\n");
}

#[test]
fn single_variables_round_to_32_bits_and_their_sums_are_doubles() {
    let n = same("Dim s As Single, d As Double\ns = 0.1\nFor k = 1 To 3000\n  s = s + 0.1\n  d = d + s\nNext k\nPrint s\nPrint d\n");
    assert_eq!(n, 1);
    same("Dim s As Single\ns = 16777216\nFor k = 1 To 3000\n  s = s + 1\nNext k\nPrint s\n");
    same("Dim s As Single\ns = 1\nFor k = 1 To 3000\n  s = s * 1.0001\nNext k\nPrint s\n");
    // past the Single range it becomes infinity, as the interpreter's `as f32` does
    same("Dim s As Single\ns = 3E+38\nFor k = 1 To 3000\n  s = s * 2\nNext k\nPrint s\n");
}

#[test]
fn single_and_integer_in_comparisons_and_logic_match() {
    same("Dim s As Single, i As Integer, c As Long\ns = 0.5\ni = 3\nFor k = 1 To 3000\n  If s < i And i >= 3 Then c = c + 1\n  If Not (i = 3) Then c = c + 100\n  s = s + 0.001\nNext k\nPrint c\nPrint s\n");
    same("Dim i As Integer, c As Long\ni = 6\nFor k = 1 To 3000\n  c = c + (i And 3) + (i Or 1) + (Not i)\nNext k\nPrint c\n");
}

#[test]
fn single_and_integer_as_for_counters_match() {
    same("Dim i As Integer, t As Long\nFor i = 1 To 3000\n  t = t + i\nNext i\nPrint i\nPrint t\n");
    same("Dim s As Single, t As Double\nFor s = 0 To 1000 Step 0.5\n  t = t + s\nNext s\nPrint s\nPrint t\n");
}

#[test]
fn undeclared_variables_that_hold_an_integer_or_single_keep_their_type() {
    same("Dim a As Integer\na = 5\nb = a\nFor k = 1 To 3000\n  b = b + 1\nNext k\nPrint b\nPrint TypeName(b)\n");
    same("Dim a As Single\na = 2.5\nb = a\nFor k = 1 To 3000\n  b = -b\nNext k\nPrint b\nPrint TypeName(b)\n");
    same("Dim a As Single\na = 2.5\nb = a\nFor k = 1 To 3000\n  c = b\nNext k\nPrint c\nPrint TypeName(c)\n");
}

#[test]
fn the_new_integer_and_single_loops_were_in_fact_compiled() {
    for src in [
        "Dim i As Integer, t As Long\ni = 32000\nFor k = 1 To 3000\n  i = i + 1\n  t = t + i\nNext k\nPrint i\n",
        "Dim s As Single\ns = 1\nFor k = 1 To 3000\n  s = s * 1.0001\nNext k\nPrint s\n",
        "Dim i As Integer, s As Single\ni = 5\ns = 1.5\nFor k = 1 To 3000\n  i = -i\n  s = -s\nNext k\nPrint i\n",
        "Dim i As Integer, t As Long\nFor i = 1 To 3000\n  t = t + i\nNext i\nPrint i\n",
        "Dim a As Single\na = 2.5\nb = a\nFor k = 1 To 3000\n  b = -b\nNext k\nPrint b\n",
    ] {
        assert!(same(src) > 0, "not compiled: {src}");
    }
}

#[test]
fn a_wider_sweep_of_integer_and_single_expressions_matches() {
    // each body runs in a loop long enough to be compiled; the variables cover
    // declared and undeclared types, and the values reach edges (wrap-around,
    // rounding halves, huge and tiny magnitudes, negative zero)
    let bodies = [
        "i = i * 3 + 1",
        "i = i \\ 3 - k",
        "i = (k Mod 40000) - 20000",
        "i = i + k * 100",
        "s = s * 1.5 - 0.25",
        "s = s / 3 + 1",
        "s = s + 16777216",
        "s = -s + 0.5",
        "i = s",
        "s = i",
        "l = i * i",
        "l = i + s",
        "d = s * s",
        "d = s - i",
        "i = d",
        "i = d + 0.5",
        "l = s",
        "s = d",
        "i = -i",
        "s = 0 * -1",
        "d = s * 0 - 1",
        "l = i \\ 7 + i Mod 7",
        "l = (i And 255) Or (k And 15)",
        "l = Not i",
        "If s > i Then l = l + 1 Else l = l - 1",
        "If i = s Then l = l + 1",
        "If s <> d Then l = l + 1",
        "If Not (s >= d) Then l = l + 1",
    ];
    let starts = [
        ("0", "0", "0.5", "0"),
        ("32767", "-32768", "-0.5", "1"),
        ("-7", "3", "1E+20", "-2.5"),
        ("100", "2.5", "3E-30", "7"),
    ];
    for body in bodies {
        for (i0, l0, s0, d0) in starts {
            let src = format!(
                "Dim i As Integer, s As Single, l As Long, d As Double\n\
                 i = {i0}\nl = {l0}\ns = {s0}\nd = {d0}\n\
                 For k = 1 To 1500\n  {body}\nNext k\n\
                 Print i\nPrint s\nPrint l\nPrint d\n"
            );
            // an error (Long overflow, a divide by zero...) must be the same error
            same(&src);
        }
    }
}

#[test]
fn negating_the_most_negative_integer_or_long_widens_in_compiled_code_too() {
    // an Integer at its minimum becomes a Long, and a Long at its minimum a Double
    let n = same("Dim i As Integer, l As Long, t As Double\ni = -32768\nl = -2147483647 - 1\nFor k = 1 To 3000\n  t = t + (-i) + (-l)\nNext k\nPrint t\n");
    assert_eq!(n, 1, "compiled, not refused");
    same("m = -32768\nDim i As Integer\ni = m\nFor k = 1 To 3000\n  m = -i\nNext k\nPrint m\nPrint TypeName(m)\n");
    same("Dim l As Long\nl = -2147483647 - 1\nFor k = 1 To 3000\n  m = -l\nNext k\nPrint m\nPrint TypeName(m)\n");
}

#[test]
fn currency_date_and_byte_variables_match_the_interpreter() {
    // a Currency is held as a plain f64; Date + and - give a Date; a Byte is a Long
    assert!(same("Dim c As Currency, t As Currency\nc = 0.1\nFor k = 1 To 3000\n  t = t + c * 2\nNext k\nPrint t\nPrint TypeName(t)\n") > 0);
    assert!(same("Dim d As Date, e As Date\nd = 36526.5\nFor k = 1 To 3000\n  d = d + 1\n  e = d - 2\nNext k\nPrint d\nPrint e\nPrint TypeName(d - e)\n") > 0);
    assert!(same("Dim b As Byte, t As Long\nb = 200\nFor k = 1 To 3000\n  b = 200 + (k Mod 50)\n  t = t + b\nNext k\nPrint b\nPrint t\n") > 0);
}

#[test]
fn a_wider_sweep_over_currency_date_and_byte_matches() {
    let bodies = [
        "c = c + 0.1",
        "c = c * 1.001 + 0.5",
        "c = -c + 1",
        "c = c / 3",
        "c = c \\ 2 + 7",
        "l = c",
        "i = c",
        "c = l + i",
        "d = d + 1.5",
        "d = d - 0.25",
        "d = 40000 - d",
        "x = d - e",
        "x = d * 2",
        "x = -d",
        "e = d",
        "l = d",
        "d = x",
        "b = b + 1",
        "b = b * 3",
        "b = b - 300",
        "b = l",
        "b = x",
        "l = -b + (b And 15)",
        "l = Not b",
        "If c > d Then l = l + 1",
        "If b = l Then l = l + 2 Else l = l - 1",
        "If d <> e Then l = l + 3",
        "If c >= x Or b < i Then l = l + 4",
    ];
    let starts = [
        ("0", "0", "0", "0", "0", "0"),
        ("1.5", "36526.5", "255", "-7", "2.5", "100"),
        ("-0.00005", "1E+9", "0", "32767", "-0.5", "1"),
        (
            "922337203685477.5",
            "0",
            "128",
            "-32768",
            "3E+20",
            "-2147483647",
        ),
    ];
    for body in bodies {
        for (c0, d0, b0, i0, x0, l0) in starts {
            let src = format!(
                "Dim c As Currency, d As Date, e As Date, b As Byte, i As Integer, l As Long, x As Double, pd As Double, pe As Double\n\
                 c = {c0}\nd = {d0}\ne = 5\nb = {b0}\ni = {i0}\nx = {x0}\nl = {l0}\n\
                 For k = 1 To 1500\n  {body}\nNext k\n\
                 pd = d\npe = e\nPrint c\nPrint pd\nPrint pe\nPrint b\nPrint i\nPrint l\nPrint x\n"
            );
            same(&src);
        }
    }
}

#[test]
fn a_byte_past_its_range_and_a_date_or_currency_out_of_range_are_overflows_either_way() {
    // each program must end with the same error, compiled or not
    for src in [
        "Dim b As Byte\nb = 250\nFor k = 1 To 3000\n  b = b + 1\nNext k\nPrint b\n",
        "Dim b As Byte\nb = 5\nFor k = 1 To 3000\n  b = b - 1\nNext k\nPrint b\n",
        "Dim d As Date\nd = 2958000\nFor k = 1 To 3000\n  d = d + 1000\nNext k\nPrint d\n",
        "Dim c As Currency\nc = 900000000000000\nFor k = 1 To 3000\n  c = c + 1000000000000\nNext k\nPrint c\n",
    ] {
        let (off, _) = run(src, false);
        assert!(off.starts_with("ERROR runtime error 6"), "the interpreter overflows: {off}");
        same(src);
    }
}

#[test]
fn a_currency_is_held_to_four_decimals_in_compiled_code() {
    let n = same("Dim c As Currency, t As Currency\nc = 0.123456789\nFor k = 1 To 3000\n  t = t + c / 3\nNext k\nPrint c\nPrint t\n");
    assert_eq!(n, 1);
    same("Dim c As Currency\nc = 1\nFor k = 1 To 3000\n  c = c * 1.00007\nNext k\nPrint c\n");
}

#[test]
fn a_statically_typed_run_that_must_widen_falls_back_to_run_time_types() {
    // undeclared sums that overflow a Long become Doubles in the interpreter; the
    // statically typed compile refuses that and the run-time typed one handles it
    let n = same("s = 2000000000\nFor i = 1 To 5000\n  s = s + 1000000\nNext i\nPrint s\nPrint TypeName(s)\n");
    assert_eq!(
        n, 1,
        "compiled with run-time types, not left to the interpreter"
    );
    // a product that overflows part way through
    same("p = 1\nFor i = 1 To 5000\n  p = p * 3\nNext i\nPrint p\nPrint TypeName(p)\n");
    // a variable that is a Long, then a Double, then a Long again
    same("s = 0\nFor i = 1 To 5000\n  If i = 2500 Then s = s + 0.5 Else s = s + 1\nNext i\nPrint s\nPrint TypeName(s)\n");
    // negating the most negative Long in an undeclared variable widens it
    same("m = -2147483647 - 1\nFor i = 1 To 3000\n  m = -m\nNext i\nPrint m\nPrint TypeName(m)\n");
}

#[test]
fn a_for_counter_that_does_not_exist_yet_is_typed_by_its_bounds() {
    same("For i = 1 To 5000\n  t = t + i\nNext i\nPrint i\nPrint TypeName(i)\n");
    same("t = 0\nFor x = 0.5 To 3000.5\n  t = t + x\nNext x\nPrint x\nPrint TypeName(x)\n");
    same("t = 0\nFor q = 1 To 3000 Step 0.5\n  t = t + q\nNext q\nPrint q\nPrint TypeName(q)\n");
}

#[test]
fn a_function_called_in_a_loop_is_compiled_in_and_matches() {
    // the result is whatever was assigned to the function's name, with that
    // value's own type, as the interpreter does; parameters are not converted
    let funcs = "Function K(x As Long) As Long\n  K = x\nEnd Function\n\
                 Function H(x As Long) As Long\n  H = 2.7\nEnd Function\n\
                 Function G(x As Long) As Double\n  G = 1\nEnd Function\n\
                 Function M(x As Long) As Long\n  M = x * 2 + 1\nEnd Function\n";
    for body in [
        "t = t + K(i)",
        "t = t + K(i + 0.5)",
        "t = t + H(i)",
        "t = t + G(i)",
        "t = t + M(i)",
        "t = t + M(M(i))",
        "t = t + M(i) * K(i Mod 7)",
        "u = K(i + 0.25)\n  t = t + u",
    ] {
        let src = format!("{funcs}t = 0\nu = 0\nFor i = 1 To 3000\n  {body}\nNext i\nPrint t\nPrint u\nPrint TypeName(t)\n");
        let n = same(&src);
        assert!(n > 0, "compiled: {body}");
    }
}

#[test]
fn functions_with_if_select_exit_and_locals_match() {
    let pal = "Function Pal(n As Long) As Long\n  Dim seg As Long, f As Long\n  If n = 0 Then\n    Pal = RGB(0, 0, 0)\n    Exit Function\n  End If\n  seg = (n \\ 43) Mod 6\n  f = (n Mod 43) * 6\n  Select Case seg\n    Case 0\n      Pal = RGB(255, f, 0)\n    Case 1\n      Pal = RGB(255 - f, 255, 0)\n    Case 2\n      Pal = RGB(0, 255, f)\n    Case 3\n      Pal = RGB(0, 255 - f, 255)\n    Case 4\n      Pal = RGB(f, 0, 255)\n    Case Else\n      Pal = RGB(255, 0, 255 - f)\n  End Select\nEnd Function\n";
    let src = format!("{pal}Dim total As Long, k As Long, n As Long\nFor k = 1 To 5000\n  n = (k * 3 + 16) Mod 256\n  total = total + Pal(n) Mod 1000\nNext k\nPrint total\n");
    assert!(same(&src) > 0);
    // a function whose result is not assigned on every path stays interpreted
    let src = "Function V(x As Long) As Long\n  If x > 0 Then V = 1\nEnd Function\nt = 0\nFor i = 1 To 3000\n  t = t + V(i - 1500)\nNext i\nPrint t\n";
    assert_eq!(same(src), 0);
}

#[test]
fn what_the_interpreter_does_not_allow_in_a_call_stays_interpreted() {
    // wrong argument count, a ByRef parameter assigned, recursion, a Sub
    for src in [
        "Function F(x As Long) As Long\n  F = x\nEnd Function\nt = 0\nFor i = 1 To 3000\n  t = t + F(i, 1)\nNext i\nPrint t\n",
        "Function F(ByRef x As Long) As Long\n  x = x + 1\n  F = x\nEnd Function\nDim a As Long\nFor i = 1 To 3000\n  a = F(a)\nNext i\nPrint a\n",
        "Function F(x As Long) As Long\n  If x < 2 Then F = x Else F = F(x - 1) + F(x - 2)\nEnd Function\nt = 0\nFor i = 1 To 20\n  t = t + F(i)\nNext i\nPrint t\n",
    ] {
        let (off, _) = run(src, false);
        let (on, _) = run(src, true);
        assert_eq!(off, on, "{src}");
    }
}

#[test]
fn a_function_in_a_loop_inside_a_sub_is_inlined_and_matches() {
    let src = "Function Twice(x As Long) As Long\n  Twice = x * 2\nEnd Function\n\
               Dim total As Long\nSub Work()\n  For i = 1 To 3000\n    total = total + Twice(i)\n  Next i\nEnd Sub\n\
               Work\nPrint total\nPrint i\n";
    let n = same(src);
    assert!(
        n > 0,
        "the loop calling the numeric Function should compile"
    );
}

#[test]
fn a_sub_call_that_writes_a_global_compiles_and_matches_the_interpreter() {
    let src = "Dim total As Long\nSub AddIt(x As Long)\n  total = total + x\nEnd Sub\n\
               For i = 1 To 3000\n  AddIt i\nNext i\nPrint total\nPrint i\n";
    let n = same(src);
    assert!(n > 0, "a loop calling a global-writing Sub should compile");
}

#[test]
fn a_sub_global_is_not_shared_with_a_same_named_caller_local() {
    let src = r#"Dim total As Long
Sub AddIt(x As Long)
  total = total + x
End Sub
Sub Work()
  Dim total As Long
  total = 0
  For i = 1 To 3000
    AddIt i
    total = total + 1
  Next i
  Print total
End Sub
Work
Print total
"#;
    same(src);
}

#[test]
fn a_sub_with_only_local_numbers_is_compiled_into_a_loop_and_matches() {
    let src = r#"Sub Square(x As Long)
  Dim y As Long
  y = x * x
End Sub
For i = 1 To 3000
  Square i
Next i
"#;
    let n = same(src);
    assert!(n > 0, "a local-only Sub call should compile:\n{src}");
}

#[test]
fn numeric_print_lines_in_supported_loops_are_compiled_and_match() {
    for src in [
        "For i = 1 To 3000\n  Print i\nNext i\n",
        "For i = 1 To 3000\n  If i Mod 3 = 0 Then Print i * 2\nNext i\n",
        "Dim total As Long\nSub Work()\n  For i = 1 To 3000\n    total = total + i\n    Print total\n  Next i\nEnd Sub\nWork\n",
    ] {
        let n = same(src);
        assert!(n > 0, "numeric whole-line Print should compile:\n{src}");
    }
}

#[test]
fn unsupported_print_forms_still_fall_back_to_the_interpreter() {
    for src in [
        "For i = 1 To 3000\n  Print \"value\"; i\nNext i\n",
        "For i = 1 To 3000\n  Print i;\nNext i\n",
        "For i = 1 To 3000\n  Print i, i\nNext i\n",
    ] {
        assert_eq!(same(src), 0, "Print form is not supported by JIT:\n{src}");
    }
}

#[test]
fn print_in_a_loop_with_a_nested_loop_stays_interpreted() {
    let src = "For i = 1 To 3000\n  For j = 1 To 2\n    Print i + j\n  Next j\nNext i\n";
    assert_eq!(
        same(src),
        0,
        "nested counters are not committed by a Print chunk"
    );
}

#[test]
fn a_refused_compiled_print_chunk_does_not_duplicate_output_on_fallback() {
    let src = "For i = 1 To 3000\n  Print i\n  x = 1 / (i - 1500)\nNext i\n";
    let run_with_partial_output = |jit| {
        let prog = oxbasic_parser::parse(src).expect("parses");
        let mut out = Buf(String::new());
        let error = {
            let mut it = Interpreter::new(&prog, &mut out);
            it.set_jit(jit);
            it.run().err().map(|e| format!("ERROR {e}"))
        };
        (out.0, error)
    };
    let interpreted = run_with_partial_output(false);
    let compiled = run_with_partial_output(true);
    assert_eq!(compiled, interpreted);
    assert_eq!(
        compiled.0.lines().count(),
        1500,
        "each reached Print runs once"
    );
    assert!(compiled
        .1
        .as_deref()
        .is_some_and(|e| e.contains("division by zero")));
}

#[test]
fn rgb_matches_including_its_errors() {
    same("Dim t As Long\nFor i = 1 To 3000\n  t = t + RGB(i Mod 256, (i * 3) Mod 256, 7)\nNext i\nPrint t\n");
    // a part out of range is error 5, from the interpreter
    let src =
        "Dim t As Long\nFor i = 1 To 3000\n  t = t + RGB(i, 0, 0) Mod 1000\nNext i\nPrint t\n";
    let (off, _) = run(src, false);
    assert!(off.starts_with("ERROR"), "{off}");
    same(src);
}

#[test]
fn a_constant_divisor_matches_the_interpreter_for_every_kind_of_constant() {
    // whole, negative, fractional (rounded half away from zero), -1, 0.4 (rounds
    // to 0, an error), and a large one; each must end the same with the JIT on
    for d in [
        "2",
        "3",
        "-3",
        "7",
        "1000",
        "2.5",
        "-2.5",
        "0.5",
        "-0.5",
        "-1",
        "1",
        "0.4",
        "0",
        "2147483647",
        "4294967296#",
    ] {
        for op in ["Mod", "\\"] {
            let src = format!(
                "Dim t As Long, i As Long\nFor i = -2000 To 3000\n  t = t + i {op} {d}\nNext i\nPrint t\n"
            );
            same(&src);
            let src = format!(
                "t = 0\nFor i = -2000 To 3000\n  t = t + (i * 1000003) {op} {d}\nNext i\nPrint t\n"
            );
            same(&src);
        }
    }
}

#[test]
fn a_sub_that_exits_early_is_compiled_and_matches() {
    let src = r#"Sub Clamp(x As Long)
  Dim y As Long
  y = x * 2
  If y > 100 Then Exit Sub
  y = y + 1
End Sub
For i = 1 To 3000
  Clamp i
Next i
"#;
    let n = same(src);
    assert!(n > 0, "a Sub with Exit Sub should compile:\n{src}");
}

#[test]
fn exit_sub_inside_a_nested_if_matches_the_interpreter() {
    let src = r#"Sub Pick(x As Long)
  Dim y As Long
  If x Mod 2 = 0 Then
    If x > 1000 Then Exit Sub
    y = x
  End If
  y = y + 1
End Sub
For i = 1 To 3000
  Pick i
Next i
"#;
    let n = same(src);
    assert!(n > 0, "nested Exit Sub should compile:\n{src}");
}

#[test]
fn exit_sub_after_a_global_write_matches_the_interpreter() {
    let src = r#"Dim total As Long
Sub Add(x As Long)
  total = total + x
  If total > 5000 Then Exit Sub
  total = total + 1
End Sub
For i = 1 To 3000
  Add i
Next i
Print total
"#;
    let n = same(src);
    assert!(
        n > 0,
        "Exit Sub after a global write should compile:\n{src}"
    );
}

#[test]
fn a_function_that_writes_a_global_reads_it_in_the_same_order_as_the_interpreter() {
    let src = r#"Dim total As Long
Function Bump(x As Long) As Long
  total = total + 100
  Bump = x
End Function
Dim t As Long
For i = 1 To 3000
  total = 1
  t = total + Bump(5)
Next i
Print t
Print total
"#;
    let n = same(src);
    assert!(n > 0, "the loop calling Bump should compile:\n{src}");
}

#[test]
fn a_function_that_calls_a_global_writing_sub_matches_the_interpreter() {
    let src = r#"Dim total As Long
Sub AddIt(x As Long)
  total = total + x
End Sub
Function Twice(x As Long) As Long
  AddIt x
  Twice = x * 2
End Function
Dim t As Long
For i = 1 To 3000
  t = Twice(i)
Next i
Print total
"#;
    let n = same(src);
    assert!(n > 0, "a Function that calls a Sub compiles:\n{src}");
}

#[test]
fn a_function_calling_a_function_that_calls_a_global_writing_sub_compiles() {
    let src = r#"Dim total As Long
Sub AddIt(x As Long)
  total = total + x
End Sub
Function Inner(x As Long) As Long
  AddIt x
  Inner = x + 1
End Function
Function Outer(x As Long) As Long
  Outer = Inner(x) * 2
End Function
Dim t As Long
For i = 1 To 3000
  t = Outer(i)
Next i
Print total
Print t
"#;
    let n = same(src);
    assert!(n > 0, "a two-level Function chain should compile:\n{src}");
}

#[test]
fn a_function_does_not_share_a_callers_local_with_a_same_named_global() {
    let src = r#"Dim total As Long
Function Twice(x As Long) As Long
  total = total + x
  Twice = x * 2
End Function
Sub Work()
  Dim total As Long
  Dim t As Long
  total = 0
  For i = 1 To 3000
    t = Twice(i)
  Next i
  Print total
End Sub
Work
Print total
"#;
    same(src);
}

#[test]
fn a_function_sees_a_global_that_the_loop_changes_between_calls() {
    let src = r#"Dim total As Long
Function Scaled(x As Long) As Long
  Scaled = x + total
End Function
Dim t As Long
For i = 1 To 3000
  total = total + 1
  t = Scaled(i)
Next i
Print t
Print total
"#;
    let n = same(src);
    assert!(
        n > 0,
        "a loop that changes a global between Function calls should compile:\n{src}"
    );
}

#[test]
fn a_function_that_reads_a_global_matches_the_interpreter() {
    let src = r#"Dim total As Long
Function Scaled(x As Long) As Long
  Scaled = x * 2 + total
End Function
total = 5
Dim t As Long
For i = 1 To 3000
  t = Scaled(i)
Next i
Print t
"#;
    let n = same(src);
    assert!(n > 0, "a Function that reads a global compiles:\n{src}");
}

#[test]
fn a_loop_calling_a_function_that_calls_a_sub_matches_the_interpreter() {
    let src = r#"Dim total As Long
Sub Bump(x As Long)
  total = total + x
End Sub
Function Add1(x As Long) As Long
  Bump x
  Add1 = x + 1
End Function
Dim v As Long
For i = 1 To 3000
  v = Add1(i)
Next i
Print total
"#;
    let n = same(src);
    assert!(n > 0, "a Function that calls a Sub compiles:\n{src}");
}

#[test]
fn an_integer_array_in_a_loop_is_refused_and_matches_the_interpreter() {
    // the array is not yet taught `Integer` elements, so the loop stays interpreted
    let n = same("Option Explicit\nDim a(5) As Integer, i As Long, s As Long\nFor i = 0 To 5\n  a(i) = i * 2\nNext i\nFor i = 0 To 5\n  s = s + a(i)\nNext i\nPrint s\n");
    assert_eq!(n, 0, "an Integer array loop should not compile yet");
}

#[test]
fn an_unknown_function_call_in_a_loop_stays_interpreted_and_matches() {
    // `Nowhere` is neither a procedure nor an array: the loop is refused, and
    // the interpreter reports the same error with the JIT on and off
    let src = "Option Explicit\nDim i As Long, s As Long\nFor i = 1 To 3\n  s = s + Nowhere(i)\nNext i\nPrint s\n";
    let n = same(src);
    assert_eq!(n, 0, "an unknown call should not compile:\n{src}");
}

#[test]
fn a_long_array_is_read_and_written_in_a_compiled_loop() {
    // the array is filled, then summed, in loops of many trips that compile
    let src = "Option Explicit\nDim a(3000) As Long, i As Long, s As Long\nFor i = 0 To 3000\n  a(i) = i * 3\nNext i\nFor i = 0 To 3000\n  s = s + a(i)\nNext i\nPrint s\n";
    let n = same(src);
    assert!(n > 0, "the array loops should compile:\n{src}");
}

#[test]
fn array_writes_from_a_compiled_loop_reach_the_array() {
    // no read-back inside the loop: the values must be applied to the array
    let src = "Option Explicit\nDim a(3000) As Long, i As Long\nFor i = 0 To 3000\n  a(i) = i * 2\nNext i\nPrint a(0)\nPrint a(1)\nPrint a(1500)\nPrint a(3000)\n";
    let n = same(src);
    assert!(n > 0, "the write loop should compile:\n{src}");
}

#[test]
fn an_out_of_range_array_index_in_a_loop_matches_the_interpreter() {
    // a bad index refuses the run; the interpreter then reports the error, as it does with the JIT off
    let src = "Option Explicit\nDim a(10) As Long, i As Long\nOn Error Resume Next\nFor i = 0 To 3000\n  a(i) = i\nNext i\nPrint Err.Number\n";
    let (off, _) = run(src, false);
    let (on, _) = run(src, true);
    assert_eq!(off, on, "JIT on and off differ for:\n{src}");
}

#[test]
fn a_short_loop_wraps_to_16_bits_and_compiles_and_matches() {
    // 100000 * 3 = 300000; 300000 wrapped to a signed 16-bit Short is -27680
    let n = same("Dim s As Short, i As Long\nFor i = 1 To 100000\n  s = s + 3\nNext i\nPrint s\nPrint TypeName(s)\n");
    assert!(n > 0, "the Short loop should compile");
}

#[test]
fn every_numeric_array_type_is_read_and_written_in_a_loop() {
    // each element type is written, then read back; the values must match the interpreter
    for ty in ["Integer", "Single", "Double", "Currency", "Date"] {
        let src = format!(
            "Option Explicit\nDim a(3000) As {ty}, i As Long\nFor i = 0 To 3000\n  a(i) = i\nNext i\nFor i = 0 To 3000\n  a(i) = a(i) + 1\nNext i\nPrint a(0)\nPrint a(1500)\nPrint a(3000)\n"
        );
        let n = same(&src);
        assert!(n > 0, "the {ty} array loops should compile:\n{src}");
    }
}

#[test]
fn an_integer_element_overflow_in_a_loop_matches_the_interpreter() {
    // 40000 does not fit an Integer: the run refuses and the interpreter raises the error
    let src = "Option Explicit\nDim a(10) As Integer, i As Long\nOn Error Resume Next\nFor i = 0 To 3000\n  a(i Mod 10) = 40000\nNext i\nPrint Err.Number\n";
    let (off, _) = run(src, false);
    let (on, _) = run(src, true);
    assert_eq!(off, on, "JIT on and off differ for:\n{src}");
}
