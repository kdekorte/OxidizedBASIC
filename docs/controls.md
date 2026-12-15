# OxidizedBASIC controls reference

Every control the form designer offers, its properties, methods and events,
and whether BASIC code can **read only (R)** or **read/write (R/W)** each
one while the program runs.

This reference reflects the current runtime and IDE. The designer inspector
exposes the model-backed design-time properties listed below; finite choices use
labeled dropdowns, resource fields have suitable browse/clear controls, and
BackColor/ForeColor have a visual color picker.

## Reading the tables

- **Run time** is what a BASIC program can do (`Label1.Caption = "x"`). This
  works in the IDE, in a packaged project (`oxbasic play`), and in the
  single-form `oxbasic gui` command. Use the IDE or `oxbasic play` for a project
  with multiple forms. `oxbasic run` is headless and has no form, so a control
  reference there is error 424, naming the control.
- **Design time** is whether the Properties window in the IDE edits it.
- **R** reads only; assigning raises error 438 (or 382 where noted).
  **R/W** reads and writes. **—** the control doesn't have it; both
  reading and writing raise error 438.
- Type is the BASIC type a read returns.

## Controls

| Control | Toolbox | Default name | Default size | Caption | Text | Value | Font/colours | Focus |
|---|---|---|---|---|---|---|---|---|
| CommandButton | OK CommandButton | `Command1` | 96x28 | yes | — | — | yes | yes |
| Label | Aa Label | `Label1` | 100x20 | yes | — | — | yes | no |
| TextBox | ab TextBox | `Text1` | 120x24 | — | yes | — | yes | yes |
| Frame | ☐ Frame | `Frame1` | 160x100 | yes | — | — | yes | no |
| ListBox | ≡ ListBox | `List1` | 120x84 | — | read-only | — | yes | yes |
| ComboBox | ⌄ ComboBox | `Combo1` | 120x24 | — | yes | — | yes | yes |
| PictureBox | ▧ PictureBox | `Picture1` | 100x100 | — | — | — | no | yes |
| CheckBox | ☑ CheckBox | `Check1` | 110x22 | yes | — | 0/1/2 | yes | yes |
| OptionButton | ◉ OptionButton | `Option1` | 110x22 | yes | — | True/False | yes | yes |
| Image | ▣ Image | `Image1` | 100x100 | — | — | — | no | no |
| Timer | ◷ Timer | `Timer1` | none | — | — | — | no | no |
| HScrollBar | ↔ HScrollBar | `HScroll1` | 120x17 | — | — | Min..Max | no | yes |
| VScrollBar | ↕ VScrollBar | `VScroll1` | 17x120 | — | — | Min..Max | no | yes |
| Line | ╱ Line | `Line1` | 120x60 | — | — | — | yes (colour) | no |
| Shape | ▭ Shape | `Shape1` | 100x60 | — | — | — | yes (colour) | no |
| VolumeListBox | ▤ VolumeListBox | `Volume1` | 120x84 | — | read-only | — | yes | yes |
| DirListBox | ▥ DirListBox | `Dir1` | 120x84 | — | read-only | — | yes | yes |
| FileListBox | ▦ FileListBox | `File1` | 120x84 | — | read-only | — | yes | yes |
| Slider | ⇆ Slider | `Slider1` | 160x40 | — | — | Min..Max | no | yes |
| ProgressBar | ▰ ProgressBar | `Progress1` | 200x20 | — | — | Min..Max | no | no |
| TabControl | ▤ TabControl | `Tab1` | 320x200 | — | — | Tab | yes | yes |
| DataGrid | ▦ DataGrid | `Grid1` | 320x140 | — | cells (`TextMatrix`) | — | yes | yes |

"Font/colours" means `ForeColor` and `Font.*`. `BackColor` applies to
everything except Timer. "Focus" means `SetFocus` works.

## Properties common to every control

