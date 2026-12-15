# Technical Specification: OxidizedBASIC (`oxbasic`) Engine & IDE

## 1. Executive Summary & Objective

### 1.1 Purpose
This document records the architecture and original implementation plan for
**OxidizedBASIC** (`oxbasic`). The phase roadmap below is historical; current
follow-up work is tracked in the README Roadmap and focused docs.

OxidizedBASIC is an open-source, fast, memory-safe classic BASIC programming suite written entirely in **Rust**. It aims at Visual Basic 6.0 (VB6) and classic VBA compatibility (`docs/keywords.md` lists what is and is not supported), while using **GPUI** to render GPU-accelerated application interfaces and a visual IDE. It runs on macOS; GPUI also targets Linux and Windows, but those have not been built or tested.

### 1.2 Key Objectives & Core Technology
- **Pure Rust Stack:** Zero dependency on legacy C++ COM/OLE subsystems or browser wrappers (Electron/Tauri). Built from the ground up using idiomatic Rust.
- **GPU-Accelerated Interfaces:** Both the IDE and the BASIC programs' forms are rendered using **GPUI** (Metal on macOS). The controls are drawn by `oxbasic_ui` itself as GPUI elements (section 5); no GPUI Kit component crate is used.
- **Parser, Interpreter and JIT:** The grammar is `pest` (`oxbasic_parser`), and the editor's highlighting uses a Tree-sitter grammar (`oxbasic_vb_grammar`). Programs run in a tree-walking interpreter; hot loops are compiled to native code with Cranelift (`docs/jit.md`). There is no intermediate representation and no LLVM backend.
- **Platform:** Built and tested on macOS. GPUI is cross-platform, so Linux and Windows are possible, but nothing here has been built for them.

---

## 2. Architecture Overview

```
+-------------------------------------------------------------+
|               OxidizedBASIC IDE Layer (Rust)                |
|  [ Form Designer ]      [ Code Editor ]       [ Inspector ] |
+-------------------------------------------------------------+
                               |
                               v
+-------------------------------------------------------------+
|             Compiler Front-End (`oxbasic_parser`)           |
|        [ Pest Parser ] -> [ AST ] -> [ Diagnostics ]         |
+-------------------------------------------------------------+
                               |
                               v
+-------------------------------------------------------------+
|            Execution & Codegen (`oxbasic_runtime`)          |
|    [ Tree-walking Interpreter ] + [ Cranelift JIT (loops) ]  |
+-------------------------------------------------------------+
                               |
                               v
+-------------------------------------------------------------+
|                  GPUI Render Bridge                         |
|   [ Element Mapping ] <-> [ Reactive Event Dispatcher ]     |
+-------------------------------------------------------------+
```

---

## 3. Rust Crate Workspace Structure

The project is structured as a cargo workspace:

```text
oxidized-basic/
├── Cargo.toml
├── crates/
│   ├── oxbasic_ast/         # AST data structures & symbol definitions
│   ├── oxbasic_parser/      # Grammar, lexer, and parser (Pest/Nom)
│   ├── oxbasic_runtime/     # Interpreter, Variant system, stdlib, file I/O, JIT engine
│   ├── oxbasic_ui/          # GPUI form model, control drawing and event bridge
│   ├── oxbasic_vb_grammar/  # Tree-sitter grammar for the editor's syntax highlighting
│   └── oxbasic_ide/         # The desktop visual IDE app binary (`oxbasic`)
```

---

## 4. Language & Runtime Specification

### 4.1 Memory & Type System (`oxbasic_runtime`)
`Variant` is implemented as a tagged enum. The current runtime supports
`Short(i16)`, `Integer(i32)`, `Long(i64)`, `Single(f32)`, `Double(f64)`,
`Currency`, `Date`, `Boolean`, `String`, `Empty`, `Null`, `Nothing`, arrays,
dynamic JSON objects, records and object references. Arrays and JSON objects use
shared interior mutability so nested dynamic values can be navigated through
`Variant` and `ByRef` parameters can see caller updates. The following is an
early architecture sketch, not the current exhaustive enum:

