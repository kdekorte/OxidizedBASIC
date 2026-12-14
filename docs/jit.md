# Compiled loops

`oxbasic_runtime` compiles eligible numeric `For` and `While` loops with
Cranelift (the `jit` feature, on by default). Some unsupported loop bodies use a
native controller with an interpreter callback; other unsupported loops remain
interpreted. The interpreter is the reference: a compiled loop must give the
same output and variable values, including `Long` behavior across the full
`i64` range.

## What is compiled now

- A `For` loop in the main frame or a regular procedure, with no debugger
  that can pause, whose counter and
  body variables are declared `Long` or hold an integral value.
- The body may use `Assign`, `If`/`Else`, and `For` loops nested inside (with
  any `Long` step, or none), and unary `-`, `+ - * \\ Mod` and comparisons on
  `Long` values, with checked `i64` arithmetic. An overflow, a zero divisor, or
  the `MIN \\ -1` edge refuses the run, and the interpreter raises the error. A
  nested loop's bounds and step are evaluated once on entry, and its counter
  keeps its last value, as the interpreter leaves it.
- A declared 32-bit `Integer` counter can use the same native `i64` loop engine
  for a narrower body subset: simple assignments to declared `Long` variables,
  with no writes to the counter, nested control flow, or non-Long body state.
  Its private loop counter continues in `i64`; the value exposed to the body
  and left in the variable is clamped to the signed 32-bit `Integer` range, as
  normal typed assignment does. Other `Integer` loop shapes remain interpreted.
- Array elements (`squares(i) = i * i`, `total = total + a(i)`,
  `g(i, j) = i * 10 + j`) are compiled for `For` loops. The elements live in a
  flat region of the loop's buffer, bounds-checked per subscript so an
  out-of-range index refuses and the interpreter raises error 9, and a
  written-mask records which elements a store touched so the hook writes back
  only those — an untouched element keeps its exact variant, as the interpreter
  leaves it. Multi-dimensional arrays use the interpreter's row-major order, so
  the flat slot matches the interpreter's. The array must be undeclared or
  declared `Long` (another element type would coerce on store), with integral
  elements at loop entry. A dynamic array (no `Dim` bounds) is one dimension.
  `While` loops do not take arrays.
- The logical operators are compiled. In conditions (`While`, `If` guards)
  `And`, `Or`, `Xor`, `Eqv`, `Imp` and `Not` combine comparisons. In value
  position (`r = a And b`) they are the interpreter's bitwise `i64` operators,
  and a boolean result (`r = (i < 2)`) coerces to 1/0 — so the target must be
  declared `Long`; an undeclared target would store a `Boolean` the compiled
  path cannot represent, and the loop is refused. `Eqv` and `Imp` compile only
  over comparison operands: their logical and bitwise forms differ, and only
  the logical one is unambiguous. A loop that uses a logical operator also
  refuses when a name holds a `Boolean` at entry, where the interpreter would
  take its logical path.
- `Select Case` compiles in a `For` body over a whole `Long` subject: `Value`
  items as equality, `Range` as `>= lo And <= hi`, `Is` as the comparison, and
  `Case Else` as the fall-through. Items are tested in written order and only
  when reached — the interpreter evaluates an item's expression lazily, and a
  hit on an earlier item never evaluates a later one — and the arms run in
  order with the first hit winning.
- Direct calls to eligible global `Sub`s and `Long`-returning `Function`s in a
  counted `For` body can be expanded into native loop code. The first supported
  subset requires required `Long` parameters, scalar `Long` state, and numeric
  assignment bodies; a `Function` body may also branch with `If`/`ElseIf`/
  `Else` over such assignments, writing its result slot in any arm, and may
  call eligible `Sub`s, which expand with the same rules as a loop-body call.
  `ByVal` arguments are captured into generated loop slots; `ByRef` arguments
  must be simple scalar variables and are mapped to caller slots. Supported
  Functions are inlined at their expression position, preserving left-to-right
  snapshots and global side effects. Unsupported arguments, shadowed globals,
  nested/recursive calls, and other statements fall back to the existing
  interpreter path. This is compile-time inlining, not a native call into a
  separately compiled procedure.
- A counted `For` with built-in calls uses a compiled loop controller and a
  callback into the interpreter for each body pass. This reuses the existing
  implementations and preserves String/Array/Variant values and BASIC errors;
  the body itself is interpreted. It works in the main frame and inside Subs.
- Each `Do` form (`Do While`, `Do Until`, and post-test `Loop While`/`Loop Until`,
  including an unconditional `Do ... Loop`) uses that same callback controller
  when JIT is enabled and debugger/error-trapping rules allow it. The controller
  preserves pre-test versus post-test behavior, `Until`, `Exit Do`, interpreter
  errors and Variant semantics; conditions and bodies remain interpreted, so
  this is not a native-code speedup.