| Property | Type | Run time | Design time | Notes |
|---|---|---|---|---|
| `Name` | String | R | R/W | Renaming rewrites `Name_Event` handlers and code references. |
| `Index` | Integer | R | R/W | Set a number to put the control in an array; blank leaves it. Reading on a non-array raises 343. |
| `Left` | Single | R/W | R/W | Form pixels. Not offered for a Timer in the Properties window; setting it at run time does nothing visible. |
| `Top` | Single | R/W | R/W | |
| `Width` | Single | R/W | R/W | Must be above 0 (else 380). |
| `Height` | Single | R/W | R/W | Must be above 0 (else 380). |
| `Enabled` | Boolean | R/W | R/W | A disabled control is greyed and can't take focus. |
| `Visible` | Boolean | R/W | R/W | A Timer is always invisible at run time. |
| `TabIndex` | Integer | R/W | R/W | Place in the tab order, from 0; every control but a Timer has one. Setting it moves the control there and the ones after it down one, as in VB. Out of range raises 380. |
| `TabStop` | Boolean | R/W | R/W | Tab skips the control when False (a click still focuses it). Only controls that take the focus. |
| `Container` | object | R/W (`Set`) | R/W | The Frame or PictureBox it sits in (reads as its name; the form's name when on the form). `Set Text1.Container = Frame1` moves it in, `= Me` back out; `Left`/`Top` then count from the container. A hidden or disabled container hides or disables what it holds. Anything but a Frame/PictureBox, or a container inside the control itself, raises 380. In the designer, dropping a control on a Frame puts it in, and the Container property is a dropdown listing Form and each Frame or PictureBox the control may move into (a container inside the control, or the control itself, is not offered). |
| `ToolTipText` | String | R/W | R/W | Shown after the pointer rests on the control for half a second. |
| `MousePointer` | Integer | R/W | R/W | `vbArrow` 1, `vbCrosshair` 2, `vbIbeam` 3, `vbSizeNESW` 6 … `vbHourglass` 11 (the macOS waiting cursor), `vbNoDrop` 12, `vbArrowHourglass` 13 (also the waiting cursor), `vbCustom` 99 (the control's `MouseIcon`). Others raise 380. |
| `MouseIcon` | picture | R/W | R/W (file picker or path) | The image shown as the pointer when `MousePointer` is 99, from `LoadPicture`. Scaled down to fit 32 by 32 pixels, its top-left corner the hot spot. A file that isn't an image, or no icon, shows the pointing hand. |
| `Move left [, top [, width [, height]]]` | method | yes | — | Sets those given; a size change raises `Resize` as `Width` would. |
| `ZOrder [position]` | method | yes | — | 0 (`vbBringToFront`, the default) draws it over the others, 1 (`vbSendToBack`) under them. The tab order is kept. |

### Designer positioning

Every visual control (except the nonvisual Timer and HttpRequest components)
has independent design-time modes for its horizontal and vertical position and
size. **Left positioning** and **Top positioning** can each be **Absolute** or
**Anchored**; **Width sizing** and **Height sizing** can each be **Fixed** or
**Anchored**. Absolute position and fixed size are the defaults, including when
loading older `.oxform` files. In anchored modes the corresponding numeric field
is replaced with a target edge and pixel offset. This allows mixed layouts, such
as an absolute left position with a width stretched between two anchors.

An anchor's target is either the form (shown as `Form.Left`, `Form.Right`,
`Form.Top` or `Form.Bottom`) or an edge of another component. Positive and
negative offsets are both allowed: for example, `Right` anchored to `Form.Right`
with offset `-10` leaves a 10-pixel right inset. A single anchored edge moves
the component while preserving its size. Anchoring both left and right, or both
top and bottom, derives that dimension from the distance between the edges.
Anchors also work across nested containers; runtime `Left`, `Top`, `Width` and
`Height` reads report the resolved geometry.

Selecting a control in the designer does not change its anchor targets, offsets
or resolved position. Dragging or resizing is an explicit layout edit; the
designer updates only the affected offsets, measured from the resolved edges in
form coordinates. This keeps controls anchored to another component in place
when either component is selected.

When an anchored component is selected, the designer can draw perpendicular
spacing guides with pixel labels. **View > Show Anchor Guides** toggles them;
they are hidden by default, and the IDE remembers the preference between runs.

System colours: every colour property also takes VB's system colours
(`vbButtonFace`, `vbWindowBackground`, `vbInfoBackground`… the
`&H800000nn` values). They read back as set, and are drawn in this IDE's
light look. In the Properties window they are typed and shown as
`&H8000000F&`.

## Properties of the text-showing controls

All controls except PictureBox and Timer.

| Property | Type | Run time | Design time | Notes |
|---|---|---|---|---|
| `ForeColor` | Long | R/W | R/W | VB colour (`&H00BBGGRR`): `RGB(r,g,b)`, `vbRed`... Design time takes `#RRGGBB` or `&HBBGGRR`; blank is the usual colour. |
| `Font.Name` (`FontName`) | String | R/W | R/W | Reads `MS Sans Serif` when unset (the system font is used). In the designer it is a list of the installed fonts, each shown in its own face, and a name not installed is kept as typed. |
| `Font.Size` (`FontSize`) | Single | R/W | R/W | Points, 1 to 2048 (else 380). |
| `Font.Italic` (`FontItalic`) | Boolean | R/W | R/W | |
| `Font.Underline` (`FontUnderline`) | Boolean | R/W | R/W | |
| `Font.Strikethrough` (`FontStrikethru`) | Boolean | R/W | Form: R/W; control inspector: not shown | |

`BackColor` (Long, R/W run time, R/W design time) applies to every control
except Timer. Values outside `0..&HFFFFFF` that aren't a system colour raise
380.

## Properties and methods per control

### CommandButton
| Member | Kind | Type | Run time | Design time |
|---|---|---|---|---|
| `Tab` | property | Integer | R/W | R/W (dropdown by caption) |
| `SetFocus` | method | | yes | |

### Label
| Member | Kind | Type | Run time | Design time |
|---|---|---|---|---|
| `Caption` | property | String | R/W | R/W |

### TextBox
| Member | Kind | Type | Run time | Design time |
|---|---|---|---|---|
| `Text` | property | String | R/W | R/W |
| `SelStart` | property | Long | R/W | — |
| `SelLength` | property | Long | R/W | — |
| `SelText` | property | String | R/W | — |
| `Locked` | property | Boolean | R/W | R/W |
| `MaxLength` | property | Long | R/W | R/W |
| `MultiLine` | property | Boolean | R | R/W |
| `ScrollBars` | property | Integer | R | R/W (dropdown) |
| `SetFocus` | method | | yes | |

Typing in the window updates `Text` before `Change` fires.

- **Selection.** `SelStart` is the caret (in characters, from 0) and
  `SelLength` the selected characters after it; setting `SelStart` drops the
  selection, `SelLength` extends it from `SelStart`. `SelText` reads the
  selection, and setting it replaces the selection (or inserts at the
  caret). In the window, Shift with the arrows, Home and End selects, and
  typing replaces the selection. Negative values raise 380.
- **`Locked`**: the text can't be changed by typing (the program still can).
- **`MaxLength`**: typing, `Text` and `SelText` stop at that many characters;
  0 is no limit.
- **`MultiLine`** and **`ScrollBars`** (0 none, 1 horizontal, 2 vertical,
  3 both) are set at design time, as in VB; assigning them raises 382. A
  MultiLine box takes Enter as a new line, moves with Up/Down, and wraps
  lines unless it has a horizontal scroll bar.
- **Mouse.** A click puts the caret between the characters nearest the
  pointer, measured in the box's own font. Dragging selects the text it
  crosses, and keeps selecting while the pointer is outside the box; a
  Shift-click extends the selection; a double click selects the word
  under it (a run of letters, digits and `_`, a run of spaces, or one
  other character); a triple click selects the line, or all of a
  one-line box. The program sees the result in `SelStart`/`SelLength`.

### Frame
| Member | Kind | Type | Run time | Design time |
|---|---|---|---|---|
| `Caption` | property | String | R/W | R/W |

A Frame is also a drawing surface: `Line`, `PSet`, `Circle`, `Print`, `Cls`
and the draw-state members work on it as they do on a PictureBox, in the
Frame's own coordinates (its controls are drawn over what was drawn).

### ListBox
| Member | Kind | Type | Run time | Design time |
|---|---|---|---|---|
| `List(i)` | property | String | R/W | R/W as one comma-separated `List` row |
| `ListCount` | property | Long | R | — (follows `List`) |
| `ListIndex` | property | Long | R/W | — |
| `Text` | property | String | R: the selected row (assigning raises 382) | — |
| `AddItem item [, index]` | method | | yes | |
| `RemoveItem index` | method | | yes | |
| `Clear` | method | | yes | |
| `Selected(i)` | property | Boolean | R/W | — |
| `SelCount` | property | Long | R | — |
| `MultiSelect` | property | Integer | R | R/W |
| `Sorted` | property | Boolean | R/W | R/W |
| `ItemData(i)` | property | Long | R/W | — |
| `TopIndex` | property | Long | R/W | — |
| `Columns` | property | Integer | R/W | R/W |
| `SetFocus` | method | | yes | |

`ListIndex` is -1 when nothing is selected. Out-of-range indexes raise 381.

`Sorted` keeps the items in VB's order (case-insensitive, equal items
keeping their order) as `AddItem` adds them — the index given to `AddItem`
is ignored — and turning it on at run time sorts what is there, the
`ItemData`, the selection and the current row moving with their items. A
ComboBox has `Sorted` and `ItemData` too.

