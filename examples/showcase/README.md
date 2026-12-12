# Control showcase

A multi-form sample project that uses every control the toolbox offers.

```
oxbasic ide examples/showcase/showcase.oxproj
```

Then press **Run** (⌘R). The project panel lists `Form1` (the start-up form),
`frmAbout` and `Module1`.

| Try this | What it shows |
|---|---|
| Type a name, press **Greet** | TextBox `Text`, Label `Caption`, `SetFocus` |
| Tick **Shout it**; switch **Formal / Casual** | CheckBox and OptionButton `Value`; choosing one option clears the other |
| Pick a **Colour** | ComboBox `ListIndex` / `Text`; PictureBox `BackColor`, `RGB()`, `vbRed` |
| **Add fruit**, **Remove**, **Clear list**, click a row | ListBox `AddItem`, `RemoveItem`, `Clear`, `ListCount`, `ListIndex`, `Text` |
| **Swatch 1 / 2 / 3** | A control array: one `cmdSwatch_Click(Index)` handler, `cmdSwatch(i).Font.Bold` |
| **Start / stop clock** | Timer `Enabled`, `Timer` events |
| **About…** | A second form: `frmAbout.Show`, writing to its controls, its own `Form_Load` |
| About's runtime details | `Screen.Width/Height` in twips, `TwipsPerPixelX/Y`, `App.Path`, `App.EXEName`, version properties, `Environ("PATH")`, `Date`, `Time`, `Now`, and `Timer` |
| About's **Hide** / **Close** | `Me.Hide` keeps the form's state; `Unload Me` drops it |
| **Quit** | `End` finishes the whole program |
| Drag the **width** and **height** scrollbars | HScrollBar / VScrollBar `Value` and `Change`; the Shape's and Line's `Width` and `Height` follow |
| Pick a **volume**, then a **folder** | VolumeListBox `Text`, DirListBox `Path` (a `Change` when it moves) |
| Pick a **file** in the list | FileListBox `Pattern` (`*.bas;*.oxproj`), `ListIndex`, and `FileName` (the full path) |
| **Quit** (⌘Q) in the application menu | The application menu (named after the app) holds About, a separator, and Quit. A form's own Quit under it replaces the built-in one |
| **File > Drawing…** (⌘D), **File > Files…** (⌘F), **File > Tabs…** (⌘T) | The menu bar: a menu item runs its `mnuName_Click` handler, and its shortcut runs the same item |
| **About…** in the application menu | An application-menu item: its handler opens the About form |
| **Slider** and **Progress** (opened from the toolbox in your own forms) | Slider `Value`, `Orientation`; ProgressBar `Value` set by the program |
| **Tabs** (in your own forms) | TabControl `Tab`, with controls on each page shown only on the selected tab |
| **Menu Editor…** (in a form's Properties) | Edit a form's menu: New, Delete, Indent, Outdent, Apply; closing the window keeps the menu |
| **Tabs…** (button, or File > Tabs… ⌘T) | A TabControl with three pages: Next and Back move between them, a tab click changes the page, and the status names the page (`TabCaption`) |
| **Graphics…** (button, or File > Graphics… ⌘G) | The drawing surfaces, one tab page each: **Pen & Fill** — `DrawWidth`, `DrawStyle`, `FillColor` and `FillStyle` shape what `Line`, `Circle`, `PSet` and `Print` draw on a PictureBox; **Scale** — the same coordinates in every `ScaleMode`, with `ScaleWidth`/`ScaleHeight` in units; **Surfaces** — `Line`, `Circle`, `Print` and `Cls` on the form itself (drawn under its controls), a Frame and an Image |
| **Lists…** (button, or File > Lists… ⌘L) | The ListBox extras: `Sorted` (each `AddItem` lands in order, and the toggle sorts at run time), `ItemData` (a Long beside each row, read on a click), `TopIndex` (scrolls the list from code) and `Columns` (the rows flow down, then across) |
| Select a control, then inspect its Properties | Design-time settings by component: range bounds, orientation, shape/fill, file-list Path/Pattern, grid dimensions/fixed headers/editability, tab captions/page, colors and resources |

`Module1.bas` holds `Plural` and `Describe`, which both forms can call.
Each form's own handlers and `Dim` variables are private to it, so two forms can
both have a `Command1_Click`.

The About form demonstrates the runtime/environment values on the current host.
The window size and process details depend on the machine running the example;
the PATH line is shortened so it fits the form. No system environment settings
are changed.

Tests run this exact project (`cargo test -p oxbasic_ide showcase`), so it
stays working. If you change a layout in `crates/oxbasic_ide/src/ide/showcase.rs`,
regenerate the files with `OXBASIC_WRITE_SHOWCASE=1 cargo test -p oxbasic_ide regenerate_when_asked`.
