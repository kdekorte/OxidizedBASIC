# JIT design note: strings and arrays

Status: proposal, not implemented. Compiled loops today handle only numbers
(see `jit.md`). This note sets out how strings and arrays could be compiled,
and asks for a decision before any code is written.

## What exists now

- A compiled value is an `f64` (`Value`) with a `Tag` (`jit.rs`): a known
  constant type `K(i64)`, or a run-time type `V`. There is no reference or
  pointer type, so nothing in compiled code can own or point to heap data.
- The interpreter keeps a string as `Variant::String(String)` and an array as
  `Variant::Array(Rc<RefCell<VbArray>>)`, inside each variable's
  `Rc<RefCell<Variant>>` cell (`lib.rs`). A `VbArray` holds `dims`, `lower` (the
  first valid index) and `data: Vec<Variant>`, so each element is a full
  `Variant` with its own type. A helper therefore checks the element's type on
  every read, which a plain `f64` slot would not need.
- A compiled loop reads its variables from `nums`/`tags` at entry and writes
  them back at exit. Globals a called `Sub` or `Function` uses share the
  caller's registers (see `jit.md`).

So compiled code has no way to hold a string or an array, and every one of
them must be read or written through the interpreter's own storage.

## The options

**A. Handles into the interpreter's storage.** Compiled code receives, at
entry, a table of raw pointers to each string or array cell that the loop
uses. Element reads and writes call small Rust helpers that take the pointer
and index, and return or store a number. The helpers do the bounds check and
the type check, and raise the same errors as the interpreter.

- Keeps one copy of the data: the interpreter's. No write-back.
- Each access is a call to a helper, so a tight array loop is faster than the
  interpreter but slower than a pure numeric loop.
- The pointers are valid only while the loop runs and the array is not
  replaced. `ReDim` swaps in a new `VbArray` and `Erase` resets its elements,
  so a `ReDim` or `Erase` of the array inside a compiled loop must refuse the run.

**B. Copy in, copy out.** Copy each array into a flat `Vec<f64>` when the loop
starts, work on the copy, and copy back at exit (as numeric variables are now).

- Fast element access, since it is plain memory.
- The copy costs time proportional to the array size on every entry, so a
  short loop over a large array can be slower than the interpreter.
- A string cannot be copied into `f64` slots, so strings still need option A.
- Any error or refusal mid-loop must restore the array, or the interpreter
  re-runs against a partly changed array.

**C. Leave them to the interpreter.** Keep the current refusal, and accept
that loops over arrays and strings are not compiled.

## Recommendation

Option A for arrays, limited to numeric element types, with the element
helpers and their errors written once in Rust and shared with the interpreter
where possible. Strings come later, as read-only handles (`Len`, `Mid`, `Asc`
on a string variable), because a string needs a length and a character store
that the helpers can read without allocating.

Option B is rejected: it changes how a loop's data is owned, and its entry cost
makes short loops slower.

## Behaviour that must match the interpreter

- Index out of range, and a `Dim` size that differs from the index: the same
  error number and message as the interpreter.
- `Option Base`, and the array's declared bounds.
- A variant array element that is not numeric: the loop is refused.
- A `ReDim` or `Erase` of the array during the loop: the run is refused.
- Element and string values are read as the interpreter reads them: a `Long`
  element stays `Long` in the result, as a numeric variable does now.

## Tests that would be needed

- Each shape compiled and checked against the interpreter with the JIT on and
  off, as the other JIT tests do.
- Out-of-range index: same error, same output, with the JIT on and off.
- `ReDim` inside a loop that reads the array: refused, same output.
- A same-named caller local that shadows a global array: not shared.

## Decisions needed

1. Accept option A, or choose another route?
2. Arrays first, with strings after, as recommended?
3. Which element types to support in the first step: `Long` only, or every
   numeric type the loop already supports?