`ItemData(i)` is a Long kept in step with the items (0 where unset, and 0
for a new item); `AddItem`, `RemoveItem` and `Clear` move it with them.

`TopIndex` is the first row shown, settable (kept inside the list; negative
raises 381). `Columns` above 1 lays the rows out in that many columns,
filled downwards then across with a horizontal scrollbar, as in VB; 0 (the
default) is one column with a vertical scrollbar.

`MultiSelect` (design time only; assigning raises 382): 0 one row, 1
(`vbMultiSelectSimple`) a click or Space toggles a row, 2
(`vbMultiSelectExtended`) a click selects one row, Shift-click a range and
⌘/Ctrl-click toggles one. `Selected(i)` says whether row `i` is selected,
and selects it; in a one-row list it is the same as `ListIndex = i`.
`ListIndex` is the row with the focus.

### ComboBox
| Member | Kind | Type | Run time | Design time |
|---|---|---|---|---|
| `Text` | property | String | R/W | R/W |
| `Style` | property | Integer | R/W | R/W |
| `List(i)`, `ListCount`, `ListIndex` | properties | | as ListBox | as ListBox |
| `SelStart`, `SelLength`, `SelText`, `Locked` | properties | | as TextBox | `Locked` R/W |
| `AddItem`, `RemoveItem`, `Clear`, `SetFocus` | methods | | yes | |

`Style`: 0 Dropdown Combo, 1 Simple Combo, 2 Dropdown List. (Real VB makes
`Style` read-only at run time; here it can be set.) Setting `ListIndex`
copies the item into `Text`.

### PictureBox
| Member | Kind | Type | Run time | Design time |
|---|---|---|---|---|
| `Picture` | property | picture | R/W | R/W (a file name) |
| `AutoSize` | property | Boolean | R/W | R/W |
| `CurrentX`, `CurrentY` | properties | Single | R/W | — |
| `DrawWidth`, `DrawStyle` | properties | Integer | R/W | — |
| `FillColor`, `FillStyle` | properties | Long / Integer | R/W | — |
| `ScaleMode`, `ScaleLeft`, `ScaleTop`, `ScaleWidth`, `ScaleHeight` | properties | Integer / Single | R/W | — |
| `Cls` | method | | yes | |
| `Line`, `PSet`, `Circle`, `Print` | statements | | yes | |
| `SetFocus` | method | | yes | |

`Picture = LoadPicture("logo.png")` shows the image at its own size from
the top-left corner (as VB does without `AutoSize`); `LoadPicture()` clears
it. Relative file names are in the project's folder. A file that isn't
there raises 53. Here a picture is its file name, so `Picture` reads as
that name. Changing it raises `Change`.

It takes the focus (`SetFocus`, Tab, a click), so it gets keys, and it can
hold other controls (`Container`), as in VB.

`AutoSize` makes the box the picture's size plus its 2-pixel border on each
side, as the picture or the setting changes (a missing file leaves it).

