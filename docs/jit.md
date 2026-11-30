# Cranelift JIT: design and measurements

Phase 4 of the technical specification compiles BASIC routines to native code
with Cranelift. This note fixes the first step's scope and records the numbers
it has to beat.

## Measurements

Both are the same 10,000,000-iteration loop as `examples/basica.bas`: an
`If` on `I MOD 2`, with `COUNT` accumulating `I` or `-I`.

| Version | Time | Result |
|---|---|---|
| Interpreter (`oxbasic run examples/basica.bas`) | 1.29 s user | `-5000000` |
| Native Rust, same loop (`black_box` on the counter) | 6.5 ms | `-5000000` |

The interpreter is about 200 times slower than native code for this loop.

## First step: numeric `For` loops only

The JIT compiles one construct: a `For` loop whose body uses only

- numeric scalar variables (`Long`, `Integer`, `Double`, `Single`) that are
  locals of the loop's procedure or the main module,
- numeric literals and arithmetic (`+ - * / \ MOD ^`), comparisons and
  `And`/`Or`/`Not`,
- `If ... Then ... Else` and nested `For` loops over the same kinds of body.

Anything else in the body (a call, a string, an array, a control, a file, an
`Exit`, a `GoTo`) means the loop is **not compiled**; the interpreter runs it
exactly as now. This keeps the compiled code free of the IDE's objects, the
frame's name map and the Variant types it cannot represent.

Compiled code must give the same answers as the interpreter, including VB's
integer overflow errors and the loop's final counter value. Where a case is not
proven to match, the loop falls back to the interpreter.

## Out of scope for the first step

- Procedures, parameters and `ByRef` (not started).
- Strings, arrays, objects, `With` and event handlers.
- Any change to the interpreter's behaviour when the JIT is off.

## Acceptance

- The compiled `basica.bas` loop gives `-5000000` and the same final counter.
- Every existing runtime test passes with the JIT on and off.
- A loop the JIT cannot compile runs unchanged in the interpreter.
- The timing against the table above is recorded here.

## Prototype result

A standalone Cranelift program (outside the repository) compiles this exact
loop to native code: `i` runs from 0 to the argument, `count` adds `i` when
`i mod 2 = 0` and subtracts it otherwise, and the function returns `count`.

| Version | Time (3 runs) | Result |
|---|---|---|
| Interpreter (`oxbasic run examples/basica.bas`) | 1.29 s user | `-5000000` |
| Cranelift JIT, prototype | 5.6 to 7.9 ms | `-5000000` |
| Native Rust (`black_box`) | 6.5 ms | `-5000000` |

So the JIT reaches native speed for this loop, roughly 180 times faster than the
interpreter. This is the loop's compiled cost only: it does not include reading
the variables from the interpreter's frame or writing the results back, which the
next step must add and measure.

## What the JIT compiles now

The feature `jit` is on by default. Turn it off for one run with the environment
variable `OXBASIC_JIT=0`, for one interpreter with `Interpreter::set_jit(false)`,
or for a build without Cranelift with `--no-default-features` on `oxbasic_runtime`.

A loop is compiled when it is a `For`, `While`, `Do While`, `Do Until`, or
`Do ... Loop While/Until` whose body (nested loops included) uses only:

- variables declared `As Long`, `As Integer`, `As Single`, `As Double`, `As Currency`,
  `As Date` or `As Byte`, and undeclared variables that
  hold a number, a `Date` or a `Boolean` when the loop starts;
- numeric and `True`/`False` literals, `+ - * / \ Mod`, comparisons,
  `And`/`Or`/`Not`, unary `-`;
- `If`, `Select Case`, and nested loops of the kinds above;
- `RGB(r, g, b)`;
- calls to a user `Function` that fits the same subset, which is compiled into
  the loop (see below);
- `Picture1.PSet (x, y), colour` on a control.

Anything else (a call to a `Sub` or another built-in, a string, an array, `Exit
Do`, `Print`) leaves the loop to the interpreter.

### Functions and drawing

A `Function` is compiled into a loop when it has only numeric parameters with
declared types, passed by value or by reference but never assigned; declares its
locals with `Dim` before its first statement; assigns its result by name on every
path before any `Exit Function`; touches no variable but its own; and does not
call itself. Its parameters are converted to their declared type, as the
interpreter does for a value argument; a `ByRef` one given a variable is not,
which the interpreter does not either. Its result is the last value assigned to
its name, with that value's own type: the interpreter ignores `As Double` and
`As Long` on a return type, so `Function F() As Double` with `F = 1` gives a
`Long`. Compiled code does the same.

`PSet` goes through the interpreter's own host: compiled code hands each pixel
to it, with the point `as f32` and the colour rounded, as `exec_graphics` does. A
colour the host refuses ends the compiled run, and the interpreter then runs the
loop again from the start, drawing the same pixels again and raising the same
error. The picture a program ends with is therefore the same either way.

When it is tried:

- a `For` loop with at least 1000 passes left is compiled at its entry, and a
  shorter one (16 or more passes) once it has been entered 16 times, which is
  how an inner loop gets compiled;
