# OxidizedBASIC keyword reference

Every keyword the language accepts, what it does, and the limits that matter.
Keywords and identifiers are case-insensitive: `print`, `PRINT` and `Print`
are the same statement. Each line is one statement, or several separated by
`:`. A `'` or `Rem` starts a comment.

This follows the grammar (`crates/oxbasic_parser/src/oxbasic.pest`) and the
runtime, so it describes what runs today. A line the parser cannot read is
reported as a syntax error, and the editor underlines it.

## Program structure

| Keyword | Form | Meaning |
|---|---|---|
| `Sub` | `[Public\|Private] Sub Name(params)` … `End Sub` | A procedure with no value. |
| `Function` | `[Public\|Private] Function Name(params) [As Type]` … `End Function` | A procedure that returns a value: assign the value to `Name`. |
| `Static` | `Static x` | Declares a variable that keeps its value between calls. |
| `Global` | `Global x` | Declares a module-level variable. |
| `Public`, `Private`, `Friend` | Visibility of a procedure | The parser retains the declared visibility. In project runs, standard-module `Private` Subs and Functions can only be called from their declaring module. Class `Private` methods and property accessors are callable only from code in the same class. Direct host event dispatch is unaffected. `Friend` module-level access is not enforced yet. |
| `Exit` | `Exit Sub`, `Exit Function`, `Exit For`, `Exit Do` | Leaves the named block early. |
| `End` | `End` | Stops the program at once. |
| `Stop` | `Stop` | Pauses in the debugger. Does nothing outside the IDE. |

Parameters may be `ByVal` or `ByRef` (ByRef is the VB default), `Optional`
with a default value, `ParamArray` for a variable list, and `As Type`. A
`ByRef` argument shares the caller's variable.

## Declarations

| Keyword | Form | Meaning |
|---|---|---|
| `Dim` | `Dim x`, `Dim x As Long`, `Dim a(10)`, `Dim a()` | Declares a variable, a fixed array (indices `0` to `10`, or `1` to `10` under `Option Base 1`), or a dynamic array (`a()`). |
| `Const` | `Const N = 10` | A named constant. |
| `ReDim` | `ReDim a(n)`, `ReDim Preserve a(n)` | Resizes a dynamic array. `Preserve` keeps the elements that are still in range. |
| `Erase` | `Erase a` | Resets a fixed array to its defaults, or empties a dynamic array. |
| `Let` | `Let x = 5` | Optional: the same as `x = 5`. |
| `Set` | `Set obj = Form2`, `Set obj = New Counter`, `Set obj.Child = other` | Assigns an object reference. Objects are compared by identity, and a class variable needs `Set` (a plain `=` is error 13). |
| `Class` | `Class Counter` … `End Class` | A class module declared in the program: `Dim`/`Public`/`Private` fields, `Sub` and `Function` members, and `Property Get`, `Property Let` and `Property Set` accessors. `Me` is the current instance. `Class_Initialize` runs when an instance is created. |
| `New` | `Set c = New Counter` | Creates a new instance of a `Class` in the program. |
| `Type` | `Type Point` … `End Type` | A record. Each line is `Field As Type`. A field may be an array (`Vals(2) As Long`) or another `Type`. |
| `Enum` | `Enum Color` … `End Enum` | Named constants. A member without `= value` is one more than the member before it, starting at 0. |
| `Declare` | `Declare Function Add (ByVal a As Long, ByVal b As Long) As Long Lib "libmath.dylib" Alias "bas_add"`, or `Declare Sub Name (...) Lib "file"` | Calls a function in a native shared library (`.dylib`) by its exported name, which `Alias` gives when it differs from the BASIC name. Parameters may be `ByVal` or `ByRef` `Long`, `Double` or `String`, with up to eight `Double` arguments, and integer-class arguments (`Long`, `String`, `ByRef` pointers) beyond the first six passed on the stack, up to 16 of them. A `ByRef` argument that is a variable receives the value C leaves in it. A `Long` argument converts to a `Double` parameter. The result is `Long`, `Double` or none for a `Sub`. The declared types are trusted: a wrong declaration can crash the process, as in VB6. Arrays, `Optional` and `ParamArray` are not supported yet. |
| `DefInt`, `DefLng`, `DefStr`, `DefBool`, `DefDbl`, `DefSng`, `DefCur`, `DefDate`, `DefVar`, `DefObj`, `DefVrnt` | `DefInt I-N, X` | The type given to undeclared names whose first letter falls in each range. An explicit `As` type wins. |

