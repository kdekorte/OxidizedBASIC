//! Shared GPUI drawing of the classic VB6 controls, used by the IDE's form
//! designer, the IDE's run window and the standalone `oxbasic gui` window,
//! so a control looks (and, at run time, behaves) the same everywhere:
//!
//! | Control | Looks like |
//! |---------|------------|
//! | `Label` | bare text — no border, no box |
//! | `CommandButton` | a push button with a centred caption |
//! | `TextBox` | a white single-line field |
//! | `Frame` | a group box: thin outline with the caption set into its top edge |
//! | `ListBox` | a white scrolling list, the selected item highlighted |
//! | `ComboBox` | a field with a ▾ button that drops a pick list (`Style` 0 and 2), or a field above an always-visible list (`Style` 1) |
//! | `PictureBox` | a plain bordered canvas |
//! | `Timer` | invisible at run time; a small ◷ icon in the designer |

use crate::{ControlKind, ControlSpec, FormSpec, DEFAULT_FONT_SIZE};
use gpui::{
    deferred, div, img, prelude::*, px, relative, rgb, AnyElement, Context, CursorStyle, Div,
    FontWeight, Keystroke, ObjectFit, SharedString, Stateful,
};

pub use crate::FORM_BACK;
const TEXT: u32 = 0x1D1D1F;
const DIM: u32 = 0x8E8E93;
const ACCENT: u32 = 0x007AFF;
const BUTTON_FACE: u32 = 0xF6F6F8;
const BUTTON_HOVER: u32 = 0xE8E8ED;
const BUTTON_ACTIVE: u32 = 0xDCEEFF;
const BUTTON_BORDER: u32 = 0xB4B4BA;
const FIELD_BORDER: u32 = 0x8E8E93;
const ROW_HOVER: u32 = 0xE8F1FD;
/// Height of one list row.
const ROW_H: f32 = 20.0;
/// Width of a combo box's ▾ button.
const ARROW_W: f32 = 20.0;

/// The interactive pieces of a control; a caller attaches its event
/// handlers to them through the `hook` of [`paint_control`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The whole control (a button, a text field, a label, a combo box...).
    Body,
    /// A combo box's text field (the part left of the ▾ button).
    Field,
    /// A combo box's ▾ button.
    Arrow,
    /// Row `i` of a list box, or of a Simple combo's list.
    ListItem(usize),
    /// Row `i` of a combo box's dropped-down list.
    DropItem(usize),
    /// Tab `i` in a TabControl's header strip.
    Tab(usize),
}

/// A control part hook: it gets the part, its element and the context, and
/// returns the element.
pub type HookFn<'a, V> = dyn FnMut(Part, Stateful<Div>, &mut Context<V>) -> Stateful<Div> + 'a;

/// What changes how a control is drawn.
#[derive(Clone, Debug, Default)]
pub struct ControlLook {
    /// Drawn in the designer: no hover effects, placeholders for empty lists.
    pub design: bool,
    /// Current text of a TextBox / ComboBox.
    pub text: String,
    /// Selected row of a ListBox / ComboBox.
    pub list_index: Option<usize>,
    /// A combo box's list is open.
    pub dropped: bool,
    /// The control has the keyboard focus.
    pub focused: bool,
    /// `Value` of a CheckBox (0, 1, 2) or OptionButton (0, 1).
    pub value: i32,
    /// The selected tab of a TabControl (`Tab`).
    pub tab: u8,
    /// Where the control is on the form (its `Left`/`Top` plus those of the
    /// containers around it); `None` is its own `Left`/`Top`.
    pub origin: Option<(f32, f32)>,
    /// The form's size, so a Shape or Line is drawn no further than the form.
    pub form_size: Option<(f32, f32)>,
    /// The caret and the other end of the selection in a text field, when
    /// it has the focus.
    pub caret: usize,
    pub anchor: Option<usize>,
    /// The rows a MultiSelect ListBox has selected.
    pub selected: Vec<usize>,
    /// `TopIndex` of a ListBox: the first row it shows.
    pub top_index: usize,
    /// What the program drew on a PictureBox.
    pub canvas: crate::canvas::Canvas,
    /// The folder a `Picture` file name is relative to.
    pub base_dir: Option<std::path::PathBuf>,
    /// Form-level inherited colors and font for controls still using defaults.
    pub form_back_color: Option<u32>,
    pub form_fore_color: Option<u32>,
    pub form_font: Option<crate::FontSpec>,
}

impl ControlLook {
    /// The designer's static view of a control.
    pub fn design(c: &ControlSpec) -> ControlLook {
        ControlLook {
            design: true,
            text: c.text().to_string(),
            value: c.value,
            tab: c.tab,
            ..Default::default()
        }
    }

    /// How a running control looks: its state, at `origin` on the form.
    pub fn running(state: &ControlState, origin: (f32, f32), focused: bool) -> ControlLook {
        ControlLook {
            design: false,
            text: state.text.clone(),
            list_index: state.list_index,
            dropped: state.dropped,
            focused,
            value: state.value,
            tab: state.tab,
            origin: Some(origin),
            form_size: None,
            caret: state.caret,
            anchor: state.anchor,
            selected: state.selected.clone(),
            top_index: state.top_index,
            canvas: state.canvas.clone(),
            base_dir: None,
            form_back_color: None,
            form_fore_color: None,
            form_font: None,
        }
    }
}

/// VB's `MousePointer` as a GPUI cursor (`None`: the control's usual one).
/// `vbHourglass` and `vbArrowHourglass` are macOS's waiting cursor, which
/// GPUI has no style for; [`crate::mac_cursor`] puts it behind
/// `CursorStyle::DragCopy`, and the arrow is shown where that isn't there.
pub fn cursor_for(pointer: i16) -> Option<CursorStyle> {
    Some(match pointer {
        1 => CursorStyle::Arrow,
        2 => CursorStyle::Crosshair,
        3 => CursorStyle::IBeam,
        // VB's size pointers: the four-way and each axis
        5 | 15 => CursorStyle::ClosedHand,
        6 => CursorStyle::ResizeUpRightDownLeft,
        7 => CursorStyle::ResizeUpDown,
        8 => CursorStyle::ResizeUpLeftDownRight,
        9 => CursorStyle::ResizeLeftRight,
        10 => CursorStyle::ResizeUp,
        11 | 13 => {
            if crate::mac_cursor::install_wait_cursor() {
                CursorStyle::DragCopy
            } else {
                CursorStyle::Arrow
            }
        }
        12 => CursorStyle::OperationNotAllowed,
        14 => CursorStyle::ContextualMenu,
        99 => CursorStyle::PointingHand,
        _ => return None,
    })
}

/// The text of a tooltip: a small yellow box (VB's ToolTipText).
pub struct Tip(pub SharedString);

impl Render for Tip {
    fn render(&mut self, _w: &mut gpui::Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .debug_selector(|| "tooltip".into())
            .px_1()
            .py(px(1.0))
            .bg(rgb(0xFFFFE1))
            .border_1()
            .border_color(rgb(0x646464))
            .text_size(px(12.0))
            .text_color(rgb(TEXT))
            .child(self.0.clone())
    }
}

