# Compiled loops: removed, and the plan to rebuild

The Cranelift JIT that compiled numeric `For`, `While` and `Do` loops has been
removed from `oxbasic_runtime`. The interpreter is now the only execution path,
and it is the reference the rebuilt compiled path must match.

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