- `For Each` over an array uses the numeric native `For` compiler when the source
  is a nonempty declared `Long` array (one or more dimensions); the iteration
  variable is a distinct declared `Long`; and the body fits the compiled `Long`
  subset without calls, output, or writes to the source array. The array's
  elements are copied into the compiler's slots at loop entry, preserving
  snapshot iteration. Multi-dimensional indices are mapped from the flat
  row-major iteration ordinal.
  `Exit For` is supported in this subset, including when nested under `If` or
  `Select Case`; nested loops exit only their innermost loop.
  Other array `For Each` loops use the callback controller (or the interpreter
  when debugging/error trapping is active), preserving `Variant` item assignment,
  errors and empty arrays. The callback fallback is not a native-code speedup.
- File and filesystem statements (`Open`, `Input #`, `Print #`, `Get`/`Put`,
  `Seek`, `Dir`, `Kill`, directory changes and related operations) take the same
  callback-controller path in a counted `For`: the controller remains available
  with JIT enabled, while each side-effecting body pass runs through the
  interpreter. This also works inside a `Sub`; it preserves normal file state
  and errors but is not a native I/O speedup.
- Outside an inlined loop call, eligible global `Sub`s and `Long`-returning
  `Function`s can still execute as separately compiled procedure bodies. The
  interpreter creates the frame and binds arguments, including ByRef aliases;
  Function results return through the interpreter frame. This standalone path
  can cost more than interpretation for tiny bodies because of per-call slot
  marshaling. Local declarations, arrays, nested calls, unsupported statements,
  class members, and recursion fall back to the interpreter. Calls inside a
  separately compiled procedure body are not emitted as native calls yet.
- A `While` loop in any frame — the main frame or a `Sub`'s — whose names are
  all `Long` (exact `i64` arithmetic), all `Double` (`f64`), or a mix of both.
  In a Sub the names are its locals, read and written through its frame. In a
  mixed loop each name keeps its own type: `Long` names are exact `i64` with
  checked `+ - *`, and `Double` names are `f64` (`jit_mixed`). A comparison
  runs on `i64` when both sides are `Long` and on `f64` when both are
  `Double`; a `Long` compared with a `Double` (or used in a `Double` expression)
  is converted to `f64` exactly, and the run refuses past 2^53, where that
  conversion would round. This is the shape of the fractal demo's
  escape loop, which runs inside `Sub DrawFractal`. The conditions of all three
  `While` paths accept `And`, `Or`, `Xor`, `Eqv`, `Imp` and `Not` over
  comparisons.