A `Public` or `Private` prefix on `Declare` is accepted and has no effect. `Private` module procedures are enforced only when source is run as a project, where the project loader supplies module ownership. Standalone source has no module map and retains the prior permissive behavior. Class `Private` methods and property accessors are enforced by the runtime.

Declared types are `Integer`, `Long`, `Byte`, `Single`, `Double`, `Currency`,
`String`, `Boolean`, `Date`, `Variant`, and any user `Type`. A numeric
variable starts at `0`, a `String` starts empty, and a `Boolean` starts
`False`.

Storing a value into a declared variable converts it to the variable's type:

| Type | What it holds | Outside its range |
|---|---|---|
| `Integer` | A 32-bit whole number, rounded (halves away from zero) | held to the range |
| `Long` | A 64-bit whole number, rounded (halves away from zero) | held to the range |
| `Byte` | A whole number from 0 to 255, rounded | overflow (error 6) |
| `Currency` | A number rounded to four decimals, within ±922,337,203,685,477.5807 | overflow (error 6) |
| `Date` | A date serial from 100-01-01 to 9999-12-31 | overflow (error 6) |

Negating the most negative `Integer` widens the result to a `Long`. Negating the
most negative `Long`, and a `Long` sum, difference or product outside the 64-bit
range, is an Overflow (error 6). A `Long` is held exactly across its whole range.

**Compatibility note:** `Integer` is now 32-bit in memory (it was 16-bit) and
`Long` is now 64-bit (it was 32-bit). Programs that relied on an `Integer`
wrapping at 16 bits, or a `Long` clamping at 32 bits, will behave differently.
Records in random/binary files use the runtime's file layout: `Integer` is
encoded in 2 bytes and `Long` in 8 bytes. This differs from classic VB6's
16-bit `Integer` / 32-bit `Long` widths; do not assume record files are
byte-compatible with VB6. See `examples/fileio/README.md` for the example
record layout.

## Option statements

| Keyword | Form | Meaning |
|---|---|---|
| `Option Explicit` | `Option Explicit` | Every variable must be declared before it is used. |
| `Err` is always defined, so `Err.Number` and `Err.Description` work under `Option Explicit` too. |
| `Option Base` | `Option Base 0` or `Option Base 1` | The lowest index of arrays declared after it. |
| `Option Compare` | `Option Compare Text` or `Option Compare Binary` | `Text` makes string comparisons ignore case. |

## Control flow

| Keyword | Form | Meaning |
|---|---|---|
| `If` | `If c Then …`, `If c Then … [ElseIf …] [Else …] End If`, `If c Then s1 Else s2` | Conditional. Block and one-line forms are both supported. |
| `Select Case` | `Select Case x` / `Case 1, 2` / `Case 3 To 5` / `Case Is > 9` / `Case Else` / `End Select` | A multi-way choice. |
| `For` | `For i = 1 To 10 [Step 2]` … `Next [i]` | A counted loop. |
| `For Each` | `For Each v In coll` … `Next [v]` | A loop over the items of an array. |
| `Do` | `Do While c` … `Loop`, `Do` … `Loop Until c` | A loop with the condition before or after the body. |
| `While` | `While c` … `Wend` | Loops while the condition holds. |
| `GoTo` | `GoTo label` | Jumps to a label in the same procedure. |
| `GoSub` | `GoSub label` … `Return` | Calls a subroutine inside the procedure. `Return` goes back to the statement after the `GoSub`. A `Return` with no `GoSub` is error 3. |
| `Return` | `Return` | Ends a `GoSub` subroutine. |
| `Call` | `Call Name(args)` | Calls a procedure. The parentheses are optional when there are no arguments. |
| `On Error` | `On Error GoTo label`, `On Error GoTo 0`, `On Error Resume Next` | Error handling. An error that is not trapped stops the program and reports its number, its description and the line it happened on (`runtime error 11: division by zero on line 3`). |
| `Resume` | `Resume`, `Resume Next`, `Resume label` | Continues after an error handler. |
| `With` | `With obj` … `End With` | Inside the block, a leading `.Member` is a member of `obj`, so `.Caption = "x"` sets `obj.Caption`. Blocks may nest. |