**Drawing.** `Line`, `PSet` and `Circle` draw on a PictureBox, on the form
itself, on a Frame and on an Image; on any other control they raise 438.

    Picture1.Line (10, 10)-(100, 60), vbRed        ' a line
    Picture1.Line (10, 10)-(100, 60), , B          ' a box (BF fills it)
    Picture1.Line -(150, 20)                       ' on from where it ended
    Picture1.Line -Step(0, 30)                     ' Step counts from there
    Picture1.PSet (50, 50), RGB(0, 128, 0)         ' one dot
    Picture1.Circle (80, 80), 30, vbBlue           ' a circle
    Picture1.Circle (80, 80), 30, , 0, 3.14159, 0.5  ' a half ellipse
    Picture1.Cls                                   ' clear it

Coordinates are pixels from the box's top-left. A colour left out is the
control's `ForeColor`; colours are VB Longs, system colours included. A
negative `start` or `end` in `Circle` also draws the radius to it (a pie
slice); `aspect` is height over width. `CurrentX`/`CurrentY` are where
the last shape ended (a circle: its centre) and `Cls` resets them. Shapes
are drawn over the picture in the order they were drawn, and a program
keeps at most 20,000 of them (the oldest go). `PSet` is the exception: it
sets a pixel of a bitmap the size of the box (clipped to it, drawn under
the shapes), so any number of pixels can be set, as in a fractal; `Cls`
clears the bitmap too.

`Point(x, y)` returns the `PSet` bitmap's VB colour Long at that pixel, or -1
if no pixel is set or the coordinates are outside the bitmap. It reads only
the `PSet` bitmap, not vector shapes or the loaded background picture.

**Draw state.** `DrawWidth` (1–32767 pixels) is the pen's width; `DrawStyle`
is 0 solid (default), 1 dash, 2 dot, 3 dash-dot, 4 dash-dot-dot, 5 invisible
and 6 inside solid. `FillColor` (a VB colour Long, white by default) and
`FillStyle` (as the Shape control's) fill the interior of a `B` box and of a
whole `Circle`, drawn after the setting is made; `BF` boxes fill solid in the
pen's colour and arcs are never filled. A `PSet` with `DrawWidth` above 1
draws a dot of that width (and sets the pixel). Out-of-range values raise
380. `Cls` does not reset the draw state.

**Printing.** `Picture1.Print "text"; x` writes at `CurrentX`/`CurrentY` in
the control's `ForeColor` and `Font.Size`, with `Print`'s usual layout (`;`
next, `,` the next 14-column zone, numbers spaced as on the console); the
line ends where an item has no separator, moving to the next line, and a
trailing separator leaves the position after the last item. `Cls` clears the
text with everything else.

**Scale.** `ScaleMode` sets the units drawing coordinates are in: 1 twips,
2 points, 3 pixels (the default), 4 characters, 5 millimeters, 6
centimeters, 7 inches — a 96-dpi screen's sizes (15 twips, 4/3 points or
96/25.4 millimetres to the pixel; a character 8 by 16 pixels). Setting it
resets any custom scale. Setting `ScaleLeft`/`ScaleTop` (where the surface's
corner is) or `ScaleWidth`/`ScaleHeight` (its size in units, so the surface
is stretched over them) makes the mode 0, a user-defined scale. The scale
applies to everything drawn — `Line`, `PSet`, `Circle` (its radius in x's
units), `Print`'s placement, `CurrentX`/`CurrentY` and `Point` — on a
PictureBox, a Frame, an Image and the form alike. `ScaleWidth`/`ScaleHeight`
read the surface's size in the current units when not set. Bad values raise
380 (`ScaleMode` 0 is set by the custom scale, not assigned).

`DoEvents` shows what the program has drawn so far, so a long drawing
appears as it goes; Stop (or closing the window) ends it. Clicks and keys
that arrive while a handler is busy are not delivered.

`Line`, `PSet` and `Circle` are not reserved words: they are drawing
statements only when a point `(x, y)` follows, so a variable called
`Line` still works.

### Image
| Member | Kind | Type | Run time | Design time |
|---|---|---|---|---|
| `Picture` | property | picture | R/W | R/W (a file name) |
| `Stretch` | property | Boolean | R/W | R/W |

VB's lightweight picture: no border and it can't hold other controls. With
`Stretch` the picture is scaled to the control's size; without it, it is
drawn at its own size from the top-left corner. (`Stretch` belongs to the
Image in VB, not the PictureBox.) It is a drawing surface too: `Line`,
`PSet`, `Circle`, `Print`, `Cls` and the draw-state members work on it as
they do on a PictureBox, drawn over the picture.

### CheckBox
| Member | Kind | Type | Run time | Design time |
|---|---|---|---|---|
| `Caption` | property | String | R/W | R/W |
| `Value` | property | Integer | R/W | R/W |
| `SetFocus` | method | | yes | |

`Value`: 0 `vbUnchecked`, 1 `vbChecked`, 2 `vbGrayed`; other values raise 380.
A click toggles 0 and 1.

### OptionButton
| Member | Kind | Type | Run time | Design time |
|---|---|---|---|---|
| `Caption` | property | String | R/W | R/W |
| `Value` | property | Boolean | R/W | R/W (0 or 1) |
| `SetFocus` | method | | yes | |

Setting or clicking one to True clears the other OptionButtons of its group:
those in the same container (the same Frame or PictureBox, or the form
itself), as in VB.

### Timer
| Member | Kind | Type | Run time | Design time |
|---|---|---|---|---|
| `Interval` | property | Long | R/W | R/W |
| `Enabled` | property | Boolean | R/W | R/W |