pub use crate::host::ControlState;

/// The text a keystroke types, if any: the platform's `key_char` (so
/// shift-' types `"` and shift-9 `(`), never a control character.
pub fn typed_text(ks: &Keystroke) -> Option<String> {
    if ks.modifiers.platform || ks.modifiers.control {
        return None;
    }
    let s = match &ks.key_char {
        Some(s) => s.clone(),
        None if ks.key == "space" => " ".to_string(),
        None if ks.key.chars().count() == 1 => {
            if ks.modifiers.shift {
                ks.key.to_uppercase()
            } else {
                ks.key.clone()
            }
        }
        None => return None,
    };
    (!s.is_empty() && !s.chars().any(|c| c.is_control())).then_some(s)
}

/// Apply a keystroke to single-line text. Returns whether it changed.
pub fn edit_text(text: &mut String, ks: &Keystroke) -> bool {
    if ks.modifiers.platform || ks.modifiers.control {
        return false;
    }
    if ks.key == "backspace" {
        return text.pop().is_some();
    }
    match typed_text(ks) {
        Some(s) => {
            text.push_str(&s);
            true
        }
        None => false,
    }
}

/// The width of one tab caption in a TabControl's strip, in pixels: the
/// caption's characters at the strip's text size, plus padding. Drawing and
/// the click that picks a tab both use this, so they always agree.
pub const TAB_CHAR_W: f32 = 8.0;
pub const TAB_PAD: f32 = 16.0;
/// The height of a TabControl's tab strip, in pixels.
pub const TAB_STRIP_H: f32 = 24.0;

pub fn tab_width(caption: &str) -> f32 {
    caption.chars().count() as f32 * TAB_CHAR_W + TAB_PAD
}

/// The tab a press at `x` (relative to the control's left edge) lands on, or
/// `None` when it is past the last tab. `captions` are the tabs' captions in
/// order.
pub fn tab_at(captions: &[String], x: f32) -> Option<usize> {
    if x < 0.0 {
        return None;
    }
    let mut left = 0.0;
    for (i, c) in captions.iter().enumerate() {
        let right = left + tab_width(c);
        if x < right {
            return Some(i);
        }
        left = right;
    }
    None
}

pub fn z_order(form: &FormSpec) -> Vec<usize> {
    let mut out = Vec::with_capacity(form.controls.len());
    // the form's own controls, frames first, then each one's contents
    let mut roots: Vec<usize> = (0..form.controls.len())
        .filter(|&i| form.container_of(i).is_none())
        .collect();
    roots.sort_by_key(|&i| form.controls[i].kind != ControlKind::Frame);
    fn add(form: &FormSpec, i: usize, out: &mut Vec<usize>) {
        if out.contains(&i) {
            return; // a loop in a hand-edited file
        }
        out.push(i);
        for j in 0..form.controls.len() {
            if form.container_of(j) == Some(i) {
                add(form, j, out);
            }
        }
    }
    for i in roots {
        add(form, i, &mut out);
    }
    // anything not reached (a container loop) still gets drawn
    for i in 0..form.controls.len() {
        if !out.contains(&i) {
            out.push(i);
        }
    }
    out
}

fn caret() -> Div {
    div().flex_none().w(px(1.5)).h(px(14.0)).bg(rgb(ACCENT))
}

/// A text field showing `text`: one line, or wrapped lines for a
/// MultiLine TextBox (scrolling when it has `ScrollBars`). With the focus
/// it shows the caret, and the selection (`SelStart`/`SelLength`) tinted.
fn text_field(base: Stateful<Div>, c: &ControlSpec, look: &ControlLook) -> Stateful<Div> {
    let multi = c.multi_line && c.kind == ControlKind::TextBox;
    let mut field = base
        .px_1()
        .bg(rgb(0xFFFFFF))
        .border_1()
        .border_color(rgb(if look.focused { ACCENT } else { FIELD_BORDER }));
    field = if multi {
        // ScrollBars: 1 horizontal (no wrapping), 2 vertical, 3 both
        let field = field.flex().flex_col().items_start();
        match c.scroll_bars {
            1 => field.overflow_x_scroll().whitespace_nowrap(),
            2 => field.overflow_y_scroll().whitespace_normal(),
            3 => field.overflow_scroll().whitespace_nowrap(),
            _ => field.overflow_hidden().whitespace_normal(),
        }
    } else {
        field
            .flex()
            .items_center()
            .overflow_hidden()
            .whitespace_nowrap()
    };
    if !look.focused || look.design {
        return if multi {
            field.children(look.text.split('\n').map(|l| {
                div()
                    .min_h(px(16.0))
                    .child(SharedString::from(l.to_string()))
            }))
        } else {
            field.child(SharedString::from(look.text.clone()))
        };
    }
    // the text in three runs around the caret: before the selection, the
    // selection (tinted), after it; the caret at its end
    let chars: Vec<char> = look.text.chars().collect();
    let caret = look.caret.min(chars.len());
    let (from, to) = match look.anchor.map(|a| a.min(chars.len())) {
        Some(a) if a != caret => (a.min(caret), a.max(caret)),
        _ => (caret, caret),
    };
    if multi {
        // one row per line, the caret and tint on the rows they fall in
        let mut rows = Vec::new();
        let mut start = 0;
        for line in look.text.split('\n') {
            let end = start + line.chars().count();
            rows.push(text_row(&chars, start, end, from, to, caret));
            start = end + 1;
        }
        return field.children(rows);
    }
    field.child(text_row(&chars, 0, chars.len(), from, to, caret))
}

/// Characters `start..end` of `chars` as one row: the part in `from..to`
/// tinted as selected, and the caret where it is in the row.
fn text_row(chars: &[char], start: usize, end: usize, from: usize, to: usize, at: usize) -> Div {
    let piece = |a: usize, b: usize| -> String { chars[a..b].iter().collect() };
    let (sel_a, sel_b) = (from.clamp(start, end), to.clamp(start, end));
    let mut row = div()
        .flex()
        .items_center()
        .min_h(px(16.0))
        .whitespace_nowrap();
    let before = piece(start, sel_a);
    let sel = piece(sel_a, sel_b);
    let after = piece(sel_b, end);
    let caret_here = at >= start && at <= end;
    // the caret sits at the selection's start or its end (or alone)
    let caret_at_start = caret_here && at == sel_a && sel_a != sel_b;
    row = row.child(SharedString::from(before));
    if caret_at_start {
        row = row.child(caret());
    }
    if !sel.is_empty() {
        row = row.child(div().bg(rgb(0xB4D7FF)).child(SharedString::from(sel)));
    }
    if caret_here && !caret_at_start {
        row = row.child(caret());
    }
    row.child(SharedString::from(after))
}

