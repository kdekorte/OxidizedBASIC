//! Toolbox tests: every control kind is added with VB6's defaults, drawn
//! the way VB6 draws it, and (in a running form) behaves the way VB6 does.

use super::*;

/// A designer with an empty 400x500 form, window sized for it.
pub(super) fn ide_window(
    cx: &mut gpui::TestAppContext,
) -> (Entity<Ide>, &mut gpui::VisualTestContext) {
    let (ide, cx) = cx.add_window_view(|_, cx| Ide::new(None, None, cx));
    cx.simulate_resize(size(px(1400.0), px(1000.0)));
    ide.update(cx, |ide, cx| {
        ide.form.controls.clear();
        ide.form.width = 400.0;
        ide.form.height = 500.0;
        cx.notify();
    });
    cx.run_until_parked();
    (ide, cx)
}

pub(super) const ALL: [ControlKind; 8] = [
    ControlKind::Label,
    ControlKind::TextBox,
    ControlKind::CommandButton,
    ControlKind::Frame,
    ControlKind::ListBox,
    ControlKind::ComboBox,
    ControlKind::PictureBox,
    ControlKind::Timer,
];

/// `debug_bounds` wants a `&'static str`; tests may leak a few.
pub(super) fn sel(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

#[gpui::test]
fn every_toolbox_button_adds_its_control_with_vb6_defaults(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    for kind in ALL {
        let button = cx
            .debug_bounds(sel(format!("tool-{}", kind.basic_name())))
            .unwrap_or_else(|| panic!("toolbox button for {:?}", kind));
        cx.simulate_click(button.center(), gpui::Modifiers::none());
        cx.run_until_parked();
    }
    ide.read_with(cx, |ide, _| {
        let c = &ide.form.controls;
        assert_eq!(c.len(), 8, "one control per toolbox button");
        let names: Vec<_> = c.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Label1", "Text1", "Command1", "Frame1", "List1", "Combo1", "Picture1", "Timer1"
            ]
        );
        for (spec, kind) in c.iter().zip(ALL) {
            assert_eq!(spec.kind, kind);
            let (w, h) = kind.default_size();
            assert_eq!((spec.rect.width, spec.rect.height), (w, h), "{}", spec.name);
            // captions / text as VB6 initialises them
            let caption = if kind.has_caption() {
                spec.name.as_str()
            } else {
                ""
            };
            assert_eq!(spec.caption, caption, "{}", spec.name);
            assert_eq!(spec.text.is_some(), kind.has_text(), "{}", spec.name);
            assert_eq!(spec.style, 0, "a new ComboBox is a Dropdown Combo");
        }
        assert_eq!(c[7].interval_ms, 1000, "Timer.Interval defaults to 1 s");
        assert!(!c[7].visible, "a Timer is invisible at run time");
        // nothing overlaps (apart from the size-less Timer)
        let sized: Vec<_> = c.iter().filter(|c| c.kind != ControlKind::Timer).collect();
        for (i, a) in sized.iter().enumerate() {
            for b in &sized[i + 1..] {
                let apart = a.rect.top + a.rect.height <= b.rect.top
                    || b.rect.top + b.rect.height <= a.rect.top;
                assert!(apart, "{} overlaps {}", a.name, b.name);
            }
        }
    });
    // every control — the Timer included — is on the designer surface
    for i in 0..8 {
        assert!(
            cx.debug_bounds(sel(format!("designer-control-{}", i)))
                .is_some(),
            "control {} is drawn",
            i
        );
    }
}

