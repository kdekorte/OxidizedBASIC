# OxidizedBASIC (`oxbasic`)

An open-source, fast, memory-safe classic BASIC programming suite written
entirely in Rust, per `oxidizedbasic_technical_specification.md`. It aims at
Visual Basic 6.0 / classic VBA compatibility and includes a visual IDE (form
designer, code editor, debugger), a GPUI form runtime, and a macOS app bundle.
For every keyword the language accepts, see
[`docs/keywords.md`](docs/keywords.md); for every control member, see
[`docs/controls.md`](docs/controls.md).

![The OxidizedBASIC IDE running the showcase project](docs/ide-screenshot.png)

*The IDE with the showcase project: the designer (Form1 with its controls),
the toolbox on the left, the project and properties on the right, and the
Immediate pane below.*

## Installation

### Homebrew

OxidizedBASIC ships its own Homebrew cask from this repository, which installs
the app from the zip on the project's GitHub releases page:

```sh
brew tap kdekorte/oxidizedbasic https://github.com/kdekorte/OxidizedBASIC
brew trust kdekorte/oxidizedbasic        # newer Homebrew: trust the third-party tap
brew install --cask kdekorte/oxidizedbasic/oxidizedbasic
```

To upgrade to a new release:

```sh
brew update
brew upgrade --cask kdekorte/oxidizedbasic/oxidizedbasic
```

To uninstall:

```sh
brew uninstall --cask kdekorte/oxidizedbasic/oxidizedbasic
brew untap kdekorte/oxidizedbasic
```

