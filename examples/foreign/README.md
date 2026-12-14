# Foreign procedures: calling a native library

This example shows how a BASIC program calls a function written in C, through a
native shared library (a `.dylib` on macOS), using `Declare ... Lib`.

## Files

- `mathlib.c`: the C source of the library. It exports six functions.
- `libmathlib.dylib`: the library built from `mathlib.c`.
- `foreign_demo.bas`: the program. It declares `Add`, `Scale`, `Slen` and
  `Upper`, calls each, and prints the results, including a `String` passed by
  value and one passed by reference.
  their results.

## Build the library

From the repository root:

```sh
clang -dynamiclib -o examples/foreign/libmathlib.dylib examples/foreign/mathlib.c
```

The library is not stored in git, so you must build it before running the
example. Rebuild it any time you change `mathlib.c`.

## Run the example

```sh
oxbasic run examples/foreign/foreign_demo.bas
```

Expected output:

```
42
6
5
ABC DEF
```

## The declaration

```basic
Declare Function Add (ByVal a As Long, ByVal b As Long) As Long Lib "examples/foreign/libmathlib.dylib" Alias "bas_add"
```

- `Declare Function` names the BASIC procedure. `Declare Sub` is used for a
  procedure with no result.
- The parameter list comes right after the name, before `As` and `Lib`.
- `Lib` gives the library file. The path is used as written, so it is relative
  to where you run `oxbasic`.
- `Alias` gives the exported C symbol name, when it differs from the BASIC name.

## Parameters

| Form | C receives | Written back to the caller |
|---|---|---|
| `ByVal x As Long` | `int64_t` | no |
| `ByVal x As Double` | `double` | no |
| `ByRef x As Long` | pointer to `int64_t` | yes |
| `ByRef x As Double` | pointer to `double` | yes |
| `ByVal s As String` | NUL-terminated `char*` | no |
| `ByRef s As String` | writable `char*` | yes |

A `ByRef` argument must be a plain variable to receive its written-back value.
A `Long` argument passed to a `Double` parameter is converted, as in VB6.

## The functions in `mathlib.c`

| C function | Declared in BASIC as | What it does |
|---|---|---|
| `bas_add(a, b)` | `Add` | Returns `a + b`. |
| `bas_scale(x, factor)` | `Scale` | Returns `x * factor`. |
| `bas_bump(&a, b)` | `ByRef a As Long`, `ByVal b As Long` | Adds `b` into `a`, and returns the old `a`. |
| `bas_halve(&x)` | `ByRef x As Double` | Halves `x` in place. |
| `bas_len(s)` | `ByVal s As String` | Returns the length of `s`. |
| `bas_upper(s)` | `ByRef s As String` | Upper-cases `s` in place, and returns its length. |

The `ByRef` string case relies on the buffer being large enough. The buffer is
exactly the string's length plus one terminator byte, so C must not write past
it. `bas_upper` only changes letters, so its output is never longer than its
input.

## Limits

- The first six integer-class arguments (`Long`, `String`, and `ByRef` pointers)
  and the first eight `Double` arguments go in registers, in any order. Further
  integer-class arguments go on the stack, up to 16 of them. A ninth `Double` is
  refused with an error, since a stack-passed `Double` is not supported.
- Only `Long`, `Double`, and `String` parameters are supported. Arrays,
  `Optional` and `ParamArray` are not.
- `Long`, `Double` and `String` arguments may be mixed; integer-class and
  `Double` arguments use their respective C ABI argument registers. `Long`
  arguments passed to `Double` parameters are converted. A ninth `Double` is
  unsupported because stack-passed `Double` arguments are not implemented.
- The declaration is trusted, as in VB6. Nothing checks that the real C
  function has the signature the declaration describes. A mismatch can crash
  the program.
- The library is macOS-only, and must be built as a `.dylib`.

## Using `bas_bump`, `bas_halve`, and the string functions

The `ByRef` `Long` and `String` cases are also covered by the tests in
`crates/oxbasic_runtime/tests/foreign.rs`. The `ByRef` `Long` example, which
is not in the demo:

```basic
Declare Function Bump (ByRef a As Long, ByVal b As Long) As Long Lib "examples/foreign/libmathlib.dylib" Alias "bas_bump"
Dim n As Long
n = 10
Print Bump(n, 5)   ' prints 10, the old value
Print n            ' prints 15
```