- A debugger that can pause at the loop's depth — a breakpoint set, or a step
  pending for that depth or shallower — refuses the compiled path, so
  breakpoints and stepping always work. A debugger hook alone does not (the
  IDE's Run button attaches one and immediately continues), so a plain Run
  uses the JIT; the break-on-start that Run mode skips cannot refuse a loop
  deeper in a Sub. A breakpoint set mid-run takes effect at the next loop
  entry.
- Eligibility is checked again at each entry: a previous refusal does not
  blacklist the site when values, bounds or array shapes change. Successful
  `While` and mixed `For` compilations are cached. Rechecking unsupported
  loops adds some entry overhead.
- `Interpreter::native_loop_run_count()` counts completed native invocations,
  not callback-controller runs or loops that resume in the interpreter. Pair
  it with JIT-on/off output comparisons when testing coverage. The runtime's
  end-to-end checks live in `crates/oxbasic_runtime/tests/jit_loops.rs`; they
  compare output in both modes and assert native dispatch for eligible paths.
- `Interpreter::callback_loop_run_count()` counts completed invocations of the
  callback controller, including `Do` and callback-fallback array `For Each`
  loops; native `For Each` loops increment `native_loop_run_count()` instead.
  Neither counter means a callback-driven BASIC body was compiled.
- Set `OXB_JIT_TRACE=1` to print, for each loop, whether it compiled, how
  long the compile and run took, or why it was refused.
- The JIT is on by default. Set `OXB_JIT=0` (or `off`, `false`, `no`) to run
  every loop in the interpreter, for comparison or to rule the JIT out.

## What is not compiled, and why

- `For Each` item assignment and bodies still use interpreter dispatch under
  the native callback controller when they are outside the restricted native
  array subset above (including empty arrays and non-`Long` item/array types).
  Native scalar loops also defer to the interpreter when
  multiple names alias the same storage, such as two `ByRef` arguments bound to
  one variable.

- Unsupported user Function calls inside loop expressions still use the
  interpreter procedure path. Eligible numeric Function calls are expanded into
  the loop code as described above.
- Built-in calls in counted `For` bodies are semantically available in JIT mode,
  but execute via the interpreter callback rather than native JIT emitters.
  `While` loops that the numeric emitters refuse use a compiled loop controller
  with the same interpreter callback for each condition/body pass. This covers
  string, array, and other `Variant` values while preserving interpreter errors;
  numeric `While` loops in the supported subset still use native emitters.
  The callback controller does not compile the BASIC body, so it is a semantic
  compatibility path rather than a promised speedup.
- Loops whose body calls a `Sub` or `Function` in other forms, `Print`, and
  file or graphics statements.
- Native numeric `For` loops with bodies that call a `Sub` or `Function` in
  unsupported forms, `Print`, and file or graphics statements. Built-in calls
  are the exception: those use the callback controller described above.
- Recursive procedure calls remain interpreted; a recursive call body is
  refused for compiled-procedure execution to preserve the runtime's stack and
  error semantics.
- A mixed-name `For` loop compiles when its counter is a `Long`; the fractal's
  `For` loops stay interpreted because their bodies call graphics statements.
- Arithmetic operator coverage is intentionally type-specific: native `Long`
  loops support unary `-`, `+ - * \\ Mod` and `^` (a call to the same
  `f64::powf` the interpreter's `Pow` uses; a whole result below 2^53 stays a
  `Long`, and anything else — fractional, past 2^53, or an operand past 2^53 —
  refuses so the interpreter answers); mixed `For` loops support `+ - * / ^`
  in `Double` expressions and `+ - * \\ Mod` in `Long` expressions.
  The narrow native `Integer`-counter path is described above. A loop
  containing an unsupported operator falls
  back to the interpreter; see `tests/jit_loops.rs` for native-versus-fallback
  operator and Integer-counter coverage.

## Measured speed (release build)

Historical wall-clock measurements from release builds, 3 runs each, JIT on vs
`OXB_JIT=0`:

| Program | JIT on | JIT off | Speedup |
|---|---|---|---|
| `basica.bas` | 0.02 s | 1.42 s | about 80× |
| `jit_bench.bas` | 0.31 s | 1.51 s | about 5× |
| Mandelbrot 320×240 (`tests/speed.rs`, 3 runs) | 0.29–0.30 s | 2.54–2.60 s | about 9× |
| `sub_loops.bas` (before compiled procedures) | 0.28 s | 0.28 s | none |
| fractal compute, top level | 1.1 s | 10.4 s | about 9× |
| fractal compute, inside the `Sub` | 1.3 s | 11.0 s | about 8× |
| fractal app, IDE Run (full draw) | 1.7 s | 11.5 s | about 7× |

The callback path was measured separately in a release build with 100,000
`While` passes doing `UCase$(Right$(...))`, five samples per mode and the median
reported. Across isolated runs, JIT-controller and interpreter-only times were
about 0.069–0.073 s (about 0.99–1.02×, within run-to-run noise). Treat this as no meaningful speedup:
the loop body remains interpreted, and the controller exists for JIT-mode
coverage and consistent semantics. The Mandelbrot row above records historical
manual JIT-on/off measurements; the current `tests/speed.rs` Mandelbrot test
compares plain execution with a debugger hook instead. Two isolated runs of that
current test measured 0.30 s plain and 0.30–0.31 s with the hook.

The native `For Each` benchmark in `tests/speed.rs` traverses a zero-initialized
array of 100,001 declared `Long` elements and sums them. In a release run on the
development Mac after native `Exit For` support (seven samples per mode, median),
the native-eligible case took 0.0011 s with JIT and 0.0201 s with JIT disabled
(19.07×); the `Variant`-typed callback case took 0.0216 s with JIT and 0.0208 s
with JIT disabled (0.96×). The latter is within measurement noise and confirms
the callback path itself does not speed up the interpreted body. The native case
was 19.64× faster than the callback JIT case in this microbenchmark. These are
local wall-clock results, including program/array setup, not a portable
performance guarantee. Re-run with:

```sh
cargo test --release -p oxbasic_runtime --test speed native_for_each_long_array_speed -- --ignored --nocapture
```

Output is identical in both modes. For `sub_loops.bas`, the measured release CLI
timings progressed as the JIT gained procedure inlining (five runs per mode):

| Implementation | JIT on (median) | JIT off (median) | Notes |
| --- | ---: | ---: | --- |
| Before procedure inlining | 0.53 s | 0.34 s | Some eligible procedure bodies were compiled, but calls still crossed the interpreter boundary. |
| Sub-call inlining | 0.40 s | 0.34 s | Three loops expanded supported Sub calls. |
| Sub and Function inlining | 0.19 s | 0.32 s | Three Sub loops and two Function loops were confirmed in the trace; output hashes matched. |

The latest warm JIT runs were 0.18–0.19 s; the first cold run was 0.20 s.
Unsupported Subs/Functions still use the interpreter. The fractal's gain is the
mixed escape `While`, which
compiles inside `DrawFractal`; its `For` loops still run in the interpreter,
and the app's draw time also includes `PSet` and `DoEvents`. With a breakpoint
set the app draws in 12.0 s again: a debugger that can pause refuses the
compiled path, so debugging behaves exactly as before.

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