## Statements

| Keyword | Form | Meaning |
|---|---|---|
| `Print` | `Print a; b, c` | Writes values. `;` joins them, and `,` pads to the next column. A number is printed with a space before and after it. |
| `Debug.Print` | `Debug.Print x` | Writes to the Immediate pane in the IDE. |
| `Mid` | `Mid(s, start [, length]) = text` | Replaces characters of a string in place. The text never extends past the end of the string. |
| `Line`, `PSet`, `Circle` | `Line (x1,y1)-(x2,y2), color, B`, `PSet (x,y), c`, `Circle (x,y), r` | Drawing on a form or a PictureBox. `Step` makes the coordinates relative to the last point. |

## Operators

| Operator | Meaning |
|---|---|
| `^` | Power. |
| `-`, `+` (unary) | Sign. |
| `*`, `/` | Multiply, divide. |
| `\` | Integer division. |
| `Mod` | Remainder. |
| `+`, `-` | Add, subtract. |
| `&` | Join strings. |
| `=`, `<>`, `<`, `<=`, `>`, `>=`, `Is`, `Like` | Comparison. String comparison follows `Option Compare`. |
| `Not`, `And`, `Or`, `Xor`, `Eqv`, `Imp` | Logical and bitwise operators, in VB's order of precedence. |

These arithmetic operators are language features evaluated by the interpreter.
The JIT compiles only a type-specific subset inside eligible loops: native
`Long` loops cover unary `-`, `+ - * \\ Mod` and `^` (whose whole results stay
`Long`); mixed loops cover `+ - * / ^`
for `Double` expressions and `+ - * \\ Mod` for `Long` expressions. A declared
32-bit `Integer` counter also has a narrower native path for simple `Long`-only
assignment bodies; the visible counter clamps to the `Integer` range while its
private loop counter continues in `i64`. See `docs/jit.md` for details.

Literals: decimal (`10`, `1.5`, `1E3`), hexadecimal (`&HFF`), octal (`&O17`),
strings in double quotes (write `""` for a quote inside one), and the
constants `True`, `False`, `Empty`, `Null`, `Nothing`, and the `vb…`
constants such as `vbCrLf`.

## Built-in functions

### Math

| Function | Returns | What it does |
|---|---|---|
| `Abs(x)` | Same type as `x` | The absolute value. |
| `Sgn(x)` | Long | `1` if `x` is positive, `-1` if negative, `0` if zero. |
| `Int(x)` | Number | The largest whole number not above `x`: `Int(-2.5)` is `-3`. |
| `Fix(x)` | Number | `x` with the fraction removed, toward zero: `Fix(-2.5)` is `-2`. |
| `Sqr(x)` | Double | The square root. Error 5 when `x` is negative. |
| `Sin(x)`, `Cos(x)`, `Tan(x)`, `Atn(x)` | Double | Sine, cosine, tangent and arctangent, in radians. |
| `Exp(x)` | Double | e raised to `x`. |
| `Log(x)` | Double | The natural logarithm. Error 5 when `x` is not positive. |
| `Round(x [, digits])` | Number | `x` rounded to `digits` decimal places (default 0). A number exactly halfway goes to the even neighbour: `Round(2.5)` is `2`, `Round(3.5)` is `4`. |
| `Rnd` | Double | A pseudo-random number from 0 up to, not including, 1. |
| `Randomize [seed]` | (statement) | Seeds `Rnd`. With no seed it uses the clock. The same seed gives the same sequence. |
| `Timer` | Single | Seconds since midnight. |
| `Hex(n)` | String | `n` in hexadecimal, capitals: `Hex(255)` is `FF`. |
| `Oct(n)` | String | `n` in octal: `Oct(8)` is `10`. |

### Strings

| Function | Returns | What it does |
|---|---|---|
| `Len(s)` | Long | The number of characters in `s`. |
| `Left(s, n)` | String | The first `n` characters. |
| `Right(s, n)` | String | The last `n` characters. |
| `Mid(s, start [, n])` | String | `n` characters from position `start` (1-based), or to the end when `n` is left out. Error 5 when `start` is below 1. |
| `InStr([start,] s, find [, compare])` | Long | The position of `find` in `s` (1-based), searched from `start`; `0` when not found. `compare` is `vbBinaryCompare` (0), `vbTextCompare` (1), or omitted / `vbUseCompareOption` (-1). Positions count Unicode characters. |
| `InStrRev(s, find [, start [, compare]])` | Long | The last position of `find` at or before `start` (default: end of `s`); `0` when not found. Supports the same compare values as `InStr`. |
| `Replace(s, find, repl [, start [, count [, compare]]])` | String | Replaces up to `count` matches from the 1-based `start` (defaults: 1 and all matches). Supports the same compare values as `InStr`. |
| `UCase(s)`, `LCase(s)` | String | `s` in capitals or in lower case. |
| `Trim(s)`, `LTrim(s)`, `RTrim(s)` | String | `s` without spaces at both ends, at the start, or at the end. |
| `Space(n)` | String | `n` spaces. |
| `String(n, c)` | String | `n` copies of the character `c` (a string or a character code). |
| `StrReverse(s)` | String | `s` backwards. |
| `Chr(code)`, `ChrW(code)` | String | The Unicode character with that code. Error 5 for an invalid code. `ChrW` is currently an alias of `Chr`. |
| `Asc(s)`, `AscW(s)` | Long | The Unicode code point of the first character of `s`. Error 5 for an empty string. `AscW` is currently an alias of `Asc`. |
| `$` string aliases | String | `Left$`, `Right$`, `Mid$`, `UCase$`, `LCase$`, `Trim$`, `LTrim$`, `RTrim$`, `Space$`, `String$`, `Chr$`, `ChrW$`, `StrReverse$`, and `Format$` dispatch to their unsuffixed forms. |
| `Str(n)` | String | `n` as text. A non-negative number gets a leading space, as `Print` gives it: `Str(5)` is ` 5`, `Str(-5)` is `-5`. |
| `Val(s)` | Double | The number at the start of `s`, ignoring leading spaces and stopping at the first character that is not part of a number: `Val("3.5 apples")` is `3.5`. `0` when there is none. |
| `StrComp(a, b [, compare])` | Long | `-1`, `0` or `1` as `a` sorts before, equal to, or after `b`. `compare` accepts 0 (binary), 1 (text), or -1 / omitted (`Option Compare`). |
| `Split(s [, delim [, limit [, compare]]])` | Array | Splits into an array starting at `Option Base`; `limit` caps results, and `compare` accepts 0 (binary), 1 (text), or -1 / omitted (`Option Compare`). An empty delimiter splits into characters. |
| `Join(array [, delim])` | String | The array's items joined by `delim` (a space by default). |
| `Filter(array, match [, include [, compare]])` | Array | Keeps elements containing `match`, or excludes them when `include` is False. Supports binary/text compare; output starts at `Option Base`. |
| `StrConv(s, conversion)` | String | Supports `vbUpperCase`, `vbLowerCase`, `vbProperCase`, `vbUnicode`, and `vbFromUnicode`. Unicode conversions are no-ops because strings are already Unicode. |
| `Hex`, `Oct` | String | See Math. |

### JSON

JSON objects are dynamic, case-sensitive maps held in a `Variant`; JSON arrays
are zero-based `Variant` arrays. Nested objects and arrays can be navigated with
the same functions:

```vb
Dim jsonText As String, root, company, departments, department, teams, team, lead, i As Long
root = JsonParse(jsonText)
company = JsonGet(root, "company")
departments = JsonGet(company, "departments")
For i = 0 To JsonLength(departments) - 1
  department = JsonAt(departments, i)
  teams = JsonGet(department, "teams")
  team = JsonAt(teams, 0)
  lead = JsonGet(team, "lead")
  Print JsonGet(lead, "name")