> **Notes:**
> - The cask downloads the zip attached to a published
>   [GitHub release](https://github.com/kdekorte/OxidizedBASIC/releases), so
>   it works only once a release and its `Casks/oxidizedbasic.rb` are
>   committed (see *Making a release* below). Until then, build from source.
> - The app is ad-hoc signed and not notarised, so macOS may refuse to open
>   it on a Mac other than the one that built it. Right-click the app and
>   choose Open, or allow it in System Settings > Privacy & Security.

### Installer or zip

Download `OxidizedBASIC-<version>.pkg` (installs to `/Applications`) or
`OxidizedBASIC-<version>.zip` from the releases page. With the zip, unzip it
and drag `OxidizedBASIC.app` to `/Applications`.

### From source

```sh
./scripts/make_app.sh --open     # build dist/OxidizedBASIC.app and open it
```

## What it does

### Language and runtime
- **Parser** (`oxbasic_parser`): a `pest` grammar for the classic VB6/VBA
  statement surface: `If/Then/ElseIf/Else` (block and single-line), `Select Case`
  (values, `To` ranges, `Is` comparators, `Case Else`), `For…Next [Step]`,
  `For Each…In`, `Do While/Until…Loop` (pre- and post-test), `While…Wend`,
  `Sub`/`Function` with `ByVal`/`ByRef`/`Optional`/`ParamArray`,
  `Class…End Class` modules with fields, methods and `Property Get/Let/Set`,
  `New` and `Set` for object references, `Me`, `Class_Initialize`,
  `Dim`/`Static`/`Const`, arrays, labels, `GoTo`, `GoSub`/`Return`,
  `On Error GoTo <label>|0`, `On Error Resume Next`, `Resume [Next|label]`,
  `Exit {Sub,Function,For,Do}`, `End`, `Stop`, `Option Explicit`,
  `Option Base 0|1` (arrays index from 1 under base 1), `Option Compare Text|Binary`,
  `Let`, `Erase`, `ReDim [Preserve]`, the `Mid` statement, `With…End With` (a
  leading `.Member` reads, writes or calls on the With object), `Type…End Type`
  (records, including array fields and fields that are other `Type`s),
  `Enum…End Enum`, `DefInt`/`DefLng`/`DefStr`/… (implicit types of undeclared
  names by first letter), `Print`/`Debug.Print` with `;`/`,` separators,
  colon-separated statements, `&H`/`&O` literals, `'` and `Rem` comments, and
  full VB operator precedence.
- **Runtime** (`oxbasic_runtime`): a tree-walking interpreter with a VB-style
  `Variant` tagged enum, shared scopes so `ByRef` parameters mutate the caller's
  variables, fixed and auto-growing arrays, dynamic JSON parsing/navigation and
  serialization, trappable `On Error` with the `Err` object, and a standard
  library (see below).
- **File I/O and filesystem**: `Open` for Input, Output, Append, Binary and
  Random; `Print #`, `Input #`, `Line Input #`, `Input$`, `Write #`, `Get`/`Put`,
  `Seek`, `Lock`/`Unlock`, `FreeFile`, `Loc`, `LOF`, `EOF` and `Reset`.
  `Dir`, `FileCopy`, `Name`, `Kill`, `FileLen`, `FileDateTime`, `MkDir`, `RmDir`,
  `ChDir` and `CurDir` work with an interpreter-local working directory.
  Random and binary files use the documented OxidizedBASIC record layout; its
  Integer/Long file widths differ from classic VB6, so binary records are not
  directly interchangeable.
  `examples/fileio`.

### Forms and controls
- **Form model** (`oxbasic_ui`): classic VB forms and controls with VB layout
  coordinates, `.oxform` JSON layout files, and an event dispatcher that routes
  UI events to BASIC subs (`Command1_Click`, `Form_Load`, `Timer1_Timer`, …).
- **GPUI rendering**: each form is a GPU-accelerated window (Metal on macOS).
  Controls are drawn as GPUI elements, with hover and pressed states, focusable
  text boxes, clickable list rows, and timers that fire `Timer` events.
- **Controls**: `CommandButton`, `Label`, `TextBox`, `Frame`, `ListBox`,
  `ComboBox`, `PictureBox`, `Image`, `CheckBox`, `OptionButton`, `Timer`,
  `HScrollBar`/`VScrollBar`, `Shape`, `Line`, the file browser
  (`VolumeListBox`, `DirListBox`, `FileListBox`), `Slider`, `ProgressBar`,
  `TabControl` and `DataGrid`. See `docs/controls.md` for every member.
- **DataGrid navigation**: fixed header rows and columns stay visible while the
  body scrolls. Use the wheel, drag a grid scrollbar thumb, or click its empty
  track to page; `TopRow`, `LeftCol` and the `Scroll` event update immediately.
- **Menus**: a form's menu bar, with shortcuts. Items marked as application
  menu items (About, Quit) sit under the app's menu, as on a Mac.
- **Events**: every event the code window lists reaches the program in VB's
  order: mouse, keys, focus, `Change`, `Scroll`, `DropDown`, `Timer`, and the
  form's `Load`, `Activate`, `Deactivate`, `Resize`, `Paint`, `QueryUnload` and
  `Unload`. `Cancel = True` stops a close. A property the program sets raises
  its event, as in VB (`Text1.Text = "x"` runs `Text1_Change`).
**Control access from BASIC** works wherever the form is bound to the program:
  in the IDE, a packaged project, or a single-form `oxbasic gui` app.
  `oxbasic run` is headless by design, so a control reference there is an error.
  Use the IDE or `oxbasic play` for full projects.

### The IDE (`oxbasic ide`)
- **Code window** (View Code / F7, or double-click a control): an object select
  box (`(General)`, `Form`, every control) and an event select box (bold = has
  code). Picking an event jumps to its handler, inserting a placeholder
  `Sub` if it doesn't exist.
- **Code editor**: Shift and mouse selection (by word and line), ⌘A, **Cut, Copy,
  Paste** (⌘X ⌘C ⌘V) on the system clipboard, **Undo / Redo** (⌘Z ⇧⌘Z), and
  **Find and Replace** in a find bar.
- **Word wrap** (View > Turn On Word Wrap, ⌥⌘W): a long line continues on the
  next row at the window's edge, breaking after a space where it can. The choice
  is kept between runs. Line numbers, breakpoints and fold markers belong to the
  whole line, shown on its first row.
- **Anchor guides** (View > Show Anchor Guides): shows perpendicular, pixel-
  labelled spacing guides for the selected anchored control. It is off by
  default, and the View setting is remembered between IDE runs.
- **Multiple carets**: ⌘-click adds a caret (⌘-click on one removes it), and
  ⌥⌘↓ / ⌥⌘↑ add one on the row below or above. Typing, Backspace, Delete, Enter,
  the arrow keys, Cut, Copy and Paste then work at every caret, and one Undo puts
  back all of an edit. With one line on the clipboard per caret, Paste gives each
  caret its own line. Escape, or a click, goes back to one caret.
- **Code folding** for `Sub`, `Function`, loops, block `If`, `Select Case`,
  `With`, `Type` and `Enum`. Folding changes only what is drawn.
- **Syntax colouring** from a Tree-sitter grammar, with a hand-written fallback
  for rows the grammar cannot colour.
- **Diagnostics**: a line the parser cannot read is underlined in red, with its
  message in the status line. Unknown names are also marked: a misspelled
  keyword, a call to a sub that doesn't exist, a misspelled control member (for
  every control kind the runtime handles), and an unknown name inside an
  expression. Declared variables, procedures in any module, controls, built-ins
  and `Err` are known. The member lists are checked against the runtime by a
  test.