`Interval` is milliseconds; 0 or a disabled timer doesn't tick. Changes take
effect on the running timer immediately. Negative intervals raise 380.

### HScrollBar and VScrollBar
Both are a slider over `Min`..`Max`. The thumb is at `Value`.

| Member | Kind | Type | Run time | Design time |
|---|---|---|---|---|
| `Min` | property | Long | R/W | R/W |
| `Max` | property | Long | R/W | R/W |
| `Value` | property | Long | R/W | R/W |
| `SmallChange` | property | Long | R/W | R/W |
| `LargeChange` | property | Long | R/W | R/W |

The Properties inspector exposes all five settings for scrollbars, Slider and
ProgressBar. Numeric range values are typed into text fields; Orientation and
other finite-valued properties use labeled dropdowns.

The defaults are `Min = 0`, `Max = 32767`, `Value = 0`,
`SmallChange = 1`, and `LargeChange = 1`. `Min` must stay below `Max`; `Value`
is kept inside the range, and changing `Min` or `Max` moves `Value` into the
new range. Out-of-range values raise 380. `SmallChange` and `LargeChange`
must be at least 1.

Dragging the thumb, or pressing on the track, sets `Value` and raises
`Change`, whose handler runs straight away. Setting `Value` in code raises
`Change` too, as VB does.

### Line
| Member | Kind | Type | Run time | Design time |
|---|---|---|---|---|
| `Diagonal` | property | Boolean | R/W | R/W |

A line runs from the control's top-left to its bottom-right corner, or from
bottom-left to top-right when `Diagonal` is True. Its colour is `ForeColor`.
`Width` and `Height` set its length, so resizing a Line from code moves it.

### Shape
| Member | Kind | Type | Run time | Design time |
|---|---|---|---|---|
| `Shape` | property | Integer | R/W | R/W (dropdown) |
| `FillStyle` | property | Integer | R/W | R/W (dropdown) |

`Shape`: 0 rectangle, 1 square, 2 oval, 3 circle, 4 rounded rectangle, or
5 rounded square (a square, circle, or rounded square takes the shorter of the
control's sides). `FillStyle`: 0 solid, 1 transparent (the default), 2
horizontal hatch, 3 vertical hatch, 4 upward diagonal, 5 downward diagonal,
6 crosshatch, or 7 diagonal crosshatch. Outlines and patterns use `ForeColor`.
Values outside these ranges raise 380.

Rounded forms use a corner radius of one fifth of their short side. Hatch
spacing is six pixels; this is a platform-rendered approximation of VB's
pattern fills rather than a Windows GDI pixel-for-pixel match.

### VolumeListBox
A list of the mounted volumes, as `/Volumes` shows them, sorted. It reads the
list when the form loads. It works as a ListBox does (`List`, `ListCount`,
`ListIndex`, `Text`, `Click`), but its items come from the disk, so `AddItem`
and `RemoveItem` change the list only until the form is reloaded.

### DirListBox
A list of the sub-folders of `Path`, sorted, with hidden entries left out.

| Member | Kind | Type | Run time | Design time |
|---|---|---|---|---|
| `Path` | property | String | R/W | R/W (folder picker) |

`Path` is the folder listed. When it is empty, the first mounted volume is
listed. Setting `Path` to something that isn't a folder raises 76 (Path not
found) and leaves the list as it was. Setting `Path` lists that folder and
raises `Change`. Pair it with a VolumeListBox by setting `Path` to
`"/Volumes/" & Volume1.Text` in the volume's `Click`.

### FileListBox
A list of the regular files in `Path` whose names match `Pattern`, sorted,
with hidden files and folders left out.

| Member | Kind | Type | Run time | Design time |
|---|---|---|---|---|
| `Path` | property | String | R/W | R/W |
| `Pattern` | property | String | R/W | R/W |
| `FileName` | property | String | R/W | R/W |

`Path` has a folder picker and clear button in the Properties inspector. `Pattern`
is typed into its field. It is one or more patterns separated by `;`, such as `*.bas;*.oxproj`.
Each is `*.ext` (names ending in `ext`) or an exact name, ignoring case. An
empty pattern lists every file. Setting `Path` or `Pattern` reloads the list.
A `Path` that isn't a folder raises 76.

`FileName` is the selected file's full path (`Path` and the file's name), or
an empty string when nothing is selected. FileName is a runtime property, not
a design-time inspector field. The same pattern rule is what BASIC file dialogs
use (see `OpenFileDialog` in the README).

### Slider
A draggable thumb over `Min`..`Max`, read and set through `Value`.

| Member | Kind | Type | Run time | Design time |
|---|---|---|---|---|
| `Min` | property | Long | R/W | R/W |
| `Max` | property | Long | R/W | R/W |
| `Value` | property | Long | R/W | R/W |
| `Orientation` | property | Integer | R/W | R/W (dropdown) |

The range values are exposed as numeric text fields in the Properties
inspector; Orientation is a labeled dropdown.

`Orientation` is 0 (horizontal, the default) or 1 (vertical); other values
raise 380. The range and `Value` follow the scrollbars' rules: `Min` stays
below `Max`, and `Value` is kept inside the range. Dragging the thumb sets
`Value` and raises `Change`; setting `Value` in code raises `Change` too.

### ProgressBar
A bar filled from `Min` to `Value` over `Min`..`Max`. The user can't drag it:
only the program sets `Value` (and `Min`/`Max`), and out-of-range values raise
380. It raises no events.