Next i
```

| Function | Returns | What it does |
|---|---|---|
| `JsonParse(text)` | Variant | Parses a JSON value. JSON null becomes BASIC `Null`; integer-form numbers fitting in `Long` become `Long`, other numbers become `Double`. Invalid JSON raises error 5. |
| `JsonStringify(value)` | String | Serializes JSON-compatible values as compact JSON. Object keys are emitted in ordinal order. `Empty`, `Nothing`, dates, records, and class objects are not JSON values and raise error 13. |
| `JsonGet(object, key)` | Variant | Gets a case-sensitive object property; a missing key returns `Null`. The key must be a String. |
| `JsonAt(array, index)` | Variant | Gets an array item using a zero-based integer index, independent of `Option Base`; a negative or out-of-range index returns `Null`. |
| `JsonHas(object, key)` | Boolean | True when the case-sensitive key exists, including when its value is JSON null; False when absent. |
| `JsonKeys(object)` | Array | Returns the object's property names as a zero-based array in ordinal order. |
| `JsonLength(objectOrArray)` | Long | Number of properties in an object or elements in an array. |
| `JsonType(value)` | String | Returns `object`, `array`, `string`, `number`, `boolean`, or `null`. |

Passing BASIC `Null` as a value, key, or index to `JsonGet`, `JsonAt`,
`JsonHas`, `JsonKeys`, or `JsonLength` raises error 94; container/key/index
type mismatches raise error 13. `JsonAt`, `JsonLength`, and `JsonStringify`
accept only one-dimensional arrays. `JsonType(Null)` returns `null`, and
`JsonStringify(Null)` returns the JSON text `null`. Missing properties and
out-of-range array positions return `Null`, so use `JsonHas` to distinguish a
missing property from one explicitly containing JSON null. In JIT-enabled
callback-controlled loops, these functions use the same interpreter
implementations; JSON operations themselves are not emitted as native code.

In a JIT-enabled counted `For` loop, string and other built-in calls run through
the same interpreter implementations used outside loops. The JIT controls the
loop counter; function arguments and results remain normal BASIC values. This
also works for counted loops inside Subs. See `docs/jit.md` for the current JIT
coverage.

### Choice

| Function | Returns | What it does |
|---|---|---|
| `IIf(cond, a, b)` | Either | `a` when `cond` is true, otherwise `b`. Both are evaluated. |
| `Choose(i, v1, v2, ...)` | Either | The `i`th value (1-based). Null when `i` is outside the list. |
| `Switch(c1, v1, c2, v2, ...)` | Either | The value after the first true condition. Null when none is true. |

### Conversion

| Function | Returns | What it does |
|---|---|---|
| `CInt(x)`, `CLng(x)` | Integer, Long | `x` rounded to a whole number. A half goes away from zero (`CInt(2.5)` is 3, `CInt(-2.5)` is -3), unlike `Round`, which sends it to the even neighbour. |
| `CDbl(x)`, `CSng(x)`, `CVar(x)` | Double | `x` as a number. |
| `CCur(x)` | Currency | `x` rounded to four decimals. Overflow (error 6) past ±922,337,203,685,477.5807. |
| `CBool(x)` | Boolean | `False` for zero, `True` for anything else. |
| `CStr(x)` | String | `x` as text, without the leading space that `Str` adds. |
| `CDate(x)` | Date | `x` as a date serial, from 100-01-01 to 9999-12-31 (overflow, error 6, outside it). A string is not parsed here: use `DateValue`. |

### Type tests

| Function | Returns | What it does |
|---|---|---|
| `IsNumeric(x)` | Boolean | True for a number, or for a string that reads as one. |
| `IsArray(x)` | Boolean | True for an array. |
| `IsEmpty(x)` | Boolean | True for a variable that has never been given a value. |
| `IsNull(x)` | Boolean | True for `Null`. |
| `IsDate(x)` | Boolean | True for a date value (not for a string). |
| `VarType(x)` | Long | The type code: 0 Empty, 1 Null, 2 Integer, 3 Long, 4 Single, 5 Double, 6 Currency, 7 Date, 8 String, 9 Object, 11 Boolean, 8204 Array. |
| `TypeName(x)` | String | The type's name: `Long`, `String`, `Boolean`, `Empty` and so on. |

### Arrays

| Function | Returns | What it does |
|---|---|---|
| `Array(v1, v2, ...)` | Array | An array of the values given, starting at the lower bound (`Option Base`). |
| `LBound(a [, dim])` | Long | The first index of the array (per dimension). |
| `UBound(a [, dim])` | Long | The last index of the array (per dimension). Error 9 when the dimension does not exist. |

### Dates and time

A date is a serial number: whole days since 1899-12-30, with the time of day as
the fraction. So `Now` is a date with a time, and `Date` is `Now` with the time
dropped.

| Function | Returns | What it does |
|---|---|---|
| `Now` | Date | The current date and time. |
| `Date` | Date | Today's date, with no time. |
| `Time` | Date | The current time of day, as a fraction of a day. |
| `Year(d)`, `Month(d)`, `Day(d)` | Long | The parts of a date. |
| `Weekday(d)` | Long | The day of the week, 1 for Sunday to 7 for Saturday. |
| `Hour(d)`, `Minute(d)`, `Second(d)` | Long | The parts of a time. |
| `DateSerial(y, m, d)` | Date | The date for a year, month and day. |
| `TimeSerial(h, m, s)` | Date | The time of day as a fraction of a day. |
| `DateAdd(unit, n, d)` | Date | `d` moved by `n` units. Units: `yyyy` years, `m` months (the day is kept where it exists), `d`, `y` or `w` days, `ww` weeks, `h` hours, `n` minutes, `s` seconds. An unknown unit is error 5. |
| `DateValue(s)` | Date | The date a string holds, such as `"2024-03-05"`. |

The no-argument clock values can be used without parentheses (`Print Now`,
`Print Date`, `Print Time`, `Print Timer`) or as `Now()`, `Date()`, `Time()` and
`Timer()`.

### Runtime environment

| Object or function | Returns | What it does |
|---|---|---|
| `Screen.Width`, `Screen.Height` | Double | Primary display width and height in VB twips. The GUI host reports its primary display; headless hosts use 1024x768 logical pixels at 96 DPI. |
| `Screen.TwipsPerPixelX`, `Screen.TwipsPerPixelY` | Double | Twips per logical display pixel for each axis. Multiply a pixel count by this value to convert it to twips. |
| `App.Path` | String | Directory of the running application. A host can provide an application identity; otherwise this is the current executable's directory. |
| `App.EXEName` | String | Running application's executable name (without its extension), or the current process executable name. |
| `App.Major`, `App.Minor`, `App.Revision` | Integer | Version components of the runtime build. |
| `Environ(name)` | String | Reads an environment variable from the current process. An unset variable returns `""`. This function is read-only; it does not alter the process or system environment. |

Example:

```vb
Print Screen.Width; Screen.Height
Print Screen.TwipsPerPixelX; Screen.TwipsPerPixelY
Print App.EXEName; App.Major; App.Minor; App.Revision
Print Environ("PATH")
Print Format(Now, "yyyy-mm-dd hh:nn:ss"); Timer
```

Changing persistent Windows environment variables is outside the runtime's
scope; doing so requires updating the appropriate registry environment key and
broadcasting `WM_SETTINGCHANGE`.

### Formatting

`Format(value, pattern)` writes a value in a form. The pattern is either a named
format or a picture made of the codes below.

Named numeric formats:

| Name | Shows |
|---|---|
| `General Number` | The number as it is. |
| `Currency` | Thousands separators and two decimals: `1234.5` is `1,234.50`. No currency sign is added. |
| `Fixed` | Two decimals, no separators: `3` is `3.00`. |
| `Standard` | Thousands separators and two decimals: `1234.5` is `1,234.50`. |
| `Percent` | Times 100 with a `%` and two decimals: `0.5` is `50.00%`. |
| `Scientific` | Scientific notation with two decimals. |
| `Yes/No`, `True/False`, `On/Off` | The words for a number: zero gives the second word, non-zero the first (`Format(12, "Yes/No")` is `Yes`). |

Picture codes for numbers:

- `0` a digit, always shown (padded with zeros).
- `#` a digit, shown only if there is one.
- `,` thousands separators.
- `.` the decimal point.
- `%` multiplies by 100 and shows `%`.
- `E+` or `E-` scientific notation, as in `0.0E+00`.

