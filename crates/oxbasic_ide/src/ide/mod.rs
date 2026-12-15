//! The OxidizedBASIC IDE (Phase 3): a GPUI application with
//!
//! - a syntax-highlighted code editor with a breakpoint gutter,
//! - a visual form designer (drag-to-move, add controls, save `.oxform`),
//! - a property inspector for the selected control,
//! - an output / immediate pane,
//! - debug controls (run, step-over, stop) with a variable watch pane.

pub mod about_window;
pub mod choose_file;
pub mod code_model;

pub mod code_window;
pub mod completion;
pub mod debug_session;
pub mod editor;
pub mod editor_input;
#[cfg(test)]
mod fileio_project_tests;
pub mod find;
pub mod find_bar;
pub mod find_bar_view;
#[cfg(test)]
mod find_tests;
pub mod highlight;
pub mod launch;
pub mod live_forms;
pub mod live_input;
#[cfg(test)]
mod menu_editor_tests;
pub mod menu_editor_window;
pub mod multi;
pub mod package;
pub mod package_command;
pub mod play;
pub mod program;
pub mod project_commands;
pub mod project_program;
pub mod recent;
pub mod recent_menu;
pub mod recent_store;
#[cfg(test)]
mod recent_tests;
#[cfg(test)]
mod scroll_drag_tests;
pub mod settings_store;
#[cfg(test)]
pub mod showcase;
#[cfg(test)]
mod showcase_control_tests;
#[cfg(test)]
mod showcase_flow_tests;
#[cfg(test)]
mod showcase_form_tests;
#[cfg(test)]
mod showcase_menu_tests;
#[cfg(test)]
mod showcase_run;
pub mod splitters;
pub mod text_field;
pub mod toolbar;
pub mod workspace;
pub mod wrap;

