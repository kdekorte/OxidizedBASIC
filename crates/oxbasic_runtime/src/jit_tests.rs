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
    assert_eq!(n, 0);
}

#[test]
fn a_loop_in_a_sub_and_one_entered_often_match() {
    same("Dim n As Long\nSub Work()\n  For k = 1 To 4000\n    n = n + k\n  Next k\nEnd Sub\nWork\nWork\nPrint n\nPrint k\n");
    let n = same("Dim t As Long, j As Long\nFor i = 1 To 200\n  For j = 1 To 40\n    t = t + i * j\n  Next j\nNext i\nPrint t\nPrint j\n");
    assert!(n > 0);
}