- a `While` or `Do` loop is compiled once it has been entered 16 times, or when
  it has run 1000 passes, when compiled code takes it over from where it is;
- never while a breakpoint is set or a step is pending.

### Matching the interpreter

Compiled code works on `f64` with a type tag, and follows the interpreter's own
rules: a sum, difference or product of two `Long`s is a `Long` while it fits in
32 bits, and a result that is a whole number below 2^31 in size is held as a
`Long` (`numeric`); a `Long` declared variable takes a `Double` rounded
half away from zero and held in range; `\` and `Mod` work on rounded whole
numbers; a comparison with a `Boolean`, `Integer` or `Single` counts a NaN as equal,
as the interpreter's general rule does. An `Integer` is held as a whole number,
a sum or product of it with a `Long` is a `Long`, and storing a result in an
`Integer` variable keeps its low 16 bits, as `coerce_typed` does; a `Single`
variable keeps the value as a 32-bit float, so an arithmetic result with a
`Single` is a `Double` until it is stored back. A `Currency` variable keeps its
value rounded to four decimals (VB's whole number of ten-thousandths), a `Date`
variable must be in VB's range of years 100 to 9999, and a `Byte` variable must
hold 0 to 255; a value outside a range is an overflow, which compiled code hands
to the interpreter to report. A `Date` plus or minus anything is a `Date`.
Where compiled code cannot be sure it matches (a zero divisor
or step, `i64::MIN \ -1`, a variable of
another type), the run reports no answer, nothing is changed, and the interpreter
runs the loop. A loop refused four times is left to the interpreter from then on.

A compiled loop runs at most 2^26 passes at a time. A top-level loop then pauses
at the top of a pass and hands back to the interpreter, which runs one pass
(honouring breakpoints, `DoEvents`-style hooks and Stop) and asks again. A nested
loop that runs far past that is abandoned.

### Measurements

User time, release build:

| Program | Interpreter | JIT |
|---|---|---|
| `examples/basica.bas` (10 million `For` passes, undeclared variables) | 1.34 s | 0.04 s |
| The same with `Dim ... As Long` | 1.48 s | 0.03 s |
| `COUNT = COUNT + 1`, 10 million passes | 0.79 s | 0.01 s |
| Mandelbrot escape loop, 640 x 480, 128 iterations (maths only) | 7.2 s | 0.13 s |
| `examples/fractal` `DrawFractal 640, 480`, with `PSet` and `Pal` | 5.4 s | 0.13 s |
| `Pal` called 307,200 times from a `For` loop | 0.33 s | 0.009 s |
| `t = t + F(i)`, 3 million calls | 0.87 s | 0.03 s |
| The same through the IDE's session, no breakpoints | 5.7 s | 0.16 s |

The whole picture is compiled now: the loops over `y` and `x`, the escape loop,
`Pal` (compiled into the loop) and `PSet`. What is left of the 0.13 s is the
escape-time maths itself.

### Typing

A loop is compiled two ways, and the first that gives an answer is used:

1. **Statically typed.** Each undeclared variable keeps the type it holds when
   the loop starts, so values carry no run-time type and `Long` arithmetic is
   as direct as for a declared variable. A step whose result type would depend on
   the data (a `Long` sum that overflows, which the interpreter turns into a
   `Double`; negating the most negative `Long`) is refused, and so is an
   assignment of another type to such a variable.
2. **Run-time types.** Each undeclared variable carries its type, so those cases
   are handled.

A refused statically typed run changes nothing, and the run-time typed code then
runs from the same start. A loop whose types never change (almost all of them)
therefore never pays for the second form.

### Tests

- `crates/oxbasic_runtime/src/jit_tests.rs`: each program runs with the JIT on and
  off and must print the same, and the loops meant to be compiled must have been.
- `crates/oxbasic_runtime/tests/jit_examples.rs` and `jit_loops.rs`: the console
  examples and whole programs, on and off.
- `crates/oxbasic_ui/tests/fractal_timing.rs` (ignored): where the fractal's time
  goes.
- `crates/oxbasic_ui/src/jit_draw_tests.rs`: the fractal and other `PSet` loops
  leave the same pixels with the JIT on and off, and a refused colour gives the
  same error and the same partial picture.

## Still to do

- Arrays, strings, `Sub` calls and recursion inside a compiled loop.
- A `Function` that reads or writes the loop's own (global) variables.
- Cache compiled loops across runs in the IDE (each run compiles again).

## Measured: If / Mod loops (item 2)

A 100-million-pass loop with `If`, `Mod` and an add takes 0.25 s, 2.5 ns a pass, and `Mod` alone 0.11 s. A hand-written i64 loop with the same body takes 0.045 s. The gap is 5x on this micro loop, but the loop was already 5x faster than the interpreter allows elsewhere, and `basica.bas` (10 million passes) runs in 0.03 s. Folding a constant divisor into the code was tried and gave no speed-up, so it was not kept; its tests were. `s = s + i` costs 0.32 s per 100 million because the sum of a long may become a Double, so every add checks the Long range.