/// A list's rows: `items`, the selected one highlighted, each wired by
/// `hook` as `part(i)`. Scrolls vertically when it overflows.
fn list_rows<V: 'static>(
    id: SharedString,
    c: &ControlSpec,
    look: &ControlLook,
    part: fn(usize) -> Part,
    hook: &mut HookFn<'_, V>,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    // where a ListBox's rows start (`TopIndex`), and how they flow: one
    // column scrolling down, or `Columns` columns filled downwards then
    // across with a horizontal scrollbar, as in VB
    let start = if c.kind == ControlKind::ListBox {
        look.top_index
    } else {
        0
    };
    let columns = if c.kind == ControlKind::ListBox && c.columns > 1 {
        c.columns as usize
    } else {
        1
    };
    let mut list = if columns > 1 {
        div().id(id.clone()).flex().flex_row().overflow_x_scroll()
    } else {
        div().id(id.clone()).flex().flex_col().overflow_y_scroll()
    };
    if c.items.is_empty() && look.design {
        // VB's designer shows the control's name in an empty list.
        list = list.child(
            div()
                .px_1()
                .h(px(ROW_H))
                .flex()
                .items_center()
                .child(SharedString::from(c.name.clone())),
        );
    }
    // one row of the list, `i` its index among all the items
    let mut row_el = |i: usize, item: &str, hook: &mut HookFn<'_, V>| {
        // a MultiSelect list shows every selected row; the others the one
        let selected = if c.multi_select != 0 {
            look.selected.contains(&i)
        } else {
            look.list_index == Some(i)
        };
        let mut row = div()
            .id((id.clone(), i))
            .debug_selector(|| format!("{}-item-{}", c.name, i))
            .flex_none()
            .h(px(ROW_H))
            .px_1()
            .flex()
            .items_center()
            .whitespace_nowrap()
            .overflow_hidden()
            .child(SharedString::from(item.to_string()));
        if selected {
            row = row.bg(rgb(ACCENT)).text_color(rgb(0xFFFFFF));
        } else if !look.design {
            row = row.hover(|s| s.bg(rgb(ROW_HOVER)));
        }
        // the focused row of a MultiSelect list has a dotted box, as in VB
        if c.multi_select != 0 && look.focused && look.list_index == Some(i) {
            row = row.border_1().border_dashed().border_color(rgb(TEXT));
        }
        hook(part(i), row, cx)
    };
    let shown = c.items.len().saturating_sub(start);
    if columns > 1 {
        // the rows fill a column, then the next
        let per = shown.div_ceil(columns).max(1);
        for col in 0..columns {
            let mut column = div().flex().flex_col().flex_none();
            for (i, item) in c.items.iter().enumerate().skip(start + col * per).take(per) {
                column = column.child(row_el(i, item, hook));
            }
            list = list.child(column);
        }
    } else {
        for (i, item) in c.items.iter().enumerate().skip(start) {
            list = list.child(row_el(i, item, hook));
        }
    }
    list
}

/// The shapes a program drew on a PictureBox, a Frame, an Image or the form,
/// as an overlay div covering its parent. `name` keys the debug selector.
pub fn canvas_overlay(name: &str, canvas: &crate::canvas::Canvas) -> Div {
    div()
        .debug_selector(move || format!("{}-canvas", name))
        .absolute()
        .left_0()
        .top_0()
        .size_full()
        .child(draw_canvas(canvas))
}

/// What a program drew on the form itself, painted over its background and
/// picture, under its controls.
pub fn form_canvas_layer(canvas: &crate::canvas::Canvas) -> Div {
    canvas_overlay("form", canvas)
}