Picture codes for dates: `yyyy`, `yy` (year); `mmmm`, `mmm`, `mm`, `m` (month
name, short name, two digits, one digit); `dddd`, `ddd`, `dd`, `d` (day name,
short name, two digits, one digit); `hh`, `nn`, `ss` (hour, minute, second);
`q` (quarter); `w` (weekday number); `AM/PM` and `A/P` (a 12-hour clock). Quote
literal text, or escape a character with a backslash.

### Dialogs and the interface

| Function or statement | What it does |
|---|---|
| `MsgBox(prompt [, buttons])` | Shows `prompt` in a dialog (in the IDE and in packaged apps) with the buttons `buttons` asks for, and returns the button chosen. The buttons are the VB constants: `vbOKOnly` (OK), `vbOKCancel`, `vbAbortRetryIgnore`, `vbYesNoCancel`, `vbYesNo` and `vbRetryCancel`. The result is VB's code: `vbOK` 1, `vbCancel` 2, `vbAbort` 3, `vbRetry` 4, `vbIgnore` 5, `vbYes` 6, `vbNo` 7. With no buttons, OK. Where there is no dialog (`oxbasic run`, the console), `prompt` is written to the output and the set's first button is the result. |
| `InputBox(prompt)` | Writes `prompt` and reads one line from the input, which it returns. |
| `OpenFileDialog(filter)`, `SaveFileDialog(filter)` | Show the file dialog. A cancelled dialog, or a file the filter rejects, gives `""`. |
| `DoEvents` | Lets the window and pending events run. |
| `Beep` | A statement that does nothing here. |
| `LoadPicture(file)` | Loads a picture for a PictureBox's `Picture`. |