`Min`, `Max`, `Value`, `SmallChange` and `LargeChange` are available in the
Properties inspector as numeric fields. The progress bar's range is design-time
configurable even though the running user cannot drag it.

### TabControl
A row of tabs with a page under them. The controls on a page sit inside the
TabControl (`Set Text1.Container = Tab1`) and are shown only while that page
is selected. A control that is on another page is hidden and takes no input,
as one in a hidden Frame does.

| Member | Kind | Type | Run time | Design time |
|---|---|---|---|---|
| `Tab` | property | Integer | R/W | R/W (dropdown by caption) |
| `Tabs` | property | Integer | R (the number of tabs) | — |
| `TabCaption` | property | String | R (the selected tab's caption, `""` if none) | — |

Setting `Tab` shows that page and raises `Click`, as VB's TabStrip does. The
Properties inspector has a **Pages** manager: select a page, add or remove
pages (at least one page is kept), and move the selected page up or down.
**Page Caption** edits the selected page, and **Selected Page** remains available
as a dropdown. When a
page is moved, its controls move with it; removing a page moves its controls to
the nearest remaining page. A TabControl supports up to 256 pages, matching the
model's byte-sized page index.

The selected tab is bold, in the page's colour, and its bottom edge is open so
it joins the page; the other tabs are greyed and sit back from the page. The
page is drawn first and the strip over it, so the selected tab covers the
page's top border. A press on a tab in the strip selects that page. A `Tab` the
program sets is shown in a form window that is already open, not only in one
opened afterwards.

### DataGrid
| Member | Kind | Type | Run time | Design time |
|---|---|---|---|---|
| `Rows`, `Cols` | property | Long | R/W | R/W |
| `FixedRows`, `FixedCols` | property | Long | R/W | R/W |
| `Editable` | property | Boolean | R/W | R/W |
| `Row`, `Col` | property | Long | R/W (the current cell) | — |
| `TopRow`, `LeftCol` | property | Long | R/W (the first scrolling row and column in view) | — |
| `TextMatrix(r, c)` | property | String | R/W | — |
| `Text` | property | String | R: the current cell, or the text being typed into it | — |
| `ColWidth(c)`, `RowHeight(r)` | property | Single | R/W | — |
| `ScrollBars` | property | Integer | R | R/W (dropdown) |
| `AddItem text` | method | | yes | |
| `RemoveItem row` | method | | yes | |
| `Clear` | method | | yes | |
| `SetFocus` | method | | yes | |

The first `FixedRows` rows and `FixedCols` columns are headers: they stay
in view and cannot be edited. `Row`/`Col` are the current cell; setting them
scrolls the cell into view. A cell is read-only unless `Editable` is true.
The Properties inspector edits Rows, Cols, FixedRows, FixedCols, Editable and
ScrollBars. Rows and Cols resize the cell matrix while preserving cells that
remain in range; fixed header counts are clamped to the new dimensions. To
avoid excessive allocations, grids are limited to one million cells total at
design time and run time, and each dimension is limited to 100,000. A resize or
`AddItem` that would exceed either limit raises error 380 without changing the
grid. An `.oxform` containing an oversized grid is rejected when loaded.
ScrollBars is a labeled dropdown.

Events, in the order they run:

- `LeaveCell`, `RowColChange`, `EnterCell`: the current cell moves (a click,
  an arrow key, Tab, Enter, or the program setting `Row`/`Col`).
- `Scroll`: the visible rows or columns change (the wheel, a scrollbar, or a
  move that scrolls the cell into view).
- `Change`: each keystroke while a cell is being typed into. `Text` is the
  text typed so far, so the program can follow the typing.
- `ValidateEdit(Row, Col, Cancel)`: before a typed value is stored. `Text`
  is the value being committed; set `Cancel = 1` to refuse it. The cell
  keeps its old value.
- `AfterEdit(Row, Col)`: after a value is stored.
- `Click`, `MouseDown`, `MouseMove`, `MouseUp`, `KeyDown`, `KeyPress`,
  `KeyUp`, `GotFocus`, `LostFocus`: as for the other controls.

Typing into the current cell starts an edit over its text. **Enter** or
**Tab** commits it; **Esc** cancels; **F2** edits the text as it is. The
arrow keys, Home and End, and PageUp/PageDown move the current cell.

When content overflows and its `ScrollBars` setting permits it, the grid shows
horizontal and/or vertical tracks. Drag a thumb to move continuously, or click
the empty part of a track to page toward that point. The visible grid updates
immediately and `Scroll` runs once the program's `TopRow` or `LeftCol` changes.

### Menu
A form's menu bar is not a control: it is the form's `menus` list. Each item
has a `name` (its handler is `name_Click`), a
`caption` (`&File`; a `-` is a separator), a `parent` (the item it sits
under; none for the bar), a `shortcut` (`Ctrl+O`, `Ctrl+Shift+S`, `F5`), and
`enabled` and `checked` flags.

- While the form's window is active, its menu is the application's menu bar,
  and the IDE's menu comes back when the window is not in front.
- A menu's caption drops the `&` mnemonic marker, because a Mac menu has no
  mnemonics: the shortcut is drawn to the right of the item instead. `&&` is a
  literal ampersand.
- Choosing an item runs its `Name_Click` handler in the program. A disabled
  item and a separator don't run.
- A shortcut runs the item it belongs to. Ctrl and Cmd both mean Command on
  the Mac.
- A menu's item and handler names must be unique; a submenu's parent must
  exist, and a menu can't contain itself (the editor refuses such moves).

### Form
Reached as `Me` or by its own name (`Form1.Caption`).

| Member | Type | Run time | Design time |
|---|---|---|---|
| `Name` | String | R | R/W |
| `Caption` | String | R/W | R/W |
| `Width` | Single | R/W | R/W |
| `Height` | Single | R/W | R/W |
| `KeyPreview` | Boolean | R/W | R/W |
| `BackColor` | Long | R/W | R/W |
| `ForeColor` | Long | R/W | R/W |
| `Font.Name`, `Font.Size`, `Font.Bold`, `Font.Italic`, `Font.Underline`, `Font.Strikethrough` | Font members | R/W | R/W |
| `Picture` | picture path | — | R/W |
| `Icon` | image path | — | R/W |

`KeyPreview` makes the form's key handlers run before the focused control's
(see *Keys* below); it is also saved in the `.oxform` file. The form's
BackColor, ForeColor and Font settings can be edited in the Properties panel;
unoverridden controls inherit these defaults. BackColor and ForeColor use the
visual color dialog. Form Picture and Icon have resource pickers and clear
actions; when a form Icon is unset, packaging falls back to the project icon.

Form `BackColor`, `ForeColor` and `Font` are defaults inherited by controls
that have not set their own corresponding appearance. `Picture` is a stretched
client-area background image, resolved relative to the project folder.
`Icon` is saved per form and can be used as the packaged app icon when the
project has no project-level icon. GPUI does not currently expose a per-window
native title-bar icon API, so the per-form icon does not alter a running
window's title bar in the IDE.

## Events

Handlers are `Sub <Name>_<Event>(...)`. Every event the code window's
event box lists is raised in the IDE's live window. In a control array each
handler also gets `Index As Integer` first. Arguments are passed by
reference, as in VB: a handler may set `KeyAscii`, `KeyCode` or `Cancel`.

| Control | Events |
|---|---|
| CommandButton | `Click`, `GotFocus`, `KeyDown`, `KeyPress`, `KeyUp`, `LostFocus`, `MouseDown`, `MouseMove`, `MouseUp` |
| Label | `Change`, `Click`, `DblClick`, `MouseDown`, `MouseMove`, `MouseUp` |
| TextBox | `Change`, `Click`, `DblClick`, `GotFocus`, `KeyDown`, `KeyPress`, `KeyUp`, `LostFocus`, `Mouse*` |
| Frame | `Click`, `DblClick`, `Mouse*` |
| Image | `Click`, `DblClick`, `Mouse*` |
| ListBox | `Click`, `DblClick`, `GotFocus`, `Key*`, `LostFocus`, `Mouse*`, `Scroll` |
| VolumeListBox | `Click`, `DblClick`, `GotFocus`, `Key*`, `LostFocus`, `Mouse*` |
| DirListBox | `Change`, `Click`, `DblClick`, `GotFocus`, `Key*`, `LostFocus`, `Mouse*` |
| FileListBox | `Click`, `DblClick`, `GotFocus`, `Key*`, `LostFocus`, `Mouse*` |
| HScrollBar | `Change`, `GotFocus`, `LostFocus`, `Mouse*` |
| VScrollBar | `Change`, `GotFocus`, `LostFocus`, `Mouse*` |
| Line, Shape | `Mouse*` |
| Slider | `Change`, `GotFocus`, `LostFocus`, `Mouse*` |
| ProgressBar | none (the program sets it) |
| TabControl | `Click`, `Mouse*` (a tab click changes the page) |
| ComboBox | `Change`, `Click`, `DblClick`, `DropDown`, `GotFocus`, `Key*`, `LostFocus`, `Scroll` |
| PictureBox | `Change`, `Click`, `DblClick`, `GotFocus`, `Key*`, `LostFocus`, `Mouse*`, `Paint`, `Resize` |
| CheckBox, OptionButton | `Click`, `GotFocus`, `Key*`, `LostFocus`, `Mouse*` |
| Timer | `Timer` |
| HttpRequest | `Complete`, `Error` |
| Form | `Activate`, `Click`, `DblClick`, `Deactivate`, `Key*`, `Load`, `Mouse*`, `Paint`, `QueryUnload`, `Resize`, `Unload` |

`Mouse*` is `MouseDown`, `MouseMove`, `MouseUp`; `Key*` is `KeyDown`,
`KeyPress`, `KeyUp`.

### When they are raised

- **Mouse.** `Button` is 1 (left), 2 (right) or 4 (middle); `Shift` is
  1 Shift + 2 Ctrl (⌘ on a Mac) + 4 Alt; `X` and `Y` are in pixels from the
  control's own top-left (from the form's for the form). The control a
  button went down on gets every `MouseMove` and the `MouseUp` until it
  comes up, even outside it. A press where there is no control, or on a
  disabled one, is the form's.