/// The shapes a program drew on a PictureBox, painted over its background
/// and picture: lines and ellipses as stroked paths, boxes and dots as
/// quads. Coordinates are the picture box's own pixels, so the canvas is as
/// big as the control and sits at its top-left corner.
fn draw_canvas(canvas: &crate::canvas::Canvas) -> gpui::Canvas<()> {
    use crate::canvas::{ellipse_points, Shape};
    let shapes = canvas.shapes.clone();
    let raster = canvas.raster.clone();
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            // the pixels `PSet` set, as one image under the shapes
            paint_raster(&raster, bounds.origin, window);
            let origin = bounds.origin;
            let pt = |p: (f32, f32)| gpui::point(origin.x + px(p.0), origin.y + px(p.1));
            // Strokes of one colour and width, in order, share one path: GPUI
            // paints a path per call, so a canvas of many lines makes far
            // fewer calls. A stroke in another colour or width, a dashed one,
            // or a filled box ends the batch so the order holds.
            let mut batch: Option<(u32, f32, gpui::PathBuilder)> = None;
            let flush =
                |window: &mut gpui::Window, batch: &mut Option<(u32, f32, gpui::PathBuilder)>| {
                    if let Some((color, _, path)) = batch.take() {
                        if let Ok(path) = path.build() {
                            window.paint_path(path, rgb(color));
                        }
                    }
                };
            // One polyline stroked as the shape's pen has it: `DrawWidth`
            // wide and, for `DrawStyle` 1..=4, dashed. Style 5 draws
            // nothing; 0 and 6 are solid.
            let stroke = |window: &mut gpui::Window,
                          batch: &mut Option<(u32, f32, gpui::PathBuilder)>,
                          pts: &[(f32, f32)],
                          color: u32,
                          width: f32,
                          style: u8| {
                if style == 5 || pts.is_empty() {
                    return;
                }
                if style > 0 && style < 5 {
                    flush(window, batch);
                    for seg in dashed(pts, style, width) {
                        let mut path = gpui::PathBuilder::stroke(px(width));
                        path.move_to(pt(seg[0]));
                        for p in &seg[1..] {
                            path.line_to(pt(*p));
                        }
                        if let Ok(path) = path.build() {
                            window.paint_path(path, rgb(color));
                        }
                    }
                    return;
                }
                if batch
                    .as_ref()
                    .is_some_and(|(c, w, _)| *c != color || *w != width)
                {
                    flush(window, batch);
                }
                let (_, _, path) = batch
                    .get_or_insert_with(|| (color, width, gpui::PathBuilder::stroke(px(width))));
                let mut it = pts.iter();
                if let Some(first) = it.next() {
                    path.move_to(pt(*first));
                    for p in it {
                        path.line_to(pt(*p));
                    }
                }
            };
            for shape in &shapes {
                match shape {
                    Shape::Line {
                        from,
                        to,
                        color,
                        width,
                        style,
                    } => stroke(window, &mut batch, &[*from, *to], *color, *width, *style),
                    Shape::Rect {
                        from,
                        to,
                        color,
                        filled,
                        fill_color,
                        fill_style,
                        rounded,
                        width,
                        style,
                    } => {
                        let (x0, x1) = (from.0.min(to.0), from.0.max(to.0));
                        let (y0, y1) = (from.1.min(to.1), from.1.max(to.1));
                        let fill = fill_color.unwrap_or(*color);
                        let ring = rounded_rect_points((x0, y0), (x1, y1), *rounded);
                        if *filled {
                            flush(window, &mut batch);
                            let mut path = gpui::PathBuilder::fill();
                            path.move_to(pt(ring[0]));
                            for p in &ring[1..] {
                                path.line_to(pt(*p));
                            }
                            path.close();
                            if let Ok(path) = path.build() {
                                window.paint_path(path, rgb(fill));
                            }
                        } else if *fill_style != 1 && *fill_style <= 7 {
                            flush(window, &mut batch);
                            for (a, b) in hatch_lines((x0, y0), (x1, y1), *fill_style) {
                                let mut path = gpui::PathBuilder::stroke(px(1.0));
                                path.move_to(pt(a));
                                path.line_to(pt(b));
                                if let Ok(path) = path.build() {
                                    window.paint_path(path, rgb(fill));
                                }
                            }
                        }
                        stroke(window, &mut batch, &ring, *color, *width, *style);
                    }
                    Shape::Ellipse {
                        center,
                        radius,
                        aspect,
                        color,
                        filled,
                        fill_color,
                        fill_style,
                        arc,
                        spokes,
                        width,
                        style,
                    } => {
                        let pts = ellipse_points(*center, *radius, *aspect, *arc, *spokes);
                        let fill = fill_color.unwrap_or(*color);
                        if *filled && pts.len() >= 3 {
                            flush(window, &mut batch);
                            let mut path = gpui::PathBuilder::fill();
                            path.move_to(pt(pts[0]));
                            for p in &pts[1..] {
                                path.line_to(pt(*p));
                            }
                            path.close();
                            if let Ok(path) = path.build() {
                                window.paint_path(path, rgb(fill));
                            }
                        } else if !*filled && *fill_style != 1 {
                            flush(window, &mut batch);
                            let (rx, ry) = if *aspect <= 1.0 {
                                (*radius, *radius * *aspect)
                            } else {
                                (*radius / *aspect, *radius)
                            };
                            let bounds = (
                                (center.0 - rx, center.1 - ry),
                                (center.0 + rx, center.1 + ry),
                            );
                            for (a, b) in hatch_lines(bounds.0, bounds.1, *fill_style) {
                                if let Some((a, b)) = clip_line_to_ellipse(a, b, *center, rx, ry) {
                                    let mut path = gpui::PathBuilder::stroke(px(1.0));
                                    path.move_to(pt(a));
                                    path.line_to(pt(b));
                                    if let Ok(path) = path.build() {
                                        window.paint_path(path, rgb(fill));
                                    }
                                }
                            }
                        }
                        stroke(window, &mut batch, &pts, *color, *width, *style);
                    }
                    Shape::Text {
                        at,
                        text,
                        color,
                        size,
                    } => {
                        flush(window, &mut batch);
                        // shaped and painted with the window's text system,
                        // like any other text the window shows
                        let runs = [gpui::TextRun {
                            len: text.len(),
                            font: gpui::font(".SystemUIFont"),
                            color: rgb(*color).into(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        }];
                        let line = window.text_system().shape_line(
                            SharedString::from(text.clone()),
                            px(*size),
                            &runs,
                            None,
                        );
                        let _ = line.paint(
                            pt(*at),
                            px(*size * 1.3),
                            gpui::TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                }
            }
            flush(window, &mut batch);
        },
    )
    .absolute()
    .left_0()
    .top_0()
    .size_full()
}

/// A polyline broken into the runs a `DrawStyle` 1..=4 pen draws: dash,
/// dot, dash-dot and dash-dot-dot, in pen-widths (the gaps and dots scale
/// with the pen, as GDI's do). The whole line is one run for the solid
/// styles, which this is never called for.
fn dashed(pts: &[(f32, f32)], style: u8, width: f32) -> Vec<Vec<(f32, f32)>> {
    // (on, off) pairs, in units of the pen's width
    let pattern: &[f32] = match style {
        1 => &[4.0, 4.0],
        2 => &[1.0, 3.0],
        3 => &[4.0, 4.0, 1.0, 3.0],
        _ => &[4.0, 4.0, 1.0, 3.0, 1.0, 3.0],
    };
    let unit = width.max(1.0);
    let mut runs = Vec::new();
    let mut run = Vec::new();
    let (mut p, mut q) = (0usize, 0usize); // point index, pattern index
    let mut left = pattern[0] * unit; // distance left of this pattern step
    let mut on = true;
    while p + 1 < pts.len() {
        let (ax, ay) = pts[p];
        let (bx, by) = pts[p + 1];
        let seg = ((bx - ax).powi(2) + (by - ay).powi(2)).sqrt();
        if seg == 0.0 {
            p += 1;
            continue;
        }
        let (dx, dy) = ((bx - ax) / seg, (by - ay) / seg);
        let mut walked = 0.0;
        while walked < seg - 1e-6 {
            let step = (seg - walked).min(left);
            if on {
                if run.is_empty() {
                    run.push((ax + dx * walked, ay + dy * walked));
                }
                run.push((ax + dx * (walked + step), ay + dy * (walked + step)));
            } else if !run.is_empty() {
                runs.push(std::mem::take(&mut run));
            }
            walked += step;
            left -= step;
            if left <= 1e-6 {
                q = (q + 1) % pattern.len();
                left = pattern[q] * unit;
                on = !on;
            }
        }
        p += 1;
    }
    if !run.is_empty() {
        runs.push(run);
    }
    runs
}

/// Polygonal outline for a rectangle with VB-style rounded corners.
fn rounded_rect_points(from: (f32, f32), to: (f32, f32), radius: f32) -> Vec<(f32, f32)> {
    let (x0, y0) = from;
    let (x1, y1) = to;
    let r = radius.max(0.0).min((x1 - x0).min(y1 - y0) / 2.0);
    if r == 0.0 {
        return vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)];
    }
    let mut points = Vec::with_capacity(20);
    for (cx, cy, start) in [
        (x1 - r, y0 + r, -std::f32::consts::FRAC_PI_2),
        (x1 - r, y1 - r, 0.0),
        (x0 + r, y1 - r, std::f32::consts::FRAC_PI_2),
        (x0 + r, y0 + r, std::f32::consts::PI),
    ] {
        for step in 0..=4 {
            let angle = start + std::f32::consts::FRAC_PI_2 * step as f32 / 4.0;
            points.push((cx + r * angle.cos(), cy + r * angle.sin()));
        }
    }
    points
}

/// Hatch segments clipped to the rectangular interior. Styles follow VB's
/// FillStyle values 2 through 7; style 0 is solid and 1 is transparent.
fn hatch_lines(from: (f32, f32), to: (f32, f32), style: u8) -> Vec<((f32, f32), (f32, f32))> {
    let (x0, y0) = from;
    let (x1, y1) = to;
    let mut lines = Vec::new();
    if matches!(style, 2 | 6) {
        let mut y = y0 + 3.0;
        while y < y1 {
            lines.push(((x0, y), (x1, y)));
            y += 6.0;
        }
    }
    if matches!(style, 3 | 6) {
        let mut x = x0 + 3.0;
        while x < x1 {
            lines.push(((x, y0), (x, y1)));
            x += 6.0;
        }
    }
    if matches!(style, 4 | 7) {
        lines.extend(diagonal_hatches((x0, y0), (x1, y1), true));
    }
    if matches!(style, 5 | 7) {
        lines.extend(diagonal_hatches((x0, y0), (x1, y1), false));
    }
    lines
}