- **Visual form designer**: click to select controls, drag to move them, drag
  the eight handles to resize them, and add controls from the toolbox. With the
  form selected, its edges resize the form. Components default to absolute
  position and fixed size; Left/Top positioning and Width/Height sizing can be
  independently set to Anchored to attach edges to the form or another
  component. Opposing anchors stretch a component while a single anchor keeps
  its size. Selecting controls does not alter anchored geometry; only an actual
  drag or resize updates offsets. Timers appear as ◷ icons.
- **Property inspector**: selected components expose design-time settings,
  including a form/component picker in the header (with nested controls and
  hidden-state markers) for selecting controls that are hidden on the canvas,
  boolean and labeled enum dropdowns, visual BackColor/ForeColor
  picking, a font-family list for Font.Name (each installed font previewed in
  its own face), a Container dropdown that lists the Frames and PictureBoxes a
  control can move into, and resource/folder pickers with clear actions. It
  includes scroll ranges, Slider orientation, Line/Shape options, file-list
  paths/patterns, TabControl page management and selected page, DataGrid
  dimensions, headers, editability and scrollbars, and HttpRequest URL, method, request text
  and headers. Renaming updates handlers and code references.
  Each axis mode controls its corresponding fields: Absolute Left/Top and Fixed
  Width/Height show numeric properties, while Anchored modes show target edges
  and signed pixel offsets. Mixed modes are supported.
  Tab pages can be added, removed, renamed and reordered in the inspector's page
  manager. With no control selected, the inspector shows form properties.
- **Debugger**: Run, Step over, Step into (F8) and Stop. Breakpoints by source
  line, pause and continue, the current line highlighted while paused, and a
  **Watch** pane listing the locals and globals.
- **Output pane**: `Print` and `Debug.Print` output, live. `MsgBox` shows a
  dialog instead.
- **Projects** (`.oxproj`): `oxbasic play <project.oxproj>` runs a project as an
  app with no editor, opening a window for each form.

### Performance
- Eligible numeric `For` and `While` loops are compiled with Cranelift. The
  compiler supports exact `Long` arithmetic, selected `Double` arithmetic, and
  1-D/multi-dimensional array access plus `Select Case`. Native `Long` loops
  support unary `-`, `+ - * \\ Mod` and `^` (whole results only); mixed loops
  support `+ - * / ^` in `Double`
  expressions and `+ - * \\ Mod` in `Long` expressions. Unsupported loop shapes
  run in the interpreter. A limited `Integer`
  counter path reuses the `i64` engine for simple `Long`-only bodies, clamping
  the visible counter to signed 32-bit range. Built-ins can run through an
  interpreter callback, and eligible numeric `Sub` and `Long`-returning
  `Function` calls in counted loops are expanded into native code. Set
  `For Each` over declared `Long` arrays also uses native loop code for a
  restricted body subset, including `Exit For`; unsupported shapes use the
  callback or interpreter path. Set `OXB_JIT_TRACE=1` to see compiled/refused
  loops; `docs/jit.md` documents the full subset and measurements.