```rust
pub enum Variant {
    Empty,
    Null,
    Nothing,
    Boolean(bool),
    Integer(i32),
    Long(i64),
    Single(f32),
    Double(f64),
    Currency(f64),                  // kept to four decimals
    Date(f64),                      // VB serial date, day 0 = 1899-12-30
    String(String),
    Array(Rc<RefCell<VbArray>>),
    JsonObject(Rc<RefCell<BTreeMap<String, Variant>>>),
    Short(i16),
    Record(Record),                 // a user-defined `Type`, fields held inline
    Object(...),                    // form controls, class instances, and references
}
```

Controls are not `Variant`s: a program reaches them by name through the host (`ObjectHost`), which `oxbasic_ui` implements for a form. A `Byte` is held as a `Long` in the range 0 to 255 by the declared-type rules.

The runtime also exposes process and display information through the built-in
`Screen` and `App` objects, plus `Environ(name)` for read-only environment
lookup. The GUI supplies primary-display dimensions; headless hosts use a
documented 1024x768 logical display fallback at 96 DPI. `App` reports executable
identity and the runtime build version. The clock built-ins `Date`, `Time`,
`Now` and `Timer` read the host system clock; see `docs/keywords.md` for the
properties and return units.

### 4.2 Syntax & Language Features
- **Control Flow:** `If...Then...Else`, `Select Case`, `For...Next`, `For Each...In`, `Do While/Until...Loop`.
- **Error Handling:** Native implementation of `On Error GoTo <label>` and `On Error Resume Next` using Rust's `Result` stack-unwinding mechanism.
- **Dynamic Invocation:** Early & Late binding runtime execution using Rust trait dispatch.

---

## 5. Visual Component Engine (GPUI Mapping)

Classic Visual BASIC controls are drawn directly by `oxbasic_ui`'s `paint_control`
(`crates/oxbasic_ui/src/gpui_controls.rs`) as GPUI `div()` elements positioned
from the form's coordinates. Each kind is one control in the form model
(`ControlKind`), and the same drawing serves the designer, the IDE's live form
windows and the packaged app.

| Classic BASIC Control | GPUI Equivalent | Description & Behavior |
| :--- | :--- | :--- |
| `Form` | `gpui::Window` | Top-level GPU window; its menu bar is the application's menu while it is in front |
| `CommandButton` | `div()` with hover/active states | Interactive button; `Click` runs its handler |
| `TextBox` | Text field with caret and selection | Editable text; `Change` on each edit |
| `Label` | Text `div()` | Static text, on the form background or its `BackColor` |
| `Frame` | Bordered `div()` with a caption | Container: its controls move and disable with it |
| `ListBox` / `ComboBox` | Virtual-scrolled list / drop-down list | Selection, `Click` / `Change`; `ComboBox` `Style` gives an editable or drop-down field |
| `CheckBox` / `OptionButton` | Box or circle with a label | `Value` 0 / 1 / 2 (CheckBox) or 0 / 1 (OptionButton) |
| `PictureBox` / `Image` | `gpui::img()` and a drawn canvas | `Picture`, `Stretch`, and `Line`/`Circle`/`PSet` drawn into the box |
| `HScrollBar` / `VScrollBar` | Track with a draggable thumb | `Value` within `Min`..`Max`; `Change` and `Scroll` |
| `Slider` | Track with a thumb | A draggable range, `Orientation` horizontal or vertical |
| `ProgressBar` | Track filled to `Value` | Set by the program; it takes no input |
| `TabControl` | A strip of tabs over a page | `Tab` is the selected page; the controls with `Container` = the tab's control and `Page` = its index show only on that page; a tab press or `Tab` raises `Click` |
| `Shape` / `Line` | Painted rectangle, oval or line | Drawn no further than the form's edge |
| `DataGrid` | Table with fixed header rows/columns and editable cells | User cell editing, scrolling and grid events |
| `VolumeListBox` / `DirListBox` / `FileListBox` | List of volumes / folders / files | `Text`, `Path`, `Pattern`, `FileName`; `DblClick` on a file |
| `Timer` | Async timer task | Not drawn; `Timer` event at `Interval` |
| `HttpRequest` | Async HTTPS request | GET/POST with UTF-8 text bodies, custom `Headers`, and an overridable default `User-Agent`; raises `Complete` or `Error` |