/// Diagonal hatch segments: `upward` rises from bottom-left to top-right;
/// otherwise it falls from top-left to bottom-right. Style 7 combines both.
/// Each line is clipped by collecting all four edge intersections, removing
/// corner duplicates, and taking the farthest pair (the line's full chord).
fn diagonal_hatches(
    from: (f32, f32),
    to: (f32, f32),
    upward: bool,
) -> Vec<((f32, f32), (f32, f32))> {
    let (x0, y0) = from;
    let (x1, y1) = to;
    let width = x1 - x0;
    let height = y1 - y0;
    if width <= 0.0 || height <= 0.0 {
        return Vec::new();
    }

    // For the rising slash, x + y is constant. For the falling backslash,
    // y - x is constant. Start offsets at the surface's top-left so both
    // families have the same regular spacing regardless of absolute origin.
    let (start, end, base) = if upward {
        (0.0, width + height, x0 + y0)
    } else {
        (-width, height, y0 - x0)
    };
    let mut lines = Vec::new();
    let mut offset = start;
    while offset <= end + 1e-4 {
        let constant = base + offset;
        let mut points = Vec::with_capacity(4);
        let mut add = |point: (f32, f32)| {
            if !points
                .iter()
                .any(|p: &(f32, f32)| (p.0 - point.0).abs() < 1e-4 && (p.1 - point.1).abs() < 1e-4)
            {
                points.push(point);
            }
        };

        for x in [x0, x1] {
            let y = if upward { constant - x } else { x + constant };
            if y >= y0 - 1e-4 && y <= y1 + 1e-4 {
                add((x, y.clamp(y0, y1)));
            }
        }
        for y in [y0, y1] {
            let x = if upward { constant - y } else { y - constant };
            if x >= x0 - 1e-4 && x <= x1 + 1e-4 {
                add((x.clamp(x0, x1), y));
            }
        }

        let mut farthest = None;
        let mut farthest_distance = 0.0;
        for a in 0..points.len() {
            for b in a + 1..points.len() {
                let dx = points[a].0 - points[b].0;
                let dy = points[a].1 - points[b].1;
                let distance = dx * dx + dy * dy;
                if distance > farthest_distance {
                    farthest_distance = distance;
                    farthest = Some((points[a], points[b]));
                }
            }
        }
        if let Some((a, b)) = farthest {
            if farthest_distance > 1e-4 {
                lines.push((a, b));
            }
        }
        offset += 6.0;
    }
    lines
}

/// Restrict a hatch segment to an ellipse, returning its interior endpoints.
fn clip_line_to_ellipse(
    from: (f32, f32),
    to: (f32, f32),
    center: (f32, f32),
    rx: f32,
    ry: f32,
) -> Option<((f32, f32), (f32, f32))> {
    if rx <= 0.0 || ry <= 0.0 {
        return None;
    }
    let (x0, y0) = ((from.0 - center.0) / rx, (from.1 - center.1) / ry);
    let (dx, dy) = ((to.0 - from.0) / rx, (to.1 - from.1) / ry);
    let a = dx * dx + dy * dy;
    let b = 2.0 * (x0 * dx + y0 * dy);
    let c = x0 * x0 + y0 * y0 - 1.0;
    let disc = b * b - 4.0 * a * c;
    if a == 0.0 || disc < 0.0 {
        return None;
    }
    let root = disc.sqrt();
    let lo = ((-b - root) / (2.0 * a)).max(0.0);
    let hi = ((-b + root) / (2.0 * a)).min(1.0);
    (lo <= hi).then(|| {
        (
            (from.0 + (to.0 - from.0) * lo, from.1 + (to.1 - from.1) * lo),
            (from.0 + (to.0 - from.0) * hi, from.1 + (to.1 - from.1) * hi),
        )
    })
}

thread_local! {
    /// The image built for each PSet bitmap (by its id): its `rev` and the
    /// GPUI image. Rebuilt only when the bitmap changed, and the old one
    /// dropped from the window's atlas.
    static RASTER_IMAGES: std::cell::RefCell<std::collections::HashMap<u64, (u64, std::sync::Arc<gpui::RenderImage>)>> =
        Default::default();
}

/// Paint the pixels `PSet` set at `origin`, one pixel to a logical pixel.
fn paint_raster(
    raster: &crate::canvas::Raster,
    origin: gpui::Point<gpui::Pixels>,
    window: &mut gpui::Window,
) {
    if raster.id == 0 || raster.width == 0 || raster.height == 0 {
        return;
    }
    let image = RASTER_IMAGES.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some((rev, img)) = cache.get(&raster.id) {
            if *rev == raster.rev {
                return Some(img.clone());
            }
        }
        // GPUI wants BGRA bytes; an unset pixel stays transparent
        let mut bytes = Vec::with_capacity(raster.pixels.len() * 4);
        for p in raster.pixels.iter() {
            if *p == 0 {
                bytes.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                bytes.extend_from_slice(&[*p as u8, (*p >> 8) as u8, (*p >> 16) as u8, 255]);
            }
        }
        let buffer = image::RgbaImage::from_raw(raster.width as u32, raster.height as u32, bytes)?;
        let img = std::sync::Arc::new(gpui::RenderImage::new(smallvec::SmallVec::from_elem(
            image::Frame::new(buffer),
            1,
        )));
        if let Some((_, old)) = cache.insert(raster.id, (raster.rev, img.clone())) {
            let _ = window.drop_image(old);
        }
        Some(img)
    });
    if let Some(img) = image {
        let size = gpui::size(px(raster.width as f32), px(raster.height as f32));
        let bounds = gpui::Bounds::new(origin, size);
        let _ = window.paint_image(bounds, bounds, gpui::Corners::default(), img, 0, false);
    }
}