- End-to-end runtime tests compare JIT-on execution with interpreter-only
  execution and assert native dispatch for eligible loop, array `For Each`, and
  procedure paths; see `crates/oxbasic_runtime/tests/jit_loops.rs`.

![The Mandelbrot fractal example, drawn pixel by pixel with PSet](docs/Mandelbrot%20Fractal.png)

*`examples/fractal`: the Mandelbrot set drawn with `PSet` into a 640 × 480
PictureBox.*

## Usage

```sh
cargo build --release -p oxbasic_ide
./target/release/oxbasic ide examples/clickme.bas examples/clickme.oxform  # the IDE
./target/release/oxbasic run examples/demo.bas                  # console program
./target/release/oxbasic gui examples/clickme.oxform \
                      examples/clickme.bas                      # GPUI form app
./target/release/oxbasic play examples/fractal/fractal.oxproj   # run a project as an app
./target/release/oxbasic repl                                   # immediate window
./target/release/oxbasic mcp                                    # MCP server on stdio
cargo test --workspace                                          # run the full workspace suite
```

A release build matters for speed. Use `cargo build -p oxbasic_ide` and
`./target/debug/oxbasic` while developing.

`.oxform` layout files are JSON:

```json
{
  "name": "Form1", "caption": "Demo", "width": 340, "height": 240,
  "controls": [
    { "name": "Command1", "kind": "CommandButton",
      "rect": { "left": 16, "top": 48, "width": 100, "height": 30 },
      "caption": "Click Me" }
  ]
}
```

Absolute positioning remains the default, including for older layouts. A
control can opt into edge anchoring with an `anchors` object. An omitted
`target` means the form; a named target refers to another control. For example,
this keeps a 50 × 30 button 10 px from the form's right and bottom edges, and
stretches a text box between 10 px form insets and a 10 px gap above the button:

```json
{
  "name": "Form1", "caption": "Anchored", "width": 400, "height": 300,
  "controls": [
    {
      "name": "Text1", "kind": "TextBox",
      "rect": { "left": 10, "top": 10, "width": 380, "height": 240 },
      "anchors": {
        "left": { "edge": "left", "offset": 10 },
        "right": { "edge": "right", "offset": -10 },
        "top": { "edge": "top", "offset": 10 },
        "bottom": { "target": "Command1", "edge": "top", "offset": -10 }
      }
    },
    {
      "name": "Command1", "kind": "CommandButton",
      "rect": { "left": 340, "top": 260, "width": 50, "height": 30 },
      "anchors": {
        "right": { "edge": "right", "offset": -10 },
        "bottom": { "edge": "bottom", "offset": -10 }
      },
      "caption": "Go"
    }
  ]
}
```

Anchors preserve offsets as the form or target control moves/resizes. Anchoring
both opposite edges derives that dimension from the gap between them; anchoring
only one edge keeps the saved width or height. The designer's spacing guides
are selected-control overlays, hidden by default and toggled from View.

Controls map to GPUI elements per spec §5 (see `oxbasic_ui`'s mapping
table); events dispatch to `<ControlName>_<Event>` subs in the BASIC
program. `scripts/gui_smoke.sh` verifies the window opens, `Form_Load`
fires, and the async timer drives `Timer1_Timer`.

## Workspace layout

```
crates/
├── oxbasic_ast/         # AST data structures & symbol definitions
├── oxbasic_parser/      # Grammar (pest), lexer, parser
├── oxbasic_runtime/     # Interpreter, Variant system, stdlib, file I/O
├── oxbasic_ui/          # Form model + event dispatcher + GPUI backend
├── oxbasic_vb_grammar/  # Tree-sitter grammar for syntax highlighting
└── oxbasic_ide/         # `oxbasic` CLI binary (ide / gui / run / play / repl)
docs/                    # keywords.md, controls.md, jit.md
examples/                # hello.bas, demo.bas, fib.bas, basica.bas, clickme.bas,
                         # classes.bas (class modules and properties; see classes.README.md)
                          # + .oxform; projects: showcase/ (every control),
                           # fractal/ (Mandelbrot, PSet), fileio/, datagrid/,
                           # httpget/ (HTTPS, custom headers and JSON),
                           # gridscroll/ (offline DataGrid scrollbar diagnostic)
scripts/                 # make_app.sh (the .app), release.sh (tag, zip, pkg,
                         # GitHub release, cask), gui_smoke.sh, ide_smoke.sh
```