- **Click order.** `GotFocus` (if the control takes the focus), `MouseDown`,
  then on release `Click` and `MouseUp`. `Click` only comes from the left
  button, released over the control it was pressed on. A double click is
  `MouseDown`, `Click`, `MouseUp`, `DblClick`, `MouseUp`. Clicks in a quick
  burst count in pairs, as in Windows: click, double, click, double. A list
  row is picked, and its `Click` raised, on the press.
- **Keys.** `KeyDown` (`KeyCode` is VB's key code, `vbKeyA` = 65 whatever
  the case), `KeyPress` for keys that type a character (`KeyAscii`: `a` is
  97, Enter 13), the control's `Change`, then `KeyUp` on release. Setting
  `KeyAscii` to 0 swallows the character; another value types that one
  instead. Setting `KeyCode` to 0 cancels a key that types nothing (an
  arrow, Delete) and skips the handlers after it. With the form's
  `KeyPreview` set, the form's handler runs before the control's for each.
- **Focus.** `LostFocus` of the control losing it, then `GotFocus` of the
  new one: on a click, on `SetFocus`, and on Tab / Shift-Tab, which move
  through the controls in `TabIndex` order (the order they were added until
  it is changed), skipping those with `TabStop` False, disabled or
  invisible ones. Labels, frames and timers take no focus.