/// Draw control `c` as VB6 shows it, at its form position. `hook` attaches
/// the caller's event handlers (and debug selectors) to each [`Part`]; the
/// designer and the run windows differ only in their hooks.
pub fn paint_control<V: 'static>(
    c: &ControlSpec,
    look: &ControlLook,
    hook: &mut HookFn<'_, V>,
    cx: &mut Context<V>,
) -> AnyElement {
    let id = SharedString::from(match c.index {
        Some(n) => format!("control-{}-{}", c.name, n),
        None => format!("control-{}", c.name),
    });
    let (w, h) = if c.kind == ControlKind::Timer {
        (28.0, 28.0)
    } else {
        (c.rect.width.max(4.0), c.rect.height.max(4.0))
    };
    let (left, top) = look.origin.unwrap_or((c.rect.left, c.rect.top));
    let font = if c.font == crate::FontSpec::default() && look.form_font.is_some() {
        look.form_font.as_ref().unwrap_or(&c.font)
    } else {
        &c.font
    };
    let mut base = div()
        .id(id.clone())
        .absolute()
        .left(px(left))
        .top(px(top))
        .w(px(w))
        .h(px(h))
        .text_color(rgb(if !c.enabled {
            DIM
        } else if c.fore_color.is_none() {
            look.form_fore_color.unwrap_or(TEXT)
        } else {
            c.fore_color.unwrap_or(TEXT)
        }));
    // `MousePointer` and `ToolTipText` at run time
    if !look.design {
        if c.mouse_pointer == 99 && !c.mouse_icon.is_empty() {
            // a custom pointer (`MouseIcon`): shown through the style GPUI
            // hands to macOS as DragLink, with the icon set as the pointer
            // enters (and cleared as it leaves)
            let icon = match &look.base_dir {
                Some(dir) => dir.join(&c.mouse_icon),
                None => std::path::PathBuf::from(&c.mouse_icon),
            };
            if crate::mac_cursor::icon_cursor_usable(&icon) {
                base = base.cursor(CursorStyle::DragLink);
            } else {
                base = base.cursor(CursorStyle::PointingHand);
            }
            // the icon is the pointer only while this control is under it
            base = base.on_hover(move |hovered, _w, _cx| {
                crate::mac_cursor::set_icon_cursor(hovered.then_some(icon.as_path()));
            });
        } else if let Some(cursor) = cursor_for(c.mouse_pointer) {
            base = base.cursor(cursor);
        }
        if !c.tool_tip.is_empty() {
            let tip = SharedString::from(c.tool_tip.clone());
            base = base.tooltip(move |_w, cx| cx.new(|_| Tip(tip.clone())).into());
        }
    }
    // `Font`: points to pixels at 96 dpi (VB's 8.25 pt MS Sans Serif is
    // 11 px); an unset size keeps the size controls are drawn at
    if c.kind.has_font() {
        if font.size != DEFAULT_FONT_SIZE && font.size > 0.0 {
            base = base.text_size(px(font.size * 96.0 / 72.0));
        }
        if !font.name.is_empty() {
            base = base.font_family(SharedString::from(font.name.clone()));
        }
        if font.bold {
            base = base.font_weight(FontWeight::BOLD);
        }
        if font.italic {
            base = base.italic();
        }
        if font.underline {
            base = base.underline();
        }
        if font.strikethrough {
            base = base.line_through();
        }
    }
    // `BackColor`, where the control has a background of its own.
    let back = |usual: u32| rgb(c.color.unwrap_or(usual));
    let el = match c.kind {
        // VB6 Label: BorderStyle 0 (None), so it is just text — on the
        // form's background unless it has a BackColor.
        ControlKind::Label => {
            let mut body = base
                .overflow_hidden()
                .child(SharedString::from(c.caption.clone()));
            if let Some(bg) = c.color {
                body = body.bg(rgb(bg));
            }
            hook(Part::Body, body, cx)
        }
        ControlKind::CommandButton => {
            let mut body = base
                .flex()
                .items_center()
                .justify_center()
                .px_1()
                .overflow_hidden()
                .whitespace_nowrap()
                .rounded_md()
                .bg(back(BUTTON_FACE))
                .border_1()
                .border_color(rgb(BUTTON_BORDER))
                .child(SharedString::from(c.caption.clone()));
            if !look.design && c.enabled {
                body = body
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(BUTTON_HOVER)))
                    .active(|s| s.bg(rgb(BUTTON_ACTIVE)));
            }
            if look.focused {
                body = body.border_color(rgb(ACCENT));
            }
            hook(Part::Body, body, cx)
        }
        ControlKind::TextBox => hook(Part::Body, text_field(base, c, look).bg(back(0xFFFFFF)), cx),
        // DataGrid: the visible cells, the current one framed, and scrollbars
        ControlKind::DataGrid => hook(Part::Body, crate::grid_paint::paint_grid(base, c, look), cx),
        // VB's TabControl: a strip of tabs across the top, the selected one
        // raised; the page below is the control's body (its controls draw on it)
        ControlKind::TabControl => {
            const STRIP: f32 = TAB_STRIP_H;
            let mut strip = div()
                .absolute()
                .left_0()
                .top_0()
                .right_0()
                .h(px(STRIP))
                .flex();
            for (i, caption) in c.tabs.iter().enumerate() {
                let selected = i as u8 == look.tab;
                // each header is its own hit target, so sibling controls
                // contained by the TabControl cannot intercept tab clicks
                let mut tab = div()
                    .id((id.clone(), i))
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(tab_width(caption)))
                    .whitespace_nowrap()
                    .border_1()
                    .border_color(rgb(BUTTON_BORDER))
                    .rounded_t_md()
                    .child(SharedString::from(caption.clone()));
                if selected {
                    tab = tab
                        .h(px(STRIP + 2.))
                        .bg(rgb(FORM_BACK))
                        .text_color(rgb(TEXT))
                        .font_weight(FontWeight::BOLD)
                        .border_b_0();
                } else {
                    tab = tab
                        .h(px(STRIP - 4.))
                        .mt(px(4.))
                        .bg(rgb(BUTTON_FACE))
                        .text_color(rgb(0x6E6E73));
                }
                strip = strip.child(hook(Part::Tab(i), tab, cx));
            }
            let page = div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(STRIP))
                .bottom_0()
                .border_1()
                .border_color(rgb(BUTTON_BORDER))
                .bg(rgb(FORM_BACK));
            // the strip is painted after the page so the selected tab can
            // reach over the page's top border and open into it
            hook(Part::Body, base.child(page).child(strip), cx)
        }
        // VB6 Frame: a group box. The caption interrupts the top border.
        ControlKind::Frame => {
            let outline = div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(8.0))
                .bottom_0()
                .border_1()
                .border_color(rgb(BUTTON_BORDER))
                .rounded_sm();
            let mut body = base.child(outline);
            if !c.caption.is_empty() {
                body = body.child(
                    div()
                        .absolute()
                        .left(px(8.0))
                        .top_0()
                        .px_1()
                        .h(px(16.0))
                        .flex()
                        .items_center()
                        .bg(rgb(FORM_BACK))
                        .whitespace_nowrap()
                        .child(SharedString::from(c.caption.clone())),
                );
            }
            // what the program drew on it
            if !look.design && (!look.canvas.shapes.is_empty() || look.canvas.raster.id != 0) {
                body = body.child(canvas_overlay(&c.name, &look.canvas));
            }
            hook(Part::Body, body, cx)
        }
        // VB's Image: just the picture, no border; Stretch scales it to the
        // control, otherwise it is drawn at its own size
        ControlKind::Image => {
            let mut body = base.overflow_hidden();
            if !c.picture.is_empty() {
                let path = match &look.base_dir {
                    Some(dir) => dir.join(&c.picture),
                    None => std::path::PathBuf::from(&c.picture),
                };
                let fit = if c.stretch {
                    ObjectFit::Fill
                } else {
                    ObjectFit::None
                };
                let mut pic = img(path)
                    .debug_selector(|| format!("{}-picture", c.name))
                    .absolute()
                    .left_0()
                    .top_0()
                    .object_fit(fit);
                if c.stretch {
                    pic = pic.size_full();
                }
                body = body.child(pic);
            }
            // what the program drew over it
            if !look.design && (!look.canvas.shapes.is_empty() || look.canvas.raster.id != 0) {
                body = body.child(canvas_overlay(&c.name, &look.canvas));
            }
            hook(Part::Body, body, cx)
        }
        ControlKind::ListBox
        | ControlKind::VolumeListBox
        | ControlKind::DirListBox
        | ControlKind::FileListBox => {
            let rows = list_rows(
                SharedString::from(format!("{}-list", c.name)),
                c,
                look,
                Part::ListItem,
                hook,
                cx,
            )
            .size_full();
            let body = base
                .bg(back(0xFFFFFF))
                .border_1()
                .border_color(rgb(if look.focused { ACCENT } else { FIELD_BORDER }))
                .overflow_hidden()
                .child(rows);
            hook(Part::Body, body, cx)
        }
        ControlKind::ComboBox => paint_combo(c, look, base, hook, cx),
        ControlKind::PictureBox => {
            let mut body = base
                .bg(back(0xFFFFFF))
                .border_1()
                .border_color(rgb(FIELD_BORDER))
                .overflow_hidden();
            // `Picture`: the image, at its own size from the top-left corner
            // as VB draws it (AutoSize off)
            if !c.picture.is_empty() {
                let path = match &look.base_dir {
                    Some(dir) => dir.join(&c.picture),
                    None => std::path::PathBuf::from(&c.picture),
                };
                body = body.child(
                    img(path)
                        .debug_selector(|| format!("{}-picture", c.name))
                        .absolute()
                        .left_0()
                        .top_0()
                        .object_fit(ObjectFit::None),
                );
            }
            // what the program drew over it
            if !look.design && (!look.canvas.shapes.is_empty() || look.canvas.raster.id != 0) {
                body = body.child(canvas_overlay(&c.name, &look.canvas));
            }
            hook(Part::Body, body, cx)
        }
        // VB6 CheckBox / OptionButton: a box (☑) or circle (◉) and the
        // caption beside it; `Value` decides the mark.
        ControlKind::CheckBox | ControlKind::OptionButton => {
            let radio = c.kind == ControlKind::OptionButton;
            let mark = match (radio, look.value) {
                (true, 0) => "",
                (true, _) => "●",
                (false, 1) => "✓",
                (false, 2) => "■",
                (false, _) => "",
            };
            let indicator = div()
                .flex_none()
                .size(px(14.0))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(10.0))
                .bg(rgb(0xFFFFFF))
                .border_1()
                .border_color(rgb(if look.focused { ACCENT } else { FIELD_BORDER }))
                .text_color(rgb(if c.kind == ControlKind::CheckBox && look.value == 2 {
                    DIM
                } else {
                    ACCENT
                }))
                .when(radio, |s| s.rounded_full())
                .when(!radio, |s| s.rounded_sm())
                .child(mark);
            let mut body = base
                .flex()
                .items_center()
                .gap_1()
                .overflow_hidden()
                .whitespace_nowrap()
                .child(indicator)
                .child(SharedString::from(c.caption.clone()));
            if let Some(bg) = c.color {
                body = body.bg(rgb(bg));
            }
            if !look.design && c.enabled {
                body = body.cursor_pointer();
            }
            hook(Part::Body, body, cx)
        }
        // VB's scrollbars: a track with a thumb at `Value` within
        // `Min`..`Max`. The thumb's position is the spec's value here; the
        // live window moves it as the program sets `Value`.
        ControlKind::HScrollBar | ControlKind::VScrollBar => {
            let horizontal = c.kind == ControlKind::HScrollBar;
            let span = (c.scroll_max - c.scroll_min).max(1) as f32;
            // the running window's live Value (look.value), or the spec's in the designer
            let value = if look.design { c.value } else { look.value };
            let frac = ((value - c.scroll_min) as f32 / span).clamp(0.0, 1.0);
            let track = base
                .overflow_hidden()
                .bg(rgb(BUTTON_FACE))
                .border_1()
                .border_color(rgb(BUTTON_BORDER));
            let thumb = div().absolute().bg(rgb(BUTTON_BORDER)).rounded_sm();
            let thumb = if horizontal {
                thumb.top_0().bottom_0().w(px(12.0)).left(relative(frac))
            } else {
                thumb.left_0().right_0().h(px(12.0)).top(relative(frac))
            };
            hook(Part::Body, track.child(thumb), cx)
        }
        // VB's Slider: a track with a thumb at Value, horizontal or vertical
        // by its Orientation (0 horizontal, 1 vertical)
        ControlKind::Slider => {
            let horizontal = c.orientation == 0;
            let span = (c.scroll_max - c.scroll_min).max(1) as f32;
            let value = if look.design { c.value } else { look.value };
            let frac = ((value - c.scroll_min) as f32 / span).clamp(0.0, 1.0);
            let track = base
                .overflow_hidden()
                .bg(rgb(BUTTON_FACE))
                .border_1()
                .border_color(rgb(BUTTON_BORDER));
            let thumb = div().absolute().bg(rgb(ACCENT)).rounded_sm();
            let thumb = if horizontal {
                thumb
                    .top(px(2.0))
                    .bottom(px(2.0))
                    .w(px(10.0))
                    .left(relative(frac))
            } else {
                thumb
                    .left(px(2.0))
                    .right(px(2.0))
                    .h(px(10.0))
                    .top(relative(frac))
            };
            hook(Part::Body, track.child(thumb), cx)
        }
        // VB's ProgressBar: a track filled from its start to Value (not draggable)
        ControlKind::ProgressBar => {
            let span = (c.scroll_max - c.scroll_min).max(1) as f32;
            let value = if look.design { c.value } else { look.value };
            let frac = ((value - c.scroll_min) as f32 / span).clamp(0.0, 1.0);
            let track = base
                .overflow_hidden()
                .bg(rgb(BUTTON_FACE))
                .border_1()
                .border_color(rgb(BUTTON_BORDER));
            let fill = div()
                .absolute()
                .top_0()
                .bottom_0()
                .left_0()
                .w(relative(frac))
                .bg(rgb(ACCENT));
            hook(Part::Body, track.child(fill), cx)
        }
        // by the same code that paints a PictureBox's drawing
        ControlKind::Line | ControlKind::Shape => {
            let mut canvas = crate::canvas::Canvas::default();
            // kept on the form: a Shape or Line past the edge is drawn to it
            let (w, h) = match look.form_size {
                Some((fw, fh)) => {
                    let (left, top) = look.origin.unwrap_or((c.rect.left, c.rect.top));
                    crate::canvas::clamped_size(c.rect.width, c.rect.height, left, top, fw, fh)
                }
                None => (c.rect.width, c.rect.height),
            };
            if let Some(shape) = crate::canvas::control_shape(
                c.kind,
                w,
                h,
                c.fore_color.unwrap_or(TEXT),
                c.shape_type,
                c.fill_style,
                c.diagonal,
            ) {
                canvas.shapes.push(shape);
            }
            hook(
                Part::Body,
                base.overflow_hidden().child(draw_canvas(&canvas)),
                cx,
            )
        }
        // Invisible at run time; the designer shows an icon to grab.
        ControlKind::Timer | ControlKind::HttpRequest => {
            let body = base
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .bg(rgb(BUTTON_FACE))
                .border_1()
                .border_color(rgb(BUTTON_BORDER))
                .child(if c.kind == ControlKind::Timer {
                    "◷"
                } else {
                    "⇅"
                });
            hook(Part::Body, body, cx)
        }
    };
    el.into_any_element()
}