## MCP server

`oxbasic mcp` serves the Model Context Protocol (version 2025-06-18) over stdio,
so an MCP client can start it and call its tools. It reads one JSON-RPC message
per line on stdin and writes one reply per line on stdout; logs go to stderr.

Its tools are headless, as `oxbasic run` is:

- `run_program(source)`: runs a BASIC program and returns what it printed. An
  error is returned as an error result, with the output printed before it. A
  program that uses a form control reports the error `oxbasic run` gives.
- `check_program(source)`: says whether the program parses, and gives the error
  and its line if not.
- `inspect_form(layout)`: reads a `.oxform` layout and lists its controls.

Nothing here opens a window. A program run through `run_program` has the same
file access as `oxbasic run`: it can read and write files that the server's
user can reach, as `Open … For Output` does. Connect only a client you trust to
run code on this machine, and keep a person in the loop for each call.

## Standard library (builtins)

Math: `Abs Sqr Int Fix Sgn Sin Cos Tan Atn Exp Log Round Rnd Randomize Hex Oct`
Strings: `Len Left Right Mid UCase LCase Trim LTrim RTrim InStr InStrRev
Replace Space String StrReverse Chr Asc Str Val Format Split Join StrComp IIf`
Conversions: `CInt CLng CDbl CSng CCur CVar CBool CStr CDate IsNumeric
IsArray IsEmpty IsNull IsDate VarType TypeName`
Arrays: `Array UBound LBound`
Dates: `Now Date Time Year Month Day Hour Minute Second Weekday DateSerial
TimeSerial DateAdd DateValue` (VB serial dates, day 0 = 1899-12-30)
Runtime: `Screen.Width`, `Screen.Height`, `Screen.TwipsPerPixelX/Y` expose
primary-display size in twips and twips-per-logical-pixel; headless output hosts
default to a 1024x768 display at 96 DPI. `App.Path`, `App.EXEName`, and
`App.Major/Minor/Revision` describe the running executable and this build's
version. `Environ(name)` reads a process environment variable and returns `""`
when it is unset. Environment lookup is read-only; persistent Windows
environment changes require registry updates and broadcasting `WM_SETTINGCHANGE`
and are not performed by this runtime.
The [Control showcase](examples/showcase/README.md) About form demonstrates
these values alongside the current time.
Console: `Print`, `Debug.Print`, `InputBox`, `Beep`, `DoEvents` (in the IDE it
shows what a long handler has drawn so far, and lets Stop end it)
Dialogs: `MsgBox(prompt [, buttons])` shows a native dialog with the buttons
it asks for, and returns the button chosen (`vbYesNo`, `vbOKCancel`, ...).
File dialogs: `OpenFileDialog(filter)` and `SaveFileDialog(filter)` show the
native macOS picker and return the chosen path, or `""` when cancelled or when
the file doesn't match `filter` (`*.bas;*.oxproj`, the same rule as
`FileListBox.Pattern`). They work in the IDE and in packaged apps.
Constants: `vbCrLf vbCr vbLf vbNewLine vbTab vbNullString vbOKOnly …`

## Building the GUI on macOS

The `gpui` feature needs Xcode's Metal toolchain once:

```sh
xcodebuild -downloadComponent MetalToolchain
```
## macOS application bundle

`scripts/make_app.sh` builds the release IDE and packages it as
`dist/OxidizedBASIC.app`, a double-clickable application with the app icon:

```sh
./scripts/make_app.sh            # build dist/OxidizedBASIC.app
./scripts/make_app.sh --open     # build, then open it
```

Run it again whenever the IDE changes. The bundle takes its version from
`Cargo.toml` and its build from the git commit. The icon comes from
`packaging/icons` (the Icon Package): the `.iconset` is the source, and the
`.icns` is rebuilt from it with `iconutil` when the iconset is newer.

The app is ad-hoc signed, so it runs on this Mac. Giving it to another Mac
needs a Developer ID signature and notarisation, which the script does not do.

A packaged project (`oxbasic play`) shows each form in its own window, with the
form's menu bar as the application's while that window is in front. The form's
window takes the focus when it opens and when it becomes active, because a menu
item is enabled only while the form holds the focus. Without that, every item
of the form's menu shows disabled.

### Making a release

`scripts/release.sh` builds and publishes a release (it needs `gh`, signed in
with `gh auth login`). The version is the workspace version in `Cargo.toml`;
bump it and commit first.

```sh
scripts/release.sh            # show the version and whether the tag/release exist
scripts/release.sh package    # build dist/ zip, .pkg installer and source zip
scripts/release.sh tag        # tag v<version> and push it
scripts/release.sh release    # package, create the GitHub release, upload the files
scripts/release.sh cask       # write the zip's SHA256 into Casks/oxidizedbasic.rb
scripts/release.sh all        # tag, release and cask in order
```

After `cask`, commit and push `Casks/oxidizedbasic.rb` so `brew install`
finds the new version. The `.pkg` is unsigned unless `INSTALLER_IDENTITY` names
a "Developer ID Installer" certificate.



## Known limitations

- **Control properties from BASIC** work when the program runs from the
  IDE or from `oxbasic play`. `oxbasic run` is headless by design: it has no
  form, so a control reference is error 424, which names the control and says
  to use `oxbasic play` or the IDE. The program reads and writes the live form, and sees
  what the user typed, picked or clicked:
  - every control: `Caption`, `Text`, `Visible`, `Enabled`,
    `Left/Top/Width/Height`, `BackColor`, `ForeColor`, `Font.Name`,
    `Font.Size`, `Font.Bold/Italic/Underline/Strikethrough` (also
    `FontBold` etc.), `TabIndex`, `TabStop`, `ToolTipText`,
    `MousePointer`, `Container` (`Set X.Container = Frame1`), `SetFocus`,
    `Move`, `ZOrder`; the form: `Caption`, `Width`, `Height`,
    `KeyPreview` through `Me` or its name;
  - `CheckBox.Value` (`vbUnchecked`/`vbChecked`/`vbGrayed`) and
    `OptionButton.Value` (True clears the other option buttons in the
    same Frame, PictureBox or form);
  - text boxes: `SelStart`, `SelLength`, `SelText`, `Locked`,
    `MaxLength`, and (set in the designer) `MultiLine` and `ScrollBars`;
  - list and combo boxes: `AddItem [, index]`, `RemoveItem`, `Clear`,
    `List(i)`, `ListCount`, `ListIndex`, and for a ListBox
    `Selected(i)`, `SelCount` and (set in the designer) `MultiSelect`;
  - a PictureBox's `Picture = LoadPicture("file.png")`, `AutoSize`, and
    its drawing statements `Line`, `PSet`, `Circle` (with `Step`, boxes,
    arcs, `CurrentX`/`CurrentY`) and `Cls`; the Image control's `Picture`
    and `Stretch`; `MouseIcon` for a custom pointer;
  - timers: `Interval` and `Enabled` take effect on the running timer;
  - control arrays: give controls the same name and distinct `Index`
    values (Properties window); the program says `Cmd(2).Caption = "x"`,
    adds and removes elements with `Load Cmd(3)` / `Unload Cmd(3)`, and
    handlers take `Index As Integer`;
  - colours are VB `Long`s: `RGB(r, g, b)`, `vbRed`..., and the system
    colours (`vbButtonFace`, `vbWindowBackground`...). Errors are VB's:
    438 unsupported member, 380 bad value, 381 bad list index, 382
    read-only, 340/343/360/362 control arrays, 53 picture not found.
  See `docs/controls.md` for every member.