use debug_session::{DebugCommand, DebugEvent, DebugSession};
#[cfg(test)]
use gpui::point;
use oxbasic_runtime::PausedInfo;
use oxbasic_ui::gpui_controls::{
    ControlLook, ControlState, FORM_BACK, Part, paint_control, typed_text as ks_text,
};
use oxbasic_ui::grid::{MAX_GRID_CELLS, size_is_allowed};
use oxbasic_ui::host::{FormSnapshot, UserEdit, set_value};
use oxbasic_ui::{
    AnchorEdge, ControlAnchors, ControlKind, ControlSpec, EdgeAnchor, FormSpec, Rect,
    default_event, event_params, event_signatures, events_for_control,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use toolbar::file_name;
use workspace::DocKind;

use gpui::{
    AnyElement, AnyWindowHandle, App, Bounds, Context, Entity, FocusHandle, KeyDownEvent,
    MouseDownEvent, MouseMoveEvent, ScrollHandle, SharedString, Subscription, Window, WindowBounds,
    WindowHandle, WindowOptions, deferred, div, img, prelude::*, px, rgb, rgba, size,
};

// macOS-inspired system surfaces. The workspace stays familiar to VB users,
// while the visual language belongs to the host platform.
const BG: u32 = 0xF5F5F7;
const PANEL: u32 = 0xFFFFFF;
const TOOLBAR: u32 = 0xF5F5F7;
const BORDER: u32 = 0xD2D2D7;
const FG: u32 = 0x1D1D1F;
const DIM: u32 = 0x6E6E73;
const ACCENT: u32 = 0x007AFF;
const SEL_BG: u32 = 0xDCEEFF;
const C_KEYWORD: u32 = 0x9B2393;
/// The underline of a syntax error in the code.
const C_ERROR: u32 = 0xD32F2F;
const C_STRING: u32 = 0xC41A16;
const C_NUMBER: u32 = 0x1C00CF;
const C_COMMENT: u32 = 0x5D6C79;
const C_IDENT: u32 = 0x1D1D1F;
const C_PUNCT: u32 = 0x1D1D1F;
const FORM_BG: u32 = FORM_BACK;
const CTRL_BORDER: u32 = 0xC7C7CC;
const WINDOW_BG: u32 = 0xFFFFFF;
const TITLE_BG: u32 = 0xF5F5F7;
const ERROR: u32 = 0xD70015;

/// Inspector rows for the form itself use this in place of a control index.
const FORM_IDX: usize = usize::MAX;
/// The index the project's package settings use in the property buffers. No
/// control or form has it, so the project's fields share the editing code of
/// the other inspector fields without colliding with them.
const PROJECT_IDX: usize = usize::MAX - 1;

fn anchor_property(key: &str) -> Option<(&'static str, bool)> {
    Some(match key {
        "leftanchor" => ("left", true),
        "rightanchor" => ("right", true),
        "topanchor" => ("top", true),
        "bottomanchor" => ("bottom", true),
        "leftoffset" => ("left", false),
        "rightoffset" => ("right", false),
        "topoffset" => ("top", false),
        "bottomoffset" => ("bottom", false),
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AxisModeKind {
    Position,
    Size,
}

fn layout_mode_property(key: &str) -> Option<(AnchorEdge, AxisModeKind)> {
    Some(match key {
        "leftmode" => (AnchorEdge::Left, AxisModeKind::Position),
        "widthmode" => (AnchorEdge::Right, AxisModeKind::Size),
        "topmode" => (AnchorEdge::Top, AxisModeKind::Position),
        "heightmode" => (AnchorEdge::Bottom, AxisModeKind::Size),
        _ => return None,
    })
}

fn anchor_for_edge(anchors: &ControlAnchors, edge: AnchorEdge) -> Option<&EdgeAnchor> {
    match edge {
        AnchorEdge::Left => anchors.left.as_ref(),
        AnchorEdge::Right => anchors.right.as_ref(),
        AnchorEdge::Top => anchors.top.as_ref(),
        AnchorEdge::Bottom => anchors.bottom.as_ref(),
    }
}

fn anchor_slot(anchors: &mut ControlAnchors, edge: AnchorEdge) -> &mut Option<EdgeAnchor> {
    match edge {
        AnchorEdge::Left => &mut anchors.left,
        AnchorEdge::Right => &mut anchors.right,
        AnchorEdge::Top => &mut anchors.top,
        AnchorEdge::Bottom => &mut anchors.bottom,
    }
}

fn anchor_edge_name(edge: AnchorEdge) -> &'static str {
    match edge {
        AnchorEdge::Left => "Left",
        AnchorEdge::Right => "Right",
        AnchorEdge::Top => "Top",
        AnchorEdge::Bottom => "Bottom",
    }
}

fn anchor_value(anchor: Option<&EdgeAnchor>) -> String {
    anchor.map_or_else(
        || "none".into(),
        |anchor| {
            format!(
                "{}|{}",
                anchor.target.as_deref().unwrap_or(""),
                anchor_edge_name(anchor.edge)
            )
        },
    )
}

fn anchor_offset(anchor: Option<&EdgeAnchor>) -> String {
    anchor.map_or_else(|| "0".into(), |anchor| anchor.offset.to_string())
}

fn edge_coordinate(rect: Rect, edge: AnchorEdge) -> f32 {
    match edge {
        AnchorEdge::Left => rect.left,
        AnchorEdge::Right => rect.left + rect.width,
        AnchorEdge::Top => rect.top,
        AnchorEdge::Bottom => rect.top + rect.height,
    }
}

/// A control's resolved rectangle in form coordinates. `form_origin` already
/// includes the control's resolved Left/Top; only its resolved size should be
/// taken from `resolved_rect`.
fn resolved_form_rect(form: &FormSpec, idx: usize) -> Rect {
    let local = form.resolved_rect(idx);
    let (left, top) = form.form_origin(idx);
    Rect::new(left, top, local.width, local.height)
}

fn commit_anchor_geometry(form: &mut FormSpec, idx: usize) {
    let Some(anchors) = form
        .controls
        .get(idx)
        .and_then(|control| control.anchors.as_ref())
        .cloned()
    else {
        return;
    };
    let own = resolved_form_rect(form, idx);
    for (anchor, side) in [
        (anchors.left.as_ref(), AnchorEdge::Left),
        (anchors.right.as_ref(), AnchorEdge::Right),
        (anchors.top.as_ref(), AnchorEdge::Top),
        (anchors.bottom.as_ref(), AnchorEdge::Bottom),
    ] {
        let Some(anchor) = anchor else { continue };
        let target = anchor_target_rect(form, anchor);
        let own_edge = match side {
            AnchorEdge::Left => own.left,
            AnchorEdge::Right => own.left + own.width,
            AnchorEdge::Top => own.top,
            AnchorEdge::Bottom => own.top + own.height,
        };
        let offset = own_edge - edge_coordinate(target, anchor.edge);
        let anchors = form.controls[idx].anchors.as_mut().unwrap();
        let slot = match side {
            AnchorEdge::Left => anchors.left.as_mut(),
            AnchorEdge::Right => anchors.right.as_mut(),
            AnchorEdge::Top => anchors.top.as_mut(),
            AnchorEdge::Bottom => anchors.bottom.as_mut(),
        };
        if let Some(slot) = slot {
            slot.offset = offset;
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct AnchorGuide {
    horizontal: bool,
    start: f32,
    end: f32,
    cross: f32,
    distance: f32,
}

fn anchor_target_rect(form: &FormSpec, anchor: &EdgeAnchor) -> Rect {
    let Some(name) = anchor.target.as_deref() else {
        return Rect::new(0.0, 0.0, form.width, form.height);
    };
    let (base, array_index) = oxbasic_ui::split_element(name);
    form.controls
        .iter()
        .position(|control| control.name.eq_ignore_ascii_case(base) && control.index == array_index)
        .map(|idx| resolved_form_rect(form, idx))
        .unwrap_or(Rect::new(0.0, 0.0, form.width, form.height))
}

fn anchor_guides(form: &FormSpec, idx: usize) -> Vec<AnchorGuide> {
    let Some(anchors) = form
        .controls
        .get(idx)
        .and_then(|control| control.anchors.as_ref())
    else {
        return Vec::new();
    };
    let own = resolved_form_rect(form, idx);
    let mut guides = Vec::new();
    for (anchor, own_edge, horizontal, lane) in [
        (anchors.left.as_ref(), AnchorEdge::Left, true, 0.0),
        (anchors.right.as_ref(), AnchorEdge::Right, true, 1.0),
        (anchors.top.as_ref(), AnchorEdge::Top, false, 0.0),
        (anchors.bottom.as_ref(), AnchorEdge::Bottom, false, 1.0),
    ] {
        let Some(anchor) = anchor else { continue };
        let target = anchor_target_rect(form, anchor);
        let own_edge = edge_coordinate(own, own_edge);
        let target_edge = edge_coordinate(target, anchor.edge);
        let cross = if horizontal {
            (own.top - 9.0 - lane * 8.0).max(2.0)
        } else {
            (own_edge + target_edge) / 2.0
        };
        guides.push(AnchorGuide {
            horizontal,
            start: own_edge.min(target_edge),
            end: own_edge.max(target_edge),
            cross,
            distance: (own_edge - target_edge).abs(),
        });
    }
    guides
}

fn vertical_guide_label_left(cross: f32, label_width: f32, form_width: f32) -> f32 {
    let right = cross + 7.0;
    if right + label_width <= form_width - 2.0 {
        right
    } else {
        (cross - label_width - 7.0).max(2.0)
    }
}

fn horizontal_guide_label_left(start: f32, end: f32, label_width: f32, form_width: f32) -> f32 {
    let centered = (start + end - label_width) / 2.0;
    centered.clamp(2.0, (form_width - label_width - 2.0).max(2.0))
}

#[cfg(test)]
fn anchor_guide_measurements(form: &FormSpec, idx: usize) -> Vec<(bool, f32)> {
    anchor_guides(form, idx)
        .into_iter()
        .map(|guide| (guide.horizontal, guide.distance))
        .collect()
}

fn paint_anchor_guides(form: &FormSpec, idx: usize) -> Vec<AnyElement> {
    anchor_guides(form, idx)
        .into_iter()
        .enumerate()
        .flat_map(|(index, guide)| {
            let length = (guide.end - guide.start).max(1.0);
            let label = format!("{} px", guide.distance.round() as i32);
            // Reserve enough room for the unit and allow for proportional
            // system-font glyph widths. A label that is too narrow wraps as
            // "20" / "px", which makes a horizontal distance look vertical.
            let label_width = label.len() as f32 * 8.0 + 10.0;
            if guide.horizontal {
                vec![
                    div()
                        .absolute()
                        .debug_selector(move || format!("designer-anchor-guide-line-{idx}-{index}"))
                        .left(px(guide.start))
                        .top(px(guide.cross))
                        .w(px(length))
                        .h(px(1.5))
                        .bg(rgb(ACCENT))
                        .into_any_element(),
                    div()
                        .absolute()
                        .left(px(guide.start))
                        .top(px(guide.cross - 3.0))
                        .w(px(1.5))
                        .h(px(7.5))
                        .bg(rgb(ACCENT))
                        .into_any_element(),
                    div()
                        .absolute()
                        .left(px(guide.end - 1.5))
                        .top(px(guide.cross - 3.0))
                        .w(px(1.5))
                        .h(px(7.5))
                        .bg(rgb(ACCENT))
                        .into_any_element(),
                    div()
                        .absolute()
                        .debug_selector(move || {
                            format!("designer-anchor-guide-label-{idx}-{index}")
                        })
                        .left(px(horizontal_guide_label_left(
                            guide.start,
                            guide.end,
                            label_width,
                            form.width,
                        )))
                        .top(px(guide.cross - 13.0))
                        .w(px(label_width))
                        .min_w(px(label_width))
                        .h(px(18.0))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .whitespace_nowrap()
                        .text_xs()
                        .text_color(rgb(ACCENT))
                        .bg(rgb(FORM_BG))
                        .child(SharedString::from(label))
                        .into_any_element(),
                ]
            } else {
                let label_left = vertical_guide_label_left(guide.cross, label_width, form.width);
                let dimension_top = guide.start.min(guide.end);
                let dimension_length = (guide.end - guide.start).abs().max(1.0);
                vec![
                    div()
                        .absolute()
                        .debug_selector(move || format!("designer-anchor-guide-line-{idx}-{index}"))
                        .left(px(guide.cross - 0.75))
                        .top(px(dimension_top))
                        .w(px(1.5))
                        .h(px(dimension_length))
                        .bg(rgb(ACCENT))
                        .into_any_element(),
                    div()
                        .absolute()
                        .left(px(guide.cross - 3.0))
                        .top(px(dimension_top))
                        .w(px(7.5))
                        .h(px(1.5))
                        .bg(rgb(ACCENT))
                        .into_any_element(),
                    div()
                        .absolute()
                        .left(px(guide.cross - 3.0))
                        .top(px(dimension_top + dimension_length - 1.5))
                        .w(px(7.5))
                        .h(px(1.5))
                        .bg(rgb(ACCENT))
                        .into_any_element(),
                    div()
                        .absolute()
                        .debug_selector(move || {
                            format!("designer-anchor-guide-label-{idx}-{index}")
                        })
                        .left(px(label_left))
                        .top(px(guide.cross - 9.0))
                        .w(px(label_width))
                        .min_w(px(label_width))
                        .h(px(18.0))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .whitespace_nowrap()
                        .text_xs()
                        .text_color(rgb(ACCENT))
                        .bg(rgb(FORM_BG))
                        .child(SharedString::from(label))
                        .into_any_element(),
                ]
            }
        })
        .collect()
}

fn parse_anchor_value(value: &str) -> Option<EdgeAnchor> {
    let (target, edge) = value.split_once('|')?;
    let edge = match edge.to_ascii_lowercase().as_str() {
        "left" => AnchorEdge::Left,
        "right" => AnchorEdge::Right,
        "top" => AnchorEdge::Top,
        "bottom" => AnchorEdge::Bottom,
        _ => return None,
    };
    Some(EdgeAnchor {
        target: (!target.is_empty()).then(|| target.to_string()),
        edge,
        offset: 0.0,
        stretch: false,
    })
}
/// The code window's object list entry for module-level code.
const GENERAL: &str = "(General)";
/// The code window's procedure list entry for the module-level code.
const DECLARATIONS: &str = "(Declarations)";
/// Width of the code window's object / procedure select boxes.
const SELECT_W: f32 = 240.0;
/// The code window's selectors start after the title-bar traffic lights.
const CODE_SELECT_LEFT: f32 = 84.0;
/// Height of one editor row (`h_5`).
const ROW_H: f32 = 20.0;
/// The Properties window's labels: a size smaller than the values beside
/// them, in a column wide enough for the longest name on one line.
const PROP_LABEL_SIZE: f32 = 11.0;
const PROP_LABEL_W: f32 = 84.0;
/// Editor fold marker (14) plus gutter (48) plus the code's left padding (8):
/// where the first character of a row is drawn.
const CODE_X: f32 = 70.0;

/// A baseline-independent dropdown chevron, centred in a 14x14 area.
/// Shared by the Properties inspector and the code-window selectors.
fn select_chevron(debug_id: String) -> impl IntoElement {
    div()
        .debug_selector(move || debug_id.clone())
        .relative()
        .flex_none()
        .w(px(14.0))
        .h(px(14.0))
        .mr_1()
        .child(
            div()
                .absolute()
                .left(px(2.0))
                .top(px(5.0))
                .w(px(2.0))
                .h(px(1.5))
                .bg(rgb(DIM)),
        )
        .child(
            div()
                .absolute()
                .left(px(10.0))
                .top(px(5.0))
                .w(px(2.0))
                .h(px(1.5))
                .bg(rgb(DIM)),
        )
        .child(
            div()
                .absolute()
                .left(px(4.0))
                .top(px(7.0))
                .w(px(2.0))
                .h(px(1.5))
                .bg(rgb(DIM)),
        )
        .child(
            div()
                .absolute()
                .left(px(8.0))
                .top(px(7.0))
                .w(px(2.0))
                .h(px(1.5))
                .bg(rgb(DIM)),
        )
        .child(
            div()
                .absolute()
                .left(px(6.0))
                .top(px(9.0))
                .w(px(2.0))
                .h(px(1.5))
                .bg(rgb(DIM)),
        )
}

/// Render numeric inspector text with its character-indexed caret/selection.
fn numeric_inspector_content(value: &str, selection: text_field::Sel) -> AnyElement {
    let chars: Vec<char> = value.chars().collect();
    let (start, end) = selection.range();
    let before: String = chars.iter().take(start).collect();
    let selected: String = chars.iter().skip(start).take(end - start).collect();
    let after: String = chars.iter().skip(end).collect();
    let caret = || div().flex_none().w(px(1.5)).h(px(14.0)).bg(rgb(ACCENT));
    let mut content = div().flex().items_center().min_w_0().overflow_hidden();
    if !before.is_empty() {
        content = content.child(div().flex_none().child(SharedString::from(before)));
    }
    if selection.is_empty() && selection.caret == 0 {
        content = content.child(caret());
    }
    if !selected.is_empty() {
        content = content.child(
            div()
                .flex_none()
                .bg(rgb(SEL_BG))
                .child(SharedString::from(selected)),
        );
    }
    if selection.is_empty() && selection.caret > 0 {
        content = content.child(caret());
    }
    if !after.is_empty() {
        content = content.child(div().flex_none().child(SharedString::from(after)));
    }
    content.into_any_element()
}

fn effective_list_directory(path: &str) -> String {
    if path.is_empty() {
        oxbasic_ui::volume_names()
            .into_iter()
            .next()
            .map(|volume| format!("/Volumes/{volume}"))
            .unwrap_or_default()
    } else {
        path.to_string()
    }
}

/// Which of the code window's two select boxes has its list open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CodeMenu {
    Object,
    Event,
}

struct ScrollbarDrag {
    pane: &'static str,
    vertical: bool,
    pointer_start: f32,
    offset_start: f32,
    max_offset: f32,
    thumb_travel: f32,
}

#[derive(Debug, Clone, Copy)]
struct ColorPickerState {
    idx: usize,
    key: &'static str,
    hue: f32,
    saturation: f32,
    value: f32,
}

impl ColorPickerState {
    fn color(self) -> u32 {
        hsv_to_rgb(self.hue, self.saturation, self.value)
    }
}

fn hsv_to_rgb(hue: f32, saturation: f32, value: f32) -> u32 {
    let chroma = value * saturation;
    let h = (hue.rem_euclid(360.0)) / 60.0;
    let x = chroma * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let m = value - chroma;
    let channel = |v: f32| ((v + m) * 255.0).round() as u32;
    (channel(r) << 16) | (channel(g) << 8) | channel(b)
}

fn rgb_to_hsv(color: u32) -> (f32, f32, f32) {
    let r = ((color >> 16) & 0xFF) as f32 / 255.0;
    let g = ((color >> 8) & 0xFF) as f32 / 255.0;
    let b = (color & 0xFF) as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let hue = if delta == 0.0 {
        0.0
    } else if max == r {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if max == g {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    let saturation = if max == 0.0 { 0.0 } else { delta / max };
    (hue, saturation, max)
}

gpui::actions!(
    ide,
    [
        Quit,
        AboutIde,
        SaveCode,
        SaveForm,
        NewProject,
        OpenProject,
        OpenRecent1,
        OpenRecent2,
        OpenRecent3,
        OpenRecent4,
        OpenRecent5,
        ClearRecent,
        SaveProject,
        SaveProjectAs,
        PackageProject,
        CloseProject,
        AddForm,
        SetStartForm,
        AddModule,
        RemoveDocument,
        DeleteComponent,
        RunProgram,
        StepProgram,
        StepIntoProgram,
        StopProgram,
        ViewCode,
        ViewObject,
        ToggleWordWrap,
        ToggleAnchorGuides,
        EditUndo,
        EditRedo,
        EditCut,
        EditCopy,
        EditPaste,
        EditSelectAll,
        EditFind,
        EditReplace,
        EditFindNext,
        EditFindPrevious
    ]
);

gpui::actions!(ide, [DeleteComponentKey]);

/// Register the IDE's keyboard shortcuts. The app calls it at start-up; the
/// tests call it too, so they use the same shortcuts a user does.
pub(super) fn bind_shortcuts(cx: &mut App) {
    cx.bind_keys([
        gpui::KeyBinding::new("cmd-q", Quit, None),
        gpui::KeyBinding::new("cmd-n", NewProject, None),
        gpui::KeyBinding::new("cmd-o", OpenProject, None),
        gpui::KeyBinding::new("cmd-s", SaveProject, None),
        gpui::KeyBinding::new("cmd-shift-s", SaveProjectAs, None),
        gpui::KeyBinding::new("cmd-r", RunProgram, None),
        gpui::KeyBinding::new("cmd-shift-r", StopProgram, None),
        gpui::KeyBinding::new("f7", ViewCode, None),
        gpui::KeyBinding::new("f8", StepIntoProgram, None),
        gpui::KeyBinding::new("shift-f7", ViewObject, None),
        gpui::KeyBinding::new("cmd-alt-w", ToggleWordWrap, None),
        gpui::KeyBinding::new("cmd-z", EditUndo, None),
        gpui::KeyBinding::new("cmd-shift-z", EditRedo, None),
        gpui::KeyBinding::new("cmd-x", EditCut, None),
        gpui::KeyBinding::new("cmd-c", EditCopy, None),
        gpui::KeyBinding::new("cmd-v", EditPaste, None),
        gpui::KeyBinding::new("cmd-a", EditSelectAll, None),
        gpui::KeyBinding::new("cmd-f", EditFind, None),
        gpui::KeyBinding::new("cmd-alt-f", EditReplace, None),
        gpui::KeyBinding::new("cmd-g", EditFindNext, None),
    ]);
}

/// The File menu. Its Open Recent submenu lists `recent`'s projects, each
/// with its name and path; the entries and their actions are numbered, so
/// the menu is built afresh whenever the list changes.
fn file_menu(recent: &recent::RecentList) -> Vec<gpui::MenuItem> {
    let recent_items: Vec<gpui::MenuItem> = if recent.items().is_empty() {
        vec![gpui::MenuItem::action("No Recent Projects", gpui::NoAction)]
    } else {
        let mut v: Vec<gpui::MenuItem> = recent
            .items()
            .iter()
            .enumerate()
            .map(|(i, p)| {
                // the label shows the name and where it is; a file that has
                // gone is marked, and opening it says so in the status line
                let mut label = format!("{} — {}", p.name, p.path.display());
                if !p.path.exists() {
                    label.push_str("  (missing)");
                }
                recent_action(i, label)
            })
            .collect();
        v.push(gpui::MenuItem::separator());
        v.push(gpui::MenuItem::action("Clear Menu", ClearRecent));
        v
    };
    vec![
        gpui::MenuItem::action("New Project", NewProject),
        gpui::MenuItem::action("Open Project…", OpenProject),
        gpui::MenuItem::Submenu(gpui::Menu {
            name: "Open Recent".into(),
            items: recent_items,
            disabled: false,
        }),
        gpui::MenuItem::separator(),
        gpui::MenuItem::action("Save Project", SaveProject),
        gpui::MenuItem::action("Save Project As…", SaveProjectAs),
        gpui::MenuItem::action("Package Project…", PackageProject),
        gpui::MenuItem::action("Save Code", SaveCode),
        gpui::MenuItem::action("Save Form", SaveForm),
        gpui::MenuItem::separator(),
        gpui::MenuItem::action("Add Form", AddForm),
        gpui::MenuItem::action("Set as Start Form", SetStartForm),
        gpui::MenuItem::action("Add Module", AddModule),
        gpui::MenuItem::action("Remove Form or Module", RemoveDocument),
        gpui::MenuItem::separator(),
        gpui::MenuItem::action("Close Project", CloseProject),
    ]
}

/// The menu item for recent entry `i` (0 is the most recent).
fn recent_action(i: usize, label: String) -> gpui::MenuItem {
    match i {
        0 => gpui::MenuItem::action(label, OpenRecent1),
        1 => gpui::MenuItem::action(label, OpenRecent2),
        2 => gpui::MenuItem::action(label, OpenRecent3),
        3 => gpui::MenuItem::action(label, OpenRecent4),
        _ => gpui::MenuItem::action(label, OpenRecent5),
    }
}

/// Launch the IDE, optionally loading a `.bas` source file and an
/// `.oxform` layout file.
pub fn run_ide(bas_path: Option<&str>, oxform_path: Option<&str>) {
    let show_welcome = bas_path.is_none() && oxform_path.is_none();
    let bas_path = bas_path.map(|s| s.to_string());
    let oxform_path = oxform_path.map(|s| s.to_string());
    gpui_platform::application().run(move |cx: &mut App| {
        bind_shortcuts(cx);
        // the File menu lists the projects kept from earlier runs
        let recent_at_start = recent_store::load(&recent_store::default_file());
        let settings_at_start = settings_store::load(&settings_store::default_file());
        cx.set_menus(recent_menu::file_menu_bar(
            &recent_at_start,
            settings_at_start.word_wrap,
            settings_at_start.show_anchor_guides,
        ));
        let bounds = Bounds::centered(None, size(px(1180.), px(760.)), cx);
        let opening = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some(SharedString::from("OxidizedBASIC IDE")),
                    // the toolbar is the title bar (toolbar.rs)
                    appears_transparent: true,
                    traffic_light_position: Some(toolbar::traffic_lights()),
                }),
                ..Default::default()
            },
            move |win, cx| {
                let bas = bas_path.clone();
                let oxform = oxform_path.clone();
                let entity = cx.new(|cx| {
                    if show_welcome {
                        Ide::new_with_welcome(bas.as_deref(), oxform.as_deref(), true, cx)
                    } else {
                        Ide::new(bas.as_deref(), oxform.as_deref(), cx)
                    }
                });
                let focus = entity.read(cx).designer_focus.clone();
                win.focus(&focus, cx);
                // the window's close box asks before losing unsaved work
                let weak = entity.downgrade();
                win.on_window_should_close(cx, move |win, cx| {
                    let Some(ide) = weak.upgrade() else {
                        return true;
                    };
                    ide.update(cx, |ide, cx| ide.allow_close || ide.may_close(win, cx))
                });
                entity
            },
        );
        cx.spawn(async move |cx| {
            if let Err(error) = opening.await {
                eprintln!("failed to open IDE window: {error}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.activate(true);
    });
}

pub struct Ide {
    /// Show the project-level welcome chooser when launched without arguments.
    welcome: bool,
    // files: the open project and its documents (see `workspace`)
    workspace: workspace::Workspace,
    /// The user answered the save prompt: the next close of the IDE's
    /// window goes through without asking again.
    allow_close: bool,
    /// The File menu's recent projects, kept in the user's app-data folder.
    recent: recent::RecentList,
    /// Where `recent` is stored (see `recent_store`).
    recent_file: PathBuf,
    /// Where the editor's settings are stored (see `settings_store`).
    settings_file: PathBuf,
    // code editor
    lines: Vec<String>,
    cursor: (usize, usize), // (row, char-col)
    /// The other end of the selection: the text between it and `cursor` is
    /// selected. `None` when nothing is.
    anchor: Option<(usize, usize)>,
    /// The editor's other carets, in text order; empty with a single caret.
    /// The first caret is `cursor` / `anchor`, and these are added to it with
    /// ⌘-click or ⌥⌘↑ ⌥⌘↓ (see [`multi`]).
    extra: Vec<multi::Caret>,
    /// Word wrap: long lines continue on the next row instead of scrolling
    /// sideways (View > Word Wrap).
    wrap: bool,
    /// Whether spacing arrows for the selected control's anchors are visible.
    show_anchor_guides: bool,
    /// How many characters fit across the editor, from its last layout; the
    /// width the lines wrap at. `None` until the window has been laid out.
    wrap_cols: Option<usize>,
    /// The width of one character of the editor's font, from its last
    /// layout: the content's width (so the horizontal scrollbar reaches the
    /// end of the longest line) is measured with it, not a guessed constant.
    char_w: f32,
    /// Undo and redo for the code.
    history: editor::History,
    /// Index of the selected item in the current completion list.
    completion_index: usize,
    /// Scroll state of the completion list, so the selected item stays visible.
    completion_scroll: ScrollHandle,
    /// Escape hides the current completion until the next edit or caret move.
    completion_hidden: bool,
    /// A mouse button is down in the editor: dragging extends the selection.
    selecting: bool,
    editor_focus: FocusHandle,
    /// The code window's find bar, when it is open.
    find: Option<find_bar::FindBar>,
    find_focus: FocusHandle,
    replace_focus: FocusHandle,
    /// Focus for the designer, so window-level shortcuts (F7) reach the
    /// IDE while no text field is being edited.
    designer_focus: FocusHandle,
    editor_scroll: ScrollHandle,
    designer_scroll: ScrollHandle,
    /// The toolbox's buttons scroll when the window is too short for them.
    toolbox_scroll: ScrollHandle,
    /// The Project panel's document list scrolls independently of its header.
    project_scroll: ScrollHandle,
    output_scroll: ScrollHandle,
    scrollbar_drag: Option<ScrollbarDrag>,
    /// The sizes of the main window's panes, set by dragging the bars
    /// between them (splitters.rs).
    panes: splitters::Panes,
    /// Scroll state for the Properties rows, independent of the panel header.
    properties_scroll: ScrollHandle,
    /// Last rendered properties offset, used to dismiss dropdown overlays as
    /// soon as their scrolling viewport moves.
    properties_last_offset: gpui::Pixels,
    split_drag: Option<splitters::SplitDrag>,
    /// The window's size at the last draw, which bounds the panes.
    viewport: gpui::Size<gpui::Pixels>,
    scrollbars_initialized: bool,
    /// Header rows of the code blocks the editor shows folded (collapsed).
    folded: std::collections::BTreeSet<usize>,

    breakpoints: Arc<Mutex<HashSet<usize>>>,
    // form designer
    form: FormSpec,
    selected: Option<usize>,
    /// The project itself is selected in the Project panel: the Properties
    /// panel then shows its package settings (version, icon, bundle id).
    project_selected: bool,
    drag: Option<DesignDrag>, // moving or resizing a control, with the last pointer position
    // property inspector buffers: (control idx or FORM_IDX, prop) -> live text
    prop_bufs: HashMap<(usize, &'static str), String>,
    /// Caret and selection for each form/control inspector value.
    prop_edit_sel: HashMap<(usize, &'static str), text_field::Sel>,
    /// The caret and selection of each project package field (Version, Icon,
    /// Bundle Id), keyed by the field's name.
    prop_sel: HashMap<&'static str, text_field::Sel>,
    /// The first character a project field shows (scrolled to keep the caret in view).
    prop_scroll: HashMap<&'static str, usize>,
    /// one focus handle per inspector field, so keystrokes always edit the
    /// row that was clicked
    prop_focus: HashMap<(usize, &'static str), FocusHandle>,
    /// A rejected `Name` edit: the control (or FORM_IDX) and why.
    rename_error: Option<(usize, String)>,
    /// The boolean inspector dropdown currently open, if any.
    prop_dropdown: Option<(usize, &'static str)>,
    /// Whether the Properties header's form/component picker is open.
    component_picker_open: bool,
    /// A visual colour picker dialog and its staged HSV selection.
    color_picker: Option<ColorPickerState>,
    /// The code window, when open. Code is shown only on request (View
    /// Code, double-clicking a control), in its own window.
    code_window: Option<AnyWindowHandle>,
    /// The code window's open select box, if any.
    code_menu: Option<CodeMenu>,
    /// The code window's object list choice when it differs from what
    /// the caret is in (e.g. a control was picked but no event yet).
    code_object: Option<String>,
    /// Scroll the caret into view on the next code-window frame.
    reveal_cursor: bool,
    // output & debug
    output: String,
    session: Option<DebugSession>,
    paused: Option<PausedInfo>,
    /// The program finished its module-level code and is serving events.
    live: bool,
    /// The running program's windows, by form index — in classic VB each
    /// form *is* a window of the application, not a pane inside the IDE.
    form_windows: HashMap<usize, WindowHandle<FormRunner>>,
    /// Per form of the running program, the events it has handlers for
    /// (`(object, event)` in lower case); the windows skip the rest of the
    /// frequent ones (`MouseMove`).
    live_handlers: Vec<HashSet<(String, String)>>,
    /// Each running form as the program has changed it
    /// (`Label1.Caption = "x"`), kept so a window that opens later (or
    /// reopens) starts from it.
    live_forms: HashMap<usize, (FormSpec, Vec<ControlState>)>,
    status: String,
    /// The combined program of the run in progress, to map its line
    /// numbers back to documents.
    run_lines: Option<program::Program>,
    evt_rx: Arc<Mutex<Receiver<DebugEvent>>>,
    evt_tx: Sender<DebugEvent>,
}

impl Ide {
    pub fn new(bas_path: Option<&str>, oxform_path: Option<&str>, cx: &mut Context<Self>) -> Ide {
        Self::new_with_welcome(bas_path, oxform_path, false, cx)
    }

    fn new_with_welcome(
        bas_path: Option<&str>,
        oxform_path: Option<&str>,
        show_welcome: bool,
        cx: &mut Context<Self>,
    ) -> Ide {
        let (evt_tx, evt_rx) = channel::<DebugEvent>();
        let evt_rx = Arc::new(Mutex::new(evt_rx));

        let default_src = "\
' OxidizedBASIC IDE — Phase 3
' Set breakpoints in the gutter, then Run or Step.

Dim Total As Long

Sub Command1_Click()
    Total = Total + 1
    MsgBox \"clicked \" & CStr(Total) & \" times\"
End Sub

For i = 1 To 10
    Total = Total + i
Next
Print \"Total = \" & CStr(Total)
";

        // A `.oxproj` opens that project; otherwise the two files (either
        // may be absent) make a one-form project.
        let opened = bas_path
            .map(std::path::Path::new)
            .filter(|p| workspace::Workspace::is_project_file(p));
        let workspace = match opened {
            Some(path) => match workspace::Workspace::open(path) {
                Ok(workspace) => workspace,
                Err(error) => {
                    eprintln!("could not open project {}: {error}", path.display());
                    workspace::Workspace::new_project()
                }
            },
            None => {
                let lines: Vec<String> =
                    match bas_path.and_then(|p| std::fs::read_to_string(p).ok()) {
                        Some(src) => workspace::to_lines(&src),
                        None => default_src.lines().map(|l| l.to_string()).collect(),
                    };
                let form = match oxform_path
                    .and_then(|p| std::fs::read_to_string(p).ok())
                    .and_then(|json| FormSpec::from_oxform(&json).ok())
                {
                    Some(f) => f,
                    None => default_form(),
                };
                let mut w = workspace::Workspace::new_project();
                let name = form.name.clone();
                w.name = bas_path
                    .and_then(|p| std::path::Path::new(p).file_stem())
                    .and_then(|s| s.to_str())
                    .unwrap_or("Project1")
                    .to_string();
                w.startup = name.clone();
                w.docs[0] = workspace::Doc::saved(
                    workspace::DocKind::Form,
                    &name,
                    oxform_path.map(std::path::PathBuf::from),
                    bas_path.map(std::path::PathBuf::from),
                    form,
                    lines,
                );
                // a file that wasn't there yet is a new, unsaved document
                if oxform_path.is_none() || bas_path.is_none() {
                    w.docs[0].mark_unsaved();
                }
                w
            }
        };
        let (form, lines) = (
            workspace.active_doc().form.clone(),
            workspace.active_doc().lines.clone(),
        );

        let settings_file = settings_store::default_file();
        let settings = settings_store::load(&settings_file);
        let mut ide = Ide {
            welcome: show_welcome,
            workspace,
            lines,
            cursor: (0, 0),
            anchor: None,
            extra: Vec::new(),
            wrap: settings.word_wrap,
            show_anchor_guides: settings.show_anchor_guides,
            wrap_cols: None,
            char_w: 8.0,
            history: editor::History::default(),
            completion_index: 0,
            completion_scroll: ScrollHandle::new(),
            completion_hidden: false,
            selecting: false,
            editor_focus: cx.focus_handle(),
            find: None,
            find_focus: cx.focus_handle(),
            replace_focus: cx.focus_handle(),
            designer_focus: cx.focus_handle(),
            editor_scroll: ScrollHandle::new(),
            designer_scroll: ScrollHandle::new(),
            toolbox_scroll: ScrollHandle::new(),
            project_scroll: ScrollHandle::new(),
            output_scroll: ScrollHandle::new(),
            properties_scroll: ScrollHandle::new(),
            properties_last_offset: px(0.0),
            scrollbar_drag: None,
            panes: splitters::Panes::default(),
            split_drag: None,
            viewport: size(px(1180.0), px(760.0)),
            scrollbars_initialized: false,
            breakpoints: Arc::new(Mutex::new(HashSet::new())),
            folded: std::collections::BTreeSet::new(),
            form,
            selected: None,
            project_selected: false,
            drag: None,
            prop_bufs: HashMap::new(),
            prop_edit_sel: HashMap::new(),
            prop_focus: HashMap::new(),
            prop_sel: HashMap::new(),
            prop_scroll: HashMap::new(),
            rename_error: None,
            prop_dropdown: None,
            component_picker_open: false,
            color_picker: None,
            code_window: None,
            code_menu: None,
            code_object: None,
            reveal_cursor: false,
            output: String::new(),
            session: None,
            paused: None,
            live: false,
            form_windows: HashMap::new(),
            live_handlers: Vec::new(),
            live_forms: HashMap::new(),
            status: "Ready".into(),
            run_lines: None,
            allow_close: false,
            recent_file: recent_store::default_file(),
            settings_file,
            recent: recent_store::load(&recent_store::default_file()),
            evt_rx,
            evt_tx,
        };

        // Leave a useful hint in the output pane for a project loaded at launch.
        if !show_welcome {
            ide.output.push_str(
                "oxbasic IDE\n\
                 \u{2022} double-click a control (or the form) to edit its event code\n\
                 \u{2022} View Code (F7) opens the code window; pick an object and event in its header\n\
                 \u{2022} select a control to edit its properties, including (Name), in Properties\n\
                 \u{2022} drag controls to move them; add more from the Toolbox\n\
                 \u{2022} Run opens the form in its own window; Step pauses at each statement\n",
            );
        }

        // Test hook: OXBASIC_IDE_AUTORUN=1 runs the program automatically
        // shortly after launch (used by scripts/ide_smoke.sh to verify the
        // Run pipeline end-to-end with a screenshot).
        if std::env::var("OXBASIC_IDE_AUTORUN").ok().as_deref() == Some("1") {
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(800))
                    .await;
                let _ = this.update(cx, |ide, cx| {
                    ide.run_program(cx);
                    cx.notify();
                });
            })
            .detach();
        }

        // Poll debug events and pump them into the entity.
        let rx = ide.evt_rx.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(40))
                    .await;
                let mut events = Vec::new();
                {
                    let rx = rx.lock().unwrap();
                    while let Ok(ev) = rx.try_recv() {
                        events.push(ev);
                    }
                }
                for ev in events {
                    let _ = this.update(cx, |ide, cx| {
                        ide.on_debug_event(ev, cx);
                        cx.notify();
                    });
                }
            }
        })
        .detach();

        ide
    }

    fn on_debug_event(&mut self, ev: DebugEvent, cx: &mut Context<Self>) {
        match ev {
            DebugEvent::Paused(mut info) => {
                // The program's line numbers are the combined program's:
                // find the document and line the user wrote, and show them.
                if let Some(origin) = self.origin_of(info.line) {
                    info.line = origin.line;
                    if origin.doc != self.workspace.active {
                        self.switch_to(origin.doc);
                    }
                }
                // a form's handlers are `Form2__Command1_Click` in the
                // combined program; show the name the user wrote
                if let Some((_, handler)) = oxbasic_ui::project_host::split_handler(&info.proc) {
                    info.proc = handler.to_string();
                }
                self.status = format!(
                    "Paused at line {} in {}",
                    info.line,
                    if info.proc.is_empty() {
                        "(module)"
                    } else {
                        &info.proc
                    }
                );
                self.paused = Some(info);
                // Show where execution stopped: the code is only on
                // screen on request, and a breakpoint hit is a request.
                if let Some(p) = &self.paused {
                    let row = p
                        .line
                        .saturating_sub(1)
                        .min(self.lines.len().saturating_sub(1));
                    self.cursor = (row, 0);
                    self.anchor = None;
                    self.extra.clear();
                    self.code_object = None;
                }
                self.show_code_window(cx);
            }
            DebugEvent::Output(s) => {
                self.output.push_str(&s);
                if !self.live {
                    self.status = "Running".into();
                }
            }
            DebugEvent::ChooseFile {
                filter,
                save,
                reply,
            } => choose_file::show_file_dialog(filter, save, reply, cx),
            DebugEvent::MessageBox {
                prompt,
                buttons,
                reply,
            } => choose_file::show_message_box(prompt, buttons, reply, cx),
            DebugEvent::Form(snap) => self.on_form_changed(snap, cx),
            DebugEvent::FormShown(snap) => self.open_form_window(snap, cx),
            DebugEvent::FormHidden(i) => self.close_form_window_at(i, false, cx),
            DebugEvent::FormClosed(i) => self.close_form_window_at(i, true, cx),
            DebugEvent::CloseRefused(i) => self.status = format!("Form {} refused to close", i + 1),
            DebugEvent::KeyResult {
                serial,
                keep,
                typed,
            } => self.on_key_result(serial, keep, typed, cx),
            DebugEvent::Handlers(sets) => {
                self.live_handlers = sets;
                for (&i, handle) in &self.form_windows {
                    let set = self.live_handlers.get(i).cloned().unwrap_or_default();
                    let _ = handle.update(cx, |runner, _, _| runner.handlers = Some(set));
                }
            }
            DebugEvent::Live => {
                self.live = true;
                self.paused = None;
                self.status =
                    "Live — the forms run in their own windows; Stop (or closing them) ends the program"
                        .into();
            }
            DebugEvent::Finished(msg) => {
                self.output.push_str(&format!("[{}]\n", msg));
                self.status = msg;
                self.paused = None;
                self.session = None;
                self.live = false;
                self.close_form_window(cx);
            }
            DebugEvent::Failed(msg) => {
                self.output.push_str(&format!("[error] {}\n", msg));
                self.status = msg;
                self.session = None;
                self.live = false;
                self.close_form_window(cx);
            }
        }
    }
}

/// Toolbar actions and control additions.
impl Ide {
    fn run_program(&mut self, cx: &gpui::App) {
        if let Some(s) = &self.session {
            s.send(DebugCommand::Continue);
            return;
        }
        self.launch(false, cx);
    }

    fn step_program(&mut self, cx: &gpui::App) {
        if let Some(s) = &self.session {
            s.send(DebugCommand::StepOver);
            return;
        }
        self.launch(true, cx);
    }

    /// Step Into (F8): run the current statement, entering a sub it calls.
    fn step_into_program(&mut self, cx: &gpui::App) {
        if let Some(s) = &self.session {
            s.send(DebugCommand::StepInto);
            return;
        }
        self.launch(true, cx);
    }

    fn stop_program(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = &self.session.take() {
            s.send(DebugCommand::Stop);
            self.output.push_str("[stopped]\n");
        }
        self.paused = None;
        self.live = false;
        self.close_form_window(cx);
        self.status = "Stopped".into();
    }

    /// View > Code (F7): the code window at the selected control's default
    /// event (or the form's when nothing is selected), like VB's View Code.
    fn view_code(&mut self, cx: &mut Context<Self>) {
        self.commit_pending_rename();
        match self.selected {
            Some(idx) => self.open_default_event(Some(idx), cx),
            None => self.show_code_window(cx),
        }
    }

    /// File > Save Code: the active document's code.
    fn save_code(&mut self) {
        match self.save_active_code() {
            Ok(()) => {}
            Err(e) => self.status = format!("save failed: {}", e),
        }
    }

    /// File > Save Form: the active form's layout.
    fn save_form(&mut self) {
        self.store_active();
        let i = self.workspace.active;
        let Some(file) = self.workspace.file.clone() else {
            self.status = "save failed: the project has no file yet".into();
            return;
        };
        let dir = file
            .parent()
            .map(std::path::PathBuf::from)
            .unwrap_or_default();
        self.workspace.ensure_files(i, &dir);
        let doc = &mut self.workspace.docs[i];
        if doc.kind != DocKind::Form {
            return;
        }
        let path = doc.layout.clone().unwrap_or_default();
        match std::fs::write(&path, doc.form_json_in(&dir)) {
            Ok(()) => {
                doc.mark_form_saved();
                self.status = format!("Saved {}", file_name(&path));
            }
            Err(e) => self.status = format!("save failed: {}", e),
        }
    }

    /// The problem to show in the code: a syntax error; else a bare word that
    /// names nothing (`Elsee` on its own line); else a misspelled member of a
    /// control (`lstFruit.RemooveItem`). The form's controls are the names the
    /// module may use.
    pub(super) fn current_diagnostic(&self) -> Option<code_model::Diagnostic> {
        // the names the module may use: this form's controls, and the
        // procedures of every other module of the project (a call to a Sub or
        // Function defined in Module1 is not an unknown name here)
        let mut controls: Vec<String> = self.form.controls.iter().map(|c| c.name.clone()).collect();
        for d in &self.workspace.docs {
            if d.kind == crate::ide::workspace::DocKind::Module
                || d.kind == crate::ide::workspace::DocKind::Form
            {
                for p in code_model::find_procedures(&d.lines) {
                    controls.push(p.name);
                }
            }
        }
        let kinds: Vec<(String, String)> = self
            .form
            .controls
            .iter()
            .map(|c| (c.name.clone(), c.kind.basic_name().to_string()))
            .collect();
        code_model::diagnostic(&self.lines)
            .or_else(|| code_model::unknown_name(&self.lines, &controls))
            .or_else(|| code_model::unknown_member(&self.lines, &kinds))
    }

    fn toggle_fold(&mut self, row: usize) {
        if !self.folded.insert(row) {
            self.folded.remove(&row);
        }
    }

    fn toggle_breakpoint(&mut self, line: usize) {
        let mut bps = self.breakpoints.lock().unwrap();
        if !bps.insert(line) {
            bps.remove(&line);
        }
    }

    fn add_control(&mut self, kind: ControlKind) {
        let prefix = match kind {
            ControlKind::CommandButton => "Command",
            ControlKind::Label => "Label",
            ControlKind::TextBox => "Text",
            ControlKind::Frame => "Frame",
            ControlKind::ListBox => "List",
            ControlKind::ComboBox => "Combo",
            ControlKind::PictureBox => "Picture",
            ControlKind::Timer => "Timer",
            ControlKind::CheckBox => "Check",
            ControlKind::OptionButton => "Option",
            ControlKind::Image => "Image",
            ControlKind::HScrollBar => "HScroll",
            ControlKind::VScrollBar => "VScroll",
            ControlKind::Line => "Line",
            ControlKind::Shape => "Shape",
            ControlKind::VolumeListBox => "Volume",
            ControlKind::DirListBox => "Dir",
            ControlKind::FileListBox => "File",
            ControlKind::Slider => "Slider",
            ControlKind::ProgressBar => "Progress",
            ControlKind::TabControl => "Tab",
            ControlKind::DataGrid => "Grid",
            ControlKind::HttpRequest => "Http",
        };
        // The first free `<Prefix><n>` — renamed controls can leave gaps or
        // already hold the next number.
        let name = (1..)
            .map(|n| format!("{}{}", prefix, n))
            .find(|n| {
                !self
                    .form
                    .controls
                    .iter()
                    .any(|c| c.name.eq_ignore_ascii_case(n))
                    && !self.form.name.eq_ignore_ascii_case(n)
            })
            .unwrap();
        // When a tab page is active, toolbox additions belong to that page.
        // This is especially important for Frames: root Frames are painted
        // behind later root controls, including a TabControl.
        let tab_parent = self.selected.and_then(|selected| {
            if self.form.controls.get(selected)?.kind == ControlKind::TabControl {
                return Some(selected);
            }
            let mut at = self.form.container_of(selected);
            while let Some(parent) = at {
                if self.form.controls[parent].kind == ControlKind::TabControl {
                    return Some(parent);
                }
                at = self.form.container_of(parent);
            }
            None
        });
        let (w, h) = kind.default_size();
        let page = tab_parent
            .map(|parent| self.form.controls[parent].tab)
            .unwrap_or(0);
        let tab_name = tab_parent.map(|parent| self.form.controls[parent].name.clone());
        let left = 16.0_f32;
        let mut top = if tab_parent.is_some() {
            oxbasic_ui::gpui_controls::TAB_STRIP_H + 8.0
        } else {
            16.0
        };
        loop {
            let hit = self
                .form
                .controls
                .iter()
                .filter(|c| c.kind != ControlKind::Timer)
                .filter(|c| c.container.as_deref() == tab_name.as_deref())
                .filter(|c| tab_parent.is_none() || c.page == page)
                .filter(|c| {
                    c.rect.left < left + w
                        && c.rect.left + c.rect.width > left
                        && c.rect.top < top + h
                        && c.rect.top + c.rect.height > top
                })
                .map(|c| c.rect.top + c.rect.height)
                .fold(None, |m: Option<f32>, b| Some(m.map_or(b, |m| m.max(b))));
            match hit {
                Some(bottom) if top < 2000.0 => top = bottom + 8.0,
                _ => break,
            }
        }
        // As in VB6, a new Label, CommandButton or Frame is captioned with
        // its name, and a new TextBox or ComboBox shows its name as text.
        let rect = if kind.is_nonvisual() {
            Rect::new(0.0, 0.0, 0.0, 0.0)
        } else {
            Rect::new(left, top, w, h)
        };
        let mut spec = ControlSpec::new(&name, kind, rect);
        spec.container = tab_name;
        spec.page = page;
        if kind.has_caption() {
            spec.caption = name.clone();
        }
        if kind.has_text() {
            spec.text = Some(name.clone());
        }
        if kind == ControlKind::Timer {
            spec.visible = false;
            spec.interval_ms = 1000;
        } else if kind == ControlKind::HttpRequest {
            spec.visible = false;
        }
        self.form.controls.push(spec);
        self.select(Some(self.form.controls.len() - 1));
    }

    /// Remove the selected designer component and everything nested inside
    /// it, keeping the remaining control indices and selection consistent.
    fn delete_selected_component(&mut self) {
        let Some(idx) = self.selected else {
            return;
        };
        self.commit_pending_rename();
        if idx >= self.form.controls.len() {
            self.selected = None;
            self.project_selected = false;
            return;
        }
        let name = self.form.controls[idx].name.clone();
        let mut remove: Vec<usize> = (0..self.form.controls.len())
            .filter(|&other| other == idx || self.form.contains(idx, other))
            .collect();
        remove.sort_unstable_by(|a, b| b.cmp(a));
        for index in remove {
            self.form.controls.remove(index);
        }
        self.selected = None;
        self.project_selected = false;
        self.prop_bufs.clear();
        self.prop_focus.clear();
        self.prop_sel.clear();
        self.prop_scroll.clear();
        self.prop_dropdown = None;
        self.rename_error = None;
        self.status = format!("deleted {}", name);
    }
}

#[cfg(test)]
mod diagnostic_tests;
#[cfg(test)]
mod editor_tests;
#[cfg(test)]
mod event_tests;
#[cfg(test)]
mod flag_sample;
#[cfg(test)]
mod fold_tests;
#[cfg(test)]
#[cfg(test)]
#[cfg(test)]
mod shapes_sample;

#[cfg(test)]
mod canvas_paint_timing;

mod fractal_ide_timing;
#[cfg(test)]
mod grid_draw_tests;
#[cfg(test)]
mod grid_input_tests;
#[cfg(test)]
mod member_tests;
#[cfg(test)]
mod multiform_tests;
#[cfg(test)]
mod project_settings_tests;
#[cfg(test)]
mod project_tests;
#[cfg(test)]
mod scroll_visual_tests;
#[cfg(test)]
mod splitter_tests;
#[cfg(test)]
mod toolbar_tests;
#[cfg(test)]
mod toolbox_tests;
#[cfg(test)]
mod wrap_tests;
#[cfg(test)]
mod designer_tests {
    use super::*;

    #[test]
    fn anchor_guides_report_perpendicular_spacing_in_pixels() {
        let mut form = FormSpec::new("Form1", "Guides", 400.0, 300.0);
        form.text_box("Text1", "", Rect::new(10.0, 10.0, 380.0, 240.0));
        form.button("Command1", "Go", Rect::new(340.0, 260.0, 50.0, 30.0));
        form.controls[0].anchors = Some(oxbasic_ui::ControlAnchors {
            left: Some(EdgeAnchor {
                target: None,
                edge: AnchorEdge::Left,
                offset: 10.0,
                stretch: false,
            }),
            right: Some(EdgeAnchor {
                target: None,
                edge: AnchorEdge::Right,
                offset: -10.0,
                stretch: true,
            }),
            top: Some(EdgeAnchor {
                target: None,
                edge: AnchorEdge::Top,
                offset: 10.0,
                stretch: false,
            }),
            bottom: Some(EdgeAnchor {
                target: Some("Command1".into()),
                edge: AnchorEdge::Top,
                offset: -10.0,
                stretch: true,
            }),
        });
        let guides = anchor_guide_measurements(&form, 0);
        assert_eq!(
            guides,
            vec![(true, 10.0), (true, 10.0), (false, 10.0), (false, 10.0)]
        );
    }

    #[test]
    fn vertical_anchor_guide_labels_stay_horizontal_and_choose_the_available_side() {
        assert_eq!(vertical_guide_label_left(390.0, 52.0, 400.0), 331.0);
        assert_eq!(vertical_guide_label_left(300.0, 52.0, 400.0), 307.0);
    }

    #[test]
    fn resolved_form_rect_does_not_add_local_position_twice() {
        let mut form = FormSpec::new("Form1", "Anchored", 400.0, 300.0);
        form.label("Label1", "Label1", Rect::new(40.0, 80.0, 100.0, 20.0));
        form.text_box("Text1", "", Rect::new(160.0, 100.0, 180.0, 24.0));
        form.controls[1].anchors = Some(ControlAnchors {
            left: Some(EdgeAnchor {
                target: None,
                edge: AnchorEdge::Left,
                offset: 20.0,
                stretch: false,
            }),
            top: Some(EdgeAnchor {
                target: Some("Label1".into()),
                edge: AnchorEdge::Bottom,
                offset: 20.0,
                stretch: false,
            }),
            ..ControlAnchors::default()
        });
        let before = form.resolved_rect(1);
        let form_bounds = resolved_form_rect(&form, 1);

        assert_eq!(form_bounds.left, 20.0);
        assert_eq!(form_bounds.top, 120.0);
        assert_eq!(
            form_bounds.top,
            edge_coordinate(resolved_form_rect(&form, 0), AnchorEdge::Bottom) + 20.0
        );
        commit_anchor_geometry(&mut form, 1);
        assert_eq!(form.resolved_rect(1), before);
        let anchors = form.controls[1].anchors.as_ref().unwrap();
        assert_eq!(anchors.left.as_ref().unwrap().offset, 20.0);
        assert_eq!(anchors.top.as_ref().unwrap().offset, 20.0);
    }

    #[gpui::test]
    fn anchor_target_selection_preserves_dependent_textbox_position(cx: &mut gpui::TestAppContext) {
        let (ide, cx) = toolbox_tests::ide_window(cx);
        ide.update(cx, |ide, cx| {
            ide.form
                .label("Label1", "Label1", Rect::new(40.0, 80.0, 100.0, 20.0));
            ide.form
                .text_box("Text1", "", Rect::new(20.0, 120.0, 180.0, 24.0));
            ide.form.controls[1].anchors = Some(ControlAnchors {
                left: Some(EdgeAnchor {
                    target: None,
                    edge: AnchorEdge::Left,
                    offset: 20.0,
                    stretch: false,
                }),
                top: Some(EdgeAnchor {
                    target: Some("Label1".into()),
                    edge: AnchorEdge::Bottom,
                    offset: 20.0,
                    stretch: false,
                }),
                ..ControlAnchors::default()
            });
            ide.select(Some(0));
            cx.notify();
        });
        cx.run_until_parked();

        let label = cx.debug_bounds("designer-control-0").expect("Label1");
        cx.simulate_click(label.center(), gpui::Modifiers::none());
        cx.run_until_parked();
        let text = cx.debug_bounds("designer-control-1").expect("Text1");
        cx.simulate_click(text.center(), gpui::Modifiers::none());
        cx.run_until_parked();
        let label = cx
            .debug_bounds("designer-control-0")
            .expect("Label1 after select");
        cx.simulate_click(label.center(), gpui::Modifiers::none());
        cx.run_until_parked();

        ide.read_with(cx, |ide, _| {
            let label_rect = resolved_form_rect(&ide.form, 0);
            let text_rect = resolved_form_rect(&ide.form, 1);
            assert_eq!(text_rect.left, 20.0);
            assert_eq!(text_rect.top, label_rect.top + label_rect.height + 20.0);
            let anchors = ide.form.controls[1].anchors.as_ref().unwrap();
            assert_eq!(anchors.left.as_ref().unwrap().offset, 20.0);
            assert_eq!(anchors.top.as_ref().unwrap().offset, 20.0);
        });
    }

    #[gpui::test]
    fn right_anchor_guide_label_has_room_for_value_and_unit(cx: &mut gpui::TestAppContext) {
        let (ide, cx) = toolbox_tests::ide_window(cx);
        ide.update(cx, |ide, cx| {
            ide.add_control(ControlKind::TextBox);
            ide.form.controls[0].rect = Rect::new(15.0, 20.0, 365.0, 24.0);
            ide.form.controls[0].anchors = Some(oxbasic_ui::ControlAnchors {
                right: Some(EdgeAnchor {
                    target: None,
                    edge: AnchorEdge::Right,
                    offset: -20.0,
                    stretch: false,
                }),
                ..oxbasic_ui::ControlAnchors::default()
            });
            ide.select(Some(0));
            ide.show_anchor_guides = true;
            cx.notify();
        });
        cx.run_until_parked();

        let form_bounds = cx.debug_bounds("designer-form").expect("designer form");
        let label = cx
            .debug_bounds("designer-anchor-guide-label-0-0")
            .expect("right anchor guide label");
        assert!(
            f32::from(label.size.width) >= 50.0,
            "the guide label needs enough width for '20 px': {:?}",
            label.size
        );
        assert!(label.origin.x >= form_bounds.origin.x);
        assert!(
            label.right() <= form_bounds.right(),
            "the label should fit within the designer form beside the guide: label={label:?}, form={form_bounds:?}"
        );
    }

    #[gpui::test]
    fn inspector_positioning_rows_show_independent_axis_modes(cx: &mut gpui::TestAppContext) {
        let (ide, cx) = toolbox_tests::ide_window(cx);
        ide.update(cx, |ide, _| ide.add_control(ControlKind::TextBox));
        cx.run_until_parked();
        ide.read_with(cx, |ide, _| {
            let rows = ide.inspector_rows(0);
            let keys: Vec<_> = rows.iter().map(|(key, _)| *key).collect();
            assert_eq!(keys.iter().position(|key| *key == "leftmode"), Some(2));
            assert!(keys.contains(&"left"));
            assert!(keys.contains(&"width"));
            assert!(!keys.contains(&"leftanchor"));
        });
        ide.update(cx, |ide, _| {
            ide.apply_enum_property(0, "leftmode", "anchored");
            ide.apply_enum_property(0, "widthmode", "anchored");
        });
        ide.read_with(cx, |ide, _| {
            let keys: Vec<_> = ide
                .inspector_rows(0)
                .into_iter()
                .map(|(key, _)| key)
                .collect();
            assert_eq!(keys.iter().position(|key| *key == "leftmode"), Some(2));
            assert!(!keys.iter().any(|key| matches!(*key, "left" | "width")));
            assert!(keys.iter().any(|key| *key == "top"));
            assert!(keys.iter().any(|key| *key == "height"));
            assert!(keys.iter().any(|key| *key == "leftanchor"));
            assert!(keys.iter().any(|key| *key == "rightanchor"));
            assert_eq!(ide.prop_value(0, "leftmode"), "anchored");
            assert_eq!(ide.prop_value(0, "widthmode"), "anchored");
            assert_eq!(ide.prop_value(0, "topmode"), "absolute");
            assert_eq!(ide.prop_value(0, "heightmode"), "fixed");
        });
        ide.update(cx, |ide, _| {
            ide.apply_enum_property(0, "heightmode", "anchored");
            ide.apply_enum_property(0, "leftmode", "absolute");
        });
        ide.read_with(cx, |ide, _| {
            let keys: Vec<_> = ide
                .inspector_rows(0)
                .into_iter()
                .map(|(key, _)| key)
                .collect();
            assert!(keys.contains(&"left"));
            assert!(!keys.contains(&"leftanchor"));
            assert!(!keys.contains(&"height"));
            assert!(keys.contains(&"bottomanchor"));
            assert_eq!(ide.prop_value(0, "leftmode"), "absolute");
            assert_eq!(ide.prop_value(0, "heightmode"), "anchored");
        });
        ide.update(cx, |ide, _| {
            let before = ide.form.resolved_rect(0);
            ide.apply_enum_property(0, "widthmode", "fixed");
            assert_eq!(ide.form.resolved_rect(0).width, before.width);
            ide.apply_enum_property(0, "heightmode", "fixed");
            assert_eq!(ide.form.resolved_rect(0).height, before.height);
            let keys: Vec<_> = ide
                .inspector_rows(0)
                .into_iter()
                .map(|(key, _)| key)
                .collect();
            assert!(keys.contains(&"left"));
            assert!(keys.contains(&"width"));
            assert!(keys.contains(&"top"));
            assert!(keys.contains(&"height"));
        });
    }

    #[gpui::test]
    fn anchor_offset_property_accepts_replacement_and_negative_decimal(
        cx: &mut gpui::TestAppContext,
    ) {
        let (ide, cx) = toolbox_tests::ide_window(cx);
        ide.update(cx, |ide, cx| {
            ide.add_control(ControlKind::TextBox);
            ide.form.controls[0].anchors = Some(oxbasic_ui::ControlAnchors {
                right: Some(EdgeAnchor {
                    target: None,
                    edge: AnchorEdge::Right,
                    offset: -10.0,
                    stretch: true,
                }),
                ..oxbasic_ui::ControlAnchors::default()
            });
            ide.select(Some(0));
            cx.notify();
        });
        cx.run_until_parked();

        let field = cx
            .debug_bounds("prop-rightoffset")
            .expect("Right offset field");
        let before = f32::from(field.size.width);
        cx.simulate_click(field.center(), gpui::Modifiers::none());
        cx.simulate_keystrokes("cmd-a");
        cx.simulate_input("-25.5");
        cx.run_until_parked();

        let after = cx
            .debug_bounds("prop-rightoffset")
            .expect("Right offset field after editing");
        assert_eq!(after.size.width, field.size.width);
        ide.read_with(cx, |ide, _| {
            assert_eq!(
                ide.form.controls[0]
                    .anchors
                    .as_ref()
                    .unwrap()
                    .right
                    .as_ref()
                    .unwrap()
                    .offset,
                -25.5
            );
            assert_eq!(ide.prop_value(0, "rightoffset"), "-25.5");
        });
        assert!(before > 0.0);
    }

    #[gpui::test]
    fn numeric_property_supports_inline_arrow_and_backspace_edits(cx: &mut gpui::TestAppContext) {
        let (ide, cx) = toolbox_tests::ide_window(cx);
        ide.update(cx, |ide, cx| {
            ide.add_control(ControlKind::TextBox);
            ide.form.controls[0].rect.left = 123.0;
            ide.select(Some(0));
            cx.notify();
        });
        cx.run_until_parked();

        let field = cx.debug_bounds("prop-left").expect("Left property field");
        cx.simulate_click(field.center(), gpui::Modifiers::none());
        cx.simulate_keystrokes("left backspace");

        ide.read_with(cx, |ide, _| {
            assert_eq!(ide.form.controls[0].rect.left, 13.0);
            assert_eq!(ide.prop_value(0, "left"), "13");
        });
    }

    #[gpui::test]
    fn numeric_property_inserts_at_moved_caret_and_delete_removes_character(
        cx: &mut gpui::TestAppContext,
    ) {
        let (ide, cx) = toolbox_tests::ide_window(cx);
        ide.update(cx, |ide, cx| {
            ide.add_control(ControlKind::TextBox);
            ide.form.controls[0].rect.left = 123.0;
            ide.select(Some(0));
            cx.notify();
        });
        cx.run_until_parked();

        let field = cx.debug_bounds("prop-left").expect("Left property field");
        cx.simulate_click(field.center(), gpui::Modifiers::none());
        cx.simulate_keystrokes("left");
        cx.simulate_input("5");
        ide.read_with(cx, |ide, _| {
            assert_eq!(ide.prop_value(0, "left"), "1253");
        });

        cx.simulate_keystrokes("left delete");
        ide.read_with(cx, |ide, _| {
            assert_eq!(ide.prop_value(0, "left"), "123");
        });
    }

    #[gpui::test]
    fn numeric_property_delete_and_replace_keep_the_typed_value(cx: &mut gpui::TestAppContext) {
        let (ide, cx) = toolbox_tests::ide_window(cx);
        ide.update(cx, |ide, cx| {
            ide.add_control(ControlKind::TextBox);
            ide.form.controls[0].rect.left = 123.0;
            ide.form.controls[0].rect.width = 123.0;
            ide.select(Some(0));
            cx.notify();
        });
        cx.run_until_parked();

        let left = cx.debug_bounds("prop-left").expect("Left field");
        cx.simulate_click(left.center(), gpui::Modifiers::none());
        cx.simulate_keystrokes("left delete");
        ide.read_with(cx, |ide, _| {
            assert_eq!(ide.form.controls[0].rect.left, 12.0)
        });

        let width = cx.debug_bounds("prop-width").expect("Width field");
        cx.simulate_click(width.center(), gpui::Modifiers::none());
        cx.simulate_keystrokes("cmd-a delete");
        cx.simulate_input("45");
        cx.run_until_parked();
        ide.read_with(cx, |ide, _| {
            assert_eq!(ide.form.controls[0].rect.width, 45.0);
            assert_eq!(ide.prop_value(0, "width"), "45");
        });
        // Moving focus away keeps the value that was already applied inline.
        let designer = cx.debug_bounds("designer-form").unwrap();
        cx.simulate_click(designer.center(), gpui::Modifiers::none());
        ide.read_with(cx, |ide, _| {
            assert_eq!(ide.form.controls[0].rect.width, 45.0);
            assert_eq!(ide.prop_value(0, "width"), "45");
        });
    }

    #[gpui::test]
    fn mac_delete_edits_numeric_field_without_deleting_selected_control(
        cx: &mut gpui::TestAppContext,
    ) {
        let (ide, cx) = toolbox_tests::ide_window(cx);
        ide.update(cx, |ide, cx| {
            ide.add_control(ControlKind::TextBox);
            ide.form.controls[0].rect.left = 123.0;
            ide.select(Some(0));
            cx.notify();
        });
        cx.run_until_parked();
        let field = cx.debug_bounds("prop-left").expect("Left field");
        cx.simulate_click(field.center(), gpui::Modifiers::none());
        cx.simulate_keystrokes("delete");
        ide.read_with(cx, |ide, _| {
            assert_eq!(ide.form.controls[0].rect.left, 12.0);
            assert_eq!(ide.form.controls.len(), 1);
        });
    }

    #[gpui::test]
    fn stopped_control_click_selects_inspector_and_background_deselects(
        cx: &mut gpui::TestAppContext,
    ) {
        let (ide, cx) = cx.add_window_view(|_, cx| Ide::new(None, None, cx));
        cx.simulate_resize(size(px(1400.0), px(900.0)));
        ide.update(cx, |ide, cx| {
            ide.stop_program(cx);
            cx.notify();
        });
        cx.run_until_parked();

        let control = cx
            .debug_bounds("designer-control-1")
            .expect("button bounds");
        cx.simulate_click(control.center(), gpui::Modifiers::none());
        ide.update(cx, |ide, cx| {
            assert_eq!(ide.selected, Some(1));
            assert_eq!(ide.form.controls[1].name, "Command1");
            // Property rows are constructed only for the selected control.
            assert!(ide.prop_bufs.contains_key(&(1, "caption")));
            cx.notify();
        });
        cx.run_until_parked();
        ide.update(cx, |ide, _| assert_eq!(ide.selected, Some(1)));

        let form = cx.debug_bounds("designer-form").expect("form bounds");
        let background = form.origin + gpui::point(px(8.0), px(8.0));
        cx.simulate_click(background, gpui::Modifiers::none());
        ide.update(cx, |ide, _| assert_eq!(ide.selected, None));
    }

    #[gpui::test]
    fn live_program_opens_and_closes_its_own_form_window(cx: &mut gpui::TestAppContext) {
        let (ide, cx) = cx.add_window_view(|_, cx| Ide::new(None, None, cx));
        cx.simulate_resize(size(px(1400.0), px(900.0)));

        ide.update(cx, |ide, cx| {
            // A real (tiny) session, so the form window has a program to
            // send its click events to.
            let (tx, _rx) = channel();
            let bps = Arc::new(Mutex::new(HashSet::new()));
            ide.session = Some(DebugSession::start("Print \"\"".into(), bps, tx));
            ide.on_debug_event(DebugEvent::Live, cx);
            // the program shows its (only) form
            let form = ide.form.clone();
            let state = form.controls.iter().map(ControlState::new).collect();
            ide.on_debug_event(
                DebugEvent::FormShown(FormSnapshot {
                    touched: vec![true; form.controls.len()],
                    form,
                    state,
                    focus: None,
                    form_index: 0,
                    form_canvas: Default::default(),
                }),
                cx,
            );
            cx.notify();
        });
        cx.run_until_parked();

        ide.update(cx, |ide, _| {
            assert!(ide.live);
            assert!(
                ide.form_window().is_some(),
                "going live must open the form in its own window"
            );
        });

        // The program ends -> its form window is taken down with it.
        ide.update(cx, |ide, cx| {
            ide.on_debug_event(DebugEvent::Finished("done".into()), cx);
            cx.notify();
        });
        cx.run_until_parked();
        ide.update(cx, |ide, _| assert!(ide.form_window().is_none()));
    }

    /// The code window opened by the IDE, as a test context of its own.
    fn code_window_cx(
        ide: &Entity<Ide>,
        cx: &mut gpui::VisualTestContext,
    ) -> gpui::VisualTestContext {
        cx.run_until_parked();
        let handle = ide
            .read_with(cx, |ide, _| ide.code_window)
            .expect("the code window must be open");
        let code = gpui::VisualTestContext::from_window(handle, cx);
        code.simulate_resize(size(px(900.0), px(640.0)));
        code.run_until_parked();
        code
    }

    fn double_click(cx: &mut gpui::VisualTestContext, at: gpui::Point<gpui::Pixels>) {
        cx.simulate_event(gpui::MouseDownEvent {
            button: gpui::MouseButton::Left,
            position: at,
            modifiers: gpui::Modifiers::none(),
            click_count: 2,
            first_mouse: false,
        });
        cx.simulate_event(gpui::MouseUpEvent {
            button: gpui::MouseButton::Left,
            position: at,
            modifiers: gpui::Modifiers::none(),
            click_count: 2,
        });
    }

    #[gpui::test]
    fn code_is_hidden_until_requested(cx: &mut gpui::TestAppContext) {
        let (ide, cx) = cx.add_window_view(|_, cx| Ide::new(None, None, cx));
        cx.simulate_resize(size(px(1400.0), px(900.0)));
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("editor-viewport").is_none(),
            "the designer window must not show the code listing"
        );
        ide.read_with(cx, |ide, _| assert!(ide.code_window.is_none()));

        // View Code shows it — in its own window.
        let view_code = cx.debug_bounds("toolbar-view-code").expect("View Code");
        cx.simulate_click(view_code.center(), gpui::Modifiers::none());
        let mut code = code_window_cx(&ide, cx);
        assert!(code.debug_bounds("editor-viewport").is_some());
        assert!(code.debug_bounds("code-object").is_some());
        assert!(code.debug_bounds("code-event").is_some());
        assert!(cx.debug_bounds("editor-viewport").is_none());
    }

    #[gpui::test]
    fn double_click_opens_the_default_event_with_a_placeholder(cx: &mut gpui::TestAppContext) {
        let (ide, cx) = cx.add_window_view(|_, cx| Ide::new(None, None, cx));
        cx.simulate_resize(size(px(1400.0), px(900.0)));
        ide.update(cx, |ide, cx| {
            ide.lines = vec!["Dim Total As Long".into()];
            cx.notify();
        });
        cx.run_until_parked();

        // Text1 (index 2) has no code yet: double-click adds Text1_Change.
        let text1 = cx.debug_bounds("designer-control-2").expect("Text1 bounds");
        double_click(cx, text1.center());
        let code = code_window_cx(&ide, cx);
        ide.read_with(&code, |ide, _| {
            let expected: Vec<String> = [
                "Dim Total As Long",
                "",
                "Private Sub Text1_Change()",
                "    ",
                "End Sub",
            ]
            .map(String::from)
            .to_vec();
            assert_eq!(ide.lines, expected);
            assert_eq!(ide.cursor, (3, 4), "caret in the placeholder's body");
            assert_eq!(ide.selected, Some(2));
            assert_eq!(
                ide.code_selection(),
                ("Text1".to_string(), "Change".to_string()),
                "the select boxes default to the opened control and event"
            );
        });

        // Opening it again doesn't duplicate the handler.
        ide.update(cx, |ide, cx| ide.open_default_event(Some(2), cx));
        cx.run_until_parked();
        ide.read_with(cx, |ide, _| {
            let n = ide
                .lines
                .iter()
                .filter(|l| l.contains("Text1_Change"))
                .count();
            assert_eq!(n, 1);
        });

        // Double-clicking the form background opens Form_Load.
        let form = cx.debug_bounds("designer-form").expect("form bounds");
        double_click(cx, form.origin + point(px(300.0), px(200.0)));
        cx.run_until_parked();
        ide.read_with(cx, |ide, _| {
            assert!(ide.lines.iter().any(|l| l == "Private Sub Form_Load()"));
            assert_eq!(ide.selected, None);
        });
    }

    #[gpui::test]
    fn header_select_boxes_list_objects_and_events(cx: &mut gpui::TestAppContext) {
        let (ide, cx) = cx.add_window_view(|_, cx| Ide::new(None, None, cx));
        cx.simulate_resize(size(px(1400.0), px(900.0)));
        ide.update(cx, |ide, cx| {
            ide.lines = vec![
                "Sub Command1_Click()".into(),
                "    MsgBox \"hi\"".into(),
                "End Sub".into(),
            ];
            ide.open_event("Command1", Some("Click"), cx);
        });
        let mut code = code_window_cx(&ide, cx);
        ide.read_with(&code, |ide, _| {
            assert_eq!(
                ide.cursor,
                (1, 4),
                "an existing handler is opened, not duplicated"
            );
            assert_eq!(ide.lines.len(), 3);
            let objects = ide.code_objects();
            assert_eq!(
                objects,
                vec!["(General)", "Form", "Label1", "Command1", "Text1"]
            );
            let events = ide.code_events("Command1");
            assert!(
                events.contains(&("Click".to_string(), true)),
                "Click has code"
            );
            assert!(events.contains(&("MouseDown".to_string(), false)));
            assert!(
                !events.iter().any(|(e, _)| e == "Change"),
                "buttons don't raise Change"
            );
        });

        // Open the event list beside the object list and pick MouseDown.
        let object_box = code.debug_bounds("code-object").expect("object select");
        let event_box = code.debug_bounds("code-event").expect("event select");
        let object_arrow = code
            .debug_bounds("code-object-arrow")
            .expect("object selector chevron");
        let event_arrow = code
            .debug_bounds("code-event-arrow")
            .expect("event selector chevron");
        assert!(
            event_box.origin.x > object_box.origin.x,
            "events sit right of objects"
        );
        assert!(
            (object_arrow.center().y - object_box.center().y).abs() < px(1.0)
                && (event_arrow.center().y - event_box.center().y).abs() < px(1.0),
            "both code-window chevrons are vertically centred in their selectors"
        );
        code.simulate_click(object_box.center(), gpui::Modifiers::none());
        let object_list = code
            .debug_bounds("code-object-list")
            .expect("object list popup");
        assert!(
            (object_list.origin.x - object_box.origin.x).abs() < px(1.0),
            "object popup aligns with its selector"
        );
        code.simulate_click(object_box.center(), gpui::Modifiers::none());
        code.simulate_click(event_box.center(), gpui::Modifiers::none());
        let event_list = code
            .debug_bounds("code-event-list")
            .expect("event list popup");
        assert!(
            (event_list.origin.x - event_box.origin.x).abs() < px(1.0),
            "event popup aligns with its selector"
        );
        let item = code
            .debug_bounds("code-event-list-MouseDown")
            .expect("MouseDown in the event list");
        code.simulate_click(item.center(), gpui::Modifiers::none());
        ide.read_with(&code, |ide, _| {
            let decl = "Private Sub Command1_MouseDown(Button As Integer, Shift As Integer, \
                        X As Single, Y As Single)";
            assert!(ide.lines.iter().any(|l| l == decl), "{:?}", ide.lines);
            assert_eq!(ide.code_selection().1, "MouseDown");
            assert_eq!(ide.code_menu, None, "picking closes the list");
        });

        // Pick another object: Form, which has no code -> Form_Load.
        code.simulate_click(object_box.center(), gpui::Modifiers::none());
        let form = code
            .debug_bounds("code-object-list-Form")
            .expect("Form in the object list");
        code.simulate_click(form.center(), gpui::Modifiers::none());
        ide.read_with(&code, |ide, _| {
            assert!(ide.lines.iter().any(|l| l == "Private Sub Form_Load()"));
            assert_eq!(
                ide.code_selection(),
                ("Form".to_string(), "Load".to_string())
            );
        });

        // Moving the caret back into Command1_Click updates both lists.
        ide.update(&mut code, |ide, _| ide.cursor = (1, 0));
        ide.read_with(&code, |ide, _| {
            assert_eq!(
                ide.code_selection(),
                ("Command1".to_string(), "Click".to_string())
            )
        });
    }

    #[gpui::test]
    fn renaming_a_control_renames_its_code(cx: &mut gpui::TestAppContext) {
        let (ide, cx) = cx.add_window_view(|_, cx| Ide::new(None, None, cx));
        cx.simulate_resize(size(px(1400.0), px(900.0)));
        ide.update(cx, |ide, cx| {
            ide.lines = vec![
                "Sub Command1_Click()".into(),
                "    Command1.Caption = \"Command1\"".into(),
                "End Sub".into(),
            ];
            cx.notify();
        });
        cx.run_until_parked();

        let button = cx.debug_bounds("designer-control-1").expect("Command1");
        cx.simulate_click(button.center(), gpui::Modifiers::none());
        let name = cx.debug_bounds("prop-name").expect("(Name) field");
        cx.simulate_click(name.center(), gpui::Modifiers::none());
        // Clear "Command1" and type a new name.
        cx.simulate_keystrokes(&["backspace"; 8].join(" "));
        cx.simulate_input("OkButton");
        ide.read_with(cx, |ide, _| {
            assert_eq!(
                ide.form.controls[1].name, "Command1",
                "applied only on Enter"
            );
        });
        cx.simulate_keystrokes("enter");
        ide.read_with(cx, |ide, _| {
            assert_eq!(ide.form.controls[1].name, "OkButton");
            let expected: Vec<String> = [
                "Sub OkButton_Click()",
                "    OkButton.Caption = \"Command1\"",
                "End Sub",
            ]
            .map(String::from)
            .to_vec();
            assert_eq!(ide.lines, expected);
            assert!(ide.rename_error.is_none());
        });
    }

    #[gpui::test]
    fn invalid_or_duplicate_names_are_rejected(cx: &mut gpui::TestAppContext) {
        let (ide, cx) = cx.add_window_view(|_, cx| Ide::new(None, None, cx));
        ide.update(cx, |ide, _| {
            for (bad, why) in [
                ("Text1", "already used"),
                ("text1", "already used"),
                ("1abc", "start with a letter"),
                ("my name", "letters, digits"),
                ("Dim", "reserved word"),
                ("", "required"),
            ] {
                let err = ide.rename_error(1, bad).unwrap_or_default();
                assert!(err.contains(why), "{:?}: {:?}", bad, err);
            }
            assert_eq!(ide.rename_error(1, "Command1"), None, "own name is fine");
            assert_eq!(ide.rename_error(1, "cmdOK_2"), None);

            // A rejected rename leaves the control untouched...
            ide.prop_bufs.insert((1, "name"), "Text1".into());
            assert!(!ide.commit_rename(1));
            assert_eq!(ide.form.controls[1].name, "Command1");
            assert!(ide.rename_error.is_some());
            // ...and selecting another control drops it.
            ide.select(Some(0));
            assert!(ide.rename_error.is_none());
            assert_eq!(ide.form.controls[1].name, "Command1");
        });
    }

    #[gpui::test]
    fn added_controls_get_unique_names_after_a_rename(cx: &mut gpui::TestAppContext) {
        let (ide, cx) = cx.add_window_view(|_, cx| Ide::new(None, None, cx));
        ide.update(cx, |ide, _| {
            // default form: Label1, Command1, Text1
            ide.form.controls[1].name = "Command2".into();
            ide.add_control(ControlKind::CommandButton);
            let names: Vec<_> = ide.form.controls.iter().map(|c| c.name.clone()).collect();
            assert_eq!(names, vec!["Label1", "Command2", "Text1", "Command1"]);
            ide.add_control(ControlKind::CommandButton);
            assert_eq!(ide.form.controls.last().unwrap().name, "Command3");
        });
    }

    #[gpui::test]
    fn wide_code_line_overflows_the_editor_viewport(cx: &mut gpui::TestAppContext) {
        let (ide, cx) = cx.add_window_view(|_, cx| Ide::new(None, None, cx));
        cx.simulate_resize(size(px(900.0), px(700.0)));
        ide.update(cx, |ide, cx| {
            ide.lines = vec![format!("Print \\\"{}\\\"", "x".repeat(300)), "short".into()];
            ide.show_code_window(cx);
        });
        let mut code = code_window_cx(&ide, cx);
        // a second frame, so the scroll handle knows its content size
        ide.update(&mut code, |_, cx| cx.notify());
        code.run_until_parked();
        let cx = &mut code;

        let viewport = cx
            .debug_bounds("editor-viewport")
            .expect("editor viewport bounds");
        let content = cx
            .debug_bounds("editor-content")
            .expect("editor content bounds");
        assert!(
            content.size.width > viewport.size.width,
            "wide source must create horizontal overflow: content={:?}, viewport={:?}",
            content,
            viewport
        );
        let long_row = cx.debug_bounds("editor-row-0").expect("long line bounds");
        let short_row = cx.debug_bounds("editor-row-1").expect("short line bounds");
        assert_eq!(
            long_row.size.width, short_row.size.width,
            "editor line gutters and row widths must align"
        );
        assert!(
            cx.debug_bounds("scrollbar-editor-horizontal").is_some(),
            "the editor must show a horizontal scrollbar when code overflows"
        );
    }
}

fn default_form() -> FormSpec {
    let mut form = FormSpec::new("Form1", "Form1", 360.0, 280.0);
    form.label(
        "Label1",
        "Hello, OxidizedBASIC!",
        Rect::new(16.0, 16.0, 240.0, 20.0),
    );
    form.button("Command1", "Click Me", Rect::new(16.0, 48.0, 96.0, 28.0));
    form.text_box("Text1", "", Rect::new(16.0, 88.0, 200.0, 24.0));
    form
}

/// Layout & rendering.
impl Render for Ide {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.welcome {
            window.set_window_title("Welcome — OxidizedBASIC");
            return self.render_welcome(cx).into_any_element();
        }
        // the window shows the project, with `*` while anything is unsaved
        let dirty = if self.has_unsaved_work() { " *" } else { "" };
        window.set_window_title(&format!("{}{} — OxidizedBASIC", self.workspace.name, dirty));
        // the window's size bounds how far the bars can be dragged; a
        // window made smaller pulls the panes back into range
        let vs = window.viewport_size();
        if vs != self.viewport {
            self.viewport = vs;
            let view = self.viewport();
            for which in [
                splitters::Split::Toolbox,
                splitters::Split::Side,
                splitters::Split::Project,
                splitters::Split::Output,
            ] {
                let now = self.panes.get(which);
                self.panes.set(which, now, view);
            }
        }
        if !self.scrollbars_initialized {
            self.scrollbars_initialized = true;
            cx.on_next_frame(window, |_this, _window, cx| cx.notify());
        }
        div()
            .id("ide-workspace")
            .on_action(cx.listener(|this, _: &Quit, win, cx| {
                this.quit(win, cx);
            }))
            .on_action(cx.listener(|this, _: &AboutIde, _win, cx| {
                this.open_about(cx);
            }))
            .on_action(cx.listener(|this, _: &NewProject, win, cx| {
                this.new_project(win, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenProject, win, cx| {
                this.open_project(win, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenRecent1, win, cx| {
                this.open_recent(0, win, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenRecent2, win, cx| {
                this.open_recent(1, win, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenRecent3, win, cx| {
                this.open_recent(2, win, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenRecent4, win, cx| {
                this.open_recent(3, win, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenRecent5, win, cx| {
                this.open_recent(4, win, cx);
            }))
            .on_action(cx.listener(|this, _: &ClearRecent, _win, cx| {
                this.clear_recent(cx);
            }))
            .on_action(cx.listener(|this, _: &SaveProject, win, cx| {
                if this.workspace.file.is_some() {
                    if let Err(e) = this.save_project() {
                        this.status = format!("save failed: {}", e);
                    }
                    cx.notify();
                } else {
                    this.save_project_as(win, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SaveProjectAs, win, cx| {
                this.save_project_as(win, cx);
            }))
            .on_action(cx.listener(|this, _: &PackageProject, win, cx| {
                this.package_project(win, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseProject, win, cx| {
                this.close_project(win, cx);
            }))
            .on_action(cx.listener(|this, _: &AddForm, _win, cx| {
                this.add_form(cx);
            }))
            .on_action(cx.listener(|this, _: &SetStartForm, _win, cx| {
                this.set_start_form(cx);
            }))
            .on_action(cx.listener(|this, _: &AddModule, _win, cx| {
                this.add_module(cx);
            }))
            .on_action(cx.listener(|this, _: &RemoveDocument, win, cx| {
                this.remove_active(win, cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteComponent, _win, cx| {
                this.delete_selected_component();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &DeleteComponentKey, win, cx| {
                if this.designer_focus.is_focused(win) {
                    this.delete_selected_component();
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &SaveCode, _win, cx| {
                this.save_code();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SaveForm, _win, cx| {
                this.save_form();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &RunProgram, _win, cx| {
                this.run_program(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &StepProgram, _win, cx| {
                this.step_program(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &StepIntoProgram, _win, cx| {
                this.step_into_program(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &StopProgram, _win, cx| {
                this.stop_program(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ViewCode, _win, cx| {
                this.view_code(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ViewObject, _win, cx| {
                this.hide_code_window(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleAnchorGuides, _win, cx| {
                this.toggle_anchor_guides(cx);
            }))
            .key_context("Designer")
            .track_focus(&self.designer_focus)
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _win, cx| {
                this.update_scrollbar_drag(ev, cx);
                this.update_designer_drag(ev, cx);
                this.update_split_drag(ev, cx);
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _ev: &gpui::MouseUpEvent, _win, cx| {
                    this.scrollbar_drag = None;
                    if this.split_drag.take().is_some() {
                        cx.notify();
                    }
                    match this.drag.take() {
                        Some(DesignDrag::Move {
                            idx, moved: true, ..
                        }) => {
                            this.drop_into_container(idx);
                            commit_anchor_geometry(&mut this.form, idx);
                            cx.notify();
                        }
                        Some(DesignDrag::Move { moved: false, .. }) | None | Some(_) => {}
                    }
                }),
            )
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(BG))
            .text_color(rgb(FG))
            .text_sm()
            .font_family(".AppleSystemUIFont")
            .child(self.render_toolbar(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .px_1()
                    .pt_1()
                    .child(self.render_toolbox(cx))
                    .child(self.splitter(splitters::Split::Toolbox, cx))
                    .child(
                        // The form designer is the document; the code is
                        // only shown when requested, in its own window.
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .rounded_lg()
                            .border_1()
                            .border_color(rgb(BORDER))
                            .bg(rgb(PANEL))
                            .child(self.document_title(&format!(
                                "{} · Designer — double-click a control to edit its code",
                                self.form.name
                            )))
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .child(self.render_designer(cx)),
                            ),
                    )
                    .child(self.splitter(splitters::Split::Side, cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_none()
                            .w(px(self.panes.side_w))
                            .min_w_0()
                            .child(self.render_project_explorer(cx))
                            .child(self.splitter(splitters::Split::Project, cx))
                            .child(self.render_inspector(window, cx)),
                    ),
            )
            .child(
                div()
                    .px_2()
                    .child(self.splitter(splitters::Split::Output, cx)),
            )
            .child(self.render_output(cx))
            .child(
                div()
                    .h_5()
                    .px_2()
                    .flex()
                    .items_center()
                    .bg(rgb(PANEL))
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .text_color(rgb(DIM))
                    .child(SharedString::from(format!("Ready    {}", self.status))),
            )
            .into_any_element()
    }
}

impl Ide {
    fn welcome_button(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Ide, &mut Window, &mut Context<Ide>) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        let id = id.into();
        let debug_id = id.clone();
        div()
            .id(id)
            .debug_selector(move || debug_id.to_string())
            .w_full()
            .px_3()
            .py_2()
            .rounded_md()
            .cursor_pointer()
            .text_color(rgb(ACCENT))
            .hover(|style| style.bg(rgb(0xE8F2FF)))
            .child(label.into())
            .on_click(cx.listener(move |this, _event, window, cx| {
                action(this, window, cx);
            }))
    }

    fn render_welcome(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut recent_rows = div().flex().flex_col().gap_1();
        if self.recent.items().is_empty() {
            recent_rows = recent_rows.child(
                div()
                    .px_3()
                    .py_2()
                    .text_color(rgb(DIM))
                    .child("No recent projects"),
            );
        } else {
            for (index, project) in self
                .recent
                .items()
                .iter()
                .take(recent::MAX_RECENT)
                .enumerate()
            {
                let id = format!("welcome-recent-{index}");
                let mut label = format!("{}    {}", project.name, project.path.display());
                if !project.path.exists() {
                    label.push_str("  (missing)");
                }
                recent_rows = recent_rows.child(self.welcome_button(
                    id,
                    SharedString::from(label),
                    cx,
                    move |ide, _window, cx| ide.welcome_open_recent(index, cx),
                ));
            }
        }

        div()
            .id("welcome-screen")
            .debug_selector(|| "welcome-screen".into())
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .bg(rgb(BG))
            .text_color(rgb(FG))
            .child(
                div()
                    .w(px(760.0))
                    .max_w_full()
                    .flex()
                    .flex_col()
                    .gap_6()
                    .child(
                        div()
                            .text_3xl()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("OxidizedBASIC"),
                    )
                    .child(
                        div()
                            .text_lg()
                            .text_color(rgb(DIM))
                            .child("Classic BASIC, native on your Mac"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().px_3().py_1().text_lg().child("Start"))
                            .child(self.welcome_button(
                                "welcome-new-project",
                                "＋  New Project",
                                cx,
                                |ide, _window, cx| ide.welcome_new_project(cx),
                            ))
                            .child(self.welcome_button(
                                "welcome-open-project",
                                "▱  Open Project…",
                                cx,
                                |ide, window, cx| ide.welcome_open_project(window, cx),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().px_3().py_1().text_lg().child("Recent Projects"))
                            .child(recent_rows),
                    )
                    .child(
                        div()
                            .px_3()
                            .text_sm()
                            .text_color(rgb(DIM))
                            .child("Projects contain forms and modules; individual files are managed inside a project."),
                    ),
            )
    }
}

impl Ide {
    fn dock_title(&self, title: &str) -> gpui::Div {
        div()
            .h_7()
            .px_3()
            .flex()
            .items_center()
            .bg(rgb(TITLE_BG))
            .text_color(rgb(DIM))
            .font_weight(gpui::FontWeight::MEDIUM)
            .child(title.to_string())
    }

    fn document_title(&self, title: &str) -> gpui::Div {
        div()
            .h_8()
            .px_3()
            .flex()
            .items_center()
            .bg(rgb(PANEL))
            .text_color(rgb(FG))
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(title.to_string())
    }
    /// The Project panel: the project's name and its forms and modules.
    /// Clicking a document shows it (its layout, or its code for a module);
    /// a form's second line shows its code file, double-clicked to edit.
    fn render_project_explorer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let ws = &self.workspace;
        let mut list = div().p_2().flex().flex_col().gap_1().child(
            div()
                .id("project-row")
                .debug_selector(|| "project-row".into())
                .px_1()
                .rounded_sm()
                .cursor_pointer()
                .when(self.project_selected, |s| s.bg(rgb(SEL_BG)))
                .hover(|s| s.bg(rgb(SEL_BG)))
                .child(SharedString::from(format!(
                    "▾  {}{}",
                    ws.name,
                    if ws.is_dirty() || self.working_copy_changed() {
                        " ●"
                    } else {
                        ""
                    }
                )))
                .on_click(cx.listener(|this: &mut Ide, _ev, _win, cx| {
                    // the project's settings replace the form's in Properties
                    this.project_selected = true;
                    this.selected = None;
                    cx.notify();
                })),
        );
        for (i, doc) in ws.docs.iter().enumerate() {
            let active = i == ws.active;
            let icon = match doc.kind {
                DocKind::Form => "◻",
                DocKind::Module => "◧",
            };
            let startup = doc.kind == DocKind::Form && doc.name.eq_ignore_ascii_case(&ws.startup);
            // the active document's unsaved edits are in the working copy
            let unsaved = if active {
                self.working_copy_changed() || doc.is_dirty()
            } else {
                doc.is_dirty()
            };
            let label = format!(
                "{}  {}{}{}",
                icon,
                doc.name,
                if startup { "  (start)" } else { "" },
                if unsaved { " ●" } else { "" }
            );
            list = list.child(
                div()
                    .id(SharedString::from(format!("doc-{}", i)))
                    .debug_selector(move || format!("project-doc-{}", i))
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .when(active, |s| s.bg(rgb(SEL_BG)))
                    .hover(|s| s.bg(rgb(SEL_BG)))
                    .child(SharedString::from(format!("    {}", label)))
                    .on_click(cx.listener(
                        move |this: &mut Ide, ev: &gpui::ClickEvent, _win, cx| {
                            this.switch_to(i);
                            if ev.click_count() >= 2 {
                                // double-click: the code window for the document
                                this.show_code_window(cx);
                            }
                            cx.notify();
                        },
                    )),
            );
        }
        div()
            .flex_none()
            .h(px(self.panes.project_h))
            .rounded_lg()
            .border_1()
            .border_color(rgb(BORDER))
            .bg(rgb(WINDOW_BG))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(self.dock_title("Project"))
            .child(
                div()
                    .id("project-list-scroll")
                    .debug_selector(|| "project-list-scroll".into())
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.project_scroll)
                    .child(list),
            )
    }

    fn toolbox_button(
        &self,
        label: &str,
        kind: ControlKind,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        div()
            .id(SharedString::from(format!("tool-{}", label)))
            .debug_selector({
                let kind_name = kind.basic_name();
                move || format!("tool-{}", kind_name)
            })
            .h_8()
            .w_full()
            .mx_1()
            .my_0p5()
            .px_2()
            .flex()
            .items_center()
            .rounded_md()
            .bg(rgb(BG))
            .border_1()
            .border_color(rgb(BORDER))
            .hover(|s| s.bg(rgb(0xE8E8ED)))
            .cursor_pointer()
            .child(label.to_string())
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this: &mut Ide, _ev: &MouseDownEvent, _win, cx| {
                    this.add_control(kind);
                    cx.notify();
                }),
            )
    }

    fn render_toolbox(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex_none()
            .w(px(self.panes.toolbox_w))
            .min_w_0()
            // the column takes no more height than the row it sits in, so the
            // scrolling buttons stay above the Immediate pane instead of under it
            .min_h_0()
            .overflow_hidden()
            .rounded_lg()
            .border_1()
            .border_color(rgb(BORDER))
            .bg(rgb(PANEL))
            .flex()
            .flex_col()
            .child(self.dock_title("Toolbox"))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("toolbox-viewport")
                            .size_full()
                            .overflow_scroll()
                            .scrollbar_width(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .content_start()
                                    .p_1()
                                    .child(self.toolbox_button("Aa Label", ControlKind::Label, cx))
                                    .child(self.toolbox_button(
                                        "ab TextBox",
                                        ControlKind::TextBox,
                                        cx,
                                    ))
                                    .child(self.toolbox_button(
                                        "OK CommandButton",
                                        ControlKind::CommandButton,
                                        cx,
                                    ))
                                    .child(self.toolbox_button("☐ Frame", ControlKind::Frame, cx))
                                    .child(self.toolbox_button(
                                        "≡ ListBox",
                                        ControlKind::ListBox,
                                        cx,
                                    ))
                                    .child(self.toolbox_button(
                                        "▤ VolumeListBox",
                                        ControlKind::VolumeListBox,
                                        cx,
                                    ))
                                    .child(self.toolbox_button(
                                        "▥ DirListBox",
                                        ControlKind::DirListBox,
                                        cx,
                                    ))
                                    .child(self.toolbox_button(
                                        "▦ FileListBox",
                                        ControlKind::FileListBox,
                                        cx,
                                    ))
                                    .child(self.toolbox_button("⇆ Slider", ControlKind::Slider, cx))
                                    .child(self.toolbox_button(
                                        "▰ ProgressBar",
                                        ControlKind::ProgressBar,
                                        cx,
                                    ))
                                    .child(self.toolbox_button(
                                        "▤ TabControl",
                                        ControlKind::TabControl,
                                        cx,
                                    ))
                                    .child(self.toolbox_button(
                                        "⌄ ComboBox",
                                        ControlKind::ComboBox,
                                        cx,
                                    ))
                                    .child(self.toolbox_button(
                                        "▧ PictureBox",
                                        ControlKind::PictureBox,
                                        cx,
                                    ))
                                    .child(self.toolbox_button(
                                        "☑ CheckBox",
                                        ControlKind::CheckBox,
                                        cx,
                                    ))
                                    .child(self.toolbox_button(
                                        "◉ OptionButton",
                                        ControlKind::OptionButton,
                                        cx,
                                    ))
                                    .child(self.toolbox_button("▣ Image", ControlKind::Image, cx))
                                    .child(self.toolbox_button("◷ Timer", ControlKind::Timer, cx))
                                    .child(self.toolbox_button(
                                        "⇅ HttpRequest",
                                        ControlKind::HttpRequest,
                                        cx,
                                    ))
                                    .child(self.toolbox_button(
                                        "↔ HScrollBar",
                                        ControlKind::HScrollBar,
                                        cx,
                                    ))
                                    .child(self.toolbox_button(
                                        "↕ VScrollBar",
                                        ControlKind::VScrollBar,
                                        cx,
                                    ))
                                    .child(self.toolbox_button("╱ Line", ControlKind::Line, cx))
                                    .child(self.toolbox_button("▭ Shape", ControlKind::Shape, cx)),
                            ),
                    )
                    .child(self.scrollbar_overlays("toolbox", &self.toolbox_scroll, false, cx)),
            )
    }

    /// A toolbar action uses the same typed GPUI action as its macOS menu
    /// item. Keeping one route prevents menu and in-window commands from
    /// drifting apart.
    fn action_button(
        &self,
        id: &'static str,
        label: &str,
        action: impl Fn(&mut Ide, &mut Context<Ide>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id)
            .debug_selector(move || id.to_string())
            .px_3()
            .py_1()
            .mx_1()
            .rounded_md()
            .bg(rgb(TOOLBAR))
            .hover(|s| s.bg(rgb(0xE8E8ED)))
            .active(|s| s.bg(rgb(SEL_BG)))
            .cursor_pointer()
            .text_color(rgb(FG))
            .child(label.to_string())
            .on_click(cx.listener(move |this: &mut Ide, _ev, _window, cx| {
                action(this, cx);
                cx.notify();
            }))
    }
}

/// The code editor pane.
impl Ide {
    fn scrollbar_overlays(
        &self,
        pane: &'static str,
        handle: &ScrollHandle,
        fixed_to_viewport: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let viewport = handle.bounds().size;
        let max = handle.max_offset();
        let offset = handle.offset();
        // Most overlays live inside the scrolled area, so shift them back by
        // the scroll offset. The editor overlay is outside its viewport and
        // stays fixed there, avoiding interference with content measurement.
        let overlay = div()
            .debug_selector(move || format!("scrollbars-{}", pane))
            .absolute()
            .left(if fixed_to_viewport {
                px(0.0)
            } else {
                -offset.x
            })
            .top(if fixed_to_viewport {
                px(0.0)
            } else {
                -offset.y
            })
            .w(viewport.width)
            .h(viewport.height)
            .child(if max.y > px(0.0) {
                let track = (f32::from(viewport.height) - 20.0).max(24.0);
                let thumb = (track * f32::from(viewport.height)
                    / (f32::from(viewport.height) + f32::from(max.y)))
                .clamp(24.0, track);
                let travel = track - thumb;
                let top = 2.0 + (-f32::from(offset.y) / f32::from(max.y)) * travel;
                let scroll = handle.clone();
                div()
                    .debug_selector(|| format!("scrollbar-{}-vertical", pane))
                    .absolute()
                    .left(px((f32::from(viewport.width) - 10.0).max(0.0)))
                    .top(px(2.0))
                    .w(px(8.0))
                    .h(px(track))
                    .rounded_full()
                    .bg(rgb(0xE5E5EA))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top(px(top - 2.0))
                            .w(px(8.0))
                            .h(px(thumb))
                            .debug_selector(move || format!("scrollbar-{}-thumb", pane))
                            .rounded_full()
                            .bg(rgb(0x8E8E93))
                            .hover(|s| s.bg(rgb(0x636366)))
                            .cursor_pointer()
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(
                                    move |this: &mut Ide, ev: &MouseDownEvent, _win, cx| {
                                        cx.stop_propagation();
                                        this.scrollbar_drag = Some(ScrollbarDrag {
                                            pane,
                                            vertical: true,
                                            pointer_start: f32::from(ev.position.y),
                                            offset_start: f32::from(scroll.offset().y),
                                            max_offset: f32::from(scroll.max_offset().y),
                                            thumb_travel: travel,
                                        });
                                    },
                                ),
                            ),
                    )
            } else {
                div()
            });

        overlay.child(if max.x > px(0.0) {
            let track = (f32::from(viewport.width) - 20.0).max(24.0);
            let thumb = (track * f32::from(viewport.width)
                / (f32::from(viewport.width) + f32::from(max.x)))
            .clamp(24.0, track);
            let travel = track - thumb;
            let left = 2.0 + (-f32::from(offset.x) / f32::from(max.x)) * travel;
            let scroll = handle.clone();
            div()
                .debug_selector(|| format!("scrollbar-{}-horizontal", pane))
                .absolute()
                .left(px(2.0))
                .top(px((f32::from(viewport.height) - 10.0).max(0.0)))
                .w(px(track))
                .h(px(8.0))
                .rounded_full()
                .bg(rgb(0xE5E5EA))
                .child(
                    div()
                        .absolute()
                        .left(px(left - 2.0))
                        .top_0()
                        .w(px(thumb))
                        .h(px(8.0))
                        .debug_selector(move || format!("scrollbar-{}-thumb", pane))
                        .rounded_full()
                        .bg(rgb(0x8E8E93))
                        .hover(|s| s.bg(rgb(0x636366)))
                        .cursor_pointer()
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this: &mut Ide, ev: &MouseDownEvent, _win, cx| {
                                cx.stop_propagation();
                                this.scrollbar_drag = Some(ScrollbarDrag {
                                    pane,
                                    vertical: false,
                                    pointer_start: f32::from(ev.position.x),
                                    offset_start: f32::from(scroll.offset().x),
                                    max_offset: f32::from(scroll.max_offset().x),
                                    thumb_travel: travel,
                                });
                            }),
                        ),
                )
        } else {
            div()
        })
    }

    fn update_scrollbar_drag(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = &self.scrollbar_drag else {
            return;
        };
        if !ev.dragging() {
            return;
        }
        let pointer = if drag.vertical {
            f32::from(ev.position.y)
        } else {
            f32::from(ev.position.x)
        };
        let offset = drag.offset_start
            - (pointer - drag.pointer_start) * drag.max_offset / drag.thumb_travel.max(1.0);
        let handle = match drag.pane {
            "editor" => self.editor_scroll.clone(),
            "designer" => self.designer_scroll.clone(),
            "toolbox" => self.toolbox_scroll.clone(),
            "properties" => self.properties_scroll.clone(),
            _ => self.output_scroll.clone(),
        };
        let mut position = handle.offset();
        if drag.vertical {
            position.y = px(offset.clamp(-drag.max_offset, 0.0));
        } else {
            position.x = px(offset.clamp(-drag.max_offset, 0.0));
        }
        handle.set_offset(position);
        cx.notify();
    }

    fn render_editor(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        // every caret, and the range each one has selected
        let carets: Vec<multi::Caret> = {
            let mut all = vec![multi::Caret {
                cursor: self.cursor,
                anchor: self.anchor,
            }];
            all.extend(self.extra.iter().copied());
            all
        };
        let selections: Vec<editor::Range> = carets
            .iter()
            .map(|c| c.range())
            .filter(|r| !r.is_empty())
            .collect();
        // the find bar's matches and the current one, tinted in the code
        let find_matches: Vec<editor::Range> = self
            .find
            .as_ref()
            .map(|b| b.found.clone())
            .unwrap_or_default();
        let find_current = self.find.as_ref().and_then(|b| b.current);
        let bps = self.breakpoints.lock().unwrap().clone();
        // Code folding: the blocks in the source, and the rows hidden by the
        // ones that are folded. The buffer itself is unchanged, so line
        // numbers, breakpoints and the debugger keep their meaning.
        let folds = code_model::find_folds(&self.lines);
        // the caret is never left on a hidden row: open whatever hides it
        // (typing, moving, find and navigation all reach here)
        while let Some(f) = code_model::folded_block_hiding(&folds, &self.folded, self.cursor.0) {
            self.folded.remove(&f.start);
        }
        // Diagnostics: a syntax error in the module is underlined on its row.
        let diag = self.current_diagnostic();
        // Colouring: the whole module is parsed once, so a block's header and
        // footer lines get their grammar colours.
        let token_rows = highlight::tokenize_module(&self.lines);
        let hidden = code_model::hidden_rows(&folds, &self.folded);
        let fold_of_row: std::collections::HashMap<usize, bool> = folds
            .iter()
            .map(|f| (f.start, self.folded.contains(&f.start)))
            .collect();
        let paused_line = self.paused.as_ref().map(|p| p.line);
        // The rows as drawn: with word wrap on, a long line is several visual
        // rows and the content is no wider than the window; otherwise the width
        // of the longest line is kept so horizontal scrolling can reach it.
        let cols = if self.wrap { self.wrap_cols } else { None };
        let layout = wrap::Layout::build(&self.lines, &hidden, cols);
        let content_width = if cols.is_some() {
            f32::from(self.editor_scroll.bounds().size.width).max(240.0)
        } else {
            // measured with the font's own advance, so the horizontal
            // scrollbar can reach the end of the longest line
            self.lines
                .iter()
                .map(|line| CODE_X + line.chars().count() as f32 * self.char_w + 8.0)
                .fold(240.0_f32, f32::max)
        };
        let mut list = div()
            .id("editor-scroll")
            .debug_selector(|| "editor-content".into())
            .flex()
            .flex_col()
            .flex_none()
            .w(px(content_width))
            .bg(rgb(WINDOW_BG))
            .font_family("Menlo");

        for vr in layout.rows.iter().copied() {
            // a folded block's inner rows are not in the layout at all; a long
            // line is several visual rows, and only the first shows the fold
            // marker and the line number
            let idx = vr.row;
            let line = self.lines[idx].clone();
            let first_piece = vr.seg == 0;
            let lineno = idx + 1;
            let has_bp = bps.contains(&lineno);
            let is_paused = paused_line == Some(lineno);

            // a header that opens a block shows its fold marker: ▾ open, ▸ folded
            let foldable = fold_of_row.contains_key(&idx);
            let fold_marker = match fold_of_row.get(&idx) {
                Some(true) => "\u{25b8}",
                Some(false) => "\u{25be}",
                None => "",
            };

            // the fold marker is its own cell, beside the gutter: a click on it
            // folds the block and does not toggle a breakpoint. A continuation
            // piece of a wrapped line has neither marker nor number.
            let fold_cell = div()
                .id((SharedString::from("fold"), idx * 1000 + vr.seg))
                .debug_selector(move || {
                    if first_piece {
                        format!("fold-{}", idx)
                    } else {
                        String::new()
                    }
                })
                .w(px(14.0))
                .h_full()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(DIM))
                .cursor_pointer()
                .child(SharedString::from(if first_piece {
                    fold_marker
                } else {
                    ""
                }))
                .on_click(
                    cx.listener(move |this: &mut Ide, _ev: &gpui::ClickEvent, _win, cx| {
                        if foldable && first_piece {
                            this.toggle_fold(idx);
                        }
                        cx.notify();
                    }),
                );

            let gutter_text = if !first_piece {
                SharedString::from("")
            } else if has_bp {
                SharedString::from("\u{25cf} ")
            } else {
                SharedString::from(format!("{} ", lineno))
            };
            let mut gutter = div()
                .id((SharedString::from("gutter"), idx * 1000 + vr.seg))
                .w(px(48.0))
                .flex_none()
                .flex()
                .justify_end()
                .items_center()
                .pr_1()
                .text_color(rgb(if has_bp { 0xF14C4C } else { DIM }))
                .cursor_pointer()
                .child(gutter_text);
            gutter = gutter.on_click(cx.listener(
                move |this: &mut Ide, _ev: &gpui::ClickEvent, _win, _cx| {
                    this.toggle_breakpoint(lineno);
                },
            ));

            let seg = vr.seg;
            let code_name = if seg == 0 {
                format!("editor-code-{}", idx)
            } else {
                format!("editor-code-{}-{}", idx, seg)
            };
            let mut code = div()
                .debug_selector(move || code_name.clone())
                .flex()
                .flex_none()
                .pl_2()
                .whitespace_nowrap();
            if is_paused {
                code = code.bg(rgb(SEL_BG));
            }
            let len = line.chars().count();
            // the selected columns of this row for every caret, cut to this piece
            let selected: Vec<(usize, Option<usize>)> = selections
                .iter()
                .filter_map(|r| r.columns_on(idx, len))
                .filter_map(|s| wrap::clip_selection(s, &vr))
                .collect();
            // the carets in this piece
            let caret_cols: Vec<usize> = carets
                .iter()
                .filter(|c| c.cursor.0 == idx)
                .filter_map(|c| wrap::clip_caret(c.cursor.1, &vr))
                .collect();
            // the find matches on this row, as (from, to, is current)
            let found: Vec<(usize, usize, bool)> = find_matches
                .iter()
                .enumerate()
                .filter(|(_, r)| r.start.0 <= idx && idx <= r.end.0)
                .filter_map(|(i, r)| {
                    let from = if r.start.0 == idx { r.start.1 } else { 0 };
                    let to = if r.end.0 == idx { r.end.1 } else { len };
                    (from < to).then_some((from, to, find_current == Some(i)))
                })
                .filter_map(|m| wrap::clip_found(m, &vr))
                .collect();
            let error_from = diag
                .as_ref()
                .filter(|d| d.row == idx)
                .and_then(|d| wrap::clip_error(d.column, &vr));
            let tokens = wrap::slice_tokens(&token_rows[idx], vr.start, vr.end);
            let text_name = format!("{}-{}", idx, vr.seg);
            code = code.child(render_code_line(
                &tokens,
                &selected,
                &caret_cols,
                &found,
                error_from,
                self.char_w,
                text_name,
            ));

            let row_name = if seg == 0 {
                format!("editor-row-{}", idx)
            } else {
                format!("editor-row-{}-{}", idx, seg)
            };
            list = list.child(
                div()
                    .debug_selector(move || row_name.clone())
                    .flex()
                    .flex_none()
                    .w(px(content_width))
                    .h_5()
                    .items_center()
                    .whitespace_nowrap()
                    .child(fold_cell)
                    .child(gutter)
                    .child(code),
            );
        }

        let viewport = div()
            .id("editor")
            .debug_selector(|| "editor-viewport".into())
            .size_full()
            .overflow_scroll()
            .scrollbar_width(px(8.0))
            .track_scroll(&self.editor_scroll)
            .track_focus(&self.editor_focus)
            .on_key_down(cx.listener(|this: &mut Ide, ev: &KeyDownEvent, _win, cx| {
                if this.editor_key(ev, cx) {
                    // keep the caret in view, and stop the key reaching the
                    // window's own shortcuts
                    this.reveal_cursor = true;
                    cx.stop_propagation();
                }
                this.code_object = None;
                cx.notify();
            }))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this: &mut Ide, ev: &MouseDownEvent, win, cx| {
                    // click-to-type: focus the editor and put the caret
                    // under the pointer (or select a word or a line)
                    win.focus(&this.editor_focus, cx);
                    this.code_menu = None;
                    this.code_object = None;
                    this.editor_mouse_down(ev, win);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this: &mut Ide, ev: &MouseMoveEvent, win, cx| {
                if this.editor_mouse_drag(ev, win) {
                    cx.notify();
                }
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this: &mut Ide, _ev: &gpui::MouseUpEvent, _win, _cx| {
                    this.selecting = false;
                }),
            )
            .child(list);

        // Keep the custom scrollbar outside the scrollable element: an overlay
        // inside it is included in GPUI's content-size measurement and can
        // create extra scroll range as it is shifted with the content.
        div()
            .relative()
            .size_full()
            .child(viewport)
            .child(self.scrollbar_overlays("editor", &self.editor_scroll, true, cx))
    }
}

/// The selection's tint behind code.
const SELECTION_BG: u32 = 0xB4D7FF;
/// The tint of a find match, and the stronger tint of the current one.
const FIND_BG: u32 = 0xFFF2A8;
const FIND_CURRENT_BG: u32 = 0xFFB020;

/// One piece of a line of code with its syntax colours, the selected columns
/// (each `(from, to)`; `to` is `None` when the selection runs on into the next
/// line) tinted, and a caret drawn as a thin bar at each of the columns in
/// `carets`. The bars are absolutely positioned at `column * char_w` — they
/// take no space in the row, so the text does not shift as the caret moves
/// (which it does constantly while selecting). `name` names this piece for the
/// visual tests.
fn render_code_line(
    tokens: &[(String, highlight::Tok)],
    selected: &[(usize, Option<usize>)],
    carets: &[usize],
    found: &[(usize, usize, bool)],
    error_from: Option<usize>,
    char_w: f32,
    name: String,
) -> gpui::Div {
    // colour each character by its token, then cut the line wherever a
    // selection, a find match or a caret starts or ends
    let mut colors: Vec<(char, u32)> = Vec::new();
    for (text, kind) in tokens {
        let color = match kind {
            highlight::Tok::Keyword => C_KEYWORD,
            highlight::Tok::Str => C_STRING,
            highlight::Tok::Num => C_NUMBER,
            highlight::Tok::Comment => C_COMMENT,
            highlight::Tok::Ident => C_IDENT,
            highlight::Tok::Punct => C_PUNCT,
        };
        colors.extend(text.chars().map(|c| (c, color)));
    }
    let len = colors.len();
    // per character: selected by any of the carets' selections
    let mut sel = vec![false; len];
    for &(a, b) in selected {
        for s in sel.iter_mut().take(b.unwrap_or(len).min(len)).skip(a) {
            *s = true;
        }
    }
    // per character: 0 no match, 1 a match, 2 the current match
    let mut mark = vec![0u8; len];
    for &(from, to, current) in found {
        for m in mark.iter_mut().take(to.min(len)).skip(from) {
            *m = (*m).max(if current { 2 } else { 1 });
        }
    }
    // the syntax error runs from its column to the end of the row
    let is_error = |i: usize| error_from.is_some_and(|from| i >= from);
    // a caret bar at `col`, floating over the text: it must not push the
    // characters after it sideways
    let caret_bar = |col: usize| {
        let n = name.clone();
        div()
            .absolute()
            .left(px(col as f32 * char_w))
            .top(px((ROW_H - 15.0) / 2.0))
            .flex_none()
            .w(px(1.5))
            .h(px(15.0))
            .bg(rgb(ACCENT))
            .debug_selector(move || format!("editor-caret-{}-{}", n, col))
    };
    // Empty lines have no text child to provide a height. Keep the row at the
    // editor's normal line height so an end-of-file caret is positioned within
    // the row instead of below it.
    let mut row = div()
        .relative()
        .flex()
        .items_center()
        .h(px(ROW_H))
        .flex_none();
    let mut i = 0;
    while i < len {
        let in_sel = sel[i];
        let color = colors[i].1;
        // a run of characters with the same colour, selection, match and error
        let mut j = i + 1;
        while j < len
            && colors[j].1 == color
            && sel[j] == in_sel
            && mark[j] == mark[i]
            && is_error(j) == is_error(i)
        {
            j += 1;
        }
        let text: String = colors[i..j].iter().map(|(c, _)| c).collect();
        let mut span = div().text_color(rgb(color)).child(SharedString::from(text));
        if i == 0 {
            // the piece's first run: where its text starts, for the tests
            let n = name.clone();
            span = span.debug_selector(move || format!("editor-text-{}", n));
        }
        if in_sel {
            span = span.bg(rgb(SELECTION_BG));
        } else if mark[i] == 2 {
            // the current match, stronger than the others
            span = span.bg(rgb(FIND_CURRENT_BG));
        } else if mark[i] == 1 {
            span = span.bg(rgb(FIND_BG));
        }
        if is_error(i) {
            span = span.border_b_2().border_color(rgb(C_ERROR));
        }
        row = row.child(span);
        i = j;
    }
    // the line break is selected: show it as a little space after the text
    if selected.iter().any(|(_, to)| to.is_none()) {
        row = row.child(div().w(px(6.0)).h(px(15.0)).bg(rgb(SELECTION_BG)));
    }
    // Carets are overlaid after the text, never used as a shaping boundary.
    // Splitting a text run at the moving caret can subtly change its measured
    // width and make the line appear to shift as the caret moves.
    for &col in carets {
        row = row.child(caret_bar(col.min(len)));
    }
    row
}

/// The visual form designer: drag controls to move them; the property
/// inspector below edits the selected control; Save Form writes `.oxform`.
impl Ide {
    /// Whether a control and each of its containing TabControls are on their
    /// selected pages. The designer uses this to keep inactive-page controls
    /// out of both the drawing and hit-testing trees.
    fn on_selected_tab_pages(form: &FormSpec, idx: usize) -> bool {
        let mut at = Some(idx);
        while let Some(control) = at {
            if !form.on_selected_page(control) {
                return false;
            }
            at = form.container_of(control);
        }
        true
    }

    fn render_designer(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let form = self.form.clone();
        let selected = self.selected;

        // Do not put an overlay over the form: controls must receive their
        // own mouse events.
        let mut form_area = div()
            .debug_selector(|| "designer-form".into())
            .relative()
            // the form keeps its own size whatever room the designer has:
            // a narrower pane scrolls instead of squeezing it
            .flex_none()
            .w(px(form.width))
            .h(px(form.height))
            .bg(rgb(form.back_color.unwrap_or(FORM_BG)))
            .text_color(rgb(form.fore_color.unwrap_or(0x1A1A1A)))
            .border_1()
            .border_color(rgb(if selected.is_none() {
                ACCENT
            } else {
                CTRL_BORDER
            }))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this: &mut Ide, ev: &MouseDownEvent, win, cx| {
                    // background click selects the form; double-click opens
                    // Form_Load, as in VB
                    this.select(None);
                    win.focus(&this.designer_focus, cx);
                    if ev.click_count >= 2 {
                        this.open_default_event(None, cx);
                    }
                    cx.notify();
                }),
            );

        if !form.picture.is_empty() {
            let picture = self
                .workspace
                .file
                .as_deref()
                .and_then(|file| file.parent())
                .map(|dir| dir.join(&form.picture))
                .unwrap_or_else(|| PathBuf::from(&form.picture));
            form_area = form_area.child(
                img(picture)
                    .debug_selector(|| "designer-form-picture".into())
                    .absolute()
                    .left_0()
                    .top_0()
                    .w(px(form.width))
                    .h(px(form.height))
                    .object_fit(gpui::ObjectFit::Fill),
            );
        }

        // Invisible-at-runtime controls (Timers) appear in the designer as
        // small icons so they can be selected and double-clicked.
        let mut icon_slot = 0.0;
        for idx in oxbasic_ui::gpui_controls::z_order(&form) {
            let mut c = form.controls[idx].clone();
            let is_nonvisual = c.kind.is_nonvisual();
            if !Self::on_selected_tab_pages(&form, idx) {
                continue;
            }
            if !form.shown(idx) && !is_nonvisual {
                continue;
            }
            if is_nonvisual {
                // nonvisual components park in the form's corner
                if c.rect.width <= 0.0 {
                    c.rect.left = form.width - 36.0 - icon_slot * 32.0;
                    c.rect.top = form.height - 36.0;
                    icon_slot += 1.0;
                }
                c.rect.left = c.rect.left.max(0.0);
                c.rect.top = c.rect.top.max(0.0);
                c.rect.width = 28.0;
                c.rect.height = 28.0;
            }
            let mut look = ControlLook::design(&c);
            look.form_size = Some((self.form.width, self.form.height));
            look.form_back_color = self.form.back_color;
            look.form_fore_color = self.form.fore_color;
            look.form_font =
                (self.form.font != oxbasic_ui::FontSpec::default()).then(|| self.form.font.clone());
            look.base_dir = self
                .workspace
                .file
                .as_deref()
                .and_then(|p| p.parent())
                .map(|p| p.to_path_buf());
            // inside a Frame or PictureBox: drawn where its container puts it
            let (ox, oy) = form.form_origin(idx);
            let resolved = form.resolved_rect(idx);
            c.rect = resolved;
            if !is_nonvisual {
                look.origin = Some((ox, oy));
            }
            // and the selection outline follows it there
            let shown_rect = if is_nonvisual {
                c.rect
            } else {
                Rect::new(ox, oy, resolved.width, resolved.height)
            };
            // The designer wires only the control as a whole: the parts
            // inside it (a combo's arrow, a list's rows) are not live here.
            let mut hook = |part: Part,
                            el: gpui::Stateful<gpui::Div>,
                            cx: &mut Context<Ide>|
             -> gpui::Stateful<gpui::Div> {
                if let Part::Tab(page) = part {
                    let selected_page = page as u8 == c.tab;
                    return el
                        .debug_selector(move || {
                            if selected_page {
                                format!("designer-tab-selected-{}-{}", idx, page)
                            } else {
                                format!("designer-tab-{}-{}", idx, page)
                            }
                        })
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this: &mut Ide, _ev: &MouseDownEvent, win, cx| {
                                // Tab headers own their press: select the page
                                // instead of starting a drag on the TabControl.
                                cx.stop_propagation();
                                this.select(Some(idx));
                                this.apply_enum_property(idx, "tab", &page.to_string());
                                win.focus(&this.designer_focus, cx);
                                cx.notify();
                            }),
                        );
                }
                if part != Part::Body {
                    return el;
                }
                el.debug_selector(move || format!("designer-control-{}", idx))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this: &mut Ide, ev: &MouseDownEvent, win, cx| {
                            // A control owns its pointer-down event; otherwise
                            // it bubbles to the form and selects the form.
                            cx.stop_propagation();
                            this.select(Some(idx));
                            win.focus(&this.designer_focus, cx);
                            if ev.click_count >= 2 {
                                // double-click: edit the control's default event
                                this.drag = None;
                                this.open_default_event(Some(idx), cx);
                            } else if !is_nonvisual || this.form.controls[idx].rect.width > 0.0 {
                                this.drag = Some(DesignDrag::Move {
                                    idx,
                                    last_x: f32::from(ev.position.x),
                                    last_y: f32::from(ev.position.y),
                                    moved: false,
                                });
                            }
                            cx.notify();
                        }),
                    )
            };
            form_area = form_area.child(paint_control(&c, &look, &mut hook, cx));
            if selected == Some(idx) {
                // selection outline, drawn over the control (no handlers, so
                // clicks pass through to the control itself)
                form_area = form_area.child(
                    div()
                        .absolute()
                        .left(px(shown_rect.left - 2.0))
                        .top(px(shown_rect.top - 2.0))
                        .w(px(c.rect.width.max(4.0) + 4.0))
                        .h(px(c.rect.height.max(4.0) + 4.0))
                        .border_1()
                        .border_color(rgb(ACCENT))
                        .border_dashed(),
                );
                if self.show_anchor_guides && c.anchors.is_some() {
                    form_area = form_area.children(paint_anchor_guides(&form, idx));
                }
                // ...and VB's eight resize handles. Nonvisual components have
                // fixed-size tray icons instead.
                if !is_nonvisual {
                    for h in ResizeHandle::ALL {
                        let (hx, hy) = h.center(&shown_rect);
                        let sel_name = format!("designer-handle-{}-{}-{}", idx, h.dx, h.dy);
                        form_area = form_area.child(
                            div()
                                .absolute()
                                .debug_selector(move || sel_name.clone())
                                .left(px(hx - RESIZE_HANDLE / 2.0))
                                .top(px(hy - RESIZE_HANDLE / 2.0))
                                .w(px(RESIZE_HANDLE))
                                .h(px(RESIZE_HANDLE))
                                .bg(rgb(PANEL))
                                .border_1()
                                .border_color(rgb(ACCENT))
                                .rounded_sm()
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(
                                        move |this: &mut Ide, ev: &MouseDownEvent, win, cx| {
                                            // the handle owns its pointer-down
                                            // event; a drag from it resizes
                                            cx.stop_propagation();
                                            this.select(Some(idx));
                                            win.focus(&this.designer_focus, cx);
                                            this.drag = Some(DesignDrag::Resize(
                                                idx,
                                                h,
                                                f32::from(ev.position.x),
                                                f32::from(ev.position.y),
                                            ));
                                            cx.notify();
                                        },
                                    ),
                                ),
                        );
                    }
                }
            }
        }

        // the form itself, when it (not a control) is selected, gets VB's
        // sizing handles on its bottom, right and bottom-right edges
        if selected.is_none() {
            let form_rect = Rect {
                left: 0.0,
                top: 0.0,
                width: form.width,
                height: form.height,
            };
            for h in [
                ResizeHandle { dx: 1, dy: 0 },
                ResizeHandle { dx: 0, dy: 1 },
                ResizeHandle { dx: 1, dy: 1 },
            ] {
                let (hx, hy) = h.center(&form_rect);
                let sel_name = format!("designer-handle-form-{}-{}", h.dx, h.dy);
                form_area = form_area.child(
                    div()
                        .absolute()
                        .debug_selector(move || sel_name.clone())
                        .left(px(hx - RESIZE_HANDLE / 2.0))
                        .top(px(hy - RESIZE_HANDLE / 2.0))
                        .w(px(RESIZE_HANDLE))
                        .h(px(RESIZE_HANDLE))
                        .bg(rgb(PANEL))
                        .border_1()
                        .border_color(rgb(ACCENT))
                        .rounded_sm()
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this: &mut Ide, ev: &MouseDownEvent, win, cx| {
                                cx.stop_propagation();
                                this.select(None);
                                win.focus(&this.designer_focus, cx);
                                this.drag = Some(DesignDrag::Resize(
                                    FORM_IDX,
                                    h,
                                    f32::from(ev.position.x),
                                    f32::from(ev.position.y),
                                ));
                                cx.notify();
                            }),
                        ),
                );
            }
        }

        // the designer region tracks mouse movement for dragging; it fills
        // its pane and scrolls a form bigger than that
        div()
            .id("designer")
            .debug_selector(|| "designer-viewport".into())
            .size_full()
            .overflow_scroll()
            .scrollbar_width(px(8.0))
            .track_scroll(&self.designer_scroll)
            .bg(rgb(PANEL))
            .flex()
            .items_start()
            .justify_start()
            // the margin is inside the scrolled content, so the scroll range is
            // only what the form needs beyond the pane: a form that fits shows
            // no bars
            .child(div().flex_none().p_4().child(form_area))
            .child(self.scrollbar_overlays("designer", &self.designer_scroll, false, cx))
    }
    /// A control dragged in the designer is dropped where its top-left
    /// corner is: into the topmost Frame or PictureBox there (not one inside
    /// it), into the content area of a TabControl (on its selected page), or
    /// onto the form. It stays where it is on screen; its `Left`/`Top` become
    /// relative to its new container, as in VB.
    fn drop_into_container(&mut self, idx: usize) {
        if idx >= self.form.controls.len() || self.form.controls[idx].kind == ControlKind::Timer {
            return;
        }
        let (x, y) = self.form.form_origin(idx);
        let target = oxbasic_ui::gpui_controls::z_order(&self.form)
            .into_iter()
            .rev()
            .find(|&j| {
                let c = &self.form.controls[j];
                let (l, t) = self.form.form_origin(j);
                let rect = self.form.resolved_rect(j);
                let in_bounds = x >= l && x < l + rect.width && y >= t && y < t + rect.height;
                let on_tab_page = c.kind != ControlKind::TabControl
                    || y >= t + oxbasic_ui::gpui_controls::TAB_STRIP_H;
                j != idx
                    && c.kind.is_container()
                    && Self::on_selected_tab_pages(&self.form, j)
                    && !self.form.contains(idx, j)
                    && in_bounds
                    && on_tab_page
            });
        let (bx, by) = target.map_or((0.0, 0.0), |j| self.form.form_origin(j));
        let key = target.map(|j| oxbasic_ui::container_key(&self.form.controls[j]));
        let page = target
            .filter(|&j| self.form.controls[j].kind == ControlKind::TabControl)
            .map(|j| self.form.controls[j].tab)
            .unwrap_or(0);
        let c = &mut self.form.controls[idx];
        if c.container != key {
            c.anchors = None;
            c.container = key;
            c.rect.left = (x - bx).round();
            c.rect.top = (y - by).round();
        }
        c.page = page;
    }

    /// Track a designer drag — moving or resizing a control, or resizing the
    /// form — while the button is held. On the workspace root (not just the
    /// designer pane), so a drag keeps working when the pointer crosses into
    /// another pane.
    fn update_designer_drag(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !ev.dragging() {
            self.drag = None;
            return;
        }
        let x = f32::from(ev.position.x);
        let y = f32::from(ev.position.y);
        let drag = match self.drag {
            Some(DesignDrag::Move {
                idx,
                last_x,
                last_y,
                moved,
            }) => {
                // on the form a control stays inside it; in a container it
                // may go past the container's edge (the drop takes it out)
                let floor = if self.form.container_of(idx).is_some() {
                    f32::MIN
                } else {
                    0.0
                };
                let (dx, dy) = (x - last_x, y - last_y);
                if self.form.controls[idx].anchors.is_some() {
                    self.shift_anchor_offsets(idx, dx, dy);
                } else {
                    let c = &mut self.form.controls[idx];
                    c.rect.left = (c.rect.left + dx).max(floor).round();
                    c.rect.top = (c.rect.top + dy).max(floor).round();
                }
                Some(DesignDrag::Move {
                    idx,
                    last_x: x,
                    last_y: y,
                    moved: moved || dx != 0.0 || dy != 0.0,
                })
            }
            Some(DesignDrag::Resize(idx, h, last_x, last_y)) => {
                let (dx, dy) = (h.dx as f32, h.dy as f32);
                if idx == FORM_IDX {
                    // the form's own handles grow its bottom and right edges
                    if dx > 0.0 {
                        self.form.width = (self.form.width + x - last_x).max(MIN_FORM).round();
                    }
                    if dy > 0.0 {
                        self.form.height = (self.form.height + y - last_y).max(MIN_FORM).round();
                    }
                    Some(DesignDrag::Resize(idx, h, x, y))
                } else {
                    if self.form.controls[idx].anchors.is_some() {
                        if dx != 0.0 {
                            self.resize_anchor_offsets(idx, true, x - last_x, h.dx < 0);
                        }
                        if dy != 0.0 {
                            self.resize_anchor_offsets(idx, false, y - last_y, h.dy < 0);
                        }
                        commit_anchor_geometry(&mut self.form, idx);
                        Some(DesignDrag::Resize(idx, h, x, y))
                    } else {
                        let c = &mut self.form.controls[idx];
                        // the right/bottom handles grow the size; the left/top
                        // ones move that edge, keeping the opposite one (and the
                        // form's border) fixed
                        if dx > 0.0 {
                            c.rect.width = (c.rect.width + x - last_x).max(MIN_CONTROL);
                        } else if dx < 0.0 {
                            let mut d = (x - last_x).min(c.rect.width - MIN_CONTROL);
                            if c.rect.left + d < 0.0 {
                                d = -c.rect.left;
                            }
                            c.rect.left += d;
                            c.rect.width -= d;
                        }
                        if dy > 0.0 {
                            c.rect.height = (c.rect.height + y - last_y).max(MIN_CONTROL);
                        } else if dy < 0.0 {
                            let mut d = (y - last_y).min(c.rect.height - MIN_CONTROL);
                            if c.rect.top + d < 0.0 {
                                d = -c.rect.top;
                            }
                            c.rect.top += d;
                            c.rect.height -= d;
                        }
                        c.rect.left = c.rect.left.round();
                        c.rect.top = c.rect.top.round();
                        c.rect.width = c.rect.width.round();
                        c.rect.height = c.rect.height.round();
                        Some(DesignDrag::Resize(idx, h, x, y))
                    }
                }
            }
            None => None,
        };
        let changed = drag.is_some();
        self.drag = drag;
        if changed {
            cx.notify();
        }
    }
}

/// What a pointer drag over the designer is doing to a control.
#[derive(Clone, Copy)]
enum DesignDrag {
    /// Moving the control: its index, the last pointer position, and whether
    /// the pointer actually moved (selection clicks are not geometry edits).
    Move {
        idx: usize,
        last_x: f32,
        last_y: f32,
        moved: bool,
    },
    /// Resizing it with a handle: index, handle, last pointer position.
    Resize(usize, ResizeHandle, f32, f32),
}

/// One of the eight handles of a selected control's outline: offsets (-1, 0
/// or 1) from the control's centre along each axis. `(0, 0)` — the centre —
/// is the control's body, which drags to move it.
#[derive(Clone, Copy)]
struct ResizeHandle {
    dx: i8,
    dy: i8,
}

impl ResizeHandle {
    /// VB's eight handles: the four corners and the side midpoints.
    const ALL: [ResizeHandle; 8] = [
        ResizeHandle { dx: -1, dy: -1 },
        ResizeHandle { dx: 0, dy: -1 },
        ResizeHandle { dx: 1, dy: -1 },
        ResizeHandle { dx: -1, dy: 0 },
        ResizeHandle { dx: 1, dy: 0 },
        ResizeHandle { dx: -1, dy: 1 },
        ResizeHandle { dx: 0, dy: 1 },
        ResizeHandle { dx: 1, dy: 1 },
    ];

    /// Where the handle's square is centred on the control's outline.
    fn center(&self, r: &Rect) -> (f32, f32) {
        let x = r.left + r.width * (self.dx as f32 + 1.0) / 2.0;
        let y = r.top + r.height * (self.dy as f32 + 1.0) / 2.0;
        (x, y)
    }
}

/// A side of the square a resize handle is drawn as, in px.
const RESIZE_HANDLE: f32 = 6.5;
/// The smallest width/height dragging a handle can leave a control with.
const MIN_CONTROL: f32 = 8.0;
/// The smallest width/height the form's own handles can leave it with.
const MIN_FORM: f32 = 60.0;

/// A live program's form, running in its own OS window. In classic VB the
/// form defines the application's window: its controls look and behave as
/// in VB6 (text boxes take typing, list and combo boxes select, a combo's
/// ▾ drops its list) and each user action fires the matching
/// `<ControlName>_<Event>` sub in the running program via the debug
/// session.
struct FormRunner {
    form: FormSpec,
    session: DebugSession,
    /// Which form of the project this window shows (0 in a one-form
    /// program); events and edits are addressed to it.
    form_index: usize,
    /// Run-time state (text, selection, open list, value) per control.
    state: Vec<ControlState>,
    /// What the program drew on the form itself, under its controls.
    form_canvas: oxbasic_ui::canvas::Canvas,
    /// Keyboard focus handles for the controls that take the keyboard.
    focus: HashMap<usize, FocusHandle>,
    /// The running timers, by control: `(interval in ms, serial)`. A timer
    /// whose interval or `Enabled` the program changed is restarted under a
    /// new serial; the task of the old one sees that and ends.
    timers: HashMap<usize, (u64, u64)>,
    timer_serial: u64,
    /// The project's folder, which a PictureBox's `Picture` file name is
    /// relative to (`LoadPicture("logo.png")`).
    base_dir: Option<std::path::PathBuf>,
    /// The modifier keys held at the last press (a MultiSelect list's
    /// Ctrl- and Shift-clicks).
    press_mods: gpui::Modifiers,
    /// The text field a button went down in: moving with it held extends
    /// its selection.
    text_drag: Option<usize>,
    /// The scrollbar a button went down on: moving with it held sets its
    /// `Value` from the pointer's place along the track.
    scroll_drag: Option<usize>,
    /// Where the scrollbar drag began (window position, the value then).
    scroll_start: Option<(gpui::Point<gpui::Pixels>, i32)>,
    /// A DataGrid's horizontal or vertical thumb being dragged.
    grid_scroll_drag: Option<live_input::GridScrollDrag>,
    /// The events the program has handlers for, as `(object, event)` in
    /// lower case: events nobody handles aren't sent. `None` until the
    /// program says (then every event VB raises is sent).
    handlers: Option<HashSet<(String, String)>>,
    /// The focus of the form itself, for keys when no control has it.
    form_focus: FocusHandle,
    /// Mouse capture, as VB does it: the object a button was pressed on
    /// (`None` = the form) gets every move and the release until the
    /// button comes up, wherever the pointer goes.
    pressed: Option<live_input::Press>,
    /// The control that has the keyboard focus, as the program was told
    /// (`GotFocus` / `LostFocus` fire when it changes).
    focused: Option<usize>,
    /// Keys sent to the program whose answer hasn't come back: the window
    /// applies each when the program says whether, and what, it types.
    pending_keys: HashMap<u64, (usize, gpui::Keystroke)>,
    /// The DataGrid cell being typed into, if any (its control and edit).
    cell_edit: Option<(usize, oxbasic_ui::grid_edit::CellEdit)>,
    key_serial: u64,
    /// The window's last inner size, to raise `Form_Resize` when it changes.
    last_size: Option<(f32, f32)>,
    /// The window is the active one (for `Form_Activate`/`Deactivate`).
    active: bool,
    /// Opt-in CPU timings for applying snapshots and building the render tree.
    repaint_trace: bool,
    snapshot_apply_time: TimingSamples,
    render_tree_time: TimingSamples,
    _subscriptions: Vec<gpui::Subscription>,
}

#[derive(Default)]
struct TimingSamples {
    count: u64,
    total: std::time::Duration,
    max: std::time::Duration,
}

impl TimingSamples {
    fn record(&mut self, elapsed: std::time::Duration) {
        self.count += 1;
        self.total += elapsed;
        self.max = self.max.max(elapsed);
    }

    fn report(&self) -> String {
        if self.count == 0 {
            return "n=0".into();
        }
        format!(
            "n={} total={:.3}s avg={:.3}ms max={:.3}ms",
            self.count,
            self.total.as_secs_f64(),
            self.total.as_secs_f64() * 1000.0 / self.count as f64,
            self.max.as_secs_f64() * 1000.0,
        )
    }
}

impl FormRunner {
    /// Print accumulated live-window CPU timings when the form is taken down.
    fn report_repaint_timings(&self) {
        if self.repaint_trace {
            eprintln!(
                "[oxbasic:repaint] form={} snapshot_apply=({}) render_tree=({}); GPU/compositor time is not included",
                self.form.name,
                self.snapshot_apply_time.report(),
                self.render_tree_time.report(),
            );
        }
    }

    fn new(
        form: FormSpec,
        form_index: usize,
        session: DebugSession,
        cx: &mut Context<Self>,
    ) -> FormRunner {
        let state = form.controls.iter().map(ControlState::new).collect();
        let mut focus = HashMap::new();
        for (i, c) in form.controls.iter().enumerate() {
            if c.kind.can_focus() {
                focus.insert(i, cx.focus_handle());
            }
        }
        let mut runner = FormRunner {
            form,
            session,
            form_index,
            state,
            form_canvas: oxbasic_ui::canvas::Canvas::default(),
            focus,
            timers: HashMap::new(),
            timer_serial: 0,
            base_dir: None,
            press_mods: gpui::Modifiers::none(),
            text_drag: None,
            scroll_drag: None,
            scroll_start: None,
            grid_scroll_drag: None,
            handlers: None,
            form_focus: cx.focus_handle(),
            pressed: None,
            focused: None,
            pending_keys: HashMap::new(),
            cell_edit: None,
            key_serial: 0,
            last_size: None,
            active: false,
            repaint_trace: std::env::var_os("OXB_REPAINT_TRACE").is_some(),
            snapshot_apply_time: TimingSamples::default(),
            render_tree_time: TimingSamples::default(),
            _subscriptions: Vec::new(),
        };
        runner.sync_timers(cx);
        runner
    }

    /// Start, stop or restart each Timer so it matches the form: it runs
    /// while `Enabled` and its `Interval` is above 0, and fires
    /// `<Timer>_Timer` (with its `Index`, in a control array) every
    /// interval — as the program sets `Timer1.Enabled` / `Timer1.Interval`.
    fn sync_timers(&mut self, cx: &mut Context<Self>) {
        let wanted: Vec<(usize, Option<u64>)> = self
            .form
            .controls
            .iter()
            .enumerate()
            .filter(|(_, c)| c.kind == ControlKind::Timer)
            .map(|(i, c)| (i, (c.enabled && c.interval_ms > 0).then_some(c.interval_ms)))
            .collect();
        for (i, want) in wanted {
            if want == self.timers.get(&i).map(|t| t.0) {
                continue;
            }
            self.timers.remove(&i);
            let Some(ms) = want else { continue };
            self.timer_serial += 1;
            let serial = self.timer_serial;
            self.timers.insert(i, (ms, serial));
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(ms))
                        .await;
                    let again = this.update(cx, |this, cx| {
                        if this.timers.get(&i).map(|t| t.1) != Some(serial) {
                            return false; // stopped or restarted
                        }
                        this.fire(i, "Timer");
                        cx.notify();
                        true
                    });
                    if !matches!(again, Ok(true)) {
                        break; // window closed, or this timer was replaced
                    }
                }
            })
            .detach();
        }
    }

    /// Fire `<control>_<event>` in the running program (a missing handler
    /// is a no-op there). A control array element's handler also gets its
    /// `Index`.
    fn fire(&self, idx: usize, event: &str) {
        let c = &self.form.controls[idx];
        self.session.send(DebugCommand::Call(
            self.form_index,
            format!("{}_{}", c.name, event),
            c.index.into_iter().collect(),
        ));
    }

    /// Tell the program what the user did, before the event it causes, so
    /// the handler reads the new `Text` / `ListIndex`.
    fn tell(&self, edit: UserEdit) {
        self.session.send(DebugCommand::Edit(self.form_index, edit));
    }

    /// Show the form as the program has changed it: its properties, the
    /// state of the controls it touched, the timers it started or stopped,
    /// and the control it gave the focus to.
    fn show(&mut self, snap: &FormSnapshot, win: &mut Window, cx: &mut Context<Self>) {
        let trace_start = self.repaint_trace.then(std::time::Instant::now);
        // Load / Unload / ZOrder changed the controls: what the window keys
        // by a control's place (focus handles, timers) follows its control
        let before: Vec<(String, Option<i32>)> = self
            .form
            .controls
            .iter()
            .map(|c| (c.name.to_lowercase(), c.index))
            .collect();
        snap.apply_to(&mut self.form, &mut self.state);
        self.form_canvas = snap.form_canvas.clone();
        let after: Vec<(String, Option<i32>)> = self
            .form
            .controls
            .iter()
            .map(|c| (c.name.to_lowercase(), c.index))
            .collect();
        if before != after {
            self.renumber(&before, &after, cx);
        }
        win.set_window_title(&self.form.caption);
        self.sync_timers(cx);
        // `SetFocus`
        if let Some(i) = snap.focus {
            if let Some(handle) = self.focus.get(&i) {
                win.focus(handle, cx);
            }
        }
        if let Some(start) = trace_start {
            self.snapshot_apply_time.record(start.elapsed());
        }
    }

    /// The controls were reordered or some added or removed: keep each
    /// control's focus handle and timer, make handles for new controls, and
    /// forget those of removed ones.
    fn renumber(
        &mut self,
        before: &[(String, Option<i32>)],
        after: &[(String, Option<i32>)],
        cx: &mut Context<Self>,
    ) {
        let old_focus = std::mem::take(&mut self.focus);
        // a running timer's task holds its control's place: the timers
        // start again (sync_timers) at their new places
        self.timers.clear();
        let place = |key: &(String, Option<i32>)| before.iter().position(|k| k == key);
        for (i, key) in after.iter().enumerate() {
            let old = place(key);
            if self.form.controls[i].kind.can_focus() {
                let handle = old
                    .and_then(|o| old_focus.get(&o).cloned())
                    .unwrap_or_else(|| cx.focus_handle());
                self.focus.insert(i, handle);
            }
        }
        self.focused = self
            .focused
            .and_then(|f| before.get(f))
            .and_then(|key| after.iter().position(|k| k == key));
        self.pressed = None;
        self.pending_keys.clear();
    }

    fn close_lists(&mut self, keep: Option<usize>) {
        for (i, s) in self.state.iter_mut().enumerate() {
            if Some(i) != keep {
                s.dropped = false;
            }
        }
    }

    /// Whether pressing `part` of control `idx` clicks it on release (VB
    /// clicks a button, a check box, a label... when the button comes up
    /// over it); a list row and a combo's arrow act on the press instead.
    fn clicks_on_release(&self, idx: usize, part: Part) -> bool {
        let kind = self.form.controls[idx].kind;
        match part {
            Part::ListItem(_) | Part::DropItem(_) | Part::Arrow | Part::Tab(_) => false,
            Part::Field if kind == ControlKind::ComboBox => false,
            // a list's own background (below its rows) raises no Click
            _ if kind == ControlKind::ListBox => false,
            // the text box clicks; it also keeps the caret where it was
            _ => true,
        }
    }

    /// What a press on `part` of control `idx` does by itself, before the
    /// release: a list row is picked (its `Click` follows straight away, as
    /// in VB), a combo's ▾ drops its list.
    fn act_on_press(&mut self, idx: usize, part: Part) {
        let spec = self.form.controls[idx].clone();
        match part {
            Part::Tab(tab) if spec.kind == ControlKind::TabControl => {
                if (tab as usize) < spec.tabs.len() && self.state[idx].tab != tab as u8 {
                    // The event loop applies this edit to the authoritative host,
                    // whose Tab change raises Click; the snapshot updates us.
                    self.tell(UserEdit::Tab {
                        control: idx,
                        tab: tab as u8,
                    });
                }
            }
            Part::Arrow | Part::Field if spec.kind == ControlKind::ComboBox => {
                // The ▾ toggles the list; so does the field of a Dropdown
                // List (Style 2), which can't be typed into.
                if part == Part::Arrow || spec.style == 2 {
                    let open = !self.state[idx].dropped;
                    self.close_lists(Some(idx));
                    self.state[idx].dropped = open;
                    if open {
                        self.fire(idx, "DropDown");
                    }
                } else {
                    self.close_lists(None);
                }
            }
            Part::ListItem(i) | Part::DropItem(i) => {
                // MultiSelect: a click (Simple, 1) or a Ctrl-click
                // (Extended, 2) toggles the row; Extended's plain click
                // selects just it
                if spec.kind == ControlKind::ListBox && spec.multi_select != 0 {
                    let ctrl = self.press_mods.control || self.press_mods.platform;
                    let shift = self.press_mods.shift;
                    if spec.multi_select == 1 || ctrl {
                        self.toggle_row(idx, i);
                    } else if shift {
                        // Extended + Shift: the rows from the focused one
                        let from = self.state[idx].list_index.unwrap_or(i);
                        let (a, b) = (from.min(i), from.max(i));
                        self.state[idx].selected = (a..=b).collect();
                        self.state[idx].list_index = Some(i);
                        self.tell_selected(idx);
                        self.fire(idx, "Click");
                    } else {
                        self.state[idx].selected = vec![i];
                        self.state[idx].list_index = Some(i);
                        self.tell_selected(idx);
                        self.fire(idx, "Click");
                    }
                    return;
                }
                let was = self.state[idx].text.clone();
                self.state[idx].pick(&spec, i);
                self.close_lists(None);
                self.tell(UserEdit::Pick {
                    control: idx,
                    index: i,
                });
                if spec.kind == ControlKind::ComboBox && self.state[idx].text != was {
                    self.fire(idx, "Change");
                }
                self.fire(idx, "Click");
            }
            _ => self.close_lists(None),
        }
    }

    /// The release clicked control `idx`: a CheckBox toggles, an
    /// OptionButton is chosen, and its `Click` runs.
    fn click(&mut self, idx: usize) {
        let spec = self.form.controls[idx].clone();
        if spec.kind.has_value() {
            // A click toggles a CheckBox (0 <-> 1; a grayed one is
            // checked) and selects an OptionButton, clearing the others.
            let value = match spec.kind {
                ControlKind::CheckBox if self.state[idx].value == 1 => 0,
                ControlKind::CheckBox => 1,
                _ => 1,
            };
            set_value(&self.form, &mut self.state, idx, value);
            self.tell(UserEdit::Value {
                control: idx,
                value,
            });
        }
        self.fire(idx, "Click");
    }

    /// Handle a keystroke in control `idx`. Returns whether it changed.
    fn key(&mut self, idx: usize, ks: &gpui::Keystroke) -> bool {
        let spec = self.form.controls[idx].clone();
        let editable = match spec.kind {
            ControlKind::TextBox => true,
            ControlKind::ComboBox => spec.style != 2,
            ControlKind::ListBox => return self.list_key(idx, ks),
            _ => false,
        };
        if !editable {
            return false;
        }
        let typed = ks_text(ks);
        let m = &ks.modifiers;
        if m.platform || m.control {
            return false;
        }
        let (changed, moved) = self.state[idx].edit_key(&spec, &ks.key, typed.as_deref(), m.shift);
        if changed {
            self.state[idx].list_index = None;
            self.tell(UserEdit::Text {
                control: idx,
                text: self.state[idx].text.clone(),
            });
        }
        if changed || moved {
            // after the text: SelStart / SelLength, as the program reads them
            self.tell(UserEdit::Caret {
                control: idx,
                caret: self.state[idx].caret,
                anchor: self.state[idx].anchor,
            });
        }
        if changed {
            self.fire(idx, "Change");
        }
        changed || moved
    }

    /// Up / Down (and Space, in a MultiSelect list) in a ListBox: move the
    /// focused row, picking it in a one-row list, as VB does.
    fn list_key(&mut self, idx: usize, ks: &gpui::Keystroke) -> bool {
        let spec = self.form.controls[idx].clone();
        let n = spec.items.len();
        if n == 0 {
            return false;
        }
        let at = self.state[idx].list_index;
        let to = match ks.key.as_str() {
            "up" => at.map_or(0, |i| i.saturating_sub(1)),
            "down" => at.map_or(0, |i| (i + 1).min(n - 1)),
            "home" => 0,
            "end" => n - 1,
            "space" if spec.multi_select != 0 => {
                let row = at.unwrap_or(0);
                self.toggle_row(idx, row);
                return true;
            }
            _ => return false,
        };
        if Some(to) == at {
            return false;
        }
        if spec.multi_select == 0 {
            self.act_on_press(idx, Part::ListItem(to));
        } else {
            // the focus moves; the selection stays (Space toggles it)
            self.state[idx].list_index = Some(to);
            self.tell_selected(idx);
        }
        true
    }

    /// A MultiSelect list's row `row` is selected or not, the other way
    /// round, and has the focus.
    fn toggle_row(&mut self, idx: usize, row: usize) {
        let s = &mut self.state[idx];
        if let Some(p) = s.selected.iter().position(|&r| r == row) {
            s.selected.remove(p);
        } else {
            s.selected.push(row);
            s.selected.sort_unstable();
        }
        s.list_index = Some(row);
        self.tell_selected(idx);
        self.fire(idx, "Click");
    }

    fn tell_selected(&self, idx: usize) {
        self.tell(UserEdit::Selected {
            control: idx,
            rows: self.state[idx].selected.clone(),
            index: self.state[idx].list_index,
        });
    }
}

impl Drop for FormRunner {
    fn drop(&mut self) {
        self.report_repaint_timings();
    }
}

/// The property inspector: the selected control's properties, or the
/// form's when nothing is selected. Text properties apply as you type;
/// `Name` is validated and applied on Enter / leaving the field, because a
/// rename also rewrites the control's event handlers in the code.
impl Ide {
    /// Whether an inspector field stores a numeric value rather than text,
    /// a color, or a selected enum value.
    fn is_numeric_prop(idx: usize, key: &str) -> bool {
        if idx == PROJECT_IDX {
            return false;
        }
        if idx == FORM_IDX {
            return matches!(key, "width" | "height" | "fontsize");
        }
        matches!(
            key,
            "left"
                | "top"
                | "width"
                | "height"
                | "interval"
                | "min"
                | "max"
                | "smallchange"
                | "largechange"
                | "rows"
                | "cols"
                | "fixedrows"
                | "fixedcols"
                | "maxlength"
                | "tabindex"
                | "value"
                | "index"
                | "fontsize"
                | "leftoffset"
                | "rightoffset"
                | "topoffset"
                | "bottomoffset"
        )
    }

    /// Accept valid prefixes while typing (including an empty field, a
    /// trailing decimal point, or a leading minus sign for signed integers).
    fn numeric_edit_is_valid(key: &str, value: &str) -> bool {
        let signed = matches!(
            key,
            "left"
                | "top"
                | "leftoffset"
                | "rightoffset"
                | "topoffset"
                | "bottomoffset"
                | "min"
                | "max"
                | "value"
        );
        let decimal = matches!(
            key,
            "left"
                | "top"
                | "width"
                | "height"
                | "leftoffset"
                | "rightoffset"
                | "topoffset"
                | "bottomoffset"
                | "fontsize"
        );
        let mut has_decimal = false;
        for (index, ch) in value.chars().enumerate() {
            if ch.is_ascii_digit() {
                continue;
            }
            if ch == '-' && signed && index == 0 {
                continue;
            }
            if ch == '.' && decimal && !has_decimal {
                has_decimal = true;
                continue;
            }
            return false;
        }
        true
    }

    /// Properties whose inspector value is a Boolean choice rather than free text.
    fn is_boolean_prop(&self, idx: usize, key: &str) -> bool {
        if idx == PROJECT_IDX {
            return false;
        }
        if idx == FORM_IDX {
            return (key.starts_with("font.")
                && matches!(
                    key,
                    "font.bold" | "font.italic" | "font.underline" | "font.strikethrough"
                ))
                || matches!(
                    key,
                    "keypreview"
                        | "fontbold"
                        | "fontitalic"
                        | "fontunderline"
                        | "fontstrikethru"
                        | "visible"
                );
        }
        if key.starts_with("font.") {
            return matches!(
                key,
                "font.bold" | "font.italic" | "font.underline" | "font.strikethrough"
            );
        }
        if matches!(key, "editable") {
            return true;
        }
        (key == "value"
            && self
                .form
                .controls
                .get(idx)
                .is_some_and(|control| control.kind == ControlKind::OptionButton))
            || matches!(
                key,
                "enabled"
                    | "visible"
                    | "tabstop"
                    | "locked"
                    | "multiline"
                    | "stretch"
                    | "autosize"
                    | "diagonal"
                    | "sorted"
                    | "fontbold"
                    | "fontitalic"
                    | "fontunderline"
                    | "fontstrikethru"
            )
    }

    fn property_choices(&self, idx: usize, key: &str) -> Option<Vec<(String, String)>> {
        if let Some((_, kind)) = layout_mode_property(key) {
            self.form.controls.get(idx)?;
            let (fixed_label, anchored_label, fixed_value) = match kind {
                AxisModeKind::Position => ("Absolute", "Anchored", "absolute"),
                AxisModeKind::Size => ("Fixed", "Anchored", "fixed"),
            };
            return Some(vec![
                (fixed_label.into(), fixed_value.into()),
                (anchored_label.into(), "anchored".into()),
            ]);
        }
        if let Some((side, _)) = anchor_property(key).filter(|(_, anchor)| *anchor) {
            self.form.controls.get(idx)?;
            let edges: &[AnchorEdge] = if matches!(side, "left" | "right") {
                &[AnchorEdge::Left, AnchorEdge::Right]
            } else {
                &[AnchorEdge::Top, AnchorEdge::Bottom]
            };
            let mut choices = vec![("None".into(), "none".into())];
            let current = self.form.controls[idx]
                .anchors
                .as_ref()
                .and_then(|anchors| match side {
                    "left" => anchors.left.as_ref(),
                    "right" => anchors.right.as_ref(),
                    "top" => anchors.top.as_ref(),
                    _ => anchors.bottom.as_ref(),
                });
            for edge in edges {
                let edge_name = anchor_edge_name(*edge);
                choices.push((format!("Form.{edge_name}"), format!("|{edge_name}")));
                choices.extend(
                    self.form
                        .controls
                        .iter()
                        .enumerate()
                        .filter(|(target_idx, _)| *target_idx != idx)
                        .map(|(_, target)| {
                            let name = oxbasic_ui::container_key(target);
                            (format!("{name}.{edge_name}"), format!("{name}|{edge_name}"))
                        }),
                );
            }
            if let Some(anchor) = current {
                let value = format!(
                    "{}|{}",
                    anchor.target.as_deref().unwrap_or(""),
                    anchor_edge_name(anchor.edge)
                );
                if !choices
                    .iter()
                    .any(|(_, existing)| existing.eq_ignore_ascii_case(&value))
                {
                    choices.push((value.clone(), value));
                }
            }
            return Some(choices);
        }
        if anchor_property(key).is_some_and(|(_, is_anchor)| !is_anchor) {
            self.form.controls.get(idx)?;
            return None;
        }
        if self.is_boolean_prop(idx, key) {
            return Some(
                [("True", "True"), ("False", "False")]
                    .into_iter()
                    .map(|(label, value)| (label.to_string(), value.to_string()))
                    .collect(),
            );
        }
        if key == "container" {
            let control = self.form.controls.get(idx)?;
            let mut choices = vec![("Form".to_string(), String::new())];
            choices.extend(
                self.form
                    .controls
                    .iter()
                    .enumerate()
                    .filter(|(candidate_idx, candidate)| {
                        candidate.kind.is_container()
                            && *candidate_idx != idx
                            && !self.form.contains(idx, *candidate_idx)
                    })
                    .map(|(_, candidate)| {
                        let name = oxbasic_ui::container_key(candidate);
                        (name.clone(), name)
                    }),
            );
            // Keep a currently assigned legacy target visible even if the
            // control graph has since changed and it is no longer valid.
            if let Some(current) = control.container.as_deref() {
                if !choices
                    .iter()
                    .any(|(_, value)| value.eq_ignore_ascii_case(current))
                {
                    choices.push((current.to_string(), current.to_string()));
                }
            }
            return Some(choices);
        }
        if key == "tab" {
            let tabs = self.form.controls.get(idx)?.tabs.as_slice();
            if !tabs.is_empty() {
                return Some(
                    tabs.iter()
                        .enumerate()
                        .map(|(index, caption)| (caption.clone(), index.to_string()))
                        .collect(),
                );
            }
            return None;
        }
        if key == "page" {
            let parent = self.form.container_of(idx)?;
            let tabs = &self.form.controls[parent].tabs;
            if self.form.controls[parent].kind == ControlKind::TabControl && !tabs.is_empty() {
                return Some(
                    tabs.iter()
                        .enumerate()
                        .map(|(index, caption)| (caption.clone(), index.to_string()))
                        .collect(),
                );
            }
            return None;
        }
        let choices: &[(&str, &str)] = match key {
            "method" => &[("GET", "GET"), ("POST", "POST")],
            "style" => &[
                ("Dropdown Combo", "0"),
                ("Simple Combo", "1"),
                ("Dropdown List", "2"),
            ],
            "scrollbars" | "gridscrollbars" => &[
                ("None", "0"),
                ("Horizontal", "1"),
                ("Vertical", "2"),
                ("Both", "3"),
            ],
            "multiselect" => &[("None", "0"), ("Simple", "1"), ("Extended", "2")],
            "orientation" => &[("Horizontal", "0"), ("Vertical", "1")],
            "shape" => &[
                ("Rectangle", "0"),
                ("Square", "1"),
                ("Oval", "2"),
                ("Circle", "3"),
                ("Rounded Rectangle", "4"),
                ("Rounded Square", "5"),
            ],
            "fillstyle" => &[
                ("Solid", "0"),
                ("Transparent", "1"),
                ("Horizontal", "2"),
                ("Vertical", "3"),
                ("Upward Diagonal", "4"),
                ("Downward Diagonal", "5"),
                ("Cross", "6"),
                ("Diagonal Cross", "7"),
            ],
            _ => return None,
        };
        Some(
            choices
                .iter()
                .map(|(label, value)| (label.to_string(), value.to_string()))
                .collect(),
        )
    }

    fn toggle_prop_dropdown(&mut self, idx: usize, key: &'static str) {
        self.color_picker = None;
        self.prop_dropdown = if self.prop_dropdown == Some((idx, key)) {
            None
        } else {
            Some((idx, key))
        };
    }

    /// The current value of inspector property `key` for `idx` (a control
    /// index, or [`FORM_IDX`]).
    fn anchor_target_rect(&self, anchor: &EdgeAnchor) -> Rect {
        anchor_target_rect(&self.form, anchor)
    }

    fn shift_anchor_offsets(&mut self, idx: usize, dx: f32, dy: f32) {
        let Some(anchors) = self
            .form
            .controls
            .get_mut(idx)
            .and_then(|control| control.anchors.as_mut())
        else {
            return;
        };
        if let Some(anchor) = anchors.left.as_mut() {
            anchor.offset += dx;
        }
        if let Some(anchor) = anchors.right.as_mut() {
            anchor.offset += dx;
        }
        if let Some(anchor) = anchors.top.as_mut() {
            anchor.offset += dy;
        }
        if let Some(anchor) = anchors.bottom.as_mut() {
            anchor.offset += dy;
        }
    }

    fn resize_anchor_offsets(
        &mut self,
        idx: usize,
        horizontal: bool,
        delta: f32,
        move_start: bool,
    ) {
        let Some(anchors) = self
            .form
            .controls
            .get_mut(idx)
            .and_then(|control| control.anchors.as_mut())
        else {
            return;
        };
        if horizontal {
            if move_start {
                if let Some(anchor) = anchors.left.as_mut() {
                    anchor.offset += delta;
                } else if let Some(anchor) = anchors.right.as_mut() {
                    anchor.offset += delta;
                }
            } else if let Some(anchor) = anchors.right.as_mut() {
                anchor.offset += delta;
            }
        } else if move_start {
            if let Some(anchor) = anchors.top.as_mut() {
                anchor.offset += delta;
            } else if let Some(anchor) = anchors.bottom.as_mut() {
                anchor.offset += delta;
            }
        } else if let Some(anchor) = anchors.bottom.as_mut() {
            anchor.offset += delta;
        }
    }

    fn prop_value(&self, idx: usize, key: &str) -> String {
        if idx == PROJECT_IDX {
            return match key {
                "version" => self.workspace.version.clone(),
                "icon" => self.workspace.icon.clone(),
                "bundleid" => self.workspace.bundle_id.clone(),
                _ => String::new(),
            };
        }
        if idx == FORM_IDX {
            let f = &self.form;
            return match key {
                "name" => f.name.clone(),
                "caption" => f.caption.clone(),
                "width" => format!("{}", f.width),
                "height" => format!("{}", f.height),
                "keypreview" => if f.key_preview { "True" } else { "False" }.to_string(),
                "backcolor" => f
                    .back_system
                    .map(|sys| format!("&H{:08X}&", sys))
                    .or_else(|| f.back_color.map(|v| format!("#{:06X}", v)))
                    .unwrap_or_default(),
                "forecolor" => f
                    .fore_system
                    .map(|sys| format!("&H{:08X}&", sys))
                    .or_else(|| f.fore_color.map(|v| format!("#{:06X}", v)))
                    .unwrap_or_default(),
                "fontname" => f.font.name.clone(),
                "fontsize" => format!("{}", f.font.size),
                "fontbold" => if f.font.bold { "True" } else { "False" }.into(),
                "fontitalic" => if f.font.italic { "True" } else { "False" }.into(),
                "fontunderline" => if f.font.underline { "True" } else { "False" }.into(),
                "fontstrikethru" => if f.font.strikethrough {
                    "True"
                } else {
                    "False"
                }
                .into(),
                "picture" => f.picture.clone(),
                "icon" => f.icon.clone(),
                _ => String::new(),
            };
        }
        let Some(c) = self.form.controls.get(idx) else {
            return String::new();
        };
        let rect = self.form.resolved_rect(idx);
        match key {
            "leftmode" => if c.anchors.as_ref().is_some_and(|a| a.left.is_some()) {
                "anchored"
            } else {
                "absolute"
            }
            .into(),
            "widthmode" => if c
                .anchors
                .as_ref()
                .is_some_and(|a| a.right.as_ref().is_some_and(|edge| edge.stretch))
            {
                "anchored"
            } else {
                "fixed"
            }
            .into(),
            "topmode" => if c.anchors.as_ref().is_some_and(|a| a.top.is_some()) {
                "anchored"
            } else {
                "absolute"
            }
            .into(),
            "heightmode" => if c
                .anchors
                .as_ref()
                .is_some_and(|a| a.bottom.as_ref().is_some_and(|edge| edge.stretch))
            {
                "anchored"
            } else {
                "fixed"
            }
            .into(),
            "leftanchor" => anchor_value(c.anchors.as_ref().and_then(|a| a.left.as_ref())),
            "rightanchor" => anchor_value(c.anchors.as_ref().and_then(|a| a.right.as_ref())),
            "topanchor" => anchor_value(c.anchors.as_ref().and_then(|a| a.top.as_ref())),
            "bottomanchor" => anchor_value(c.anchors.as_ref().and_then(|a| a.bottom.as_ref())),
            "leftoffset" => anchor_offset(c.anchors.as_ref().and_then(|a| a.left.as_ref())),
            "rightoffset" => anchor_offset(c.anchors.as_ref().and_then(|a| a.right.as_ref())),
            "topoffset" => anchor_offset(c.anchors.as_ref().and_then(|a| a.top.as_ref())),
            "bottomoffset" => anchor_offset(c.anchors.as_ref().and_then(|a| a.bottom.as_ref())),
            "tabindex" => format!("{}", self.form.tab_index_of(idx)),
            "tabstop" => if c.tab_stop { "True" } else { "False" }.to_string(),
            "enabled" => if c.enabled { "True" } else { "False" }.to_string(),
            "visible" => if c.visible { "True" } else { "False" }.to_string(),
            "locked" => if c.locked { "True" } else { "False" }.to_string(),
            "maxlength" => format!("{}", c.max_length),
            "multiline" => if c.multi_line { "True" } else { "False" }.to_string(),
            "scrollbars" => format!("{}", c.scroll_bars),
            "multiselect" => format!("{}", c.multi_select),
            "sorted" => if c.sorted { "True" } else { "False" }.to_string(),
            "columns" => format!("{}", c.columns),
            "min" => c.scroll_min.to_string(),
            "max" => c.scroll_max.to_string(),
            "smallchange" => c.small_change.to_string(),
            "largechange" => c.large_change.to_string(),
            "orientation" => c.orientation.to_string(),
            "shape" => c.shape_type.to_string(),
            "fillstyle" => c.fill_style.to_string(),
            "path" => c.path.clone(),
            "pattern" => c.pattern.clone(),
            "tabcaptionedit" => c.tabs.get(c.tab as usize).cloned().unwrap_or_default(),
            "tab" => c.tab.to_string(),
            "page" => c.page.to_string(),
            "rows" => c.grid.rows.to_string(),
            "cols" => c.grid.cols.to_string(),
            "fixedrows" => c.grid.fixed_rows.to_string(),
            "fixedcols" => c.grid.fixed_cols.to_string(),
            "gridscrollbars" => c.grid.scroll_bars.to_string(),
            "picture" => c.picture.clone(),
            "stretch" => if c.stretch { "True" } else { "False" }.to_string(),
            "autosize" => if c.auto_size { "True" } else { "False" }.to_string(),
            // blank: on the form itself
            "container" => c.container.clone().unwrap_or_default(),
            "tooltiptext" => c.tool_tip.clone(),
            "mousepointer" => format!("{}", c.mouse_pointer),
            "mouseicon" => c.mouse_icon.clone(),
            "name" => c.name.clone(),
            "caption" => c.caption.clone(),
            "text" => c.text.clone().unwrap_or_default(),
            "items" => c.items.join(", "),
            "left" => format!("{}", rect.left),
            "top" => format!("{}", rect.top),
            "width" => format!("{}", rect.width),
            "height" => format!("{}", rect.height),
            "interval" => format!("{}", c.interval_ms),
            "url" => c
                .http
                .as_ref()
                .map(|http| http.url.clone())
                .unwrap_or_default(),
            "method" => c
                .http
                .as_ref()
                .map(|http| http.method.clone())
                .unwrap_or_else(|| "GET".into()),
            "requesttext" => c
                .http
                .as_ref()
                .map(|http| http.request_text.clone())
                .unwrap_or_default(),
            "headers" => c
                .http
                .as_ref()
                .map(|http| http.headers.clone())
                .unwrap_or_default(),
            "style" => format!("{}", c.style),
            "value" => format!("{}", c.value),
            "index" => c.index.map(|i| i.to_string()).unwrap_or_default(),
            "backcolor" => match c.back_system {
                Some(sys) => format!("&H{:08X}&", sys),
                None => c.color.map(|v| format!("#{:06X}", v)).unwrap_or_default(),
            },
            "forecolor" => match c.fore_system {
                Some(sys) => format!("&H{:08X}&", sys),
                None => c
                    .fore_color
                    .map(|v| format!("#{:06X}", v))
                    .unwrap_or_default(),
            },
            "fontname" => c.font.name.clone(),
            "fontsize" => format!("{}", c.font.size),
            "fontbold" => if c.font.bold { "True" } else { "False" }.to_string(),
            "fontitalic" => if c.font.italic { "True" } else { "False" }.to_string(),
            "fontunderline" => if c.font.underline { "True" } else { "False" }.to_string(),
            "diagonal" => if c.diagonal { "True" } else { "False" }.to_string(),
            "editable" => if c.grid.editable { "True" } else { "False" }.to_string(),
            _ => String::new(),
        }
    }

    /// A colour typed in the inspector: `#RRGGBB`, `&HBBGGRR` (VB's order)
    /// or blank for "the control's usual colour".
    fn parse_color(val: &str) -> Option<Option<u32>> {
        let v = val.trim();
        if v.is_empty() {
            return Some(None);
        }
        if let Some(hex) = v.strip_prefix('#') {
            return u32::from_str_radix(hex, 16)
                .ok()
                .filter(|n| *n <= 0xFF_FFFF)
                .map(Some);
        }
        let hex = v
            .strip_prefix("&H")
            .or_else(|| v.strip_prefix("&h"))
            .map(|h| h.trim_end_matches('&'))?;
        let vb = i64::from_str_radix(hex, 16).ok()?;
        oxbasic_ui::host::from_vb_color(vb).ok().map(Some)
    }

    /// The system colour bits of a colour typed as `&H8000000F&`, if it is
    /// one (so the Properties window and the program keep showing it).
    fn parse_system_color(val: &str) -> Option<u32> {
        let v = val.trim();
        let hex = v
            .strip_prefix("&H")
            .or_else(|| v.strip_prefix("&h"))?
            .trim_end_matches('&');
        let vb = i64::from_str_radix(hex, 16).ok()?;
        oxbasic_ui::host::system_bits(vb)
    }

    /// `True`/`False` (or 1/0) typed in the inspector.
    fn parse_bool(val: &str) -> Option<bool> {
        match val.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "-1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        }
    }

    /// Apply an inspector edit as it is typed. `Name` is not applied here
    /// (see [`Ide::commit_rename`]); numbers apply once they parse.
    fn apply_prop(&mut self, idx: usize, key: &str, val: &str) {
        if idx == PROJECT_IDX {
            // the package settings: text, saved with the project
            let v = val.trim().to_string();
            match key {
                "version" => self.workspace.version = v,
                "icon" => self.workspace.icon = v,
                "bundleid" => self.workspace.bundle_id = v,
                _ => {}
            }
            return;
        }
        let num = val
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0);
        if idx == FORM_IDX {
            match key {
                "caption" => self.form.caption = val.to_string(),
                "width" => self.form.width = num.unwrap_or(self.form.width),
                "height" => self.form.height = num.unwrap_or(self.form.height),
                "keypreview" => {
                    if let Some(b) = Self::parse_bool(val) {
                        self.form.key_preview = b;
                    }
                }
                "backcolor" => {
                    if let Some(color) = Self::parse_color(val) {
                        self.form.back_color = color;
                        self.form.back_system = Self::parse_system_color(val);
                    }
                }
                "forecolor" => {
                    if let Some(color) = Self::parse_color(val) {
                        self.form.fore_color = color;
                        self.form.fore_system = Self::parse_system_color(val);
                    }
                }
                "fontname" => self.form.font.name = val.trim().to_string(),
                "fontsize" => {
                    if let Ok(size) = val.trim().parse::<f32>() {
                        if (1.0..=2048.0).contains(&size) {
                            self.form.font.size = size;
                        }
                    }
                }
                "fontbold" => {
                    self.form.font.bold = Self::parse_bool(val).unwrap_or(self.form.font.bold)
                }
                "fontitalic" => {
                    self.form.font.italic = Self::parse_bool(val).unwrap_or(self.form.font.italic)
                }
                "fontunderline" => {
                    self.form.font.underline =
                        Self::parse_bool(val).unwrap_or(self.form.font.underline)
                }
                "fontstrikethru" => {
                    self.form.font.strikethrough =
                        Self::parse_bool(val).unwrap_or(self.form.font.strikethrough)
                }
                "picture" => self.form.picture = val.trim().to_string(),
                "icon" => self.form.icon = val.trim().to_string(),
                _ => {}
            }
            return;
        }
        // TabIndex moves the control within the order, so it needs the form
        if key == "tabindex" {
            if let Ok(n) = val.trim().parse::<i32>() {
                if n >= 0 && (n as usize) < self.form.controls.len() {
                    self.form.set_tab_index(idx, n);
                }
            }
            return;
        }
        // Container: a Frame, PictureBox or TabControl of the form (blank:
        // the form). Reparenting into a TabControl starts the control on that
        // tab's currently selected page.
        if key == "container" {
            let name = val.trim();
            if name.is_empty() {
                self.form.controls[idx].container = None;
                self.form.controls[idx].page = 0;
                return;
            }
            let (base, index) = oxbasic_ui::split_element(name);
            let target = self
                .form
                .controls
                .iter()
                .position(|c| c.name.eq_ignore_ascii_case(base) && c.index == index);
            if let Some(j) = target {
                let ok = self.form.controls[j].kind.is_container()
                    && j != idx
                    && !self.form.contains(idx, j);
                if ok {
                    self.form.controls[idx].container =
                        Some(oxbasic_ui::container_key(&self.form.controls[j]));
                    self.form.controls[idx].page =
                        if self.form.controls[j].kind == ControlKind::TabControl {
                            self.form.controls[j].tab
                        } else {
                            0
                        };
                }
            }
            return;
        }
        if key == "page" {
            let Some(parent) = self.form.container_of(idx) else {
                return;
            };
            let page_count = self.form.controls[parent].tabs.len();
            if self.form.controls[parent].kind == ControlKind::TabControl {
                if let Ok(page) = val.trim().parse::<usize>() {
                    if page < page_count {
                        self.form.controls[idx].page = page as u8;
                    }
                }
            }
            return;
        }
        if let Some((edge, kind)) = layout_mode_property(key) {
            let current = self.form.resolved_rect(idx);
            let (form_x, form_y) = self.form.form_origin(idx);
            let fixed_value = match kind {
                AxisModeKind::Position => "absolute",
                AxisModeKind::Size => "fixed",
            };
            let local_edge = match edge {
                AnchorEdge::Left => current.left,
                AnchorEdge::Right => current.left + current.width,
                AnchorEdge::Top => current.top,
                AnchorEdge::Bottom => current.top + current.height,
            };
            let slot_value = if val.eq_ignore_ascii_case("anchored") {
                let existing = self.form.controls[idx]
                    .anchors
                    .as_ref()
                    .and_then(|anchors| anchor_for_edge(anchors, edge))
                    .cloned();
                let mut anchor = existing.clone().unwrap_or(EdgeAnchor {
                    target: None,
                    edge,
                    offset: 0.0,
                    stretch: false,
                });
                if existing.is_none() {
                    let target = anchor_target_rect(&self.form, &anchor);
                    let own_edge = local_edge
                        + if matches!(edge, AnchorEdge::Left | AnchorEdge::Right) {
                            form_x
                        } else {
                            form_y
                        };
                    anchor.offset = own_edge - edge_coordinate(target, anchor.edge);
                }
                anchor.stretch = kind == AxisModeKind::Size;
                Some(anchor)
            } else if val.eq_ignore_ascii_case(fixed_value) {
                None
            } else {
                return;
            };
            let anchors = self.form.controls[idx]
                .anchors
                .get_or_insert_with(ControlAnchors::default);
            let switching_to_fixed = slot_value.is_none();
            *anchor_slot(anchors, edge) = slot_value;
            if anchors.is_empty() {
                self.form.controls[idx].anchors = None;
            }
            if switching_to_fixed {
                let control = &mut self.form.controls[idx];
                match edge {
                    AnchorEdge::Left => control.rect.left = local_edge,
                    AnchorEdge::Right => {
                        control.rect.width = current.width;
                    }
                    AnchorEdge::Top => control.rect.top = local_edge,
                    AnchorEdge::Bottom => {
                        control.rect.height = current.height;
                    }
                }
            }
            return;
        }
        if let Some((side, is_anchor)) = anchor_property(key) {
            let old = self.form.controls[idx]
                .anchors
                .as_ref()
                .and_then(|anchors| match side {
                    "left" => anchors.left.as_ref(),
                    "right" => anchors.right.as_ref(),
                    "top" => anchors.top.as_ref(),
                    _ => anchors.bottom.as_ref(),
                })
                .cloned();
            if is_anchor {
                let local = self.form.resolved_rect(idx);
                let (origin_x, origin_y) = self.form.form_origin(idx);
                let current = Rect::new(origin_x, origin_y, local.width, local.height);
                if val.eq_ignore_ascii_case("none") {
                    let was_stretch = old.as_ref().is_some_and(|anchor| anchor.stretch);
                    let had_opposite_anchor = self.form.controls[idx].anchors.as_ref().is_some_and(
                        |anchors| match side {
                            "right" => anchors.left.is_some(),
                            "bottom" => anchors.top.is_some(),
                            _ => false,
                        },
                    );
                    if let Some(anchors) = self.form.controls[idx].anchors.as_mut() {
                        match side {
                            "left" => anchors.left = None,
                            "right" => anchors.right = None,
                            "top" => anchors.top = None,
                            _ => anchors.bottom = None,
                        }
                        if anchors.is_empty() {
                            self.form.controls[idx].anchors = None;
                        }
                    }
                    let control = &mut self.form.controls[idx];
                    match side {
                        "left" => control.rect.left = local.left,
                        "right" => {
                            control.rect.left = local.left;
                            if was_stretch || had_opposite_anchor {
                                control.rect.width = local.width;
                            }
                        }
                        "top" => control.rect.top = local.top,
                        "bottom" => {
                            control.rect.top = local.top;
                            if was_stretch || had_opposite_anchor {
                                control.rect.height = local.height;
                            }
                        }
                        _ => {}
                    }
                    return;
                }
                let Some(mut replacement) = parse_anchor_value(val) else {
                    return;
                };
                replacement.stretch = old.as_ref().is_some_and(|anchor| anchor.stretch);
                if old.as_ref().is_some_and(|old| {
                    old.target == replacement.target && old.edge == replacement.edge
                }) {
                    replacement.offset = old.as_ref().map_or(0.0, |old| old.offset);
                } else {
                    let target = self.anchor_target_rect(&replacement);
                    let own_edge = match side {
                        "left" => current.left,
                        "right" => current.left + current.width,
                        "top" => current.top,
                        _ => current.top + current.height,
                    };
                    let target_edge = edge_coordinate(target, replacement.edge);
                    replacement.offset = own_edge - target_edge;
                }
                let anchors = self.form.controls[idx]
                    .anchors
                    .get_or_insert_with(ControlAnchors::default);
                match side {
                    "left" => anchors.left = Some(replacement),
                    "right" => anchors.right = Some(replacement),
                    "top" => anchors.top = Some(replacement),
                    _ => anchors.bottom = Some(replacement),
                }
            } else if let Ok(offset) = val.trim().parse::<f32>() {
                if offset.is_finite() {
                    let Some(anchor) =
                        self.form.controls[idx]
                            .anchors
                            .as_mut()
                            .and_then(|anchors| match side {
                                "left" => anchors.left.as_mut(),
                                "right" => anchors.right.as_mut(),
                                "top" => anchors.top.as_mut(),
                                _ => anchors.bottom.as_mut(),
                            })
                    else {
                        return;
                    };
                    anchor.offset = offset;
                }
            }
            return;
        }
        let resolved_before_edit = self.form.resolved_rect(idx);
        let Some(c) = self.form.controls.get_mut(idx) else {
            return;
        };
        match key {
            "caption" => c.caption = val.to_string(),
            "text" => c.text = Some(val.to_string()),
            "items" => {
                c.items = val
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            }
            "left" => {
                if let Some(value) = val.trim().parse::<f32>().ok().filter(|v| v.is_finite()) {
                    if let Some(anchors) = c.anchors.as_mut() {
                        anchors.left = None;
                        if anchors.is_empty() {
                            c.anchors = None;
                        }
                    }
                    c.rect.left = value;
                }
            }
            "top" => {
                if let Some(value) = val.trim().parse::<f32>().ok().filter(|v| v.is_finite()) {
                    if let Some(anchors) = c.anchors.as_mut() {
                        anchors.top = None;
                        if anchors.is_empty() {
                            c.anchors = None;
                        }
                    }
                    c.rect.top = value;
                }
            }
            "width" => {
                c.rect.width = num.unwrap_or(resolved_before_edit.width);
            }
            "height" => {
                c.rect.height = num.unwrap_or(resolved_before_edit.height);
            }
            "interval" => c.interval_ms = val.trim().parse().unwrap_or(c.interval_ms),
            "url" => c.http.get_or_insert_with(Default::default).url = val.to_string(),
            "method" => {
                let method = val.trim().to_ascii_uppercase();
                if matches!(method.as_str(), "GET" | "POST") {
                    c.http.get_or_insert_with(Default::default).method = method;
                }
            }
            "requesttext" => {
                c.http.get_or_insert_with(Default::default).request_text = val.to_string()
            }
            "headers" => c.http.get_or_insert_with(Default::default).headers = val.to_string(),
            "tab" => {
                if let Ok(n) = val.trim().parse::<usize>() {
                    if n < c.tabs.len() {
                        c.tab = n as u8;
                    }
                }
            }
            "min" => {
                if let Ok(n) = val.trim().parse::<i32>() {
                    if n < c.scroll_max {
                        c.scroll_min = n;
                        c.value = c.value.clamp(c.scroll_min, c.scroll_max);
                    } else {
                        self.status = "Min must be less than Max".into();
                    }
                }
            }
            "max" => {
                if let Ok(n) = val.trim().parse::<i32>() {
                    if n > c.scroll_min {
                        c.scroll_max = n;
                        c.value = c.value.clamp(c.scroll_min, c.scroll_max);
                    } else {
                        self.status = "Max must be greater than Min".into();
                    }
                }
            }
            "smallchange" => {
                if let Ok(n) = val.trim().parse::<i32>() {
                    if n >= 1 {
                        c.small_change = n;
                    }
                }
            }
            "largechange" => {
                if let Ok(n) = val.trim().parse::<i32>() {
                    if n >= 1 {
                        c.large_change = n;
                    }
                }
            }
            "orientation" => {
                if let Ok(n @ 0..=1) = val.trim().parse::<u8>() {
                    c.orientation = n;
                }
            }
            "shape" => {
                if let Ok(n @ 0..=5) = val.trim().parse::<u8>() {
                    c.shape_type = n;
                }
            }
            "fillstyle" => {
                if let Ok(n @ 0..=7) = val.trim().parse::<u8>() {
                    c.fill_style = n;
                }
            }
            "path" => {
                let path = val.trim();
                if path.is_empty() || std::path::Path::new(path).is_dir() {
                    c.path = path.to_string();
                    if matches!(c.kind, ControlKind::DirListBox | ControlKind::FileListBox) {
                        let effective = effective_list_directory(path);
                        c.items = oxbasic_ui::list_items(c.kind, &effective, &c.pattern);
                    }
                }
            }
            "pattern" => {
                c.pattern = val.trim().to_string();
                if c.kind == ControlKind::FileListBox {
                    let directory = effective_list_directory(&c.path);
                    c.items = oxbasic_ui::list_items(c.kind, &directory, &c.pattern);
                }
            }
            "tabcaptionedit" => {
                if let Some(caption) = c.tabs.get_mut(c.tab as usize) {
                    *caption = val.to_string();
                }
            }
            "rows" => {
                if let Ok(n @ 1..=10000) = val.trim().parse::<usize>() {
                    if size_is_allowed(n, c.grid.cols) {
                        c.grid.resize(n, c.grid.cols);
                        c.grid.fixed_rows = c.grid.fixed_rows.min(n);
                    } else {
                        self.status = format!(
                            "DataGrid is limited to {} design-time cells",
                            MAX_GRID_CELLS
                        );
                    }
                }
            }
            "cols" => {
                if let Ok(n @ 1..=10000) = val.trim().parse::<usize>() {
                    if size_is_allowed(c.grid.rows, n) {
                        c.grid.resize(c.grid.rows, n);
                        c.grid.fixed_cols = c.grid.fixed_cols.min(n);
                    } else {
                        self.status = format!(
                            "DataGrid is limited to {} design-time cells",
                            MAX_GRID_CELLS
                        );
                    }
                }
            }
            "fixedrows" => {
                if let Ok(n) = val.trim().parse::<usize>() {
                    if n <= c.grid.rows {
                        c.grid.set_fixed_rows(n);
                    }
                }
            }
            "fixedcols" => {
                if let Ok(n) = val.trim().parse::<usize>() {
                    if n <= c.grid.cols {
                        c.grid.set_fixed_cols(n);
                    }
                }
            }
            "editable" => {
                if let Some(b) = Self::parse_bool(val) {
                    c.grid.editable = b;
                }
            }
            "gridscrollbars" => {
                if let Ok(n @ 0..=3) = val.trim().parse::<u8>() {
                    c.grid.scroll_bars = n;
                }
            }
            // Style 0 Dropdown Combo, 1 Simple Combo, 2 Dropdown List; a
            // Simple Combo needs room for its list, so it grows to show it
            "style" => {
                if let Ok(s @ 0..=2) = val.trim().parse::<u8>() {
                    c.style = s;
                    if s == 1 && c.rect.height < 80.0 {
                        c.rect.height = 80.0;
                    }
                }
            }
            // CheckBox 0/1/2; an OptionButton is 0 or 1
            "value" => {
                if c.kind.is_scroll() {
                    if let Ok(v) = val.trim().parse::<i32>() {
                        if (c.scroll_min..=c.scroll_max).contains(&v) {
                            c.value = v;
                        }
                    }
                } else {
                    let max = if c.kind == ControlKind::CheckBox {
                        2
                    } else {
                        1
                    };
                    if let Ok(v) = val.trim().parse::<i32>() {
                        if (0..=max).contains(&v) {
                            c.value = v;
                        }
                    }
                }
            }
            // the array's Index: blank leaves the array
            "index" => {
                if val.trim().is_empty() {
                    c.index = None;
                } else if let Ok(n) = val.trim().parse::<i32>() {
                    if n >= 0 {
                        c.index = Some(n);
                    }
                }
            }
            "enabled" => {
                if let Some(b) = Self::parse_bool(val) {
                    c.enabled = b;
                }
            }
            "visible" => {
                if let Some(b) = Self::parse_bool(val) {
                    c.visible = b;
                }
            }
            "tabstop" => {
                if let Some(b) = Self::parse_bool(val) {
                    c.tab_stop = b;
                }
            }
            "locked" => {
                if let Some(b) = Self::parse_bool(val) {
                    c.locked = b;
                }
            }
            "multiline" => {
                if let Some(b) = Self::parse_bool(val) {
                    c.multi_line = b;
                }
            }
            "maxlength" => c.max_length = val.trim().parse().unwrap_or(c.max_length),
            "scrollbars" => {
                if let Ok(n) = val.trim().parse::<u8>() {
                    if n <= 3 {
                        c.scroll_bars = n;
                    }
                }
            }
            "multiselect" => {
                if let Ok(n) = val.trim().parse::<u8>() {
                    if n <= 2 {
                        c.multi_select = n;
                    }
                }
            }
            "sorted" => {
                if let Some(b) = Self::parse_bool(val) {
                    c.sorted = b;
                }
            }
            "columns" => {
                if let Ok(n) = val.trim().parse::<u8>() {
                    if n <= 32 {
                        c.columns = n;
                    }
                }
            }
            "picture" => c.picture = val.trim().to_string(),
            "stretch" => {
                if let Some(b) = Self::parse_bool(val) {
                    c.stretch = b;
                }
            }
            "autosize" => {
                if let Some(b) = Self::parse_bool(val) {
                    c.auto_size = b;
                }
            }
            "tooltiptext" => c.tool_tip = val.to_string(),
            "mouseicon" => c.mouse_icon = val.trim().to_string(),
            "mousepointer" => {
                if let Ok(n) = val.trim().parse::<i16>() {
                    if (0..=15).contains(&n) || n == 99 {
                        c.mouse_pointer = n;
                    }
                }
            }
            "backcolor" => {
                if let Some(col) = Self::parse_color(val) {
                    c.color = col;
                    c.back_system = Self::parse_system_color(val);
                }
            }
            "forecolor" => {
                if let Some(col) = Self::parse_color(val) {
                    c.fore_color = col;
                    c.fore_system = Self::parse_system_color(val);
                }
            }
            "fontname" => c.font.name = val.trim().to_string(),
            "fontsize" => {
                if let Ok(s) = val.trim().parse::<f32>() {
                    if (1.0..=2048.0).contains(&s) {
                        c.font.size = s;
                    }
                }
            }
            "fontbold" => c.font.bold = Self::parse_bool(val).unwrap_or(c.font.bold),
            "fontitalic" => c.font.italic = Self::parse_bool(val).unwrap_or(c.font.italic),
            "fontunderline" => c.font.underline = Self::parse_bool(val).unwrap_or(c.font.underline),
            _ => {}
        }
    }

    fn apply_enum_property(&mut self, idx: usize, key: &'static str, value: &str) {
        self.prop_bufs.insert((idx, key), value.to_string());
        self.apply_prop(idx, key, value);
        if key == "tab" {
            let caption = self
                .form
                .controls
                .get(idx)
                .and_then(|control| control.tabs.get(control.tab as usize))
                .cloned()
                .unwrap_or_default();
            self.prop_bufs.insert((idx, "tabcaptionedit"), caption);
        }
        self.prop_dropdown = None;
    }

    fn add_tab_page(&mut self, idx: usize) {
        let Some(control) = self.form.controls.get_mut(idx) else {
            return;
        };
        if control.kind != ControlKind::TabControl || control.tabs.len() >= 256 {
            self.status = "A TabControl can have at most 256 pages".into();
            return;
        }
        let page_number = control.tabs.len() + 1;
        control.tabs.push(format!("Page {page_number}"));
        control.tab = (control.tabs.len() - 1) as u8;
        let caption = control.tabs.last().cloned().unwrap_or_default();
        self.prop_bufs.insert((idx, "tabcaptionedit"), caption);
        self.prop_dropdown = None;
    }

    fn remove_tab_page(&mut self, idx: usize, page: usize) {
        let Some(control) = self.form.controls.get_mut(idx) else {
            return;
        };
        if control.kind != ControlKind::TabControl
            || control.tabs.len() <= 1
            || page >= control.tabs.len()
        {
            return;
        }
        let container = control.name.clone();
        control.tabs.remove(page);
        let last_page = control.tabs.len().saturating_sub(1);
        control.tab = if control.tabs.is_empty() {
            0
        } else if control.tab as usize > page {
            control.tab - 1
        } else if control.tab as usize == page {
            (page.min(control.tabs.len() - 1)) as u8
        } else {
            control.tab
        };
        let remaining = control
            .tabs
            .get(control.tab as usize)
            .cloned()
            .unwrap_or_default();
        for child in &mut self.form.controls {
            if child
                .container
                .as_deref()
                .is_some_and(|name| name.eq_ignore_ascii_case(&container))
            {
                if child.page as usize > page {
                    child.page -= 1;
                } else if child.page as usize == page {
                    child.page = page.min(last_page) as u8;
                }
            }
        }
        self.prop_bufs.insert((idx, "tabcaptionedit"), remaining);
        self.prop_dropdown = None;
    }

    fn move_tab_page(&mut self, idx: usize, page: usize, delta: isize) {
        let Some(control) = self.form.controls.get_mut(idx) else {
            return;
        };
        let target = page as isize + delta;
        if control.kind != ControlKind::TabControl
            || page >= control.tabs.len()
            || !(0..control.tabs.len() as isize).contains(&target)
        {
            return;
        }
        let target = target as usize;
        let container = control.name.clone();
        control.tabs.swap(page, target);
        if control.tab as usize == page {
            control.tab = target as u8;
        } else if control.tab as usize == target {
            control.tab = page as u8;
        }
        for child in &mut self.form.controls {
            if child
                .container
                .as_deref()
                .is_some_and(|name| name.eq_ignore_ascii_case(&container))
            {
                if child.page as usize == page {
                    child.page = target as u8;
                } else if child.page as usize == target {
                    child.page = page as u8;
                }
            }
        }
        let caption = self.form.controls[idx]
            .tabs
            .get(self.form.controls[idx].tab as usize)
            .cloned()
            .unwrap_or_default();
        self.prop_bufs.insert((idx, "tabcaptionedit"), caption);
        self.prop_dropdown = None;
    }

    /// Why `new` can't name control `idx` (or the form), if it can't:
    /// it must be a BASIC identifier, not a keyword, and unique on the form.
    fn rename_error(&self, idx: usize, new: &str) -> Option<String> {
        let mut chars = new.chars();
        match chars.next() {
            None => return Some("a name is required".into()),
            Some(c) if !c.is_ascii_alphabetic() => {
                return Some("a name must start with a letter".into());
            }
            _ => {}
        }
        if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Some("use only letters, digits and _".into());
        }
        if new.len() > 40 {
            return Some("a name can be at most 40 characters".into());
        }
        if highlight::is_keyword(new) {
            return Some(format!("\"{}\" is a reserved word", new));
        }
        if idx != FORM_IDX && new.eq_ignore_ascii_case("Form") {
            return Some("\"Form\" names the form's own events".into());
        }
        // A name another control already has is a control array (both in
        // it, with distinct indexes, and the same kind); otherwise taken.
        let me = self.form.controls.get(idx);
        let taken = self.form.controls.iter().enumerate().any(|(i, c)| {
            i != idx
                && c.name.eq_ignore_ascii_case(new)
                && !me.is_some_and(|m| {
                    m.kind == c.kind && m.index.is_some() && c.index.is_some() && m.index != c.index
                })
        }) || (idx != FORM_IDX && self.form.name.eq_ignore_ascii_case(new));
        taken.then(|| format!("\"{}\" is already used on this form", new))
    }

    /// Validate and apply a pending `Name` edit. A control's event
    /// handlers and references in the code are renamed along with it
    /// (`Command1_Click` -> `OkButton_Click`), as VB's designer does.
    /// Returns false (keeping the edit pending) when the name is invalid.
    fn commit_rename(&mut self, idx: usize) -> bool {
        let Some(new) = self
            .prop_bufs
            .get(&(idx, "name"))
            .map(|s| s.trim().to_string())
        else {
            return true;
        };
        let old = self.prop_value(idx, "name");
        if new == old {
            self.rename_error = None;
            return true;
        }
        if let Some(err) = self.rename_error(idx, &new) {
            self.status = format!("cannot rename {}: {}", old, err);
            self.rename_error = Some((idx, err));
            return false;
        }
        self.rename_error = None;
        self.prop_bufs.insert((idx, "name"), new.clone());
        if idx == FORM_IDX {
            // The form's name is the project document's name: the Project
            // panel, the startup object and `Form2.Show` in code all use
            // it. Form *events* stay `Form_<Event>` whatever it is called.
            self.store_active();
            let active = self.workspace.active;
            if let Err(e) = self.workspace.rename(active, &new) {
                self.status = format!("cannot rename {}: {}", old, e);
                self.rename_error = Some((idx, e));
                return false;
            }
            self.form.name = new.clone();
            // other forms' code refers to this form by name (`Form2.Show`)
            let n = self.rename_form_references(&old, &new);
            self.status = if n == 0 {
                format!("renamed form {} to {}", old, new)
            } else {
                format!(
                    "renamed form {} to {} ({} reference(s) updated)",
                    old, new, n
                )
            };
            return true;
        }
        let kind = self.form.controls[idx].kind;
        self.form.controls[idx].name = new.clone();
        // The code follows the name unless other controls still carry the
        // old one (this control just left a control array, or joined one
        // whose handlers already exist).
        let old_still_used = self
            .form
            .controls
            .iter()
            .any(|c| c.name.eq_ignore_ascii_case(&old));
        let new_shared = self
            .form
            .controls
            .iter()
            .enumerate()
            .any(|(i, c)| i != idx && c.name.eq_ignore_ascii_case(&new));
        let n = if old_still_used || new_shared {
            0
        } else {
            let events = events_for_control(kind.basic_name());
            code_model::rename_control(&mut self.lines, &old, &new, &events)
        };
        self.cursor.1 = self.cursor.1.min(self.line_len(self.cursor.0));
        // the rename changed the form too, so it isn't undone from the code
        // editor (that would split the two); undo history from before it
        // would restore the old names, so it is dropped
        if n > 0 {
            self.anchor = None;
            self.extra.clear();
            self.history.clear();
        }
        self.status = if n == 0 {
            format!("renamed {} to {}", old, new)
        } else {
            format!(
                "renamed {} to {} ({} reference(s) updated in code)",
                old, new, n
            )
        };
        true
    }

    /// Drop a pending `Name` edit, restoring the current name.
    fn cancel_rename(&mut self, idx: usize) {
        let current = self.prop_value(idx, "name");
        self.prop_bufs.insert((idx, "name"), current);
        self.rename_error = None;
    }

    /// Commit whatever `Name` edit is pending (another control was
    /// selected, or focus moved away); an invalid one is dropped.
    fn commit_pending_rename(&mut self) {
        let pending: Vec<usize> = self
            .prop_bufs
            .iter()
            .filter(|((i, k), v)| *k == "name" && v.trim() != self.prop_value(*i, "name"))
            .map(|((i, _), _)| *i)
            .collect();
        for idx in pending {
            if !self.commit_rename(idx) {
                self.cancel_rename(idx);
            }
        }
    }

    /// Select control `idx` (or the form, for `None`), committing any
    /// pending rename of the previous selection first.
    fn select(&mut self, idx: Option<usize>) {
        if self.selected != idx {
            self.commit_pending_rename();
        }
        self.component_picker_open = false;
        self.selected = idx;
        // choosing a control or the form leaves the project's settings
        self.project_selected = false;
    }

    /// A key in a project package field (Version, Icon, Bundle Id): a real
    /// single-line edit with a caret, a selection, the clipboard (⌘A ⌘C ⌘X
    /// ⌘V) and scrolling. Enter applies the value, Escape reverts it.
    fn project_field_key(&mut self, key: &'static str, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        use text_field::{Move, Sel};
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        let mut buf = self
            .prop_bufs
            .get(&(PROJECT_IDX, key))
            .cloned()
            .unwrap_or_default();
        let len = buf.chars().count();
        let mut sel = self.prop_sel.get(key).copied().unwrap_or(Sel::at(len));
        // the text may have changed since the selection was kept
        sel = Sel {
            anchor: sel.anchor.min(len),
            caret: sel.caret.min(len),
        };
        let cmd = m.platform || m.control;
        match ks.key.as_str() {
            "enter" => {
                self.apply_prop(PROJECT_IDX, key, &buf);
                self.prop_bufs.insert((PROJECT_IDX, key), buf);
                self.prop_sel.remove(key);
                return;
            }
            "escape" => {
                let v = self.prop_value(PROJECT_IDX, key);
                self.prop_bufs.insert((PROJECT_IDX, key), v);
                self.prop_sel.remove(key);
                return;
            }
            "left" | "right" | "home" | "end" if !cmd => {
                let mv = match ks.key.as_str() {
                    "left" => Move::Left,
                    "right" => Move::Right,
                    "home" => Move::Home,
                    _ => Move::End,
                };
                sel = text_field::move_sel(&buf, sel, mv, m.shift);
            }
            "backspace" => sel = text_field::backspace_sel(&mut buf, sel),
            "delete" => sel = text_field::delete_sel(&mut buf, sel),
            "a" if cmd => sel = text_field::select_all(&buf),
            "c" if cmd => {
                let (a, b) = sel.range();
                let s: String = buf.chars().skip(a).take(b - a).collect();
                if !s.is_empty() {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(s));
                }
                return;
            }
            "x" if cmd => {
                let (a, b) = sel.range();
                let s: String = buf.chars().skip(a).take(b - a).collect();
                if !s.is_empty() {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(s));
                    sel = text_field::delete_selection(&mut buf, sel);
                }
            }
            "v" if cmd => {
                if let Some(paste) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    // a path or version is one line: line breaks are dropped
                    let one_line: String =
                        paste.chars().filter(|c| *c != '\r' && *c != '\n').collect();
                    sel = text_field::insert_over(&mut buf, sel, &one_line);
                }
            }
            _ => {
                if cmd {
                    return;
                }
                match typed_text(ev) {
                    Some(s) => sel = text_field::insert_over(&mut buf, sel, &s),
                    None => return,
                }
            }
        }
        self.prop_bufs.insert((PROJECT_IDX, key), buf.clone());
        // the project takes the value as it is typed (Enter only confirms it)
        self.apply_prop(PROJECT_IDX, key, &buf);
        self.prop_sel.insert(key, sel);
        // the field scrolls so the caret stays in view (about 30 characters show)
        let scroll = self.prop_scroll.get(key).copied().unwrap_or(0);
        let scroll = text_field::scrolled_to_caret(scroll, sel.caret, 30);
        self.prop_scroll.insert(key, scroll);
    }

    /// One keystroke into inspector field `key` of `idx`.
    fn prop_key(
        &mut self,
        idx: usize,
        key: &'static str,
        ev: &KeyDownEvent,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // the project's package fields have their own editor (caret, selection,
        // clipboard, scrolling); the form's and control's rows keep theirs
        if idx == PROJECT_IDX {
            self.project_field_key(key, ev, cx);
            return;
        }

        let ks = &ev.keystroke;
        match ks.key.as_str() {
            "enter" | "tab" => {
                if key != "name" || self.commit_rename(idx) {
                    win.blur(cx);
                }
                return;
            }
            "escape" => {
                if key == "name" {
                    self.cancel_rename(idx);
                } else if Self::is_numeric_prop(idx, key) {
                    self.prop_bufs.insert((idx, key), self.prop_value(idx, key));
                    self.prop_edit_sel.remove(&(idx, key));
                } else {
                    self.prop_bufs.remove(&(idx, key));
                    self.prop_edit_sel.remove(&(idx, key));
                }
                win.blur(cx);
                return;
            }
            _ => {}
        }
        if Self::is_numeric_prop(idx, key) {
            self.prop_key_editable_numeric(idx, key, ev, cx);
            return;
        }
        if ks.modifiers.platform || ks.modifiers.control {
            return;
        }
        let buf = self.prop_bufs.entry((idx, key)).or_default();
        let mut candidate = buf.clone();
        if ks.key == "backspace" {
            candidate.pop();
        } else if let Some(s) = typed_text(ev) {
            candidate.push_str(&s);
        } else {
            return;
        }
        if Self::is_numeric_prop(idx, key) && !Self::numeric_edit_is_valid(key, &candidate) {
            return;
        }
        *buf = candidate;
        let val = buf.clone();
        if key == "name" {
            // validate as you type; the rename itself waits for Enter
            let current = self.prop_value(idx, "name");
            self.rename_error = if val.trim() == current {
                None
            } else {
                self.rename_error(idx, val.trim()).map(|e| (idx, e))
            };
        } else {
            if key == "path" && !val.trim().is_empty() && !std::path::Path::new(val.trim()).is_dir()
            {
                self.status = format!("Path not found: {}", val.trim());
                return;
            }
            self.apply_prop(idx, key, &val);
        }
    }

    fn prop_key_editable_numeric(
        &mut self,
        idx: usize,
        key: &'static str,
        ev: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        use text_field::{Move, Sel};
        let ks = &ev.keystroke;
        let command = ks.modifiers.platform || ks.modifiers.control;
        let mut value = self.prop_bufs.get(&(idx, key)).cloned().unwrap_or_default();
        let len = value.chars().count();
        let mut sel = self
            .prop_edit_sel
            .get(&(idx, key))
            .copied()
            .unwrap_or(Sel::at(len));
        sel.anchor = sel.anchor.min(len);
        sel.caret = sel.caret.min(len);
        match ks.key.as_str() {
            "left" | "right" | "home" | "end" => {
                let movement = match ks.key.as_str() {
                    "left" => Move::Left,
                    "right" => Move::Right,
                    "home" => Move::Home,
                    _ => Move::End,
                };
                sel = text_field::move_sel(&value, sel, movement, ks.modifiers.shift);
            }
            // On a Mac keyboard the key labelled Delete is usually Backspace.
            // Treat it that way at the end of the field, while retaining
            // forward-delete behavior when the caret is before a character.
            "backspace" | "delete" if sel.is_empty() && sel.caret == value.chars().count() => {
                sel = text_field::backspace_sel(&mut value, sel)
            }
            "backspace" => sel = text_field::backspace_sel(&mut value, sel),
            "delete" => sel = text_field::delete_sel(&mut value, sel),
            "a" if command => {
                sel = Sel {
                    anchor: 0,
                    caret: len,
                }
            }
            "c" if command => {
                let (start, end) = sel.range();
                let selected: String = value.chars().skip(start).take(end - start).collect();
                if !selected.is_empty() {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(selected));
                }
                return;
            }
            "x" if command => {
                let (start, end) = sel.range();
                let selected: String = value.chars().skip(start).take(end - start).collect();
                if !selected.is_empty() {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(selected));
                    sel = text_field::delete_selection(&mut value, sel);
                }
            }
            "v" if command => {
                let Some(pasted) = cx.read_from_clipboard().and_then(|item| item.text()) else {
                    return;
                };
                let single_line: String = pasted
                    .chars()
                    .filter(|ch| *ch != '\r' && *ch != '\n')
                    .collect();
                sel = text_field::insert_over(&mut value, sel, &single_line);
            }
            _ => {
                if command {
                    return;
                }
                if let Some(typed) = typed_text(ev) {
                    sel = text_field::insert_over(&mut value, sel, &typed);
                } else {
                    return;
                }
            }
        }
        if !Self::numeric_edit_is_valid(key, &value) {
            return;
        }
        self.prop_bufs.insert((idx, key), value.clone());
        self.prop_edit_sel.insert((idx, key), sel);
        self.apply_prop(idx, key, &value);
    }

    /// The Icon's ▸ button: the native file picker, and the file chosen becomes
    /// the project's icon (applied at once, as Enter would).
    fn choose_icon(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let chosen = match rx.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            };
            if let Some(path) = chosen {
                let _ = this.update(cx, |ide, cx| {
                    let v = path.to_string_lossy().to_string();
                    ide.prop_bufs.insert((PROJECT_IDX, "icon"), v.clone());
                    ide.apply_prop(PROJECT_IDX, "icon", &v);
                    ide.prop_sel.remove("icon");
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn choose_form_resource(&mut self, idx: usize, key: &'static str, cx: &mut Context<Self>) {
        let prompt = match key {
            "icon" => "Choose Form Icon",
            "path" => "Choose Folder",
            "mouseicon" => "Choose Mouse Icon",
            _ if idx == FORM_IDX => "Choose Form Picture",
            _ => "Choose Control Picture",
        };
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: key != "path",
            directories: key == "path",
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn(async move |this, cx| {
            let chosen = match rx.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            };
            if let Some(path) = chosen {
                let _ = this.update(cx, |ide, cx| {
                    let value = path.to_string_lossy().to_string();
                    match (idx, key) {
                        (FORM_IDX, "icon") => ide.form.icon = value.clone(),
                        (FORM_IDX, "picture") => ide.form.picture = value.clone(),
                        (control_idx, "path") => {
                            if let Some(control) = ide.form.controls.get_mut(control_idx) {
                                if !path.is_dir() {
                                    return;
                                }
                                control.path = value.clone();
                                let directory = effective_list_directory(&control.path);
                                control.items = oxbasic_ui::list_items(
                                    control.kind,
                                    &directory,
                                    &control.pattern,
                                );
                            }
                        }
                        (control_idx, "mouseicon") => {
                            if let Some(control) = ide.form.controls.get_mut(control_idx) {
                                control.mouse_icon = value.clone();
                            }
                        }
                        (control_idx, "picture") => {
                            if let Some(control) = ide.form.controls.get_mut(control_idx) {
                                control.picture = value.clone();
                            }
                        }
                        _ => return,
                    }
                    ide.prop_bufs.insert((idx, key), value);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn clear_resource_property(&mut self, idx: usize, key: &'static str, cx: &mut Context<Self>) {
        if !matches!(key, "picture" | "mouseicon" | "path") {
            return;
        }
        if idx == FORM_IDX {
            self.form.picture.clear();
        } else if let Some(control) = self.form.controls.get_mut(idx) {
            match key {
                "picture" => control.picture.clear(),
                "mouseicon" => control.mouse_icon.clear(),
                "path" => {
                    control.path.clear();
                    let effective = oxbasic_ui::volume_names()
                        .into_iter()
                        .next()
                        .unwrap_or_default();
                    control.items =
                        oxbasic_ui::list_items(control.kind, &effective, &control.pattern);
                }
                _ => {}
            }
        }
        self.prop_bufs.insert((idx, key), String::new());
        cx.notify();
    }

    fn tab_manager_row(&mut self, idx: usize, cx: &mut Context<Self>) -> AnyElement {
        let tabs = self
            .form
            .controls
            .get(idx)
            .filter(|control| control.kind == ControlKind::TabControl)
            .map(|control| (control.tabs.clone(), control.tab as usize))
            .unwrap_or_default();
        let mut pages = div().flex().flex_col().gap_1().flex_1().min_w_0();
        for (page, caption) in tabs.0.iter().enumerate() {
            let selected = page == tabs.1;
            let page_row = div()
                .id(SharedString::from(format!("tab-page-{idx}-{page}")))
                .debug_selector(move || format!("tab-page-{page}"))
                .h_6()
                .px_2()
                .flex()
                .items_center()
                .rounded_sm()
                .border_1()
                .border_color(rgb(if selected { ACCENT } else { BORDER }))
                .bg(rgb(if selected { SEL_BG } else { BG }))
                .cursor_pointer()
                .child(format!("{}  {}", page + 1, caption))
                .on_click(cx.listener(move |this: &mut Ide, _ev, win, cx| {
                    win.blur(cx);
                    this.apply_enum_property(idx, "tab", &page.to_string());
                    this.prop_bufs.insert(
                        (idx, "tabcaptionedit"),
                        this.form.controls[idx]
                            .tabs
                            .get(page)
                            .cloned()
                            .unwrap_or_default(),
                    );
                    cx.notify();
                }));
            pages = pages.child(page_row);
        }
        let page_count = tabs.0.len();
        let selected_page = tabs.1;
        let can_add = page_count < 256;
        let can_remove = page_count > 1;
        let can_move_up = selected_page > 0 && selected_page < page_count;
        let can_move_down = selected_page + 1 < page_count;
        let add = div()
            .id(SharedString::from(format!("tab-page-add-{idx}")))
            .debug_selector(|| "tab-page-add".into())
            .h_6()
            .px_2()
            .flex()
            .items_center()
            .rounded_sm()
            .border_1()
            .border_color(rgb(BORDER))
            .bg(rgb(TOOLBAR))
            .text_color(rgb(if can_add { FG } else { DIM }))
            .cursor_pointer()
            .child("+ Add")
            .when(can_add, |button| {
                button.on_click(cx.listener(move |this: &mut Ide, _ev, win, cx| {
                    win.blur(cx);
                    this.add_tab_page(idx);
                    cx.notify();
                }))
            });
        let remove = div()
            .id(SharedString::from(format!("tab-page-remove-{idx}")))
            .debug_selector(|| "tab-page-remove".into())
            .h_6()
            .px_2()
            .flex()
            .items_center()
            .rounded_sm()
            .border_1()
            .border_color(rgb(BORDER))
            .bg(rgb(TOOLBAR))
            .text_color(rgb(if can_remove { FG } else { DIM }))
            .cursor_pointer()
            .child("− Remove")
            .when(can_remove, |button| {
                button.on_click(cx.listener(move |this: &mut Ide, _ev, win, cx| {
                    win.blur(cx);
                    this.remove_tab_page(idx, selected_page);
                    cx.notify();
                }))
            });
        let up = div()
            .id(SharedString::from(format!("tab-page-up-{idx}")))
            .debug_selector(|| "tab-page-up".into())
            .h_6()
            .w(px(28.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded_sm()
            .border_1()
            .border_color(rgb(BORDER))
            .bg(rgb(TOOLBAR))
            .text_color(rgb(if can_move_up { FG } else { DIM }))
            .cursor_pointer()
            .child("↑")
            .when(can_move_up, |button| {
                button.on_click(cx.listener(move |this: &mut Ide, _ev, win, cx| {
                    win.blur(cx);
                    this.move_tab_page(idx, selected_page, -1);
                    cx.notify();
                }))
            });
        let down = div()
            .id(SharedString::from(format!("tab-page-down-{idx}")))
            .debug_selector(|| "tab-page-down".into())
            .h_6()
            .w(px(28.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded_sm()
            .border_1()
            .border_color(rgb(BORDER))
            .bg(rgb(TOOLBAR))
            .text_color(rgb(if can_move_down { FG } else { DIM }))
            .cursor_pointer()
            .child("↓")
            .when(can_move_down, |button| {
                button.on_click(cx.listener(move |this: &mut Ide, _ev, win, cx| {
                    win.blur(cx);
                    this.move_tab_page(idx, selected_page, 1);
                    cx.notify();
                }))
            });
        let toolbar = div()
            .flex()
            .items_center()
            .gap_1()
            .child(add)
            .child(remove)
            .child(up)
            .child(down);
        let mut contents = div().flex().flex_col().gap_1().flex_1().min_w_0();
        if page_count == 0 {
            contents = contents.child(
                div()
                    .h_6()
                    .flex()
                    .items_center()
                    .text_xs()
                    .text_color(rgb(DIM))
                    .child("No pages yet"),
            );
        } else {
            contents = contents.child(pages);
        }
        contents = contents.child(toolbar);
        div()
            .debug_selector(|| "prop-tabmanager-row".into())
            .flex()
            .items_start()
            .gap_2()
            .child(
                div()
                    .w(px(PROP_LABEL_W))
                    .flex_none()
                    .pt_1()
                    .text_size(px(PROP_LABEL_SIZE))
                    .text_color(rgb(DIM))
                    .child("Pages"),
            )
            .child(contents)
            .into_any_element()
    }

    fn open_color_picker(&mut self, idx: usize, key: &'static str, cx: &mut Context<Self>) {
        // Deferred boolean menus render above ordinary elements. Close them
        // before showing the dialog so their choices cannot cover the picker
        // or receive clicks intended for its controls.
        self.prop_dropdown = None;
        if self
            .color_picker
            .is_some_and(|picker| picker.idx == idx && picker.key == key)
        {
            self.color_picker = None;
        } else {
            let initial = Self::parse_color(&self.prop_value(idx, key))
                .flatten()
                .unwrap_or(0x000000);
            let (hue, saturation, value) = rgb_to_hsv(initial);
            self.color_picker = Some(ColorPickerState {
                idx,
                key,
                hue,
                saturation,
                value,
            });
        }
        cx.notify();
    }

    fn update_color_picker(
        &mut self,
        hue: f32,
        saturation: f32,
        value: f32,
        cx: &mut Context<Self>,
    ) {
        if let Some(picker) = &mut self.color_picker {
            picker.hue = hue.clamp(0.0, 360.0);
            picker.saturation = saturation.clamp(0.0, 1.0);
            picker.value = value.clamp(0.0, 1.0);
        }
        cx.notify();
    }

    fn commit_color_picker(&mut self, color: Option<u32>, cx: &mut Context<Self>) {
        let Some(picker) = self.color_picker.take() else {
            return;
        };
        let value = color
            .map(|color| format!("#{color:06X}"))
            .unwrap_or_default();
        self.apply_prop(picker.idx, picker.key, &value);
        self.prop_bufs.insert((picker.idx, picker.key), value);
        self.color_picker = None;
        cx.notify();
    }

    fn prop_row(
        &mut self,
        idx: usize,
        key: &'static str,
        label: &str,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Each field owns its focus handle, so keystrokes always edit the
        // row that was clicked.
        let focus = self
            .prop_focus
            .entry((idx, key))
            .or_insert_with(|| cx.focus_handle())
            .clone();
        let focused = focus.is_focused(win);
        let error = self
            .rename_error
            .as_ref()
            .filter(|(i, _)| key == "name" && *i == idx)
            .map(|(_, e)| e.clone());
        // A field that isn't being edited always shows the live value (so
        // dragging a control updates Left/Top); a rejected name stays put
        // until it is fixed or cancelled.
        if !focused && error.is_none() {
            let v = self.prop_value(idx, key);
            self.prop_bufs.insert((idx, key), v);
        }
        let text = self.prop_bufs.get(&(idx, key)).cloned().unwrap_or_default();
        let shown = if idx == FORM_IDX && key == "icon" && text.trim().is_empty() {
            format!("(Project icon: {})", self.workspace.icon)
        } else {
            text.clone()
        };
        let numeric_edit = focused && Self::is_numeric_prop(idx, key);
        let numeric_sel = numeric_edit.then(|| {
            let len = text.chars().count();
            let sel = self
                .prop_edit_sel
                .get(&(idx, key))
                .copied()
                .unwrap_or_else(|| text_field::Sel::at(len));
            text_field::Sel {
                anchor: sel.anchor.min(len),
                caret: sel.caret.min(len),
            }
        });
        let options = if key == "fontname" && idx != PROJECT_IDX {
            let mut names = win.text_system().all_font_names();
            let current = self.prop_value(idx, key);
            if !current.is_empty() && !names.iter().any(|name| name.eq_ignore_ascii_case(&current))
            {
                names.push(current);
                names.sort_by_key(|name| name.to_lowercase());
            }
            Some(
                names
                    .into_iter()
                    .map(|name| (name.clone(), name))
                    .collect::<Vec<_>>(),
            )
        } else {
            self.property_choices(idx, key)
        };
        if let Some(options) = options {
            let boolean = self.is_boolean_prop(idx, key);
            let font_family_selector = key == "fontname";
            let dropdown_focus = focus.clone();
            let key_choices = options.clone();
            let open = self.color_picker.is_none() && self.prop_dropdown == Some((idx, key));
            let border = if open { ACCENT } else { BORDER };
            let mut control = div()
                .id(SharedString::from(format!("prop-{}-{}", key, idx)))
                .debug_selector(move || format!("prop-{}", key))
                .relative()
                .h_6()
                .px_2()
                .flex()
                .items_center()
                .rounded_sm()
                .border_1()
                .border_color(rgb(border))
                .bg(rgb(BG))
                .track_focus(&focus)
                .cursor_pointer()
                .child(
                    div().flex_1().child(SharedString::from(
                        options
                            .iter()
                            .find(|(_, value)| value.eq_ignore_ascii_case(&shown))
                            .map(|(label, _)| label.as_str())
                            .unwrap_or(shown.as_str())
                            .to_string(),
                    )),
                )
                .child(
                    // Geometry, not a font glyph's baseline, centres the arrow.
                    select_chevron(format!("prop-dropdown-arrow-{key}")),
                )
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this: &mut Ide, _ev: &MouseDownEvent, win, cx| {
                        cx.stop_propagation();
                        win.focus(&dropdown_focus, cx);
                        this.toggle_prop_dropdown(idx, key);
                    }),
                )
                .on_key_down(
                    cx.listener(move |this: &mut Ide, ev: &KeyDownEvent, _win, cx| {
                        let choices = key_choices.clone();
                        let current = this.prop_value(idx, key);
                        let current_index = choices
                            .iter()
                            .position(|(_, value)| value.eq_ignore_ascii_case(&current))
                            .unwrap_or(0);
                        match ev.keystroke.key.as_str() {
                            "escape" => this.prop_dropdown = None,
                            "up" if !choices.is_empty() => {
                                let value = &choices[current_index.saturating_sub(1)].1;
                                this.apply_enum_property(idx, key, value);
                            }
                            "down" if !choices.is_empty() => {
                                let value = &choices[(current_index + 1).min(choices.len() - 1)].1;
                                this.apply_enum_property(idx, key, value);
                            }
                            "enter" | "space"
                                if this.prop_dropdown == Some((idx, key)) && choices.len() == 2 =>
                            {
                                let value = if current_index == 0 {
                                    &choices[1].1
                                } else {
                                    &choices[0].1
                                };
                                this.apply_enum_property(idx, key, value);
                            }
                            "enter" | "space" => this.toggle_prop_dropdown(idx, key),
                            _ => return,
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }),
                );
            if boolean {
                control = control.w(px(120.0)).flex_none();
            } else {
                control = control.flex_1().min_w_0();
            }
            if open {
                let selected = options
                    .iter()
                    .position(|(_, value)| value.eq_ignore_ascii_case(&text));
                let mut menu = div()
                    .id(SharedString::from(format!("prop-choice-menu-{key}-{idx}")))
                    .absolute()
                    .top(px(24.0))
                    .left_0()
                    .right_0()
                    .occlude()
                    .flex()
                    .flex_col()
                    .max_h(px(if font_family_selector { 320.0 } else { 480.0 }))
                    .overflow_y_scroll()
                    .py_1()
                    .rounded_sm()
                    .bg(rgb(WINDOW_BG))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .shadow_md();
                for (choice_index, (choice, value)) in options.iter().enumerate() {
                    let value = value.clone();
                    let choice = choice.clone();
                    let choice_id = format!("prop-{key}-choice-{}", value.to_ascii_lowercase());
                    let choice_debug_id = choice_id.clone();
                    let mut font_preview = gpui::font(value.clone());
                    if Self::parse_bool(&self.prop_value(idx, "fontbold")).unwrap_or(false) {
                        font_preview = font_preview.bold();
                    }
                    if Self::parse_bool(&self.prop_value(idx, "fontitalic")).unwrap_or(false) {
                        font_preview = font_preview.italic();
                    }
                    let row = div()
                        .id(SharedString::from(choice_id))
                        .debug_selector(move || choice_debug_id.clone())
                        .h_6()
                        .px_2()
                        .items_center()
                        .cursor_pointer()
                        .bg(rgb(if selected == Some(choice_index) {
                            SEL_BG
                        } else {
                            WINDOW_BG
                        }))
                        .hover(|style| style.bg(rgb(SEL_BG)))
                        .child(if font_family_selector {
                            div().font(font_preview).child(choice)
                        } else {
                            div().child(choice)
                        })
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this: &mut Ide, _ev: &MouseDownEvent, _win, cx| {
                                cx.stop_propagation();
                                this.apply_enum_property(idx, key, &value);
                                cx.notify();
                            }),
                        );
                    menu = menu.child(row);
                }
                // Menus sit above controls in later property rows (including
                // color swatches), so every menu item remains visible/clickable.
                control = control.child(deferred(menu).with_priority(4));
            }
            let row = div()
                .debug_selector(move || format!("prop-{}-row", key))
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(px(PROP_LABEL_W))
                        .flex_none()
                        .text_size(px(PROP_LABEL_SIZE))
                        .text_color(rgb(DIM))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .child(label.to_string()),
                )
                .child(control);
            return row.into_any_element();
        }
        let border = match (&error, focused) {
            (Some(_), _) => ERROR,
            (None, true) => ACCENT,
            (None, false) => BORDER,
        };
        let focus_click = focus.clone();
        let field_text = if idx == PROJECT_IDX {
            let scroll = self.prop_scroll.get(key).copied().unwrap_or(0);
            shown.chars().skip(scroll).collect::<String>()
        } else {
            shown
        };
        let mut field = div()
            .id(SharedString::from(format!("prop-{}-{}", key, idx)))
            .debug_selector(move || format!("prop-{}", key))
            .flex_1()
            .min_w_0()
            .h_6()
            .px_1()
            .bg(rgb(BG))
            .border_1()
            .border_color(rgb(border))
            .rounded_sm()
            .flex()
            .items_center()
            .overflow_hidden()
            .whitespace_nowrap()
            .track_focus(&focus)
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this: &mut Ide, _ev: &MouseDownEvent, win, cx| {
                    // click-to-edit: give this row keyboard focus
                    cx.stop_propagation();
                    if Self::is_numeric_prop(idx, key) {
                        let len = this.prop_value(idx, key).chars().count();
                        this.prop_edit_sel.insert(
                            (idx, key),
                            text_field::Sel {
                                anchor: len,
                                caret: len,
                            },
                        );
                    }
                    win.focus(&focus_click, cx);
                }),
            )
            .on_key_down(
                cx.listener(move |this: &mut Ide, ev: &KeyDownEvent, win, cx| {
                    this.prop_key(idx, key, ev, win, cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(match numeric_sel {
                Some(selection) => numeric_inspector_content(&field_text, selection),
                None => SharedString::from(field_text).into_any_element(),
            });
        if key == "name" {
            field = field.font_weight(gpui::FontWeight::SEMIBOLD);
        }
        if focused && numeric_sel.is_none() {
            field = field.child(div().flex_none().w(px(1.5)).h(px(14.0)).bg(rgb(ACCENT)));
        }
        let row = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    // labels are a size smaller than the values; wide enough
                    // for the longest (ToolTipText, MousePointer, Font.Name)
                    .w(px(PROP_LABEL_W))
                    .flex_none()
                    .text_size(px(PROP_LABEL_SIZE))
                    .text_color(rgb(DIM))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(label.to_string()),
            )
            .child(field);
        match error {
            Some(err) => div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(row)
                .child(
                    div()
                        .debug_selector(|| "rename-error".into())
                        .pl(px(PROP_LABEL_W + 8.0))
                        .text_xs()
                        .text_color(rgb(ERROR))
                        .child(SharedString::from(err)),
                )
                .into_any_element(),
            None => row.into_any_element(),
        }
    }
}

/// The text a keystroke types, if any (see `oxbasic_ui::gpui_controls`).
fn typed_text(ev: &KeyDownEvent) -> Option<String> {
    ks_text(&ev.keystroke)
}

/// Inspector panel and output/watch panes.
impl Ide {
    /// The properties the inspector lists for control `idx` (or the form),
    /// as `(key, label)`: only those the control has in VB6 — Caption for
    /// buttons, labels and frames; Text for text boxes and combos; List for
    /// list and combo boxes; Style for combos; Interval for timers.
    fn inspector_rows(&self, idx: usize) -> Vec<(&'static str, &'static str)> {
        let mut rows = vec![("name", "(Name)")];
        if idx == FORM_IDX {
            rows.extend([
                ("caption", "Caption"),
                ("width", "Width"),
                ("height", "Height"),
                ("keypreview", "KeyPreview"),
                ("backcolor", "BackColor"),
                ("forecolor", "ForeColor"),
                ("fontname", "Font.Name"),
                ("fontsize", "Font.Size"),
                ("picture", "Picture"),
                ("icon", "Icon (project fallback)"),
            ]);
            rows.extend([
                ("fontbold", "Font.Bold"),
                ("fontitalic", "Font.Italic"),
                ("fontunderline", "Font.Underline"),
                ("fontstrikethru", "Font.Strikethrough"),
            ]);
            return rows;
        }
        let k = self.form.controls[idx].kind;
        if k == ControlKind::HttpRequest {
            return vec![
                ("name", "(Name)"),
                ("url", "URL"),
                ("method", "Method"),
                ("requesttext", "Request Text"),
                ("headers", "Headers"),
            ];
        }
        if k.has_caption() {
            rows.push(("caption", "Caption"));
        }
        if k.has_text() {
            rows.push(("text", "Text"));
        }
        if matches!(k, ControlKind::ListBox | ControlKind::ComboBox) {
            rows.push(("items", "List"));
        }
        if k == ControlKind::ComboBox {
            rows.push(("style", "Style"));
        }
        if k.has_value() {
            rows.push(("value", "Value"));
        }
        if matches!(
            k,
            ControlKind::HScrollBar
                | ControlKind::VScrollBar
                | ControlKind::Slider
                | ControlKind::ProgressBar
        ) {
            rows.extend([
                ("min", "Min"),
                ("max", "Max"),
                ("value", "Value"),
                ("smallchange", "SmallChange"),
                ("largechange", "LargeChange"),
            ]);
        }
        if k == ControlKind::Timer {
            rows.push(("interval", "Interval"));
        } else if k != ControlKind::DataGrid {
            let anchors = self.form.controls[idx].anchors.as_ref();
            let left_anchored = anchors.is_some_and(|a| a.left.is_some());
            let width_anchored =
                anchors.is_some_and(|a| a.right.as_ref().is_some_and(|anchor| anchor.stretch));
            let top_anchored = anchors.is_some_and(|a| a.top.is_some());
            let height_anchored =
                anchors.is_some_and(|a| a.bottom.as_ref().is_some_and(|anchor| anchor.stretch));
            rows.extend([
                ("leftmode", "Left positioning"),
                ("left", "Left"),
                ("leftanchor", "Left relative to"),
                ("leftoffset", "Left offset"),
                ("widthmode", "Width sizing"),
                ("width", "Width"),
                ("rightanchor", "Right relative to"),
                ("rightoffset", "Right offset"),
                ("topmode", "Top positioning"),
                ("top", "Top"),
                ("topanchor", "Top relative to"),
                ("topoffset", "Top offset"),
                ("heightmode", "Height sizing"),
                ("height", "Height"),
                ("bottomanchor", "Bottom relative to"),
                ("bottomoffset", "Bottom offset"),
            ]);
            if left_anchored {
                rows.retain(|(key, _)| *key != "left");
            } else {
                rows.retain(|(key, _)| !matches!(*key, "leftanchor" | "leftoffset"));
            }
            if width_anchored {
                rows.retain(|(key, _)| *key != "width");
            } else {
                rows.retain(|(key, _)| !matches!(*key, "rightanchor" | "rightoffset"));
            }
            if top_anchored {
                rows.retain(|(key, _)| *key != "top");
            } else {
                rows.retain(|(key, _)| !matches!(*key, "topanchor" | "topoffset"));
            }
            if height_anchored {
                rows.retain(|(key, _)| *key != "height");
            } else {
                rows.retain(|(key, _)| !matches!(*key, "bottomanchor" | "bottomoffset"));
            }
        }
        if k == ControlKind::TextBox {
            rows.extend([
                ("locked", "Locked"),
                ("maxlength", "MaxLength"),
                ("multiline", "MultiLine"),
                ("scrollbars", "ScrollBars"),
            ]);
        }
        if k == ControlKind::DataGrid {
            rows.push(("gridscrollbars", "ScrollBars"));
        }
        if k == ControlKind::ComboBox {
            rows.push(("locked", "Locked"));
            rows.push(("sorted", "Sorted"));
        }
        if k == ControlKind::ListBox {
            rows.push(("multiselect", "MultiSelect"));
            rows.push(("sorted", "Sorted"));
            rows.push(("columns", "Columns"));
        }
        match k {
            ControlKind::DirListBox => rows.push(("path", "Path")),
            ControlKind::FileListBox => rows.extend([("path", "Path"), ("pattern", "Pattern")]),
            ControlKind::Line => rows.push(("diagonal", "Diagonal")),
            ControlKind::Shape => rows.extend([("shape", "Shape"), ("fillstyle", "FillStyle")]),
            ControlKind::Slider => rows.push(("orientation", "Orientation")),
            ControlKind::TabControl => rows.extend([
                ("tabmanager", "Pages"),
                ("tabcaptionedit", "Page Caption"),
                ("tab", "Selected Page"),
            ]),
            ControlKind::DataGrid => rows.extend([
                ("rows", "Rows"),
                ("cols", "Cols"),
                ("fixedrows", "FixedRows"),
                ("fixedcols", "FixedCols"),
                ("editable", "Editable"),
            ]),
            _ => {}
        }
        if self
            .form
            .container_of(idx)
            .is_some_and(|parent| self.form.controls[parent].kind == ControlKind::TabControl)
        {
            rows.push(("page", "Page"));
        }
        if k.has_picture() {
            rows.push(("picture", "Picture"));
        }
        if k == ControlKind::Image {
            rows.push(("stretch", "Stretch"));
        }
        if k == ControlKind::PictureBox {
            rows.push(("autosize", "AutoSize"));
        }
        if !k.is_nonvisual() {
            rows.push(("container", "Container"));
            rows.push(("tooltiptext", "ToolTipText"));
            rows.push(("mousepointer", "MousePointer"));
            rows.push(("mouseicon", "MouseIcon"));
        }
        rows.push(("enabled", "Enabled"));
        if !k.is_nonvisual() {
            rows.push(("visible", "Visible"));
        }
        rows.push(("index", "Index"));
        if !k.is_nonvisual() {
            rows.push(("tabindex", "TabIndex"));
        }
        if k.can_focus() {
            rows.push(("tabstop", "TabStop"));
        }
        if k != ControlKind::Timer
            && !matches!(
                k,
                ControlKind::Line | ControlKind::Shape | ControlKind::ProgressBar
            )
        {
            rows.push(("backcolor", "BackColor"));
        }
        if k.has_font()
            && !matches!(
                k,
                ControlKind::Line | ControlKind::Shape | ControlKind::ProgressBar
            )
        {
            rows.extend([
                ("forecolor", "ForeColor"),
                ("fontname", "Font.Name"),
                ("fontsize", "Font.Size"),
                ("fontbold", "Font.Bold"),
                ("fontitalic", "Font.Italic"),
                ("fontunderline", "Font.Underline"),
            ]);
        } else if matches!(k, ControlKind::Line | ControlKind::Shape) {
            rows.push(("forecolor", "ForeColor"));
        }
        rows
    }

    fn render_inspector(&mut self, win: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The project's package settings, when the project is selected in the
        // Project panel: the same fields as the form's, for the app's version,
        // icon and bundle id (saved with the project).
        if self.project_selected {
            let mut list = div().p_2().flex().flex_col().gap_1();
            for (key, label) in [
                ("version", "Version"),
                ("icon", "Icon"),
                ("bundleid", "Bundle Id"),
            ] {
                let row = self.prop_row(PROJECT_IDX, key, label, win, cx);
                if key == "icon" {
                    // the Icon's file picker, beside the field
                    let pick = div()
                        .id("project-icon-pick")
                        .debug_selector(|| "project-icon-pick".into())
                        .flex_none()
                        .px_2()
                        .h_6()
                        .flex()
                        .items_center()
                        .rounded_sm()
                        .border_1()
                        .border_color(rgb(BORDER))
                        .bg(rgb(BG))
                        .cursor_pointer()
                        .child(if key == "path" { "Browse…" } else { "…" })
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this: &mut Ide, _ev: &MouseDownEvent, _win, cx| {
                                cx.stop_propagation();
                                this.choose_icon(cx);
                            }),
                        );
                    list = list.child(div().flex().items_center().gap_1().child(row).child(pick));
                } else {
                    list = list.child(row);
                }
            }
            return div()
                .flex_1()
                .min_h_0()
                .rounded_lg()
                .border_1()
                .border_color(rgb(BORDER))
                .bg(rgb(WINDOW_BG))
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(self.dock_title("Properties"))
                .child(
                    div()
                        .debug_selector(|| "project-settings".into())
                        .px_3()
                        .py_2()
                        .flex()
                        .items_center()
                        .bg(rgb(PANEL))
                        .border_b_1()
                        .border_color(rgb(BORDER))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(SharedString::from(self.workspace.name.clone())),
                )
                .child(
                    div()
                        .id("project-settings-scroll")
                        .debug_selector(|| "project-settings-scroll".into())
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .scrollbar_width(px(8.0))
                        .track_scroll(&self.properties_scroll)
                        .child(list),
                )
                .child(
                    div()
                        .px_3()
                        .pt_1()
                        .text_xs()
                        .text_color(rgb(DIM))
                        .child("Used by File > Package Project. Enter applies a value."),
                )
                .into_any_element();
        }
        // The selected control, or the form itself (as VB's Properties
        // window shows when the form background is selected).
        let (idx, title, kind) = match self.selected.and_then(|i| self.form.controls.get(i)) {
            Some(c) => (self.selected.unwrap(), c.name.clone(), c.kind.basic_name()),
            None => (FORM_IDX, self.form.name.clone(), "Form"),
        };
        let component_picker_open = self.component_picker_open;
        let mut component_menu = div()
            .id("component-picker-menu")
            .debug_selector(|| "component-picker-menu".into())
            .absolute()
            .top(px(30.0))
            .left_0()
            .right_0()
            .occlude()
            .flex()
            .flex_col()
            .max_h(px(320.0))
            .overflow_y_scroll()
            .py_1()
            .rounded_sm()
            .bg(rgb(WINDOW_BG))
            .border_1()
            .border_color(rgb(BORDER))
            .shadow_md();
        let form_selected = idx == FORM_IDX;
        let form_choice = div()
            .id("component-choice-form")
            .debug_selector(|| "component-choice-form".into())
            .h_7()
            .px_2()
            .flex()
            .items_center()
            .cursor_pointer()
            .bg(rgb(if form_selected { SEL_BG } else { WINDOW_BG }))
            .hover(|style| style.bg(rgb(SEL_BG)))
            .child(format!("{}  · Form", self.form.name))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this: &mut Ide, _ev: &MouseDownEvent, _win, cx| {
                    cx.stop_propagation();
                    this.select(None);
                    cx.notify();
                }),
            );
        component_menu = component_menu.child(form_choice);
        for (control_idx, control) in self.form.controls.iter().enumerate() {
            let mut depth = 0usize;
            let mut parent = self.form.container_of(control_idx);
            while let Some(parent_idx) = parent {
                depth += 1;
                if depth > self.form.controls.len() {
                    break;
                }
                parent = self.form.container_of(parent_idx);
            }
            let state = if control.kind.is_nonvisual() {
                " · nonvisual"
            } else if !self.form.shown(control_idx) {
                " · hidden"
            } else {
                ""
            };
            let label = if let Some(array_index) = control.index {
                format!(
                    "{}{}  · {}{}",
                    "  ".repeat(depth + 1),
                    control.name,
                    control.kind.basic_name(),
                    format!(" ({array_index}){state}")
                )
            } else {
                format!(
                    "{}{}  · {}{}",
                    "  ".repeat(depth + 1),
                    control.name,
                    control.kind.basic_name(),
                    state
                )
            };
            let selected = self.selected == Some(control_idx);
            let choice = div()
                .id(SharedString::from(format!(
                    "component-choice-{control_idx}"
                )))
                .debug_selector(move || format!("component-choice-{control_idx}"))
                .h_7()
                .px_2()
                .flex()
                .items_center()
                .cursor_pointer()
                .bg(rgb(if selected { SEL_BG } else { WINDOW_BG }))
                .hover(|style| style.bg(rgb(SEL_BG)))
                .child(label)
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this: &mut Ide, _ev: &MouseDownEvent, _win, cx| {
                        cx.stop_propagation();
                        this.select(Some(control_idx));
                        cx.notify();
                    }),
                );
            component_menu = component_menu.child(choice);
        }
        let picker_focus = self.designer_focus.clone();
        let mut component_picker = div()
            .id("component-picker")
            .debug_selector(|| "component-picker".into())
            .relative()
            .flex_1()
            .min_w_0()
            .h_7()
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .rounded_sm()
            .cursor_pointer()
            .hover(|style| style.bg(rgb(BG)))
            .child(
                div()
                    .debug_selector(|| "inspector-title".into())
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(SharedString::from(title)),
            )
            .child(div().text_color(rgb(DIM)).child(kind))
            .child(select_chevron("component-picker-arrow".into()))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this: &mut Ide, _ev: &MouseDownEvent, win, cx| {
                    cx.stop_propagation();
                    win.focus(&picker_focus, cx);
                    this.component_picker_open = !this.component_picker_open;
                    cx.notify();
                }),
            );
        if component_picker_open {
            component_picker = component_picker.child(deferred(component_menu).with_priority(5));
        }
        // Only the properties the control has in VB6.
        let rows = self.inspector_rows(idx);
        let current_scroll = self.properties_scroll.offset().y;
        if current_scroll != self.properties_last_offset {
            self.properties_last_offset = current_scroll;
            self.prop_dropdown = None;
        }
        let mut list = div().p_2().flex().flex_col().gap_1().flex_none();
        for (key, label) in rows {
            if key == "tabmanager" {
                list = list.child(self.tab_manager_row(idx, cx));
                continue;
            }
            let row = self.prop_row(idx, key, label, win, cx);
            if matches!(key, "backcolor" | "forecolor") {
                let current = Self::parse_color(&self.prop_value(idx, key)).flatten();
                let picker = div()
                    .id(SharedString::from(format!("color-pick-{key}-{idx}")))
                    .debug_selector(move || format!("color-pick-{key}"))
                    .relative()
                    .flex_none()
                    .w(px(30.0))
                    .h_6()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .border_1()
                    .border_color(rgb(BORDER))
                    .bg(rgb(BG))
                    .cursor_pointer()
                    .child(
                        div()
                            .w(px(16.0))
                            .h(px(14.0))
                            .rounded_sm()
                            .border_1()
                            .border_color(rgb(BORDER))
                            .bg(rgb(current.unwrap_or(WINDOW_BG))),
                    )
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this: &mut Ide, _ev: &MouseDownEvent, _win, cx| {
                            cx.stop_propagation();
                            this.open_color_picker(idx, key, cx);
                        }),
                    );
                let row = div().flex().items_center().gap_1().child(row);
                // Only elevate a color button when an open dropdown would
                // otherwise intercept it. Ordinarily it stays in the clipped
                // scroll content with its row.
                list = if self.prop_dropdown.is_some() {
                    list.child(row.child(deferred(picker).with_priority(3)))
                } else {
                    list.child(row.child(picker))
                };
                continue;
            }
            if matches!(key, "picture" | "mouseicon" | "path") || (idx == FORM_IDX && key == "icon")
            {
                let clear_id = match (idx == FORM_IDX, key) {
                    (true, "picture") => "form-picture-clear",
                    (false, "picture") => "control-picture-clear",
                    (false, "mouseicon") => "control-mouseicon-clear",
                    (false, "path") => "control-path-clear",
                    _ => "unused-resource-clear",
                };
                let picker_id = match (idx == FORM_IDX, key) {
                    (true, "icon") => "form-icon-pick",
                    (true, _) => "form-picture-pick",
                    (false, "mouseicon") => "control-mouseicon-pick",
                    (false, "path") => "control-path-pick",
                    (false, _) => "control-picture-pick",
                };
                let pick_key = key;
                let picker = div()
                    .id(picker_id)
                    .debug_selector(move || picker_id.to_string())
                    .flex_none()
                    .px_2()
                    .h_6()
                    .flex()
                    .items_center()
                    .rounded_sm()
                    .border_1()
                    .border_color(rgb(BORDER))
                    .bg(rgb(BG))
                    .cursor_pointer()
                    .child("…")
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this: &mut Ide, _ev: &MouseDownEvent, _win, cx| {
                            cx.stop_propagation();
                            this.choose_form_resource(idx, pick_key, cx);
                        }),
                    );
                let mut resource_buttons = div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(picker);
                if matches!(key, "picture" | "mouseicon" | "path") {
                    let clear = div()
                        .id(clear_id)
                        .debug_selector(move || clear_id.to_string())
                        .h_6()
                        .px_2()
                        .flex()
                        .items_center()
                        .rounded_sm()
                        .border_1()
                        .border_color(rgb(BORDER))
                        .bg(rgb(BG))
                        .cursor_pointer()
                        .child("×")
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this: &mut Ide, _ev: &MouseDownEvent, _win, cx| {
                                cx.stop_propagation();
                                this.clear_resource_property(idx, key, cx);
                            }),
                        );
                    resource_buttons = resource_buttons.child(clear);
                }
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(row)
                        .child(resource_buttons),
                );
            } else {
                list = list.child(row);
            }
        }
        let handler_target = if idx == FORM_IDX { None } else { Some(idx) };
        // a form's menu is edited from the form's own Properties
        let menu_button = (idx == FORM_IDX).then(|| {
            div().px_2().pt_2().child(
                self.action_button(
                    "inspector-menu-editor",
                    "Menu Editor…",
                    move |this, cx| this.open_menu_editor(cx),
                    cx,
                )
                .border_1()
                .border_color(rgb(BORDER)),
            )
        });
        let color_dialog = self
            .color_picker
            .filter(|picker| picker.idx == idx)
            .map(|picker| {
                let color = picker.color();
                let mut hue_strip = div()
                    .id("color-dialog-hue")
                    .debug_selector(|| "color-dialog-hue".into())
                    .flex()
                    .flex_wrap()
                    .gap_0p5()
                    .w(px(266.0));
                for step in 0..36 {
                    let hue = step as f32 * 10.0;
                    let swatch = div()
                        .id(SharedString::from(format!("color-hue-{step}")))
                        .debug_selector(move || format!("color-hue-{step}"))
                        .w(px(6.0))
                        .h(px(22.0))
                        .bg(rgb(hsv_to_rgb(hue, 1.0, 1.0)))
                        .cursor_pointer()
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this: &mut Ide, _ev: &MouseDownEvent, _win, cx| {
                                if let Some(picker) = &mut this.color_picker {
                                    picker.hue = hue;
                                }
                                cx.notify();
                            }),
                        );
                    hue_strip = hue_strip.child(swatch);
                }

                let mut shades = div()
                    .id("color-dialog-shades")
                    .debug_selector(|| "color-dialog-shades".into())
                    .flex()
                    .flex_col()
                    .gap_0()
                    .w(px(264.0));
                for value_step in (0..24).rev() {
                    let value = value_step as f32 / 23.0;
                    let mut shade_row = div().flex().gap_0();
                    for saturation_step in 0..24 {
                        let saturation = saturation_step as f32 / 23.0;
                        let shade = div()
                            .id(SharedString::from(format!(
                                "color-shade-{}-{}",
                                saturation_step, value_step
                            )))
                            .debug_selector(move || {
                                format!("color-shade-{}-{}", saturation_step, value_step)
                            })
                            .w(px(11.0))
                            .h(px(8.0))
                            .bg(rgb(hsv_to_rgb(picker.hue, saturation, value)))
                            .cursor_pointer()
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(
                                    move |this: &mut Ide, _ev: &MouseDownEvent, _win, cx| {
                                        this.update_color_picker(picker.hue, saturation, value, cx);
                                    },
                                ),
                            );
                        shade_row = shade_row.child(shade);
                    }
                    shades = shades.child(shade_row);
                }

                let preview = div()
                    .id("color-dialog-preview")
                    .debug_selector(|| "color-dialog-preview".into())
                    .w(px(64.0))
                    .h(px(28.0))
                    .rounded_sm()
                    .border_1()
                    .border_color(rgb(BORDER))
                    .bg(rgb(color));
                let hex = div()
                    .id("color-dialog-hex")
                    .debug_selector(|| "color-dialog-hex".into())
                    .flex_1()
                    .h(px(28.0))
                    .px_2()
                    .flex()
                    .items_center()
                    .rounded_sm()
                    .border_1()
                    .border_color(rgb(BORDER))
                    .bg(rgb(WINDOW_BG))
                    .child(format!("#{color:06X}"));
                let ok = self.action_button(
                    "color-dialog-ok",
                    "OK",
                    move |this, cx| this.commit_color_picker(Some(color), cx),
                    cx,
                );
                let cancel = self.action_button(
                    "color-dialog-cancel",
                    "Cancel",
                    move |this, cx| {
                        this.color_picker = None;
                        cx.notify();
                    },
                    cx,
                );
                let reset = self.action_button(
                    "color-dialog-default",
                    "Use Default",
                    move |this, cx| this.commit_color_picker(None, cx),
                    cx,
                );
                div()
                    .id("color-picker-dialog")
                    .debug_selector(|| "color-picker-dialog".into())
                    .occlude()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba(0x00000066))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|_: &mut Ide, _ev: &MouseDownEvent, _win, cx| {
                            cx.stop_propagation();
                        }),
                    )
                    .on_click(cx.listener(|_: &mut Ide, _ev, _win, cx| {
                        cx.stop_propagation();
                    }))
                    .child(
                        div()
                            .w(px(390.0))
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .rounded_lg()
                            .border_1()
                            .border_color(rgb(BORDER))
                            .bg(rgb(WINDOW_BG))
                            .shadow_lg()
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child("Choose Color"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .child("Hue")
                                            .child(hue_strip),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .child(format!("{:.0}°", picker.hue)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child("Saturation / Value")
                                    .child(shades),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(preview)
                                    .child(hex),
                            )
                            .child(
                                div()
                                    .flex()
                                    .justify_end()
                                    .items_center()
                                    .gap_2()
                                    .child(reset)
                                    .child(cancel)
                                    .child(ok),
                            ),
                    )
            });
        let mut inspector = div()
            .flex_1()
            .min_h_0()
            .rounded_lg()
            .border_1()
            .border_color(rgb(BORDER))
            .bg(rgb(WINDOW_BG))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(self.dock_title("Properties"))
            .child(
                div()
                    .relative()
                    .px_3()
                    .py_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .bg(rgb(PANEL))
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(component_picker),
            )
            .child(
                div()
                    .id("properties-scroll")
                    .debug_selector(|| "properties-scroll".into())
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("properties-scroll-viewport")
                            .debug_selector(|| "properties-scroll-viewport".into())
                            .flex_1()
                            .min_h_0()
                            .overflow_scroll()
                            // Keep the native scrollbar visible and interactive;
                            // a second custom overlay here duplicates the native
                            // thumb and causes an apparent bounce when dragged.
                            .scrollbar_width(px(8.0))
                            .track_scroll(&self.properties_scroll)
                            .child(list),
                    ),
            )
            .child(
                div()
                    .debug_selector(|| "inspector-hint".into())
                    .px_3()
                    .pt_1()
                    .text_xs()
                    .text_color(rgb(DIM))
                    .child("Enter applies a new name, Esc reverts it."),
            )
            .child(
                div().px_2().pt_2().child(
                    self.action_button(
                        "inspector-view-code",
                        "Edit Event Code…",
                        move |this, cx| this.open_default_event(handler_target, cx),
                        cx,
                    )
                    .border_1()
                    .border_color(rgb(BORDER)),
                ),
            )
            .children(menu_button)
            .into_any_element();
        if let Some(dialog) = color_dialog {
            inspector = div()
                .size_full()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom_0()
                .child(inspector)
                .child(deferred(dialog).with_priority(10))
                .into_any_element();
        }
        inspector
    }

    fn render_output(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let output_width = self
            .output
            .lines()
            .map(|line| line.chars().count() as f32 * 8.0)
            .fold(160.0_f32, f32::max);
        let mut panel = div()
            .flex_none()
            .h(px(self.panes.output_h))
            .mx_2()
            .mb_2()
            .rounded_lg()
            .border_1()
            .border_color(rgb(BORDER))
            .bg(rgb(WINDOW_BG))
            .flex()
            .overflow_hidden();
        // VB's Immediate window receives Print, MsgBox, and debugger output.
        panel = panel.child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(self.dock_title("Immediate"))
                .child(
                    div()
                        .id("output-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_scroll()
                        .scrollbar_width(px(8.0))
                        .track_scroll(&self.output_scroll)
                        .font_family("Menlo")
                        .whitespace_nowrap()
                        // the padding is inside the scrolled content, so only
                        // text that is really too big for the window scrolls
                        .child(
                            div()
                                .flex_none()
                                .w(px(output_width + 16.0))
                                .p_2()
                                .whitespace_nowrap()
                                .child(SharedString::from(self.output.clone())),
                        )
                        .child(self.scrollbar_overlays("output", &self.output_scroll, false, cx)),
                ),
        );
        // Show debugger state beside output only while paused.
        if let Some(p) = &self.paused {
            let mut watch = div()
                .w_2_5()
                .flex()
                .flex_col()
                .border_l_1()
                .border_color(rgb(BORDER))
                .child(self.dock_title("Variables"))
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .text_color(rgb(ACCENT))
                        .child(SharedString::from(format!(
                            "Line {} · {}",
                            p.line,
                            if p.proc.is_empty() {
                                "(module)"
                            } else {
                                &p.proc
                            }
                        ))),
                );
            for (name, value) in p.locals.iter().chain(p.globals.iter()) {
                watch = watch.child(
                    div()
                        .flex()
                        .gap_2()
                        .px_2()
                        .child(
                            div()
                                .text_color(rgb(C_IDENT))
                                .child(SharedString::from(name.clone())),
                        )
                        .child(
                            div()
                                .text_color(rgb(C_STRING))
                                .child(SharedString::from(value.clone())),
                        ),
                );
            }
            panel.child(watch)
        } else {
            panel
        }
    }
}