## File I/O

| Statement | Form | Meaning |
|---|---|---|
| `Open` | `Open path For mode [Access Read\|Write\|Read Write] [Shared\|Lock Read\|Write\|Read Write] As #n [Len = size]` | Opens a file under number `n` (1 to 511). `Output` replaces the file, `Append` adds to it; `Random` and `Binary` are also supported. Access/share clauses are accepted for source compatibility; the host filesystem and explicit `Lock`/`Unlock` ranges control access. |
| `Close` | `Close`, `Close #n [, #m]` | Closes the files named; bare `Close` closes them all. Files still open at the end of the program are closed then. |
| `Reset` | `Reset` | Closes every file opened by `Open` (the same effect as bare `Close`). |
| `Input #` | `Input #n, a, b` | Reads comma-separated values into variables. A quoted value keeps its commas. |
| `Line Input #` | `Line Input #n, s` | Reads one whole line into a variable. |
| `Input$` | `Input$(count, #n)` | Reads up to `count` characters from an Input-mode file. `Input(count, #n)` is accepted as the same function. |
| `Print #` | `Print #n, a; b` | Writes a line, laid out as `Print` lays it out. |
| `Write #` | `Write #n, "text", 3` | Writes a line with strings quoted and items comma-separated, so `Input #` can read it back. |
| `EOF` | `EOF(n)` | True once the last line of file `n` has been read. |
| `Open … For Random` | `Open path For Random As #n [Len = size]` | Fixed-length records, `size` bytes each (default 128). |
| `Open … For Binary` | `Open path For Binary As #n` | Raw bytes, read and written at a position. |
| `Get` | `Get #n, [recnum], var` | Reads a record (random) into `var`, decoding the runtime's file layout. |
| `Put` | `Put #n, [recnum], value` | Writes a record in the runtime's file layout, padded to the record length. |
| `Seek` | `Seek #n, pos`; `Seek(n)` | Statement form moves to a 1-based record number (random) or byte (binary); function form returns the next record/byte position. |
| `Loc` | `Loc(n)` | Random: the last record number. Binary: the next byte position. |
| `Lof` | `Lof(n)` | The file's length in bytes. Works for sequential files too: an output file's buffered text is counted. |
| `Lock` | `Lock #n [, record \| , from To to]` | Locks a file, or the records in a range. A range that overlaps one already locked is error 70, Permission denied. Locks are released when the file is closed. |
| `Unlock` | `Unlock #n [, record \| , from To to]` | Releases a lock made with the same range. Unlocking a range that is not locked is error 70. |
| `FreeFile` | `FreeFile` or `FreeFile()` | The lowest file number (1 to 511) not in use. Error 67 when all are in use. |
| `Dir`, `Dir$` | `Dir(pattern [, attributes])`, then `Dir()` | Returns matching basenames in case-insensitive sorted order; repeated no-argument calls continue and finally return `""`. `*` patterns and `;`-separated pattern lists work. `vbDirectory` (16) includes directories. |
| `FileCopy` | `FileCopy source, destination` | Copies a file. |
| `Name` | `Name oldPath As newPath` | Renames or moves a file or directory. |
| `Kill` | `Kill pathOrPattern` | Deletes matching regular files; `*` and `;` patterns work. |
| `FileLen` | `FileLen(path)` | Returns the byte length of a closed file. |
| `FileDateTime` | `FileDateTime(path)` | Returns the modification time as a VB `Date`. |
| `MkDir`, `RmDir` | `MkDir path`, `RmDir path` | Creates one directory or removes one empty directory. |
| `ChDir`, `CurDir` | `ChDir path`, `CurDir` or `CurDir()` | Changes or returns this program's working directory. It does not change the host process directory. |