- **Window.** `Activate` / `Deactivate` when the form's window becomes or
  stops being the active one; `Resize` and `Paint` when it opens and when
  it is resized (the program reads the new `Width` and `Height`), and
  `Paint` again each time the window is activated, which is how a window
  that was covered comes back to the front. Closing
  the window raises `QueryUnload(Cancel, UnloadMode)` with `UnloadMode` 0,
  then `Unload(Cancel)`; either can set `Cancel` to keep the window. The
  `Unload` statement raises the same pair with `UnloadMode` 1.
- **From the program's own changes.** Setting a property raises its event
  inside the statement, before the next line runs, as in VB: `Text` of a
  TextBox or ComboBox and a Label's `Caption` raise `Change`; `ListIndex`
  raises `Click`; a CheckBox's `Value` raises `Click`, as does setting an
  OptionButton to `True`; a PictureBox's or the form's size raises
  `Resize`. Setting a property to the value it has raises nothing.

`Click` on a ListBox or ComboBox fires after the row is picked, so
`ListIndex` and `Text` already show it.

### HttpRequest

`HttpRequest` is an invisible form component; the designer shows a small tray
icon. Configure `URL`, `Method` (`GET` or `POST`), `RequestText` and optional
`Headers`, then call `Send`. `Headers` is a string with one `Name: Value` pair
per line. Requests use HTTPS with certificate verification, a 30-second timeout,
and an 8 MiB response limit. POST sends UTF-8 text as `text/plain` unless
overridden with a `Content-Type` header. Requests default to the
`OxidizedBASIC/<version>` User-Agent; a `User-Agent` in `Headers` overrides it.

`Busy`, `StatusCode`, `ResponseText` and `ErrorDescription` are read-only.
`Complete` fires for any HTTP status, including 4xx/5xx; inspect `StatusCode`.
`Error(Description As String)` is for URL, TLS, connection, timeout, invalid
headers, body-limit or response-encoding failures. `Abort` (also `Cancel`) stops
the active request; it raises no event, and late results are ignored. Calling
`Send` while busy is an error. Results are applied and handlers run on the BASIC
interpreter thread; while a long-running BASIC handler is active, completion
waits until it returns or reaches `DoEvents`.

Only HTTPS GET and POST with UTF-8 text bodies are supported in this first
version. Binary bodies, streaming/progress events, or headless `oxbasic run`
integration are not supported yet.

Not raised: a ListBox's `ItemCheck` and `Change`. VB raises these only for
checkbox-style lists (`Style` 1), which aren't supported, so the event box
doesn't list them.

## Control arrays at run time

`Load Cmd(n)` adds element `n` to control array `Cmd`: a copy of its
lowest-numbered element as designed, hidden (`Visible = False`) until the
program shows it, with an empty text and selection. It raises the array's
events with its `Index`. `Unload Cmd(n)` removes it again. Loading an
element that exists raises 360, unloading one placed in the designer 362,
an element that doesn't exist 340; `Load` of something that isn't an array
343.

## Run-time errors

| Number | Meaning here |
|---|---|
| 5 | `SetFocus` on a disabled or invisible control (or one in a disabled or hidden container); `ZOrder` other than 0 or 1 |
| 53 | `LoadPicture` of a file that isn't there |
| 340 | Control-array element doesn't exist (`Cmd(9)`) |
| 343 | Not an array (`Label1(0)`, `Cmd.Caption` on an array, `Index` of a plain control, `Load Label1(1)`) |
| 360 | `Load` of an array element that is loaded already |
| 362 | `Unload` of an array element placed in the designer |
| 76 | `Path` of a DirListBox or FileListBox that isn't a folder |
| 380 | Invalid property value (size/colour/`Value`/`Min`/`Max`/`SmallChange`/`Style`/`Interval`/`TabIndex`/`MousePointer`/`SelStart`/`Shape`/`FillStyle` out of range, a `Container` that can't hold the control) |
| 381 | Invalid list index |
| 382 | Read-only property assigned (`ListBox.Text`; `MultiLine`, `ScrollBars` and `MultiSelect` at run time) |
| 424 | Unknown object |
| 438 | Control doesn't have that property or method |
| 450 | Wrong number of arguments |

## Not supported yet

Checkbox-style lists (`ListBox.Style` 1). `DragDrop` and `OLEDrag`. Animated
or `.cur` cursors (a `MouseIcon` is a still image). On a platform other than
macOS the waiting cursor and `MouseIcon` show the arrow and the pointing hand.
Shapes and Lines are drawn no further than the form's edge.

Menus are edited in the Menu Editor (Properties → Menu Editor…), which sets the
items, their shortcuts (modifier toggles and a key, F1–F12 included) and their
order. An **App Menu** button makes the selected top-level item an
application-menu item (About, Quit): it sits under the menu named after the app,
not on the bar. The IDE's own application menu has an About item.

`FileListBox.Pattern` raises `Change`, and `FileName` can be set to select a
file (error 53 when it isn't in the list). A double-click on a file raises
`DblClick`.