### 5.1 Event Dispatcher Engine
Events travel from the window to the BASIC runtime through the debug session:
the window sends a `UserEdit` (a click, a value, a tab) to the program, and the
program's changes come back as a `FormSnapshot` (the form, its per-control state,
and which controls the program touched). `FormSnapshot::apply_to` applies the
program's copy of each touched control to the window, so keystrokes typed while
a snapshot is in flight are kept. Handlers are named `<Control>_<Event>` and run
in the program; `wire()` attaches the pointer, focus and key handlers to each part
of a control.

Menu items (`Menu` on a form) are GPUI actions. A menu item is enabled only while
its form's window holds the focus, because the action's handler sits on the
focus path; a form window therefore focuses its form when it opens and when it
becomes active.


---

## 6. IDE Architecture (`oxbasic_ide`)

The OxidizedBASIC IDE is a native GPUI application. Its editor and inspector
are reactive; this is an architectural overview, not a latency guarantee:

1. **Form Canvas (Visual Designer):** Drag-and-drop layout canvas with selection, movement, resizing handles, toolbox insertion and `.oxform` persistence. Controls default to absolute `rect` geometry; optional per-edge anchors target the form or another control. Left/Top position and Width/Height sizing can be independently absolute/fixed or anchored, enabling mixed layouts. Opposing anchors determine the size on that axis, while one anchor preserves the stored size. Selection is non-mutating; only explicit drags/resizes update anchor offsets using resolved form-space geometry. The designer can display perpendicular, pixel-labelled anchor guides for the selected control through a default-off, persistent View setting.
2. **Code Editor:** Tree-sitter syntax coloring/diagnostics, fallback token coloring and code folding. The editor stores lines in `Vec<String>`; a rope was benchmarked but not adopted for typical module sizes.
3. **Property Inspector:** Scrollable side panel for model-backed design-time properties. Component-specific rows include ranges, enums, file-list paths/patterns, tabs, DataGrid layout, and HttpRequest URL/method/body/headers; the nonvisual HttpRequest inspector omits visual appearance and layout properties. A visual control independently chooses Absolute or Anchored for Left and Top, and Fixed or Anchored for Width and Height; each mode shows only its applicable numeric values or target-edge and signed-offset fields. Mixed positioning and sizing modes are supported. Dropdowns, resource pickers and the color dialog are supported.
4. **Immediate Window / REPL:** Interactive execution window connected directly to the `oxbasic_runtime` environment context.
5. **Menu Editor:** Properties → Menu Editor… edits a form's `menus` list (New, Delete, Indent, Outdent, Apply, and shortcuts from modifier toggles and a key box). Closing the window keeps the menu.
6. **Form windows:** Each form the program shows opens its own window (`FormRunner` in the IDE, the same runner in a packaged app). The form's menu becomes the application's menu bar while its window is in front; the IDE's Edit, View and Run stay in the bar.

### 6.1 Packaged Apps
- `scripts/make_app.sh` builds the release `oxbasic` binary and packages it as `dist/OxidizedBASIC.app` (the IDE, started with `ide`), with the app icon and an ad-hoc signature.
- `oxbasic play <project.oxproj>` runs a project as an app with no editor or designer: it starts the program on the IDE's debug session and opens a window for each form the program shows. The app ends when the program ends or its last form window closes. Its own menu bar holds About and Quit.
- `scripts/release.sh` tags a release, builds the zip, the `.pkg` installer (unsigned unless `INSTALLER_IDENTITY` names a Developer ID Installer certificate) and the source archive in `dist/`, creates the GitHub release with `gh`, and writes the zip's SHA256 into `Casks/oxidizedbasic.rb` for Homebrew.
- A notarised, Developer ID-signed copy for another Mac is not produced yet; the ad-hoc signature runs on the build Mac only.


---

## 7. Implementation Roadmap

The phase headings below are the original project plan, not a statement that
those phases are still pending. The core parser/runtime, GPUI controls, IDE and
release pipeline are implemented. Current follow-up work is listed in the
README Roadmap and `docs/jit.md`.