Relative file names are in the program's folder (or the project's, from the
IDE). Errors: 52 bad file number, 53 file not found, 54 wrong use for the file's
mode, 55 file already open, 58 file/directory already exists, 62 input past the
end of the file, 63 bad record number, 70 permission denied, 75 path/file access
error, 76 path not found.
Records use the runtime's documented binary layout. `Integer` is 32-bit and
`Long` 64-bit in memory; in files `Integer` is encoded in 2 bytes and `Long`
fields are encoded as follows: `Integer` 2 bytes, `Long` 8, `Single` 4, `Double` 8,
widths and from classic VB6's `Long`. A `Type` is its fields in order with no
padding; fields are encoded as follows: `Integer` 2 bytes, `Long` 8, `Single` 4, `Double` 8,
`Currency` 8 (scaled by 10,000), `Date` 8, `Boolean` 2 (`-1` or `0`), a
`String * n` field exactly `n` bytes space-padded, and a dynamic `String`
length-prefixed. A nested `Type` is laid out field by field. The record is then
padded to the `Len =` length. `Get` decodes the bytes back into the variable,
with each field's own type. A record file written by classic VB has not yet been
compared byte-for-byte; do not assume file interchange compatibility.


## Not supported

- `Option Base` values other than `0` and `1` (error: "Option Base must be 0 or 1").
- COM or ActiveX objects: `New` of a name that is not a `Class` in the program
  raises error 429, and an object reference that is not a control of the form
  or a program class raises error 424.
- `ChDrive`, `GetAttr` and `SetAttr` are not supported. DOS/Windows-only
  attributes such as Hidden, System and Archive have no portable behavior here.

The IDE's debugger is separate from the language: Run (⌘R), Step Into (F8),
Step Over (a toolbar control, with no key), breakpoints and the Watch pane are
in the IDE, not keywords.