- Run opens the form in its own OS window. Every event the code window
  lists reaches the program, in VB's order: mouse (`MouseDown`,
  `MouseMove`, `MouseUp` with button, shift and position; `Click` on
  release; `DblClick`), keys (`KeyDown`, `KeyPress`, `KeyUp`, with
  `KeyAscii`/`KeyCode` changeable and `KeyPreview`), focus (`GotFocus`,
  `LostFocus`, Tab), `Change`, `Scroll`, `DropDown`, `Timer`, and the
  form's `Load`, `Activate`, `Deactivate`, `Resize`, `Paint`,
  `QueryUnload` and `Unload`. Closing the window can be cancelled with
  `Cancel = True`. A property the program sets raises its event as in VB
  (`Text1.Text = "x"` runs `Text1_Change`). See `docs/controls.md`.
- TabControl pages are managed in the inspector; a TabControl supports 1–256
  pages there. DataGrid allocation is capped at one million cells total, both
  at design time and at run time; each dimension is also capped at 100,000.
- The IDE's editor has word wrap and multiple carets (see above), and find and
  replace. Selections of several carets can be dragged out only for the newest
  caret, and Find, Replace and the object/event boxes go back to one caret.
  Undo history is per document and is cleared when you switch documents or a
  rename changes the code. The debugger supports breakpoints, step-over,
  step-into (F8), and watch.
- `MsgBox` shows a native dialog with the buttons it asks for (`vbYesNo`,
  `vbOKCancel`, and the rest) in the IDE and in packaged apps. With
  `oxbasic run` and the console, the prompt is written to the output and the
  set's first button is the result.
- The BASIC `OpenFileDialog` filters after the user picks a file, so the picker
  shows every file; a rejected file returns `""`. Design-time resource pickers
  select file or folder resources directly.
- Shapes and Lines are kept within the form. A FileListBox's double click
  raises `DblClick`; the program opens the file it names with `FileName`.
- Menus are edited in the Menu Editor (Properties → Menu Editor…), with
  shortcuts set from modifier toggles and a key box.
- `Resume`/`Resume Next` resume precisely when the handler sits at the
  same block level as the failing statement (the common VB idiom).
- Language gaps: class modules run in the interpreter, and loops are compiled
  only when they qualify (see `docs/jit.md`). Eligible numeric `Long`-returning
  Function calls are inlined in counted `For` loops; unsupported Function
  shapes still use the interpreter.

## Roadmap

Current follow-up work:

- **Compiled loop coverage:** eligible `For`/`While` loops compile; all `Do`
  forms use native callback controllers, and a narrow `For Each` subset over
  declared `Long` arrays now uses native numeric loop code. Other `For Each`
  loops retain the callback/interpreter path. The native subset supports
  `Exit For` and keeps loop bodies within the proven numeric subset. Unsupported
  procedure shapes and graphics operations remain interpreted. Keep expanding
  coverage while checking JIT-on/off behavior against the interpreter (see
  `docs/jit.md`).
- **Backlog — signed and notarised app (blocked):** a Developer ID signature and
  notarisation for copies that run on other Macs. The current bundle is ad-hoc
  signed and runs on the build Mac. Revisit if an Apple Developer ID becomes
  available.
- **Intrinsic-control compatibility backlog:** DAO-bound Data control; a
  DriveListBox equivalent beyond the macOS mounted-volume list; popup/context
  menus; and checkbox-style ListBox (`ListBox.Style` 1).

Completed investigation:

- **Window repaint:** no actionable CPU repaint bottleneck was found in the
  fractal run. Snapshot application measured 0.003 ms average (61 snapshots,
  0.013 ms maximum), and GPUI render-tree construction measured 0.026 ms average
  (20 renders, 0.076 ms maximum). GPU rasterization and compositor/presentation
  time were not measured; profile them only if users observe on-screen latency.

The original phase plan and architecture notes are in
`oxidizedbasic_technical_specification.md` (section 7).