/// The VB6 ComboBox, by `Style`:
///
/// * 0 *Dropdown Combo* — an editable text field with a ▾ button that
///   drops the list down;
/// * 1 *Simple Combo* — an editable text field with the list always shown
///   below it (the control is as tall as both);
/// * 2 *Dropdown List* — like 0, but the text can only be picked.
///
/// A dropped list floats over the controls below and closes on a pick.
fn paint_combo<V: 'static>(
    c: &ControlSpec,
    look: &ControlLook,
    base: Stateful<Div>,
    hook: &mut HookFn<'_, V>,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let id = SharedString::from(format!("{}-combo", c.name));
    let field_h = ROW_H + 6.0;
    if c.style == 1 {
        // Text field on top, list below.
        let field = text_field(
            div().id((id.clone(), 0usize)).h(px(field_h)).w_full(),
            c,
            look,
        );
        let rows = list_rows(
            SharedString::from(format!("{}-list", c.name)),
            c,
            look,
            Part::ListItem,
            hook,
            cx,
        )
        .flex_1()
        .min_h_0();
        let list = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(rgb(0xFFFFFF))
            .border_1()
            .border_color(rgb(FIELD_BORDER))
            .overflow_hidden()
            .child(rows);
        let body = base
            .flex()
            .flex_col()
            .child(hook(Part::Field, field, cx))
            .child(list);
        return hook(Part::Body, body, cx);
    }

    let editable = c.style == 0;
    let shown = if editable {
        look.text.clone()
    } else {
        // a Dropdown List shows the picked item, or nothing yet
        look.list_index
            .and_then(|i| c.items.get(i).cloned())
            .unwrap_or_else(|| look.text.clone())
    };
    let arrow = hook(
        Part::Arrow,
        div()
            .id((id.clone(), 1usize))
            .flex_none()
            .w(px(ARROW_W))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .border_l_1()
            .border_color(rgb(FIELD_BORDER))
            .bg(rgb(if look.dropped {
                BUTTON_ACTIVE
            } else {
                BUTTON_FACE
            }))
            .when(!look.design, |s| s.cursor_pointer())
            .child(if look.dropped { "▴" } else { "▾" }),
        cx,
    );
    let mut field = hook(
        Part::Field,
        div()
            .id((id.clone(), 2usize))
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .px_1()
            .overflow_hidden()
            .whitespace_nowrap()
            .when(!editable && !look.design, |s| s.cursor_pointer())
            .child(SharedString::from(shown)),
        cx,
    );
    if editable && look.focused {
        field = field.child(caret());
    }
    let mut body = base
        .flex()
        .items_center()
        .bg(rgb(0xFFFFFF))
        .border_1()
        .border_color(rgb(if look.focused || look.dropped {
            ACCENT
        } else {
            FIELD_BORDER
        }))
        .child(field)
        .child(arrow);
    if look.dropped && !look.design {
        let rows = list_rows(
            SharedString::from(format!("{}-drop", c.name)),
            c,
            look,
            Part::DropItem,
            hook,
            cx,
        );
        let visible = (c.items.len().max(1) as f32).min(8.0);
        body = body.child(deferred(
            div()
                .id((id, 3usize))
                .occlude()
                .absolute()
                .top(px(c.rect.height.max(4.0) - 1.0))
                .left(px(-1.0))
                .w(px(c.rect.width.max(4.0)))
                .h(px(visible * ROW_H + 2.0))
                .bg(rgb(0xFFFFFF))
                .border_1()
                .border_color(rgb(FIELD_BORDER))
                .shadow_md()
                .overflow_hidden()
                .child(rows.size_full()),
        ));
    }
    hook(Part::Body, body, cx)
}

