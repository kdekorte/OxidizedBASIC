# Cranelift JIT: design and measurements

Phase 4 of the technical specification compiles BASIC routines to native code
with Cranelift. The JIT is in the `oxbasic_runtime` crate (`src/jit.rs`), on by
default, and compiles the hot loops of a program. Anything it cannot compile,
or cannot be sure matches the interpreter, runs in the interpreter as before.

The interpreter is the reference. Every compiled construct is tested by running
the same program with the JIT on and off and comparing the output.

## Why

`examples/basica.bas` is a 10,000,000-iteration loop: an `If` on `I MOD 2`,
with `COUNT` accumulating `I` or `-I`.

| Version | Time | Result |
|---|---|---|
| Interpreter, `OXBASIC_JIT=0` | 1.2 to 1.3 s user | `-5000000` |
| Cranelift JIT (the default) | 0.03 s user | `-5000000` |
| Native Rust, same loop (`black_box` on the counter) | 6.5 ms | `-5000000` |

A standalone Cranelift prototype of this loop ran in 5.6 to 7.9 ms, which showed
the approach could reach native speed. The compiled loop in the runtime costs
more because it reads its variables from the interpreter's frame first, writes
them back after, and checks each step against the interpreter's rules.

## Switches

- `OXBASIC_JIT=0` turns the JIT off for one run.
- `Interpreter::set_jit(false)` turns it off for one interpreter.
- `--no-default-features` on `oxbasic_runtime` builds without Cranelift.
- A breakpoint anywhere in the program, or a pending step, also keeps every loop
  in the interpreter, because compiled code cannot stop at a line.

## What the JIT compiles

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
- `Print` of one numeric expression per complete line in a loop with no nested
  loop. Output from a compiled chunk is buffered and committed only after it
  succeeds, so a refused chunk can safely be rerun by the interpreter;
- `Picture1.PSet (x, y), colour` on a control.

Multi-item or separator-continuation `Print`, strings and arrays, a call to a
`Sub` or another unsupported built-in, `Exit Do`, and other statements outside
the subset leave the loop to the interpreter. Whole-number values are still
represented as `f64` in compiled code; an `i64` arithmetic path remains future
work for the `If`/`Mod` microbenchmark gap below.

### Functions and drawing

A `Function` is compiled into a loop when it has only numeric parameters with
declared types, passed by value or by reference but never assigned; declares its
locals with `Dim` before its first statement; assigns its result by name on every
path before any `Exit Function`; and does not call itself. It may read and write
globals, directly or through the `Function`s and `Sub`s it calls at any depth:
the loop gives each one a register shared with the caller, and a same-named
caller local keeps the loop out of compiled code rather than being confused with
the global. Its parameters are converted to their declared type, as the
interpreter does for a value argument; a `ByRef` one given a variable is not,
which the interpreter does not either. Its result is the last value assigned to
its name, with that value's own type: the interpreter ignores `As Double` and
`As Long` on a return type, so `Function F() As Double` with `F = 1` gives a
`Long`. Compiled code does the same.

A `Sub` is compiled into a loop when it has numeric parameters and locals, with
no drawing, no `Print`, and no call to another procedure. It may read and write
globals in the same way as a `Function`. Its `Exit Sub` jumps to the end of the
inlined body.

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
`Integer` variable keeps its 32-bit value, as `coerce_typed` does; a `Single`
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

To compare a compiled `If`/`Mod` loop with a `Sub`-calling loop that currently
falls back to the interpreter, run the paired benchmark in release mode:

```sh
cargo test --release -p oxbasic_runtime --test jit_benchmark -- --ignored --nocapture
```

It runs `examples/jit_bench.bas` with the JIT disabled and enabled, verifies both
checksums (`-5000000` and `50005000`) match, and confirms exactly one loop was
compiled: the `If`/`Mod` loop. The separate loop calls `AddToTotal` and remains
interpreted. It then prints median whole-program wall times from seven
alternating samples. This is a benchmark, not a CI timing assertion; results
vary by machine and build environment.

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

## Measured: `If` and `Mod` loops

A 100-million-pass loop with `If`, `Mod` and an add takes 0.25 s (2.5 ns a pass),
and `Mod` alone 0.11 s. A hand-written `i64` loop with the same body takes
0.045 s, so there is a 5x gap on this micro loop. `basica.bas` (10 million
passes) runs in 0.03 s, so the gap does not show in the programs measured here.

Folding a constant divisor into the code was tried and gave no speed-up, so it
was not kept; its tests were (`jit_tests.rs`, divisors of every kind). Values are
`f64` inside compiled code, so each `Mod` converts to an integer and back.
`s = s + i` costs 0.32 s per 100 million passes because the sum of two `Long`s
may become a `Double`, so every add checks the `Long` range. A `Long` is 64-bit
in the interpreter, but compiled code holds numbers as `f64`, which is exact only
to 2^53: a `Long` beyond ±2^53 refuses the compiled run, so the interpreter's
exact 64-bit arithmetic applies there. An `i64` path for values known to be whole
numbers would close the speed gap.

## Repainting in the IDE

The fractal's draw logic runs in 0.16 s through the IDE's session, with 61 form
snapshots for the window (one per `DoEvents`, every 8 rows). Rebuilding the
640 x 480 picture for the window costs about 14 to 23 ms in all, so the byte
conversion is not the cost. The GPU upload and the window's frame time were not
measured.

## Still to do

- Arrays, strings, multi-item/separator `Print`, and `Print` in a
  loop that contains a nested loop.
- An `i64` path for whole-number arithmetic (above).
- Cache compiled loops across runs in the IDE (each run compiles again).
- Breakpoints keep the whole program in the interpreter. A fractal run with one
  breakpoint takes about 5.9 s instead of 0.16 s.