/// Simulate a left-button drag from `from` by `(dx, dy)` px.
pub(super) fn drag_by(
    cx: &mut gpui::VisualTestContext,
    from: gpui::Point<gpui::Pixels>,
    dx: f32,
    dy: f32,
) {
    let to = gpui::Point::new(from.x + px(dx), from.y + px(dy));
    cx.simulate_event(gpui::MouseDownEvent {
        button: gpui::MouseButton::Left,
        position: from,
        modifiers: gpui::Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
    cx.simulate_event(gpui::MouseMoveEvent {
        position: to,
        pressed_button: Some(gpui::MouseButton::Left),
        modifiers: gpui::Modifiers::none(),
    });
    cx.simulate_event(gpui::MouseUpEvent {
        button: gpui::MouseButton::Left,
        position: to,
        modifiers: gpui::Modifiers::none(),
        click_count: 1,
    });
    cx.run_until_parked();
}

#[gpui::test]
fn resize_handles_resize_the_selected_control(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    ide.update(cx, |ide, cx| {
        ide.add_control(ControlKind::CommandButton);
        cx.notify();
    });
    cx.run_until_parked();
    let before = ide.read_with(cx, |ide, _| {
        let r = ide.form.controls[0].rect;
        (r.left, r.top, r.width, r.height)
    });

    // select the control by clicking its body, so the handles appear
    let body = cx
        .debug_bounds(sel("designer-control-0".into()))
        .expect("control is drawn");
    cx.simulate_click(body.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| {
        assert_eq!(ide.selected, Some(0), "the click selects the control");
    });

    // drag the south-east handle 30 right and 10 down: it must grow the
    // control and move no edges
    let se = cx
        .debug_bounds(sel("designer-handle-0-1-1".into()))
        .expect("SE handle is drawn");
    drag_by(cx, se.center(), 30.0, 10.0);
    ide.read_with(cx, |ide, _| {
        let r = ide.form.controls[0].rect;
        assert_eq!(
            (r.left, r.top),
            (before.0, before.1),
            "the SE handle moves no edges"
        );
        assert_eq!(
            (r.width, r.height),
            (before.2 + 30.0, before.3 + 10.0),
            "the SE handle grows the control"
        );
    });

    // then the north-west handle 8 left and 4 up: it moves left/top and
    // keeps the bottom-right corner fixed
    let before = ide.read_with(cx, |ide, _| {
        let r = ide.form.controls[0].rect;
        (r.left, r.top, r.width, r.height)
    });
    let nw = cx
        .debug_bounds(sel("designer-handle-0--1--1".into()))
        .expect("NW handle is drawn");
    drag_by(cx, nw.center(), -8.0, -4.0);
    ide.read_with(cx, |ide, _| {
        let r = ide.form.controls[0].rect;
        assert_eq!(
            (r.left, r.top),
            (before.0 - 8.0, before.1 - 4.0),
            "the NW handle moves the top-left corner"
        );
        assert_eq!(
            (r.width, r.height),
            (before.2 + 8.0, before.3 + 4.0),
            "the NW handle keeps the bottom-right corner fixed"
        );
    });
}

#[gpui::test]
fn typing_form_appearance_properties_updates_the_form_spec(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    ide.update(cx, |ide, _| {
        ide.apply_prop(FORM_IDX, "backcolor", "#123456");
        ide.apply_prop(FORM_IDX, "forecolor", "#654321");
        ide.apply_prop(FORM_IDX, "fontname", "Courier");
        ide.apply_prop(FORM_IDX, "fontsize", "14");
        ide.apply_prop(FORM_IDX, "fontbold", "True");
        ide.apply_prop(FORM_IDX, "picture", "wallpaper.png");
        ide.apply_prop(FORM_IDX, "icon", "form-icon.png");
        assert_eq!(ide.form.back_color, Some(0x123456));
        assert_eq!(ide.form.fore_color, Some(0x654321));
        assert_eq!(ide.form.font.name, "Courier");
        assert_eq!(ide.form.font.size, 14.0);
        assert!(ide.form.font.bold);
        assert_eq!(ide.form.picture, "wallpaper.png");
        assert_eq!(ide.form.icon, "form-icon.png");
        let back = FormSpec::from_oxform(&ide.form.to_oxform()).unwrap();
        assert_eq!(back.back_color, ide.form.back_color);
        assert_eq!(back.fore_color, ide.form.fore_color);
        assert_eq!(back.font, ide.form.font);
        assert_eq!(back.picture, ide.form.picture);
        assert_eq!(back.icon, ide.form.icon);
    });
}

#[gpui::test]
fn the_forms_own_handles_resize_the_form(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    cx.run_until_parked();

    // with no control selected the form is selected (VB's convention here);
    // drag its bottom-right handle 50 right and 40 down
    let se = cx
        .debug_bounds(sel("designer-handle-form-1-1".into()))
        .expect("the form's SE handle is drawn");
    drag_by(cx, se.center(), 50.0, 40.0);
    ide.read_with(cx, |ide, _| {
        assert_eq!(
            (ide.form.width, ide.form.height),
            (400.0 + 50.0, 500.0 + 40.0),
            "the SE handle grows the form"
        );
    });
}

#[gpui::test]
fn inspector_offers_only_the_properties_a_control_has(cx: &mut gpui::TestAppContext) {
    let geometry = [
        "leftmode",
        "left",
        "widthmode",
        "width",
        "topmode",
        "top",
        "heightmode",
        "height",
    ];
    // every control has Enabled and Index; all but a Timer BackColor;
    // those that show text, ForeColor and Font
    let font = [
        "forecolor",
        "fontname",
        "fontsize",
        "fontbold",
        "fontitalic",
        "fontunderline",
    ];
    // after the geometry, a kind's own rows, then Container, ToolTipText
    // and MousePointer (all but a Timer)
    let with = |first: &[&'static str],
                own: &[&'static str],
                shows_text: bool,
                focus: bool|
     -> Vec<&'static str> {
        let mut v: Vec<&'static str> = first.iter().copied().chain(geometry).collect();
        v.extend(own.iter().copied());
        v.extend(["container", "tooltiptext", "mousepointer", "mouseicon"]);
        v.extend(["enabled", "visible", "index", "tabindex"]);
        if focus {
            v.push("tabstop");
        }
        v.push("backcolor");
        if shows_text {
            v.extend(font);
        }
        v
    };
    let without_tabstop = |mut properties: Vec<&'static str>| {
        properties.retain(|key| *key != "tabstop");
        properties
    };
    let without_visual_appearance = |mut properties: Vec<&'static str>| {
        properties.retain(|key| {
            ![
                "forecolor",
                "fontname",
                "fontsize",
                "fontbold",
                "fontitalic",
                "fontunderline",
            ]
            .contains(key)
        });
        properties
    };
    let text_rows = ["locked", "maxlength", "multiline", "scrollbars"];
    let expect: [(ControlKind, Vec<&str>); 22] = [
        (
            ControlKind::Label,
            with(&["name", "caption"], &[], true, false),
        ),
        (
            ControlKind::TextBox,
            with(&["name", "text"], &text_rows, true, true),
        ),
        (
            ControlKind::CommandButton,
            with(&["name", "caption"], &[], true, true),
        ),
        (
            ControlKind::Frame,
            with(&["name", "caption"], &[], true, false),
        ),
        (
            ControlKind::ListBox,
            with(
                &["name", "items"],
                &["multiselect", "sorted", "columns"],
                true,
                true,
            ),
        ),
        (
            ControlKind::ComboBox,
            with(
                &["name", "text", "items", "style"],
                &["locked", "sorted"],
                true,
                true,
            ),
        ),
        // a PictureBox takes the focus; a Timer isn't on the tab order
        (
            ControlKind::PictureBox,
            with(&["name"], &["picture", "autosize"], false, true),
        ),
        // an Image takes no focus and no font; it has Picture and Stretch
        (
            ControlKind::Image,
            with(&["name"], &["picture", "stretch"], false, false),
        ),
        (
            ControlKind::Timer,
            vec!["name", "interval", "enabled", "index"],
        ),
        (
            ControlKind::HttpRequest,
            vec!["name", "url", "method", "requesttext", "headers"],
        ),
        (
            ControlKind::CheckBox,
            with(&["name", "caption", "value"], &[], true, true),
        ),
        (
            ControlKind::OptionButton,
            with(&["name", "caption", "value"], &[], true, true),
        ),
        (
            ControlKind::HScrollBar,
            with(
                &["name", "min", "max", "value", "smallchange", "largechange"],
                &[],
                true,
                false,
            ),
        ),
        (
            ControlKind::VScrollBar,
            with(
                &["name", "min", "max", "value", "smallchange", "largechange"],
                &[],
                true,
                false,
            ),
        ),
        (
            ControlKind::Slider,
            with(
                &["name", "min", "max", "value", "smallchange", "largechange"],
                &["orientation"],
                true,
                false,
            ),
        ),
        (ControlKind::ProgressBar, {
            let mut properties = without_visual_appearance(with(
                &["name", "min", "max", "value", "smallchange", "largechange"],
                &[],
                true,
                false,
            ));
            properties.retain(|key| *key != "backcolor");
            properties
        }),
        (
            ControlKind::Line,
            [
                "name",
                "leftmode",
                "left",
                "widthmode",
                "width",
                "topmode",
                "top",
                "heightmode",
                "height",
                "diagonal",
                "container",
                "tooltiptext",
                "mousepointer",
                "mouseicon",
                "enabled",
                "visible",
                "index",
                "tabindex",
                "forecolor",
            ]
            .to_vec(),
        ),
        (
            ControlKind::Shape,
            [
                "name",
                "leftmode",
                "left",
                "widthmode",
                "width",
                "topmode",
                "top",
                "heightmode",
                "height",
                "shape",
                "fillstyle",
                "container",
                "tooltiptext",
                "mousepointer",
                "mouseicon",
                "enabled",
                "visible",
                "index",
                "tabindex",
                "forecolor",
            ]
            .to_vec(),
        ),
        (
            ControlKind::DirListBox,
            without_tabstop(with(&["name"], &["path"], true, true)),
        ),
        (
            ControlKind::FileListBox,
            without_tabstop(with(&["name"], &["path", "pattern"], true, true)),
        ),
        (
            ControlKind::TabControl,
            without_tabstop(with(
                &["name"],
                &["tabmanager", "tabcaptionedit", "tab"],
                true,
                true,
            )),
        ),
        (
            ControlKind::DataGrid,
            vec![
                "name",
                "gridscrollbars",
                "rows",
                "cols",
                "fixedrows",
                "fixedcols",
                "editable",
                "container",
                "tooltiptext",
                "mousepointer",
                "mouseicon",
                "enabled",
                "visible",
                "index",
                "tabindex",
                "tabstop",
                "backcolor",
                "forecolor",
                "fontname",
                "fontsize",
                "fontbold",
                "fontitalic",
                "fontunderline",
            ],
        ),
    ];

    let (ide, cx) = ide_window(cx);
    for (kind, props) in expect {
        ide.update(cx, |ide, _| {
            ide.select(None);
            ide.add_control(kind);
            let idx = ide.form.controls.len() - 1;
            let keys: Vec<_> = ide
                .inspector_rows(idx)
                .into_iter()
                .map(|(k, _)| k)
                .collect();
            assert_eq!(keys, props, "{:?}", kind);
        });
    }
    // and the rows of the selected control are really drawn
    ide.update(cx, |ide, cx| {
        ide.select(Some(5)); // Combo1
        cx.notify();
    });
    cx.run_until_parked();
    for p in ["name", "text", "items", "style", "left", "height"] {
        assert!(
            cx.debug_bounds(sel(format!("prop-{}", p))).is_some(),
            "prop-{}",
            p
        );
    }
}

#[gpui::test]
fn form_inspector_exposes_appearance_resources_and_optional_icon(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    ide.update(cx, |ide, _| {
        let keys = ide
            .inspector_rows(FORM_IDX)
            .into_iter()
            .map(|(key, _)| key)
            .collect::<Vec<_>>();
        for key in [
            "backcolor",
            "forecolor",
            "fontname",
            "fontsize",
            "picture",
            "icon",
        ] {
            assert!(keys.contains(&key), "form inspector includes {key}");
        }
        for key in ["fontbold", "fontitalic", "fontunderline", "fontstrikethru"] {
            assert!(keys.contains(&key), "form inspector includes {key}");
        }
    });
    assert!(cx.debug_bounds("prop-backcolor").is_some());
    assert!(cx.debug_bounds("prop-fontname").is_some());
    assert!(cx.debug_bounds("prop-picture").is_some());
    assert!(cx.debug_bounds("form-picture-pick").is_some());
    assert!(cx.debug_bounds("prop-icon").is_some());
    assert!(cx.debug_bounds("form-icon-pick").is_some());
}

#[gpui::test]
fn form_inspector_lists_appearance_settings_and_resource_pickers(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    ide.update(cx, |ide, _| {
        let keys = ide
            .inspector_rows(FORM_IDX)
            .into_iter()
            .map(|(key, _)| key)
            .collect::<Vec<_>>();
        for key in [
            "backcolor",
            "forecolor",
            "fontname",
            "fontsize",
            "fontbold",
            "fontitalic",
            "fontunderline",
            "fontstrikethru",
            "picture",
            "icon",
        ] {
            assert!(keys.contains(&key), "form inspector includes {key}");
        }
    });
    for selector in [
        "prop-backcolor",
        "prop-fontname",
        "prop-picture",
        "form-picture-pick",
        "prop-icon",
        "form-icon-pick",
        "form-picture-clear",
    ] {
        assert!(
            cx.debug_bounds(sel(selector.into())).is_some(),
            "{selector}"
        );
    }
}

#[gpui::test]
fn form_appearance_inspector_values_apply_and_round_trip(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    ide.update(cx, |ide, _| {
        ide.apply_prop(FORM_IDX, "backcolor", "#123456");
        ide.apply_prop(FORM_IDX, "forecolor", "#654321");
        ide.apply_prop(FORM_IDX, "fontname", "Courier");
        ide.apply_prop(FORM_IDX, "fontsize", "14");
        ide.apply_prop(FORM_IDX, "fontbold", "True");
        ide.apply_prop(FORM_IDX, "picture", "wallpaper.png");
        ide.apply_prop(FORM_IDX, "icon", "form-icon.png");
        assert_eq!(ide.form.back_color, Some(0x123456));
        assert_eq!(ide.form.fore_color, Some(0x654321));
        assert_eq!(ide.form.font.name, "Courier");
        assert_eq!(ide.form.font.size, 14.0);
        assert!(ide.form.font.bold);
        assert_eq!(ide.form.picture, "wallpaper.png");
        assert_eq!(ide.form.icon, "form-icon.png");
        let back = FormSpec::from_oxform(&ide.form.to_oxform()).unwrap();
        assert_eq!(back.back_color, ide.form.back_color);
        assert_eq!(back.fore_color, ide.form.fore_color);
        assert_eq!(back.font, ide.form.font);
        assert_eq!(back.picture, ide.form.picture);
        assert_eq!(back.icon, ide.form.icon);
    });
}

#[gpui::test]
fn color_properties_open_a_visual_picker_and_apply_or_reset_colors(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    let button = cx
        .debug_bounds("color-pick-backcolor")
        .expect("form BackColor picker button");
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds("color-picker-dialog").is_some());
    assert!(cx.debug_bounds("color-dialog-hue").is_some());
    assert!(cx.debug_bounds("color-dialog-shades").is_some());

    let red_hue = cx.debug_bounds("color-hue-0").expect("red hue");
    cx.simulate_click(red_hue.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    let red = cx
        .debug_bounds("color-shade-23-23")
        .expect("fully saturated red");
    cx.simulate_click(red.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| {
        assert_eq!(ide.form.back_color, None, "selection is staged")
    });
    let ok = cx.debug_bounds("color-dialog-ok").expect("OK button");
    cx.simulate_click(ok.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| {
        assert_eq!(ide.form.back_color, Some(0xFF0000));
        assert_eq!(ide.prop_value(FORM_IDX, "backcolor"), "#FF0000");
        assert!(ide.color_picker.is_none());
    });

    let button = cx
        .debug_bounds("color-pick-backcolor")
        .expect("form BackColor picker button");
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    let reset = cx
        .debug_bounds("color-dialog-default")
        .expect("Use Default button");
    cx.simulate_click(reset.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| assert_eq!(ide.form.back_color, None));
}

#[gpui::test]
fn control_color_properties_have_visual_picker_buttons(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    ide.update(cx, |ide, cx| {
        ide.add_control(ControlKind::TextBox);
        ide.select(Some(0));
        cx.notify();
    });
    cx.run_until_parked();
    for selector in ["color-pick-backcolor", "color-pick-forecolor"] {
        assert!(cx.debug_bounds(selector).is_some(), "{selector}");
    }
}

#[gpui::test]
fn cancelling_color_dialog_keeps_existing_property_unchanged(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    ide.update(cx, |ide, cx| {
        ide.apply_prop(FORM_IDX, "backcolor", "#123456");
        cx.notify();
    });
    let button = cx
        .debug_bounds("color-pick-backcolor")
        .expect("BackColor picker button");
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    let green_hue = cx.debug_bounds("color-hue-12").expect("green hue option");
    cx.simulate_click(green_hue.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    let cancel = cx
        .debug_bounds("color-dialog-cancel")
        .expect("Cancel button");
    cx.simulate_click(cancel.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| {
        assert_eq!(ide.form.back_color, Some(0x123456));
        assert!(ide.color_picker.is_none());
    });
}

#[gpui::test]
fn opening_color_dialog_closes_boolean_dropdown_underneath(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    ide.update(cx, |ide, cx| {
        ide.add_control(ControlKind::TextBox);
        ide.select(Some(0));
        ide.toggle_prop_dropdown(0, "fontbold");
        cx.notify();
    });
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| {
        assert_eq!(ide.prop_dropdown, Some((0, "fontbold")))
    });

    let color = cx
        .debug_bounds("color-pick-backcolor")
        .expect("BackColor picker button");
    cx.simulate_click(color.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| {
        assert!(
            ide.prop_dropdown.is_none(),
            "opening the dialog dismisses dropdowns: dropdown={:?}, picker={:?}",
            ide.prop_dropdown,
            ide.color_picker
        );
        assert!(ide.color_picker.is_some(), "color dialog remains open");
    });
    assert!(cx.debug_bounds("color-picker-dialog").is_some());
    let shade = cx
        .debug_bounds("color-shade-23-23")
        .expect("dialog shade is interactive above other inspector elements");
    cx.simulate_click(shade.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| {
        assert!(
            !ide.form.controls[0].font.bold,
            "a click on the dialog must not select the hidden Font.Bold dropdown"
        );
    });
}

#[gpui::test]
fn boolean_dropdown_covers_the_color_picker_buttons_below_it(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    cx.simulate_resize(size(px(900.0), px(700.0)));
    ide.update(cx, |ide, cx| {
        ide.select(None);
        ide.toggle_prop_dropdown(FORM_IDX, "keypreview");
        cx.notify();
    });
    cx.run_until_parked();

    let true_choice = cx
        .debug_bounds("prop-keypreview-choice-true")
        .expect("True option in open menu");
    let color_picker = cx
        .debug_bounds("color-pick-backcolor")
        .expect("BackColor picker below the dropdown");
    let overlap_left = true_choice.origin.x.max(color_picker.origin.x);
    let overlap_right = (true_choice.origin.x + true_choice.size.width)
        .min(color_picker.origin.x + color_picker.size.width);
    let overlap_top = true_choice.origin.y.max(color_picker.origin.y);
    let overlap_bottom = (true_choice.origin.y + true_choice.size.height)
        .min(color_picker.origin.y + color_picker.size.height);
    assert!(overlap_right > overlap_left && overlap_bottom > overlap_top);
    let point = point(
        px(f32::from(overlap_left) + f32::from(overlap_right - overlap_left) / 2.0),
        px(f32::from(overlap_top) + f32::from(overlap_bottom - overlap_top) / 2.0),
    );
    cx.simulate_click(point, gpui::Modifiers::none());
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| {
        assert!(
            ide.form.key_preview,
            "click in overlap selects the menu item"
        );
        assert!(ide.prop_dropdown.is_none());
    });
}