#[cfg(all(test, feature = "gpui"))]
mod cursor_tests {
    use super::*;

    #[test]
    fn fill_styles_have_distinct_hatch_patterns() {
        fn slopes(lines: &[((f32, f32), (f32, f32))]) -> Vec<i8> {
            let mut out: Vec<i8> = lines
                .iter()
                .map(|(a, b)| {
                    let dx = b.0 - a.0;
                    let dy = b.1 - a.1;
                    if (dx + dy).abs() < 1e-4 {
                        -1 // rising rightwards
                    } else if (dx - dy).abs() < 1e-4 {
                        1 // falling rightwards
                    } else {
                        0 // horizontal/vertical
                    }
                })
                .collect();
            out.sort_unstable();
            out.dedup();
            out
        }
        let rect = ((0.0, 0.0), (48.0, 48.0));
        let upward = hatch_lines(rect.0, rect.1, 4);
        let downward = hatch_lines(rect.0, rect.1, 5);
        let cross = hatch_lines(rect.0, rect.1, 7);
        assert_eq!(slopes(&upward), vec![-1]);
        assert_eq!(slopes(&downward), vec![1]);
        assert_eq!(slopes(&cross), vec![-1, 1]);
        assert!(upward.len() > 10 && downward.len() > 10);
        assert!(cross.len() > 20);
        for (a, b) in &cross {
            assert_ne!(
                a, b,
                "corner intersections must not produce zero-length lines"
            );
            for p in [a, b] {
                assert!((0.0..=48.0).contains(&p.0) && (0.0..=48.0).contains(&p.1));
            }
        }

        // The same properties hold for the showcase's non-square B rectangle.
        let showcase_box = ((10.0, 55.0), (280.0, 85.0));
        let up = hatch_lines(showcase_box.0, showcase_box.1, 4);
        let down = hatch_lines(showcase_box.0, showcase_box.1, 5);
        let both = hatch_lines(showcase_box.0, showcase_box.1, 7);
        assert!(up.len() > 30 && down.len() > 30 && both.len() > 60);
        assert_eq!(slopes(&up), vec![-1]);
        assert_eq!(slopes(&down), vec![1]);
        assert_eq!(slopes(&both), vec![-1, 1]);

        for style in 2..=7 {
            assert!(
                !hatch_lines(rect.0, rect.1, style).is_empty(),
                "style {style}"
            );
        }
    }

    #[test]
    fn mouse_pointers_map_to_gpui_cursors() {
        assert_eq!(cursor_for(0), None, "the default is the control's own");
        assert_eq!(cursor_for(1), Some(CursorStyle::Arrow));
        assert_eq!(cursor_for(3), Some(CursorStyle::IBeam));
        assert_eq!(cursor_for(99), Some(CursorStyle::PointingHand));
        assert_eq!(cursor_for(42), None);
        // the hourglass: the wait cursor where macOS has it, else the arrow
        let wait = if crate::mac_cursor::install_wait_cursor() {
            CursorStyle::DragCopy
        } else {
            CursorStyle::Arrow
        };
        assert_eq!(cursor_for(11), Some(wait));
        assert_eq!(cursor_for(13), Some(wait));
    }
}
