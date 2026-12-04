//! The numeric fast paths must give the answers the general rules give:
//! Long arithmetic that overflows becomes a Double, a whole-number Double
//! result becomes a Long, `Mod` and division by zero still raise errors, and
//! names match whatever their case.

use oxbasic_runtime::{Interpreter, Output};

struct Buf(String);
impl Output for Buf {
    fn write(&mut self, s: &str) {
        self.0.push_str(s);
    }
}

fn run(src: &str) -> String {
    let prog = oxbasic_parser::parse(src).unwrap();
    let mut out = Buf(String::new());
    Interpreter::new(&prog, &mut out).run().unwrap();
    out.0
}

#[test]
fn long_arithmetic_overflows_into_a_double() {
    let out = run("Dim a As Long\na = 2000000000\nPrint a + a\nPrint a * 3\nPrint a - 5\n");
    assert_eq!(
        out.split_whitespace().collect::<Vec<_>>(),
        ["4000000000", "6000000000", "1999999995"]
    );
}

#[test]
fn double_results_that_are_whole_numbers_behave_as_before() {
    let out =
        run("Dim d As Double\nd = 1.5\nPrint d + d\nPrint d * 2\nPrint d / 2\nPrint d - 0.5\n");
    assert_eq!(
        out.split_whitespace().collect::<Vec<_>>(),
        ["3", "3", "0.75", "1"]
    );
}

#[test]
fn comparisons_and_logic_on_numbers() {
    let out = run("Dim a As Long, d As Double\na = 3: d = 3.0\n\
         Print a = d; a < 4; d >= 3.5; (a < 4) And (d <= 3); (a > 4) Or (d <> 3)\n");
    assert_eq!(out.trim(), "TrueTrueFalseTrueFalse");
}

#[test]
fn mod_and_division_keep_their_rules() {
    assert_eq!(
        run("Print 17 Mod 5; -17 Mod 5; 7 \\ 2; 7 / 2\n")
            .split_whitespace()
            .collect::<Vec<_>>(),
        ["2", "-2", "3", "3.5"]
    );
    let prog = oxbasic_parser::parse("Dim z As Long\nPrint 5 Mod z\n").unwrap();
    let mut out = Buf(String::new());
    let e = Interpreter::new(&prog, &mut out).run().unwrap_err();
    assert_eq!(e.number, 11, "division by zero");
    let prog = oxbasic_parser::parse("Dim z As Double\nPrint 5 / z\n").unwrap();
    let e = Interpreter::new(&prog, &mut out).run().unwrap_err();
    assert_eq!(e.number, 11);
}

#[test]
fn variable_names_ignore_case() {
    let out = run("Dim Total As Long\nTOTAL = 4\ntotal = Total + 1\nPrint tOtAl\n");
    assert_eq!(out.trim(), "5");
}

#[test]
fn assigning_converts_to_the_declared_type() {
    let out = run("Dim i As Integer, l As Long, s As Single, t As String\ni = 3.7\nl = 2.5\ns = 1\nt = 12\nPrint i; l; s; t\n");
    assert_eq!(
        out.split_whitespace().collect::<Vec<_>>(),
        ["4", "3", "1", "12"]
    );
}

/// Negating the most negative Integer or Long widens instead of overflowing (a
/// debug build used to panic and a release build to wrap).
#[test]
fn negating_the_most_negative_integer_or_long_widens() {
    // an Integer at its minimum widens to a Long; a Long at its 64-bit minimum
    // has no positive twin, so it is an Overflow (see the next test)
    let out = run("Dim i As Integer, l As Long\ni = -2147483647 - 1\nl = -2147483647 - 1\nPrint TypeName(-i); -i\nPrint TypeName(-l); -l\ni = 5\nl = 5\nPrint TypeName(-i); -i\nPrint TypeName(-l); -l\n");
    assert_eq!(
        out.split_whitespace().collect::<Vec<_>>(),
        [
            "Long",
            "2147483648",
            "Long",
            "2147483648",
            "Integer",
            "-5",
            "Long",
            "-5"
        ]
    );
}

#[test]
fn negating_the_most_negative_long_is_an_overflow() {
    let out = run_error("Dim l As Long\nl = -9223372036854775807 - 1\nPrint -l\n");
    assert!(out.contains("Overflow"), "{out}");
}

/// The interpreter's text for a program that stops with an error.
fn run_error(src: &str) -> String {
    let prog = oxbasic_parser::parse(src).unwrap();
    let mut out = Buf(String::new());
    Interpreter::new(&prog, &mut out)
        .run()
        .expect_err("the program should stop")
        .to_string()
}

#[test]
fn a_currency_is_held_to_four_decimals_and_has_a_range() {
    let out = run("Dim c As Currency\nc = 0.123456789\nPrint c\nc = 2.5\nc = c / 3\nPrint c\nPrint TypeName(CCur(1.23456)); CCur(1.23456)\nc = 922337203685477.5807\nPrint c\n");
    assert_eq!(
        out.split_whitespace().collect::<Vec<_>>(),
        [
            "0.1235",
            "0.8333",
            "Currency",
            "1.2346",
            "922337203685477.6"
        ]
    );
    assert!(run_error("Dim c As Currency\nc = 9.3E+14\n").contains("overflow"));
    assert!(run_error("Print CCur(1E+20)\n").contains("overflow"));
}

#[test]
fn a_byte_holds_0_to_255() {
    let out = run(
        "Dim b As Byte\nb = 255\nPrint b\nb = 2.5\nPrint b\nb = 3.5\nPrint b\nb = 0\nPrint b\n",
    );
    assert_eq!(
        out.split_whitespace().collect::<Vec<_>>(),
        ["255", "3", "4", "0"]
    );
    assert!(run_error("Dim b As Byte\nb = 256\n").contains("overflow"));
    assert!(run_error("Dim b As Byte\nb = -1\n").contains("overflow"));
}

#[test]
fn a_date_outside_years_100_to_9999_is_an_overflow_not_a_crash() {
    let out = run("Dim d As Date\nd = 40000.5\nPrint d\nd = DateAdd(\"yyyy\", 2, d)\nPrint d\n");
    assert_eq!(
        out.lines().map(str::trim).collect::<Vec<_>>(),
        ["2009-07-06 12:00:00", "2011-07-06 12:00:00"]
    );
    for src in [
        "Dim d As Date\nd = 1E+15\n",
        "Dim d As Date\nd = -1E+15\n",
        "Print CDate(3E+20)\n",
        "Print DateAdd(\"yyyy\", 3E+20, 40000)\n",
        "Print DateAdd(\"m\", 3E+20, 40000)\n",
        "Print DateAdd(\"d\", 3E+6, 40000)\n",
    ] {
        assert!(run_error(src).contains("overflow"), "{src}");
    }
    // a Date sum that left the range is not stored (that is an overflow above); one
    // that is only printed is shown at the edge of the range, not a crash
    let out = run("Dim d As Date\nd = 40000\nPrint d + 1E+15\n");
    assert_eq!(out.trim(), "9999-12-31");
}
