# Compiled loops

`oxbasic_runtime` compiles some `For` loops with Cranelift (the `jit` feature,
on by default). The interpreter is the reference: a compiled loop must give the
same output and the same variable values as the interpreter, across the full
`i64` range. Loops the compiled path does not cover run in the interpreter.

## What is compiled now

- A `For` loop in the main frame, with no debugger attached, whose counter and
  body variables are declared `Long` or hold an integral value.
- The body may use `Assign`, `If`/`Else`, and `+ - * \ Mod` and comparisons on
  `Long` values, with checked `i64` arithmetic. An overflow, a zero divisor, or
  the `MIN \ -1` edge refuses the run, and the interpreter raises the error.
- A top-level `Sub` call in the body is a pause point: the compiled loop stores
  its variables, returns, and the interpreter runs the call and the rest of the
  pass. Each `Sub` call costs about 0.8 µs in the interpreter.
- Set `OXB_JIT_TRACE=1` to print, for each `For` loop, whether it compiled, how
  long the compile and run took, or why it was refused.
- The JIT is on by default. Set `OXB_JIT=0` (or `off`, `false`, `no`) to run
  every `For` loop in the interpreter, for comparison or to rule the JIT out.

## What is not compiled, and why

- **Function calls inside an expression** (`tsum = tsum + Tally(i)`). The loop
  is refused. Compiling around the call would need the loop to pause mid-
  statement and resume with the call's value. That resume path is the riskiest
  part of the JIT, and the call itself still runs in the interpreter at about
  0.4 µs, so the gain is small. This is a known limit, not planned work.
- Loops whose body calls a `Sub` or `Function` in other forms, `Print`, arrays,
  `Double` arithmetic, and file or graphics statements.

## Measured speed (release build)

Release build, wall clock, 3 runs each, JIT on vs `OXB_JIT=0`:

| Program | JIT on | JIT off | Speedup |
|---|---|---|---|
| `basica.bas` | 0.01–0.03 s | 1.34–1.35 s | about 100× |
| `jit_bench.bas` | 0.01 s | 1.42–1.43 s | about 140× |
| `sub_loops.bas` | 0.25–0.27 s | 0.25–0.26 s | none |

Output is identical in both modes. `sub_loops.bas` gains nothing because its
time goes to `Sub` calls and `Function` calls in expressions, which the
interpreter still runs.

## History

The first JIT compiled numeric loops with each number held as an `f64`. Past
2^53 that is inexact, so each boundary needed a refusal and a new edge case.
That JIT was removed, then rebuilt on exact `i64` values. The sections below
are the record of that decision and the rebuild.

# Previous: why the first JIT was removed

The Cranelift JIT that compiled numeric `For`, `While` and `Do` loops was
removed. The interpreter was the only execution path, and it was the reference
the rebuilt compiled path had to match.

## Why it was removed

The compiled code held every number as an `f64`. A `Long` is a 64-bit integer,
and an `f64` holds integers exactly only up to 2^53, so every fix at that
boundary was a refusal that sent the loop back to the interpreter, plus a new
edge case. Loop counters past 2^53 stalled, and the compiled and interpreted
results needed a separate guard each time. Making `Long` exact needed the value
model itself changed, not one more check. Rather than keep patching it, the
compiled path was removed and is to be rebuilt on an exact model.

## What the interpreter does now

- `Long` is a 64-bit integer. `+`, `-`, `*`, negation, and `For` counters use
  checked `i64` arithmetic, and an overflow raises Overflow (error 6).
- A `For` counter with whole-number bounds counts in `i64`, so it stays exact
  across the whole `Long` range.
- Integer literals are exact up to `i64`.

## Measurements that informed the decision

These were taken with the compiled path on and off, on a release build.

| Loop | Interpreter | Compiled, `f64` store |
|---|---|---|
| `COUNT = COUNT + I`, 100 million passes | about 0.5 s | about 0.08 s |
| `If`/`Mod` loop, 100 million passes | about 0.4 s | about 0.14 s |

The compiled path was about 5 times faster on numeric loops. The `i64` per-operation
add was tried and was slower, since each add converted between `f64` and `i64`.

## The rebuild

The rebuilt compiled path keeps each `Long` variable as an exact `i64` in
compiled code, and each `Double` as an `f64`, so there is no shadow copy to
drift. The plan:

1. Store `Long` variables as `i64` in the compiled frame, and read and write
   them only as `i64`. `Double` stays `f64`.
2. Make `Long` arithmetic, comparisons and `For` counters use checked `i64`,
   with the interpreter's rules and its Overflow.
3. Compile only what is proven equal to the interpreter, and check each
   construct by running the same program with compiled code on and off.
4. Include tests across the whole `i64` range, not only inside 2^53: counters
   at `i64::MAX` and `i64::MIN`, steps that overflow, and mixed `Long`/`Double`
   operands.

Until that is built and its tests pass, loops run in the interpreter, which is
correct across the full range but slower.