#[gpui::test]
fn picture_properties_offer_picker_and_clear_for_controls(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    let idx = ide.update(cx, |ide, cx| {
        ide.add_control(ControlKind::PictureBox);
        let idx = ide.form.controls.len() - 1;
        ide.select(Some(idx));
        cx.notify();
        idx
    });
    cx.run_until_parked();
    for selector in ["control-picture-pick", "control-picture-clear"] {
        assert!(
            cx.debug_bounds(sel(selector.into())).is_some(),
            "{selector}"
        );
    }
    ide.update(cx, |ide, _cx| {
        ide.form.controls[idx].picture = "control.png".into()
    });
    ide.update(cx, |ide, cx| {
        ide.clear_resource_property(idx, "picture", cx);
        assert!(ide.form.controls[idx].picture.is_empty());
    });
}

#[gpui::test]
fn clearing_a_form_picture_removes_its_resource(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    ide.update(cx, |ide, _cx| ide.form.picture = "background.png".into());
    ide.update(cx, |ide, cx| {
        ide.clear_resource_property(FORM_IDX, "picture", cx)
    });
    ide.read_with(cx, |ide, _| assert!(ide.form.picture.is_empty()));
}

#[gpui::test]
fn component_inspector_lists_new_design_time_settings(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    let control_idx = ide.update(cx, |ide, cx| {
        ide.add_control(ControlKind::TextBox);
        let idx = ide.form.controls.len() - 1;
        ide.select(Some(idx));
        cx.notify();
        idx
    });
    cx.run_until_parked();

    let enabled = cx.debug_bounds("prop-enabled").expect("Enabled field");
    cx.simulate_click(enabled.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| {
        assert!(
            !ide.form.controls[control_idx].enabled,
            "dropdown value={}, open={:?}",
            ide.prop_value(control_idx, "enabled"),
            ide.prop_dropdown
        );
        assert_eq!(ide.prop_value(control_idx, "enabled"), "False");
    });

    let enabled = cx.debug_bounds("prop-enabled").expect("Enabled field");
    cx.simulate_click(enabled.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    cx.simulate_keystrokes("up");
    ide.read_with(cx, |ide, _| assert!(ide.form.controls[control_idx].enabled));
}

#[gpui::test]
fn control_font_style_properties_are_boolean_dropdowns(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    ide.update(cx, |ide, cx| {
        ide.add_control(ControlKind::TextBox);
        ide.select(Some(0));
        cx.notify();
        for key in ["fontbold", "fontitalic", "fontunderline"] {
            assert!(
                ide.is_boolean_prop(0, key),
                "{key} should use a boolean dropdown"
            );
        }
        for key in [
            "font.bold",
            "font.italic",
            "font.underline",
            "font.strikethrough",
        ] {
            assert!(
                ide.is_boolean_prop(0, key),
                "{key} should use a boolean dropdown"
            );
        }
    });
}

#[gpui::test]
fn container_property_dropdown_lists_form_and_valid_containers(cx: &mut gpui::TestAppContext) {
    let (ide, _cx) = ide_window(cx);
    let child = ide.update(cx, |ide, cx| {
        ide.form.controls = vec![
            ControlSpec::new(
                "Frame1",
                ControlKind::Frame,
                Rect::new(10.0, 10.0, 200.0, 150.0),
            ),
            ControlSpec::new(
                "Picture1",
                ControlKind::PictureBox,
                Rect::new(20.0, 20.0, 120.0, 80.0),
            ),
            ControlSpec::new(
                "Text1",
                ControlKind::TextBox,
                Rect::new(30.0, 30.0, 80.0, 24.0),
            ),
        ];
        ide.form.controls[1].container = Some("Frame1".into());
        ide.select(Some(2));
        cx.notify();
        let choices = ide.property_choices(2, "container").unwrap();
        assert_eq!(choices[0], ("Form".into(), String::new()));
        assert_eq!(choices[1], ("Frame1".into(), "Frame1".into()));
        assert!(
            choices.iter().any(|(_, value)| value == "Picture1"),
            "an ancestor container is a valid choice"
        );
        let frame_choices = ide.property_choices(0, "container").unwrap();
        assert_eq!(
            frame_choices.len(),
            1,
            "Frame1 cannot contain itself or Picture1"
        );
        assert_eq!(frame_choices[0].0, "Form");
        ide.apply_enum_property(2, "container", "");
        assert_eq!(ide.form.controls[2].container, None);
        ide.apply_enum_property(2, "container", "Frame1");
        assert_eq!(ide.form.controls[2].container.as_deref(), Some("Frame1"));
        2
    });
    assert_eq!(child, 2);
}

#[gpui::test]
fn font_name_property_keeps_an_unknown_font_selectable(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    let installed = cx.text_system().all_font_names();
    let chosen = installed
        .iter()
        .find(|font| !font.starts_with('.'))
        .cloned()
        .unwrap_or_else(|| "Oxidized Missing Font".to_string());
    ide.update(cx, |ide, _| {
        ide.apply_prop(FORM_IDX, "fontname", "Oxidized Missing Font");
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("prop-fontname").is_some());
    ide.update(cx, |ide, _| {
        let choices = ide.property_choices(FORM_IDX, "fontname");
        assert!(
            choices.is_none(),
            "installed fonts are provided by the window system"
        );
        assert_eq!(
            ide.prop_value(FORM_IDX, "fontname"),
            "Oxidized Missing Font"
        );
    });
    let selector = cx.debug_bounds("prop-fontname").unwrap();
    cx.simulate_click(selector.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    let font_choice = cx
        .debug_bounds(sel(format!(
            "prop-fontname-choice-{}",
            chosen.to_lowercase()
        )))
        .expect("installed font appears in the selector");
    cx.simulate_click(font_choice.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| {
        assert_eq!(ide.form.font.name, chosen);
    });
}

#[gpui::test]
fn extended_component_properties_apply_and_round_trip(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    ide.update(cx, |ide, _| {
        ide.form.controls = vec![
            ControlSpec::new(
                "Slider1",
                ControlKind::Slider,
                Rect::new(0.0, 0.0, 160.0, 40.0),
            ),
            ControlSpec::new(
                "Shape1",
                ControlKind::Shape,
                Rect::new(0.0, 50.0, 100.0, 60.0),
            ),
            ControlSpec::new(
                "Grid1",
                ControlKind::DataGrid,
                Rect::new(0.0, 120.0, 320.0, 140.0),
            ),
            ControlSpec::new(
                "Tabs1",
                ControlKind::TabControl,
                Rect::new(0.0, 270.0, 320.0, 200.0),
            ),
        ];
        ide.form.controls[3].tabs = vec!["General".into(), "Advanced".into(), "About".into()];
        for (idx, key, value) in [
            (0, "min", "10"),
            (0, "max", "90"),
            (0, "smallchange", "2"),
            (0, "largechange", "8"),
            (0, "orientation", "1"),
            (1, "shape", "3"),
            (1, "fillstyle", "0"),
            (2, "rows", "8"),
            (2, "cols", "6"),
            (2, "fixedrows", "2"),
            (2, "fixedcols", "2"),
            (2, "editable", "True"),
            (2, "gridscrollbars", "1"),
            (3, "tab", "2"),
        ] {
            ide.apply_prop(idx, key, value);
        }
        assert_eq!(
            (
                ide.form.controls[0].scroll_min,
                ide.form.controls[0].scroll_max
            ),
            (10, 90)
        );
        assert_eq!(ide.form.controls[0].orientation, 1);
        assert_eq!(ide.prop_value(0, "orientation"), "1");
        assert_eq!(ide.form.controls[1].shape_type, 3);
        assert_eq!(ide.form.controls[1].fill_style, 0);
        assert_eq!(ide.form.controls[2].grid.rows, 8);
        assert_eq!(ide.form.controls[2].grid.cols, 6);
        assert_eq!(ide.form.controls[2].grid.fixed_rows, 2);
        assert_eq!(ide.form.controls[2].grid.fixed_cols, 2);
        assert!(ide.form.controls[2].grid.editable);
        assert_eq!(ide.form.controls[2].grid.scroll_bars, 1);
        assert_eq!(ide.form.controls[3].tabs, ["General", "Advanced", "About"]);
        assert_eq!(ide.form.controls[3].tab, 2);
        ide.apply_prop(2, "rows", "1000");
        ide.apply_prop(2, "cols", "1000");
        ide.apply_prop(2, "rows", "1001");
        assert_eq!(
            ide.form.controls[2].grid.rows, 1000,
            "reject sizes above the design allocation cap"
        );
        assert!(ide.status.contains("1000000"));
        assert_eq!(ide.prop_value(3, "tab"), "2");
        let round_trip = FormSpec::from_oxform(&ide.form.to_oxform()).unwrap();
        assert_eq!(round_trip.controls[0].scroll_min, 10);
        assert_eq!(round_trip.controls[0].orientation, 1);
        assert_eq!(round_trip.controls[1].shape_type, 3);
        assert_eq!(round_trip.controls[2].grid.fixed_rows, 2);
        assert!(round_trip.controls[2].grid.editable);
        assert_eq!(
            round_trip.controls[3].tabs,
            ["General", "Advanced", "About"]
        );
        assert_eq!(round_trip.controls[3].tab, 2);
    });
}

#[gpui::test]
fn tab_page_manager_adds_renames_reorders_and_removes_pages(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    ide.update(cx, |ide, cx| {
        let mut tabs = ControlSpec::new(
            "Tabs1",
            ControlKind::TabControl,
            Rect::new(0.0, 0.0, 320.0, 200.0),
        );
        tabs.tabs = vec!["General".into(), "Advanced".into(), "About".into()];
        tabs.tab = 1;
        let mut child = ControlSpec::new(
            "Text1",
            ControlKind::TextBox,
            Rect::new(10.0, 40.0, 120.0, 24.0),
        );
        child.container = Some("Tabs1".into());
        child.page = 2;
        ide.form.controls = vec![tabs, child];
        ide.select(Some(0));
        cx.notify();
    });
    cx.run_until_parked();

    assert!(cx.debug_bounds("tab-page-0").is_some());
    assert!(cx.debug_bounds("tab-page-add").is_some());
    assert!(cx.debug_bounds("tab-page-remove").is_some());
    assert!(cx.debug_bounds("tab-page-up").is_some());
    assert!(cx.debug_bounds("tab-page-down").is_some());

    let advanced = cx.debug_bounds("tab-page-1").unwrap();
    cx.simulate_click(advanced.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| {
        assert_eq!(ide.form.controls[0].tab, 1);
        assert_eq!(ide.prop_value(0, "tabcaptionedit"), "Advanced");
    });

    let page_caption = cx.debug_bounds("prop-tabcaptionedit").unwrap();
    cx.simulate_click(page_caption.center(), gpui::Modifiers::none());
    cx.simulate_keystrokes("Options");
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| {
        assert_eq!(ide.form.controls[0].tabs[1], "Advancedoptions");
    });

    ide.update(cx, |ide, _| {
        ide.apply_prop(0, "tabcaptionedit", "Options");
        ide.move_tab_page(0, 1, 1);
    });
    ide.read_with(cx, |ide, _| {
        assert_eq!(ide.form.controls[0].tabs, ["General", "About", "Options"]);
        assert_eq!(ide.form.controls[0].tab, 2);
        assert_eq!(
            ide.form.controls[1].page, 1,
            "child page follows its page when moved"
        );
    });

    ide.update(cx, |ide, _| ide.remove_tab_page(0, 1));
    ide.read_with(cx, |ide, _| {
        assert_eq!(ide.form.controls[0].tabs, ["General", "Options"]);
        assert_eq!(
            ide.form.controls[1].page, 1,
            "child on a removed page moves to a remaining page"
        );
    });

    ide.update(cx, |ide, _| {
        ide.add_tab_page(0);
        assert_eq!(ide.form.controls[0].tabs.last().unwrap(), "Page 3");
        assert_eq!(ide.form.controls[0].tab, 2);
    });
}

#[gpui::test]
fn designer_tab_headers_show_and_select_components_on_each_page(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    ide.update(cx, |ide, cx| {
        let mut tabs = ControlSpec::new(
            "Tabs1",
            ControlKind::TabControl,
            Rect::new(20.0, 20.0, 300.0, 220.0),
        );
        tabs.tabs = vec!["General".into(), "Advanced".into()];
        let mut general = ControlSpec::new(
            "GeneralButton",
            ControlKind::CommandButton,
            Rect::new(16.0, 56.0, 120.0, 28.0),
        );
        general.caption = "General control".into();
        general.container = Some("Tabs1".into());
        let mut advanced = ControlSpec::new(
            "AdvancedButton",
            ControlKind::CommandButton,
            Rect::new(16.0, 56.0, 120.0, 28.0),
        );
        advanced.caption = "Advanced control".into();
        advanced.container = Some("Tabs1".into());
        advanced.page = 1;
        ide.form.controls = vec![tabs, general, advanced];
        cx.notify();
    });
    cx.run_until_parked();

    assert!(cx.debug_bounds("designer-control-1").is_some());
    assert!(cx.debug_bounds("designer-control-2").is_none());

    let advanced_tab = cx
        .debug_bounds("designer-tab-0-1")
        .expect("the Advanced tab header is interactive in the designer");
    cx.simulate_click(advanced_tab.center(), gpui::Modifiers::none());
    cx.run_until_parked();

    ide.read_with(cx, |ide, _| {
        assert_eq!(ide.form.controls[0].tab, 1);
        assert_eq!(ide.selected, Some(0), "the TabControl remains selected");
    });
    assert!(cx.debug_bounds("designer-control-1").is_none());
    assert!(cx.debug_bounds("designer-control-2").is_some());

    let advanced_control = cx.debug_bounds("designer-control-2").unwrap();
    cx.simulate_click(advanced_control.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| {
        assert_eq!(ide.selected, Some(2));
        assert_eq!(ide.prop_value(2, "caption"), "Advanced control");
    });

    ide.update(cx, |ide, _| {
        ide.apply_prop(2, "caption", "Edited on Advanced")
    });
    ide.read_with(cx, |ide, _| {
        assert_eq!(ide.form.controls[2].caption, "Edited on Advanced");
    });
}

#[gpui::test]
fn hiding_a_frame_hides_its_contained_controls_in_the_designer(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    ide.update(cx, |ide, cx| {
        let frame = ControlSpec::new(
            "Frame1",
            ControlKind::Frame,
            Rect::new(16.0, 16.0, 200.0, 120.0),
        );
        let mut label = ControlSpec::new(
            "Label1",
            ControlKind::Label,
            Rect::new(12.0, 24.0, 100.0, 20.0),
        );
        label.caption = "Inside frame".into();
        label.container = Some("Frame1".into());
        ide.form.controls = vec![frame, label];
        cx.notify();
    });
    cx.run_until_parked();

    assert!(cx.debug_bounds("designer-control-0").is_some());
    assert!(cx.debug_bounds("designer-control-1").is_some());

    ide.update(cx, |ide, cx| {
        ide.apply_prop(0, "visible", "False");
        cx.notify();
    });
    cx.run_until_parked();

    assert!(cx.debug_bounds("designer-control-0").is_none());
    assert!(cx.debug_bounds("designer-control-1").is_none());

    ide.update(cx, |ide, cx| {
        ide.apply_prop(0, "visible", "True");
        cx.notify();
    });
    cx.run_until_parked();

    assert!(cx.debug_bounds("designer-control-0").is_some());
    assert!(cx.debug_bounds("designer-control-1").is_some());
}

#[gpui::test]
fn component_picker_selects_hidden_controls_and_can_reveal_their_container(
    cx: &mut gpui::TestAppContext,
) {
    let (ide, cx) = ide_window(cx);
    ide.update(cx, |ide, cx| {
        let frame = ControlSpec::new(
            "Frame1",
            ControlKind::Frame,
            Rect::new(16.0, 16.0, 200.0, 120.0),
        );
        let mut label = ControlSpec::new(
            "Label1",
            ControlKind::Label,
            Rect::new(12.0, 24.0, 100.0, 20.0),
        );
        label.caption = "Inside frame".into();
        label.container = Some("Frame1".into());
        ide.form.controls = vec![frame, label];
        ide.apply_prop(0, "visible", "False");
        cx.notify();
    });
    cx.run_until_parked();

    assert!(cx.debug_bounds("designer-control-1").is_none());
    let picker = cx
        .debug_bounds("component-picker")
        .expect("component selector in the Properties header");
    cx.simulate_click(picker.center(), gpui::Modifiers::none());
    cx.run_until_parked();

    let hidden_label = cx
        .debug_bounds("component-choice-1")
        .expect("hidden child remains listed in the picker");
    cx.simulate_click(hidden_label.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| {
        assert_eq!(ide.selected, Some(1));
        assert_eq!(ide.prop_value(1, "visible"), "True");
    });

    let picker = cx.debug_bounds("component-picker").unwrap();
    cx.simulate_click(picker.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    let hidden_frame = cx
        .debug_bounds("component-choice-0")
        .expect("hidden parent remains listed in the picker");
    cx.simulate_click(hidden_frame.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| {
        assert_eq!(ide.selected, Some(0));
        assert_eq!(ide.prop_value(0, "visible"), "False");
    });

    let visible = cx
        .debug_bounds("prop-visible")
        .expect("the hidden Frame's Visible property");
    cx.simulate_click(visible.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    let true_choice = cx
        .debug_bounds("prop-visible-choice-true")
        .expect("True choice for Visible");
    cx.simulate_click(true_choice.center(), gpui::Modifiers::none());
    cx.run_until_parked();

    ide.read_with(cx, |ide, _| {
        assert!(ide.form.controls[0].visible);
    });
    assert!(cx.debug_bounds("designer-control-0").is_some());
    assert!(cx.debug_bounds("designer-control-1").is_some());
}

#[gpui::test]
fn dropping_and_moving_a_control_uses_the_selected_tab_page(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    ide.update(cx, |ide, cx| {
        let mut tabs = ControlSpec::new(
            "Tabs1",
            ControlKind::TabControl,
            Rect::new(100.0, 100.0, 300.0, 220.0),
        );
        tabs.tabs = vec!["General".into(), "Advanced".into()];
        ide.form.controls.push(tabs);
        cx.notify();
    });
    cx.run_until_parked();

    let advanced_tab = cx.debug_bounds("designer-tab-0-1").unwrap();
    cx.simulate_click(advanced_tab.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| {
        assert_eq!(ide.form.controls[0].tab, 1);
        assert_eq!(ControlLook::design(&ide.form.controls[0]).tab, 1);
    });
    assert!(cx.debug_bounds("designer-tab-selected-0-1").is_some());

    ide.update(cx, |ide, cx| {
        let mut label = ControlSpec::new(
            "Label1",
            ControlKind::Label,
            Rect::new(40.0, 56.0, 100.0, 20.0),
        );
        label.caption = "Label1".into();
        ide.form.controls.push(label);
        ide.select(Some(1));
        cx.notify();
    });
    cx.run_until_parked();

    let label = cx.debug_bounds("designer-control-1").unwrap();
    let tabs = cx.debug_bounds("designer-control-0").unwrap();
    let target = gpui::point(tabs.origin.x + px(120.0), tabs.origin.y + px(120.0));
    drag_by(
        cx,
        label.center(),
        f32::from(target.x - label.center().x),
        f32::from(target.y - label.center().y),
    );
    ide.read_with(cx, |ide, _| {
        assert_eq!(ide.form.controls[1].container.as_deref(), Some("Tabs1"));
        assert_eq!(ide.form.controls[1].page, 1, "drop inherits active page");
    });
    assert!(cx.debug_bounds("designer-control-1").is_some());
    assert!(cx.debug_bounds("designer-tab-selected-0-1").is_some());

    let page = cx
        .debug_bounds("prop-page")
        .expect("a child has a Page selector");
    cx.simulate_click(page.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    let general = cx
        .debug_bounds("prop-page-choice-0")
        .expect("the General page is selectable in Properties");
    cx.simulate_click(general.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| {
        assert_eq!(
            ide.form.controls[1].page, 0,
            "a control can be moved to General"
        );
    });
}

#[gpui::test]
fn toolbox_frames_are_added_to_the_active_tab_and_components_can_be_deleted(
    cx: &mut gpui::TestAppContext,
) {
    let (ide, cx) = ide_window(cx);
    cx.update(|_, app| bind_shortcuts(app));
    ide.update(cx, |ide, cx| {
        let mut tabs = ControlSpec::new(
            "Tabs1",
            ControlKind::TabControl,
            Rect::new(100.0, 100.0, 300.0, 220.0),
        );
        tabs.tabs = vec!["General".into(), "Options".into()];
        ide.form.controls.push(tabs);
        cx.notify();
    });
    cx.run_until_parked();

    let designer = cx.debug_bounds("designer-viewport").unwrap();
    cx.simulate_click(designer.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    let options = cx.debug_bounds("designer-tab-0-1").unwrap();
    cx.simulate_click(options.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    let frame_tool = cx.debug_bounds("tool-Frame").unwrap();
    cx.simulate_click(frame_tool.center(), gpui::Modifiers::none());
    cx.run_until_parked();

    let frame = cx.debug_bounds("designer-control-1").unwrap();
    let tab = cx.debug_bounds("designer-control-0").unwrap();
    ide.read_with(cx, |ide, _| {
        assert_eq!(ide.form.controls[0].tab, 1);
        assert_eq!(ide.form.controls[1].kind, ControlKind::Frame);
        assert_eq!(ide.form.controls[1].container.as_deref(), Some("Tabs1"));
        assert_eq!(ide.form.controls[1].page, 1);
    });
    assert!(frame.origin.y >= tab.origin.y + px(oxbasic_ui::gpui_controls::TAB_STRIP_H));

    let frame_bounds = cx.debug_bounds("designer-control-1").unwrap();
    cx.simulate_click(frame_bounds.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    cx.simulate_keystrokes("delete");
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| {
        assert_eq!(
            ide.form.controls.len(),
            1,
            "Delete removes the selected Frame"
        );
        assert_eq!(ide.selected, None);
    });

    ide.update(cx, |ide, cx| {
        ide.add_control(ControlKind::Label);
        cx.notify();
    });
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| assert_eq!(ide.form.controls.len(), 2));

    let designer = cx.debug_bounds("designer-viewport").unwrap();
    cx.simulate_click(designer.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    let label_bounds = cx.debug_bounds("designer-control-1").unwrap();
    cx.simulate_click(label_bounds.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    cx.dispatch_action(DeleteComponent);
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| {
        assert_eq!(
            ide.form.controls.len(),
            1,
            "Edit > Delete Component removes it"
        );
        assert_eq!(ide.selected, None);
    });
}

#[gpui::test]
fn invalid_component_properties_are_rejected_without_corrupting_the_model(
    cx: &mut gpui::TestAppContext,
) {
    let (ide, _cx) = ide_window(cx);
    ide.update(_cx, |ide, _| {
        ide.form.controls = vec![
            ControlSpec::new(
                "Scroll1",
                ControlKind::HScrollBar,
                Rect::new(0.0, 0.0, 120.0, 17.0),
            ),
            ControlSpec::new(
                "Grid1",
                ControlKind::DataGrid,
                Rect::new(0.0, 30.0, 320.0, 140.0),
            ),
        ];
        ide.apply_prop(0, "min", "32767");
        assert_eq!(ide.form.controls[0].scroll_min, 0);
        assert!(ide.status.contains("Min must be less than Max"));
        ide.apply_prop(1, "fixedrows", "6");
        assert_eq!(ide.form.controls[1].grid.fixed_rows, 1);
        ide.apply_prop(1, "cols", "10000");
        assert_eq!(ide.form.controls[1].grid.cols, 10000);
        ide.apply_prop(1, "rows", "10000");
        assert_eq!(
            ide.form.controls[1].grid.rows, 5,
            "reject total grid size over the cap"
        );
    });
}

#[gpui::test]
fn numeric_property_editor_rejects_non_numeric_keystrokes(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    let idx = ide.update(cx, |ide, cx| {
        ide.add_control(ControlKind::HScrollBar);
        let idx = ide.form.controls.len() - 1;
        ide.select(Some(idx));
        cx.notify();
        idx
    });
    cx.run_until_parked();
    let field = cx.debug_bounds("prop-min").expect("Min numeric field");
    cx.simulate_click(field.center(), gpui::Modifiers::none());
    cx.simulate_keystrokes("backspace");
    cx.simulate_input("1x2");
    ide.read_with(cx, |ide, _| {
        assert_eq!(
            ide.prop_bufs.get(&(idx, "min")).map(String::as_str),
            Some("12")
        );
        assert_eq!(ide.form.controls[idx].scroll_min, 12);
    });
    assert!(Ide::numeric_edit_is_valid("left", "-1.5"));
    assert!(!Ide::numeric_edit_is_valid("left", "1.2.3"));
    assert!(!Ide::numeric_edit_is_valid("left", "1e3"));
    assert!(Ide::numeric_edit_is_valid("min", "-12"));
    assert!(!Ide::numeric_edit_is_valid("min", "1.5"));
}

#[gpui::test]
fn component_enum_and_resource_properties_render_editors(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    ide.update(cx, |ide, cx| {
        ide.form.controls = vec![
            ControlSpec::new(
                "Slider1",
                ControlKind::Slider,
                Rect::new(0.0, 0.0, 160.0, 40.0),
            ),
            ControlSpec::new(
                "Shape1",
                ControlKind::Shape,
                Rect::new(0.0, 50.0, 100.0, 60.0),
            ),
            ControlSpec::new(
                "Grid1",
                ControlKind::DataGrid,
                Rect::new(0.0, 120.0, 320.0, 140.0),
            ),
            ControlSpec::new(
                "Tabs1",
                ControlKind::TabControl,
                Rect::new(0.0, 270.0, 320.0, 200.0),
            ),
            ControlSpec::new(
                "Files1",
                ControlKind::FileListBox,
                Rect::new(0.0, 480.0, 120.0, 84.0),
            ),
        ];
        ide.form.controls[3].tabs = vec!["General".into(), "Advanced".into()];
        ide.select(Some(0));
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("prop-orientation").is_some());
    let orientation = cx.debug_bounds("prop-orientation").unwrap();
    cx.simulate_click(orientation.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds("prop-orientation-choice-1").is_some());
    let vertical = cx.debug_bounds("prop-orientation-choice-1").unwrap();
    cx.simulate_click(vertical.center(), gpui::Modifiers::none());
    ide.read_with(cx, |ide, _| assert_eq!(ide.form.controls[0].orientation, 1));

    for (index, expected) in [
        (1, "prop-shape"),
        (2, "prop-editable"),
        (3, "prop-tabmanager-row"),
        (3, "prop-tabcaptionedit"),
        (4, "prop-path"),
        (4, "prop-pattern"),
    ] {
        ide.update(cx, |ide, cx| {
            ide.select(Some(index));
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds(expected).is_some(), "{expected}");
        if index == 4 {
            assert!(cx.debug_bounds("control-path-pick").is_some());
            assert!(cx.debug_bounds("control-path-clear").is_some());
        }
    }
    ide.update(cx, |ide, cx| {
        ide.select(Some(1));
        cx.notify();
    });
    cx.run_until_parked();
    let shape = cx.debug_bounds("prop-shape").expect("Shape dropdown");
    cx.simulate_click(shape.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    let circle = cx
        .debug_bounds("prop-shape-choice-3")
        .expect("Circle enum choice");
    cx.simulate_click(circle.center(), gpui::Modifiers::none());
    ide.read_with(cx, |ide, _| assert_eq!(ide.form.controls[1].shape_type, 3));
    ide.update(cx, |_ide, cx| cx.notify());
    let shape = cx.debug_bounds("prop-shape").expect("Shape dropdown");
    cx.simulate_click(shape.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    let rounded = cx
        .debug_bounds("prop-shape-choice-4")
        .expect("Rounded Rectangle enum choice");
    cx.simulate_click(rounded.center(), gpui::Modifiers::none());
    ide.read_with(cx, |ide, _| assert_eq!(ide.form.controls[1].shape_type, 4));
    ide.update(cx, |_ide, cx| cx.notify());
    let fill_style = cx
        .debug_bounds("prop-fillstyle")
        .expect("FillStyle dropdown");
    cx.simulate_click(fill_style.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    let diagonal_cross = cx
        .debug_bounds("prop-fillstyle-choice-7")
        .expect("Diagonal Cross hatch choice");
    cx.simulate_click(diagonal_cross.center(), gpui::Modifiers::none());
    ide.read_with(cx, |ide, _| assert_eq!(ide.form.controls[1].fill_style, 7));
}

#[gpui::test]
fn boolean_properties_use_a_true_false_dropdown(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    let index = ide.update(cx, |ide, cx| {
        ide.add_control(ControlKind::TextBox);
        cx.notify();
        ide.form.controls.len() - 1
    });
    cx.run_until_parked();

    let enabled = cx.debug_bounds("prop-enabled").expect("Enabled property");
    let arrow = cx
        .debug_bounds("prop-dropdown-arrow-enabled")
        .expect("centered dropdown arrow");
    assert!(
        enabled.size.width < px(200.0),
        "boolean dropdown is content-sized"
    );
    assert!(
        (enabled.center().y - arrow.center().y).abs() < px(1.0),
        "dropdown arrow is vertically centered"
    );
    assert!(
        arrow.origin.x > enabled.origin.x + enabled.size.width * 0.6,
        "chevron is aligned toward the select's right edge"
    );
    let row = cx.debug_bounds("prop-enabled-row").expect("Enabled row");
    assert!(
        enabled.origin.x > row.origin.x
            && enabled.origin.x + enabled.size.width < row.origin.x + row.size.width,
        "boolean select stays narrower than its row"
    );
    cx.simulate_click(enabled.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    let false_choice = cx
        .debug_bounds("prop-enabled-choice-false")
        .expect("False choice");
    cx.simulate_click(false_choice.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| assert!(!ide.form.controls[index].enabled));

    let enabled = cx.debug_bounds("prop-enabled").expect("Enabled property");
    cx.simulate_click(enabled.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    let true_choice = cx
        .debug_bounds("prop-enabled-choice-true")
        .expect("True choice");
    cx.simulate_click(true_choice.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| assert!(ide.form.controls[index].enabled));
}

#[test]
fn style_round_trips_through_oxform_and_old_files_default_to_zero() {
    let mut f = FormSpec::new("Form1", "F", 100.0, 100.0);
    let mut combo = ControlSpec::new(
        "Combo1",
        ControlKind::ComboBox,
        Rect::new(0.0, 0.0, 100.0, 24.0),
    );
    combo.text = Some("a".into());
    combo.items = vec!["a".into(), "b".into()];
    combo.style = 2;
    f.control(combo);
    let back = FormSpec::from_oxform(&f.to_oxform()).unwrap();
    assert_eq!(back.controls[0].style, 2);
    // a pre-Style file has no "style" key
    let old = r#"{"name":"F","caption":"F","width":10,"height":10,"controls":[
        {"name":"C","kind":"ComboBox","rect":{"left":0,"top":0,"width":9,"height":9}}]}"#;
    assert_eq!(FormSpec::from_oxform(old).unwrap().controls[0].style, 0);
}

#[gpui::test]
fn combo_style_property_is_validated_and_a_simple_combo_gets_room(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    ide.update(cx, |ide, _| {
        ide.add_control(ControlKind::ComboBox);
        ide.apply_prop(0, "style", "2");
        assert_eq!(ide.form.controls[0].style, 2);
        ide.apply_prop(0, "style", "7");
        assert_eq!(
            ide.form.controls[0].style, 2,
            "out-of-range Style is ignored"
        );
        ide.apply_prop(0, "style", "x");
        assert_eq!(ide.form.controls[0].style, 2);
        let h = ide.form.controls[0].rect.height;
        ide.apply_prop(0, "style", "1");
        assert!(
            ide.form.controls[0].rect.height > h,
            "Simple Combo shows its list"
        );
    });
}

/// A form with one of each interactive control, laid out in a column.
fn sample_form() -> FormSpec {
    let mut f = FormSpec::new("Form1", "Sample", 400.0, 500.0);
    let spec = |name: &str, kind: ControlKind, top: f32| {
        let (w, h) = kind.default_size();
        let mut c = ControlSpec::new(name, kind, Rect::new(16.0, top, w, h));
        if kind.has_caption() {
            c.caption = name.into();
        }
        c.text = kind.has_text().then(String::new);
        c
    };
    f.control(spec("Label1", ControlKind::Label, 16.0));
    f.control(spec("Text1", ControlKind::TextBox, 44.0));
    f.control(spec("Command1", ControlKind::CommandButton, 80.0));
    let mut list = spec("List1", ControlKind::ListBox, 120.0);
    list.items = ["Apple", "Banana", "Cherry"].map(String::from).to_vec();
    f.control(list);
    let mut combo = spec("Combo1", ControlKind::ComboBox, 220.0);
    combo.items = ["Red", "Green", "Blue"].map(String::from).to_vec();
    f.control(combo);
    f
}

/// A live program that records each event it receives with `Print`.
fn live_session() -> (DebugSession, std::sync::mpsc::Receiver<DebugEvent>) {
    let src = "Sub Command1_Click()\n Print \"Command1_Click\"\nEnd Sub\n\
               Sub Text1_Change()\n Print \"Text1_Change\"\nEnd Sub\n\
               Sub List1_Click()\n Print \"List1_Click\"\nEnd Sub\n\
               Sub Combo1_Click()\n Print \"Combo1_Click\"\nEnd Sub\n\
               Sub Combo1_Change()\n Print \"Combo1_Change\"\nEnd Sub\n\
               Sub Combo1_DropDown()\n Print \"Combo1_DropDown\"\nEnd Sub\n";
    let (tx, rx) = channel();
    let session = DebugSession::start(src.into(), Arc::new(Mutex::new(HashSet::new())), tx);
    session.send(DebugCommand::Run);
    loop {
        match rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("live")
        {
            DebugEvent::Live => break,
            DebugEvent::Failed(e) => panic!("{}", e),
            _ => {}
        }
    }
    (session, rx)
}

/// The events the program has printed so far.
fn events(rx: &std::sync::mpsc::Receiver<DebugEvent>) -> Vec<String> {
    let mut out = String::new();
    while let Ok(ev) = rx.recv_timeout(std::time::Duration::from_millis(300)) {
        if let DebugEvent::Output(s) = ev {
            out.push_str(&s);
        }
    }
    out.lines().map(String::from).collect()
}

fn run_window(
    cx: &mut gpui::TestAppContext,
    form: FormSpec,
    session: DebugSession,
) -> (Entity<FormRunner>, &mut gpui::VisualTestContext) {
    let (runner, cx) = cx.add_window_view(|_, cx| FormRunner::new(form, 0, session, cx));
    cx.simulate_resize(size(px(500.0), px(560.0)));
    cx.run_until_parked();
    (runner, cx)
}

#[gpui::test]
fn running_list_and_combo_select_items_and_fire_events(cx: &mut gpui::TestAppContext) {
    let (session, rx) = live_session();
    let (runner, cx) = run_window(cx, sample_form(), session);

    // ListBox: click an item to select it
    let banana = cx.debug_bounds("run-List1-item-1").expect("Banana row");
    cx.simulate_click(banana.center(), gpui::Modifiers::none());
    runner.read_with(cx, |r, _| assert_eq!(r.state[3].list_index, Some(1)));

    // ComboBox (Dropdown Combo): closed by default, the arrow drops the list
    // (debug_bounds keeps entries from earlier frames, so "closed" is
    // checked through the control's state, not by a missing element)
    runner.read_with(cx, |r, _| {
        assert!(!r.state[4].dropped, "list starts closed")
    });
    let arrow = cx.debug_bounds("run-Combo1-arrow").expect("combo arrow");
    cx.simulate_click(arrow.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    runner.read_with(cx, |r, _| assert!(r.state[4].dropped));
    let green = cx
        .debug_bounds("run-Combo1-drop-1")
        .expect("Green in the list");
    cx.simulate_click(green.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    runner.read_with(cx, |r, _| {
        assert_eq!(r.state[4].text, "Green", "picking sets Text");
        assert!(!r.state[4].dropped, "the list closes after a pick");
    });
    assert_eq!(
        events(&rx),
        [
            "List1_Click",
            "Combo1_DropDown",
            "Combo1_Change",
            "Combo1_Click"
        ]
    );
}

#[gpui::test]
fn running_textbox_types_and_button_and_label_are_plain(cx: &mut gpui::TestAppContext) {
    let (session, rx) = live_session();
    let (runner, cx) = run_window(cx, sample_form(), session);
    let text = cx.debug_bounds("run-Text1").expect("Text1");
    cx.simulate_click(text.center(), gpui::Modifiers::none());
    cx.simulate_input("hi");
    cx.simulate_keystrokes("backspace");
    runner.read_with(cx, |r, _| assert_eq!(r.state[1].text, "h"));
    let button = cx.debug_bounds("run-Command1").expect("Command1");
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    let label = cx.debug_bounds("run-Label1").expect("Label1");
    cx.simulate_click(label.center(), gpui::Modifiers::none()); // no handler: a no-op
    assert_eq!(
        events(&rx),
        [
            "Text1_Change",
            "Text1_Change",
            "Text1_Change",
            "Command1_Click"
        ]
    );
}

#[gpui::test]
fn dropdown_list_style_cannot_be_typed_into(cx: &mut gpui::TestAppContext) {
    let (session, rx) = live_session();
    let mut form = sample_form();
    form.controls[4].style = 2; // Dropdown List
    let (runner, cx) = run_window(cx, form, session);

    // clicking the text area drops the list; typing does nothing
    let field = cx.debug_bounds("run-Combo1-field").expect("field");
    cx.simulate_click(field.center(), gpui::Modifiers::none());
    runner.read_with(cx, |r, _| assert!(r.state[4].dropped));
    cx.simulate_input("xyz");
    runner.read_with(cx, |r, _| assert_eq!(r.state[4].text, ""));
    let blue = cx.debug_bounds("run-Combo1-drop-2").expect("Blue");
    cx.simulate_click(blue.center(), gpui::Modifiers::none());
    runner.read_with(cx, |r, _| assert_eq!(r.state[4].text, "Blue"));
    assert_eq!(
        events(&rx),
        ["Combo1_DropDown", "Combo1_Change", "Combo1_Click"]
    );
}

#[gpui::test]
fn simple_combo_shows_its_list_and_dropdown_combo_is_editable(cx: &mut gpui::TestAppContext) {
    let (session, rx) = live_session();
    let mut form = sample_form();
    form.controls[4].style = 1; // Simple Combo
    form.controls[4].rect.height = 100.0;
    let (runner, cx) = run_window(cx, form, session);

    assert!(
        cx.debug_bounds("run-Combo1-arrow").is_none(),
        "a Simple Combo has no arrow"
    );
    let item = cx
        .debug_bounds("run-Combo1-item-0")
        .expect("list is always visible");
    cx.simulate_click(item.center(), gpui::Modifiers::none());
    runner.read_with(cx, |r, _| assert_eq!(r.state[4].text, "Red"));
    drop(events(&rx));

    // Style 0: typing edits Text and fires Change per keystroke
    runner.update(cx, |r, cx| {
        r.form.controls[4].style = 0;
        r.form.controls[4].rect.height = 24.0;
        r.state[4] = ControlState::new(&r.form.controls[4]);
        cx.notify();
    });
    cx.run_until_parked();
    let field = cx.debug_bounds("run-Combo1-field").expect("field");
    cx.simulate_click(field.center(), gpui::Modifiers::none());
    cx.simulate_input("ab");
    runner.read_with(cx, |r, _| assert_eq!(r.state[4].text, "ab"));
    assert_eq!(events(&rx), ["Combo1_Change", "Combo1_Change"]);
}

#[gpui::test]
fn dropped_list_closes_when_clicking_elsewhere(cx: &mut gpui::TestAppContext) {
    let (session, _rx) = live_session();
    let (runner, cx) = run_window(cx, sample_form(), session);
    let arrow = cx.debug_bounds("run-Combo1-arrow").expect("arrow");
    cx.simulate_click(arrow.center(), gpui::Modifiers::none());
    runner.read_with(cx, |r, _| assert!(r.state[4].dropped));
    // a second click on the arrow toggles it shut
    let arrow = cx.debug_bounds("run-Combo1-arrow").expect("arrow");
    cx.simulate_click(arrow.center(), gpui::Modifiers::none());
    runner.read_with(cx, |r, _| assert!(!r.state[4].dropped));
    // clicking another control closes it too
    cx.simulate_click(arrow.center(), gpui::Modifiers::none());
    let button = cx.debug_bounds("run-Command1").expect("Command1");
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    runner.read_with(cx, |r, _| assert!(!r.state[4].dropped));
}

/// A live program that writes to the form: loading retitles it, and a
/// click shows the typed text in `Label1` and adds it to `List1`.
fn writing_session(form: FormSpec) -> (DebugSession, std::sync::mpsc::Receiver<DebugEvent>) {
    let src = "Dim Clicks As Long\n\
               Sub Form_Load()\n Me.Caption = \"Ready\"\nEnd Sub\n\
               Sub Command1_Click()\n Clicks = Clicks + 1\n \
               Label1.Caption = CStr(Clicks) & \":\" & Text1.Text\n \
               List1.AddItem Text1.Text\nEnd Sub\n";
    let (tx, rx) = channel();
    let session = DebugSession::start_with_form(
        src.into(),
        Some(form),
        Arc::new(Mutex::new(HashSet::new())),
        tx,
    );
    session.send(DebugCommand::Run);
    (session, rx)
}

/// Feed the session's events to the IDE (as its poll task does) until a
/// form change or a form window has arrived.
pub(super) fn pump_until_form(
    ide: &Entity<Ide>,
    rx: &std::sync::mpsc::Receiver<DebugEvent>,
    cx: &mut gpui::VisualTestContext,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut forms = 0;
    while forms == 0 && std::time::Instant::now() < deadline {
        while let Ok(ev) = rx.recv_timeout(std::time::Duration::from_millis(100)) {
            if matches!(ev, DebugEvent::Form(_) | DebugEvent::FormShown(_)) {
                forms += 1;
            }
            ide.update(cx, |ide, cx| ide.on_debug_event(ev, cx));
        }
    }
    cx.run_until_parked();
}

#[gpui::test]
fn program_changes_reach_the_live_window(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    let form = sample_form();
    let (session, rx) = writing_session(form.clone());
    ide.update(cx, |ide, cx| {
        ide.form = form;
        ide.session = Some(session.clone());
        cx.notify();
    });

    // the program loads and shows its form: the window opens from the
    // events the session sends (Form_Load has already retitled the form)
    pump_until_form(&ide, &rx, cx);
    cx.run_until_parked();
    let handle = ide
        .read_with(cx, |ide, _| ide.form_window())
        .expect("the form window is open");
    let mut win = gpui::VisualTestContext::from_window(handle.into(), cx);
    win.simulate_resize(size(px(500.0), px(560.0)));
    win.run_until_parked();
    handle
        .read_with(&win, |r, _| assert_eq!(r.form.caption, "Ready"))
        .unwrap();

    // the user types in Text1 and clicks the button
    let text = win.debug_bounds("run-Text1").expect("Text1");
    win.simulate_click(text.center(), gpui::Modifiers::none());
    win.simulate_input("hi");
    let button = win.debug_bounds("run-Command1").expect("Command1");
    win.simulate_click(button.center(), gpui::Modifiers::none());
    pump_until_form(&ide, &rx, cx);
    win.run_until_parked();

    // the program saw the typed text and wrote to Label1 and List1; the
    // window shows it, and still holds what the user typed
    handle
        .read_with(&win, |r, _| {
            assert_eq!(r.form.controls[0].caption, "1:hi");
            assert_eq!(
                r.form.controls[3].items,
                ["Apple", "Banana", "Cherry", "hi"]
            );
            assert_eq!(r.state[1].text, "hi", "the typed text stays");
        })
        .unwrap();
    session.send(DebugCommand::Stop);
}

/// A form with a Label, CheckBox, two OptionButtons, a Timer, a two-button
/// array and a TextBox, and a program that reacts to each.
fn interactive_session() -> (
    FormSpec,
    DebugSession,
    std::sync::mpsc::Receiver<DebugEvent>,
) {
    let mut f = FormSpec::new("Form1", "Interactive", 400.0, 300.0);
    f.label("Label1", "start", Rect::new(16.0, 8.0, 200.0, 20.0));
    f.control(ControlSpec::new(
        "Check1",
        ControlKind::CheckBox,
        Rect::new(16.0, 40.0, 110.0, 22.0),
    ));
    for n in 1..=2 {
        f.control(ControlSpec::new(
            &format!("Option{}", n),
            ControlKind::OptionButton,
            Rect::new(16.0, 40.0 + 24.0 * n as f32, 110.0, 22.0),
        ));
    }
    let mut timer = ControlSpec::new("Timer1", ControlKind::Timer, Rect::new(0.0, 0.0, 0.0, 0.0));
    timer.interval_ms = 100;
    timer.visible = false;
    f.control(timer);
    for i in 0..2 {
        let mut b = ControlSpec::new(
            "Cmd",
            ControlKind::CommandButton,
            Rect::new(150.0, 40.0 + 34.0 * i as f32, 90.0, 28.0),
        );
        b.index = Some(i);
        f.control(b);
    }
    f.text_box("Text1", "", Rect::new(16.0, 150.0, 120.0, 24.0));

    let src = "Dim Ticks As Long\n\
        Sub Check1_Click()\n Label1.Caption = \"check=\" & Check1.Value\nEnd Sub\n\
        Sub Option2_Click()\n Label1.Caption = \"opt2=\" & Option2.Value & Option1.Value\nEnd Sub\n\
        Sub Cmd_Click(Index As Integer)\n Label1.Caption = \"cmd\" & Index\n Text1.SetFocus\nEnd Sub\n\
        Sub Timer1_Timer()\n Ticks = Ticks + 1\n Label1.Caption = \"tick\" & Ticks\n \
        If Ticks = 2 Then Timer1.Enabled = False\nEnd Sub\n";
    let (tx, rx) = channel();
    let session = DebugSession::start_with_form(
        src.into(),
        Some(f.clone()),
        Arc::new(Mutex::new(HashSet::new())),
        tx,
    );
    session.send(DebugCommand::Run);
    (f, session, rx)
}

/// Open the IDE's live window for `form` and `session`.
pub(super) fn open_live_window(
    ide: &Entity<Ide>,
    form: FormSpec,
    session: &DebugSession,
    rx: &std::sync::mpsc::Receiver<DebugEvent>,
    cx: &mut gpui::VisualTestContext,
) -> (WindowHandle<FormRunner>, gpui::VisualTestContext) {
    ide.update(cx, |ide, cx| {
        ide.form = form;
        ide.session = Some(session.clone());
        cx.notify();
    });
    // the session announces itself and shows its startup form
    pump_until_form(ide, rx, cx);
    cx.run_until_parked();
    let handle = ide
        .read_with(cx, |ide, _| ide.form_window())
        .expect("the form window is open");
    let win = gpui::VisualTestContext::from_window(handle.into(), cx);
    win.simulate_resize(size(px(500.0), px(400.0)));
    win.run_until_parked();
    (handle, win)
}

#[gpui::test]
fn checkbox_option_and_control_array_events(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    let (form, session, rx) = interactive_session();
    let (handle, mut win) = open_live_window(&ide, form, &session, &rx, cx);
    let click = |win: &mut gpui::VisualTestContext, sel: &'static str| {
        let b = win.debug_bounds(sel).unwrap_or_else(|| panic!("{}", sel));
        win.simulate_click(b.center(), gpui::Modifiers::none());
    };
    let label = |win: &gpui::VisualTestContext| -> String {
        handle
            .read_with(win, |r, _| r.form.controls[0].caption.clone())
            .unwrap()
    };

    // a click checks the box, and the handler reads Value = 1
    click(&mut win, "run-Check1");
    pump_until_form(&ide, &rx, cx);
    win.run_until_parked();
    assert_eq!(label(&win), "check=1");
    handle
        .read_with(&win, |r, _| assert_eq!(r.state[1].value, 1))
        .unwrap();
    // a second click unchecks it
    click(&mut win, "run-Check1");
    pump_until_form(&ide, &rx, cx);
    win.run_until_parked();
    assert_eq!(label(&win), "check=0");

    // choosing Option1 then Option2 leaves only Option2 chosen
    click(&mut win, "run-Option1");
    click(&mut win, "run-Option2");
    pump_until_form(&ide, &rx, cx);
    win.run_until_parked();
    assert_eq!(label(&win), "opt2=TrueFalse");
    handle
        .read_with(&win, |r, _| {
            assert_eq!((r.state[2].value, r.state[3].value), (0, 1));
        })
        .unwrap();

    // the second element of the array raises Cmd_Click with Index = 1, and
    // its handler moves the focus to Text1
    click(&mut win, "run-Cmd(1)");
    pump_until_form(&ide, &rx, cx);
    win.run_until_parked();
    assert_eq!(label(&win), "cmd1");
    // Cmd_Click called Text1.SetFocus: the text box now has the keyboard
    let runner = handle.entity(&win).expect("the runner");
    let focused = runner.update_in(&mut win, |r, window, _| r.focus[&7].is_focused(window));
    assert!(focused, "SetFocus gave Text1 the focus");
    // the first element is told it is element 0
    click(&mut win, "run-Cmd(0)");
    pump_until_form(&ide, &rx, cx);
    win.run_until_parked();
    assert_eq!(label(&win), "cmd0");
    session.send(DebugCommand::Stop);
}

/// Let the program run what the window asked of it, and show the result.
pub(super) fn settle(
    ide: &Entity<Ide>,
    rx: &std::sync::mpsc::Receiver<DebugEvent>,
    win: &mut gpui::VisualTestContext,
    cx: &mut gpui::VisualTestContext,
) {
    std::thread::sleep(std::time::Duration::from_millis(150));
    while let Ok(ev) = rx.try_recv() {
        ide.update(cx, |ide, cx| ide.on_debug_event(ev, cx));
    }
    cx.run_until_parked();
    win.run_until_parked();
}

#[gpui::test]
fn timers_fire_in_the_live_window_and_obey_enabled(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    let (form, session, rx) = interactive_session();
    let (handle, mut win) = open_live_window(&ide, form, &session, &rx, cx);
    let label = |win: &gpui::VisualTestContext| -> String {
        handle
            .read_with(win, |r, _| r.form.controls[0].caption.clone())
            .unwrap()
    };
    handle
        .read_with(&win, |r, _| assert_eq!(r.timers.len(), 1, "Timer1 runs"))
        .unwrap();

    // one interval: Timer1_Timer runs once
    win.executor()
        .advance_clock(std::time::Duration::from_millis(100));
    settle(&ide, &rx, &mut win, cx);
    assert_eq!(label(&win), "tick1");

    // the second tick sets Timer1.Enabled = False, which stops the timer
    win.executor()
        .advance_clock(std::time::Duration::from_millis(100));
    settle(&ide, &rx, &mut win, cx);
    assert_eq!(label(&win), "tick2");
    handle
        .read_with(&win, |r, _| {
            assert!(!r.form.controls[4].enabled);
            assert!(r.timers.is_empty(), "a disabled timer is stopped");
        })
        .unwrap();

    // more time brings no more ticks
    win.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    settle(&ide, &rx, &mut win, cx);
    assert_eq!(label(&win), "tick2");
    session.send(DebugCommand::Stop);
}

#[gpui::test]
fn the_inspector_edits_tab_index_tab_stop_and_key_preview(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    ide.update(cx, |ide, cx| {
        ide.add_control(ControlKind::TextBox); // 0: Text1
        ide.add_control(ControlKind::CommandButton); // 1: Command1
        ide.add_control(ControlKind::Label); // 2: Label1
        ide.select(Some(1));
        cx.notify();
    });
    cx.run_until_parked();
    // type a new TabIndex for the button: it goes first
    let field = cx.debug_bounds("prop-tabindex").expect("TabIndex field");
    cx.simulate_click(field.center(), gpui::Modifiers::none());
    cx.simulate_keystrokes("backspace backspace");
    cx.simulate_input("0");
    ide.read_with(cx, |ide, _| {
        assert_eq!(ide.form.tab_order(), [1, 0, 2]);
        assert_eq!(ide.prop_value(0, "tabindex"), "1");
    });
    // TabStop off
    let field = cx.debug_bounds("prop-tabstop").expect("TabStop field");
    cx.simulate_click(field.center(), gpui::Modifiers::none());
    cx.simulate_keystrokes("down enter");
    ide.read_with(cx, |ide, _| {
        assert!(!ide.form.controls[1].tab_stop);
        assert_eq!(ide.form.tab_stops(), [0], "the button is skipped");
    });
    // the form's own KeyPreview
    ide.update(cx, |ide, cx| {
        ide.select(None);
        cx.notify();
    });
    cx.run_until_parked();
    let field = cx.debug_bounds("prop-keypreview").expect("KeyPreview");
    cx.simulate_click(field.center(), gpui::Modifiers::none());
    cx.simulate_keystrokes("space");
    ide.read_with(cx, |ide, _| assert!(ide.form.key_preview));
    // nothing but a Timer lacks a TabIndex; a label has no TabStop row
    ide.update(cx, |ide, _| {
        assert!(!ide.inspector_rows(2).iter().any(|(k, _)| *k == "tabstop"));
        assert!(ide.inspector_rows(2).iter().any(|(k, _)| *k == "tabindex"));
    });
}

#[gpui::test]
fn properties_panel_scrolls_its_rows_without_scrolling_its_header(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    ide.update(cx, |ide, cx| {
        ide.form.controls.push(ControlSpec::new(
            "Grid1",
            ControlKind::DataGrid,
            Rect::new(8.0, 8.0, 320.0, 140.0),
        ));
        ide.select(Some(0));
        cx.notify();
    });
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| {
        assert_eq!(ide.selected, Some(0), "grid selection remains active")
    });
    assert!(cx.debug_bounds("properties-scroll").is_some());
    assert!(cx.debug_bounds("properties-scroll-viewport").is_some());
    assert!(cx.debug_bounds("scrollbar-properties-vertical").is_none());
    assert!(cx.debug_bounds("inspector-title").is_some());
    assert!(cx.debug_bounds("prop-name").is_some());
    // Wheel scrolling past the end stays clamped rather than overscrolling.
    let viewport = cx
        .debug_bounds("properties-scroll-viewport")
        .expect("properties scroll viewport");
    let wheel_at = viewport.center();
    for _ in 0..20 {
        cx.simulate_event(gpui::ScrollEvent {
            position: wheel_at,
            delta: gpui::ScrollDelta::Lines(gpui::point(0.0, -8.0)),
            modifiers: gpui::Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
    }
    cx.run_until_parked();
    let max = ide.read_with(cx, |ide, _| ide.properties_scroll.max_offset().y);
    let offset = ide.read_with(cx, |ide, _| ide.properties_scroll.offset().y);
    assert!(
        offset >= -max,
        "scroll offset {offset:?} must not bounce past {max:?}"
    );
    let header = cx.debug_bounds("inspector-title").unwrap();
    let hint = cx.debug_bounds("inspector-hint").unwrap();
    let last_row = cx.debug_bounds("prop-fontunderline-row").unwrap();
    assert!(hint.origin.y >= last_row.origin.y + last_row.size.height);
    assert!(hint.origin.y >= viewport.origin.y + viewport.size.height);
    assert!(header.origin.y + header.size.height <= viewport.origin.y);
}

#[gpui::test]
fn scrolling_properties_dismisses_an_open_dropdown(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    cx.simulate_resize(size(px(900.0), px(480.0)));
    ide.update(cx, |ide, cx| {
        ide.form.controls.clear();
        ide.select(None);
        ide.toggle_prop_dropdown(FORM_IDX, "keypreview");
        cx.notify();
    });
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| assert!(ide.prop_dropdown.is_some()));

    ide.update(cx, |ide, cx| {
        ide.properties_scroll.set_offset(point(px(0.0), px(-24.0)));
        cx.notify();
    });
    cx.run_until_parked();
    let offset = ide.read_with(cx, |ide, _| ide.properties_scroll.offset().y);
    assert_ne!(
        offset,
        px(0.0),
        "test must actually scroll the Properties viewport"
    );
    ide.read_with(cx, |ide, _| {
        assert!(
            ide.prop_dropdown.is_none(),
            "scroll closes the menu before it can escape the viewport"
        );
    });
}

#[gpui::test]
fn dragging_a_control_onto_a_frame_puts_it_in_and_off_takes_it_out(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    ide.update(cx, |ide, cx| {
        let mut frame = ControlSpec::new(
            "Frame1",
            ControlKind::Frame,
            Rect::new(150.0, 20.0, 200.0, 150.0),
        );
        frame.caption = "Box".into();
        ide.form.control(frame);
        ide.form
            .button("Command1", "Go", Rect::new(16.0, 200.0, 90.0, 28.0));
        cx.notify();
    });
    cx.run_until_parked();
    // drag the button 200 right and 150 up, into the frame
    let b = cx.debug_bounds("designer-control-1").expect("Command1");
    drag_by(
        cx,
        gpui::point(b.origin.x + px(5.0), b.origin.y + px(5.0)),
        200.0,
        -150.0,
    );
    ide.read_with(cx, |ide, _| {
        let c = &ide.form.controls[1];
        assert_eq!(c.container.as_deref(), Some("Frame1"));
        // it stays where it was dropped on screen: 216,50 on the form is
        // 66,30 inside the frame at 150,20
        assert_eq!((c.rect.left, c.rect.top), (66.0, 30.0));
        assert_eq!(ide.form.form_origin(1), (216.0, 50.0));
    });
    // moving the frame moves what is in it
    ide.update(cx, |ide, cx| {
        ide.form.controls[0].rect.left = 160.0;
        cx.notify();
    });
    cx.run_until_parked();
    let b2 = cx.debug_bounds("designer-control-1").expect("Command1");
    assert_eq!(
        b2.origin.x - b.origin.x,
        px(210.0),
        "200 dragged + 10 the frame moved"
    );
    // and dragging it back out leaves it on the form
    drag_by(
        cx,
        gpui::point(b2.origin.x + px(5.0), b2.origin.y + px(5.0)),
        -200.0,
        150.0,
    );
    ide.read_with(cx, |ide, _| {
        let c = &ide.form.controls[1];
        assert_eq!(c.container, None);
        assert_eq!((c.rect.left, c.rect.top), (26.0, 200.0));
    });
}

#[gpui::test]
fn the_image_toolbox_button_adds_an_image_with_vb_defaults(cx: &mut gpui::TestAppContext) {
    let (ide, cx) = ide_window(cx);
    let button = cx.debug_bounds("tool-Image").expect("the Image button");
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| {
        let c = &ide.form.controls[0];
        assert_eq!((c.kind, c.name.as_str()), (ControlKind::Image, "Image1"));
        assert_eq!(
            (c.rect.width, c.rect.height),
            ControlKind::Image.default_size()
        );
        assert!(!c.stretch && c.caption.is_empty());
    });
}