### Phase 1: Syntax Parser & Core Runtime (Months 1–3)
- Build AST and grammar definition using `pest` crate in `oxbasic_parser`.
- Implement runtime `Variant` system and basic execution engine in `oxbasic_runtime`.
- Implement standard BASIC string, math, and date function libraries.

### Phase 2: GPUI Element Binding Engine (Months 4–5)
- Create `oxbasic_ui` crate mapping BASIC layout coordinates to GPUI elements.
- Implement event listener registry connecting GPUI input/mouse events to BASIC subroutines.

### Phase 3: IDE Development (Months 6–9)
- Build the visual Form Designer in GPUI. (Done: drag, resize handles, toolbox, Property Inspector.)
- Integrate Tree-sitter syntax highlighting editor and Property Inspector. (Done: the editor parses the whole module once and colours every row from that parse, so a block's `Sub` and `End If` lines get grammar colours. A row the grammar cannot colour falls back to a hand-written tokenizer. The drawing statements `Line`, `PSet` and `Circle` are in the grammar: `PSet` and `Circle` always, and `Line` only when a point follows it (`Line (x, y)` or `Line -Step(x, y)`), so `Line = 5` stays a variable.)
- Implement debug controls (Breakpoints, Step-over, Step-into (F8), Variable Watch). (Done.)
- Editor diagnostics are done: a line the parser cannot read is underlined, and its message shows in the status line with the caret on it (`parse_diagnostic` in the parser's `check`). Only the first error is marked. The editor stores lines in a `Vec<String>`, not a rope, by decision: a rope was benchmarked on a 20,000-line module and was about 5x faster for edits (2.1ms against 11.0ms for 4,000 edits), but a typical BASIC module is a few hundred lines where both are instant, and the editing core (caret, selection, undo) would have to be rewritten to gain it. Code folding is done for blocks (Sub, Function, loops, If, Select, With, Type, Enum). Unknown names are reported, inside expressions as well as on their own lines, and misspelled members are reported for every control kind the runtime handles (the member tables are checked against the runtime by a test, so they cannot drift from it).

### Phase 4: JIT Codegen & Packaging (Months 10–12)
- Cranelift JIT backend for numeric `For` and `While` loops, rebuilt on exact
  `i64` values for `Long` arithmetic. Eligible loops compile with checked
  arithmetic; other `For`/`While` bodies can use an interpreter callback, and
  unsupported loops remain interpreted. Eligible numeric global `Sub`s and
  `Long`-returning `Function`s can be inlined into counted loops; unsupported
  procedure shapes remain interpreted. Native arithmetic coverage is
  type-specific: `Long` loops cover unary `-`, `+ - * \\ Mod`, and mixed loops
  cover `+ - * / ^` in `Double` expressions and `+ - * \\ Mod` in `Long`
  expressions. A restricted `Integer`-counter path reuses the `i64` loop engine
  for simple `Long`-only assignment bodies, clamping the visible counter to the
  signed 32-bit range while its private counter continues in `i64`.
  Exponentiation (`^`) compiles as a native `powf` call in `Double`
  expressions and, in `Long` loops, for whole results below 2^53; other `^`
  results refuse so the interpreter answers. The interpreter remains the
  reference; see `docs/jit.md` for current details and tests.
- Packaging: `scripts/make_app.sh` produces the macOS `.app` (for the IDE and for `oxbasic play`), and `scripts/release.sh` builds the zip, the `.pkg` installer and the source archive and publishes the GitHub release and Homebrew cask. The bundle is ad-hoc signed. A Developer ID-signed, notarised build for other Macs is still to do; it needs an Apple Developer ID.
- Performance measurements and current JIT coverage are in `docs/jit.md`; the
  compiled subset continues to expand while the interpreter remains the
  reference.

### Current component-inspector state

The Properties panel exposes the model-backed design-time fields. Finite
choices use dropdowns; BackColor/ForeColor use a visual picker; picture, MouseIcon
and folder values have browse/clear actions. TabControls use a page manager for
adding, removing, renaming, reordering and selecting pages.

DataGrid dimensions are capped at one million cells total and 100,000 rows or
columns in both the designer and runtime. Oversized `.oxform` grids are rejected
before their cell matrix is allocated. Min must remain below Max; invalid range,
path, tab-count, and grid-size edits are rejected and reported in the IDE status.
