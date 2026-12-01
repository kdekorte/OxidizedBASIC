//! Visual checks of the editor's scrolling and painting: the row height the
//! code assumes, the reach of the horizontal scrollbar, and how far the view
//! jumps when the caret moves out of view.

use super::*;

/// The IDE with `text` in its code window (the same helper the other editor
/// test files carry), focused and parked.
fn editor_with(
    text: &str,
    cx: &mut gpui::TestAppContext,
) -> (Entity<Ide>, gpui::VisualTestContext) {
    let (ide, cx) = cx.add_window_view(|_, cx| Ide::new(None, None, cx));
    cx.simulate_resize(size(px(1200.0), px(800.0)));
    ide.update(cx, |ide, cx| {
        ide.lines = text.split('\n').map(String::from).collect();
        ide.cursor = (0, 0);
        ide.show_code_window(cx);
    });
    cx.run_until_parked();
    let handle = ide
        .read_with(cx, |ide, _| ide.code_window)
        .expect("code window");
    let mut code = gpui::VisualTestContext::from_window(handle, cx);
    code.simulate_resize(size(px(900.0), px(640.0)));
    code.run_until_parked();
    ide.update(&mut code, |_, cx| cx.notify());
    code.run_until_parked();
    let row = code.debug_bounds("editor-row-0").expect("row 0");
    code.simulate_click(row.center(), gpui::Modifiers::none());
    code.simulate_keystrokes("cmd-up");
    (ide, code)
}

/// One row's height and the editor's measured character width.
#[gpui::test]
fn the_rows_are_as_tall_as_the_scroller_assumes(cx: &mut gpui::TestAppContext) {
    let (ide, mut cx) = editor_with("one\ntwo", cx);
    let row = cx.debug_bounds("editor-row-0").expect("row 0");
    assert_eq!(row.size.height, px(ROW_H), "h_5 must match ROW_H");
    let _ = ide;
}

/// With wrap off, a long line: the content must be wide enough that the
/// horizontal scrollbar can reach the line's last character.
#[gpui::test]
fn a_long_line_is_reachable_by_horizontal_scroll(cx: &mut gpui::TestAppContext) {
    let line = "x".repeat(300);
    let (ide, mut cx) = editor_with(&line, cx);
    let row = cx.debug_bounds("editor-row-0").expect("row 0");
    // the row's own width is the content width; the text starts at CODE_X
    // and is 300 advances wide. measure the advance the window draws with.
    let window = ide
        .read_with(&mut cx, |ide, _| ide.code_window)
        .expect("code window")
        .into();
    let advance = cx
        .update_window(window, |_, win, _| Ide::editor_char_width(win))
        .expect("advance");
    let needed = CODE_X + 300.0 * advance;
    assert!(
        f32::from(row.size.width) >= needed - 0.5,
        "content {} px but the text ends at {} px (advance {})",
        f32::from(row.size.width),
        needed,
        advance
    );
    let _ = ide;
}

/// Moving the caret down past the bottom of the view scrolls just far
/// enough to show it, not a whole screen.
#[gpui::test]
fn moving_down_scrolls_minimally_instead_of_jumping(cx: &mut gpui::TestAppContext) {
    let text: Vec<String> = (0..200).map(|i| format!("line {}", i)).collect();
    let (ide, mut cx) = editor_with("", cx);
    ide.update(&mut cx, |ide, _| {
        ide.lines = text;
        ide.cursor = (0, 0);
    });
    cx.run_until_parked();
    // jump to the last line: the view must put it at the bottom, not 3 rows
    // from the top (which would look like a bounce)
    ide.update(&mut cx, |ide, cx| {
        ide.cursor = (199, 6);
        ide.reveal_cursor = true;
        cx.notify();
    });
    cx.run_until_parked();
    let handle = ide.read_with(&mut cx, |ide, _| ide.editor_scroll.clone());
    let offset = handle.offset();
    let viewport = f32::from(handle.bounds().size.height);
    let top = -f32::from(offset.y);
    let content_h = 200.0 * ROW_H;
    let caret_bottom = 199.0 * ROW_H + ROW_H;
    assert!(
        top + viewport >= caret_bottom - 0.5,
        "the caret row is not visible: top {} viewport {} of {}",
        top,
        viewport,
        content_h
    );
    assert!(
        top + viewport <= content_h + 0.5,
        "the view scrolled past the end (a jump): top {} viewport {} content {}",
        top,
        viewport,
        content_h
    );

    // a caret that is already in view must not move the view at all
    let before = ide.read_with(&mut cx, |ide, _| ide.editor_scroll.offset());
    ide.update(&mut cx, |ide, cx| {
        ide.cursor = (190, 6);
        ide.reveal_cursor = true;
        cx.notify();
    });
    cx.run_until_parked();
    let after = ide.read_with(&mut cx, |ide, _| ide.editor_scroll.offset());
    assert_eq!(before, after, "an in-view caret moved the view");

    // and a jump to the top leaves the view at the very top, not above it
    ide.update(&mut cx, |ide, cx| {
        ide.cursor = (0, 0);
        ide.reveal_cursor = true;
        cx.notify();
    });
    cx.run_until_parked();
    let top = -f32::from(
        ide.read_with(&mut cx, |ide, _| ide.editor_scroll.offset())
            .y,
    );
    assert!(
        top.abs() < 0.5,
        "the view scrolled above the first row: {}",
        top
    );
}

/// A short source file must not acquire a phantom scroll range from the
/// scrollbar overlay or allow wheel scrolling past its rows.
#[gpui::test]
fn short_editor_content_cannot_be_scrolled_out_of_view(cx: &mut gpui::TestAppContext) {
    let (_ide, mut cx) = editor_with("one\ntwo\nthree", cx);
    let viewport = cx.debug_bounds("editor-viewport").expect("editor viewport");
    let content = cx.debug_bounds("editor-content").expect("editor content");
    assert!(
        content.size.height <= viewport.size.height,
        "short source should fit: content={:?}, viewport={:?}",
        content.size.height,
        viewport.size.height
    );

    let handle = _ide.read_with(&mut cx, |ide, _| ide.editor_scroll.clone());
    assert_eq!(
        handle.max_offset().height,
        px(0.0),
        "no vertical scroll range"
    );
    let at = viewport.center();
    for _ in 0..8 {
        cx.simulate_event(gpui::ScrollWheelEvent {
            position: at,
            delta: gpui::ScrollDelta::Lines(gpui::point(0.0, -5.0)),
            modifiers: gpui::Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
        });
    }
    cx.run_until_parked();
    assert_eq!(
        handle.offset().y,
        px(0.0),
        "wheel cannot scroll past short source"
    );
}

/// Selecting text must not move it: the caret is drawn floating over the
/// row, not as a space-taking child of it, so the characters stay put as
/// the caret moves through them.
#[gpui::test]
fn selecting_text_does_not_shift_it(cx: &mut gpui::TestAppContext) {
    let (ide, mut cx) = editor_with("xxxxxxxxxx", cx);
    let before = cx.debug_bounds("editor-text-0-0").expect("text before");
    // the selection grows and the caret moves through the line
    for _ in 0..6 {
        cx.simulate_keystrokes("shift-right");
        let during = cx.debug_bounds("editor-text-0-0").expect("text during");
        assert_eq!(
            during.origin.x, before.origin.x,
            "the text shifted while selecting"
        );
    }
    // a drag-selection moves the caret the same way
    let row = cx.debug_bounds("editor-row-0").expect("row 0");
    let start = gpui::point(row.origin.x + px(CODE_X + 2.0 * 8.4), row.center().y);
    let end = gpui::point(row.origin.x + px(CODE_X + 6.0 * 8.4), row.center().y);
    let mouse = |cx: &mut gpui::VisualTestContext,
                 at: gpui::Point<gpui::Pixels>,
                 down: bool,
                 held: Option<gpui::MouseButton>| {
        if down {
            cx.simulate_event(gpui::MouseDownEvent {
                button: gpui::MouseButton::Left,
                position: at,
                modifiers: gpui::Modifiers::none(),
                click_count: 1,
                first_mouse: false,
            });
        } else {
            cx.simulate_event(gpui::MouseMoveEvent {
                position: at,
                pressed_button: held,
                modifiers: gpui::Modifiers::none(),
            });
        }
    };
    mouse(&mut cx, start, false, None);
    for at in 1..=8 {
        mouse(&mut cx, start, true, None);
        let x = start.x + (end.x - start.x) * (at as f32 / 8.0);
        mouse(
            &mut cx,
            gpui::point(x, start.y),
            false,
            Some(gpui::MouseButton::Left),
        );
        cx.simulate_event(gpui::MouseUpEvent {
            button: gpui::MouseButton::Left,
            position: gpui::point(x, start.y),
            modifiers: gpui::Modifiers::none(),
            click_count: 1,
        });
        let during = cx
            .debug_bounds("editor-text-0-0")
            .expect("text while dragging");
        assert_eq!(
            during.origin.x, before.origin.x,
            "the text shifted while dragging a selection"
        );
    }
    // The caret uses the editor's measured monospaced advance. The text stays
    // as one shaped run rather than being split at the moving caret.
    let char_w = ide.read_with(&mut cx, |ide, _| ide.char_w);
    cx.simulate_keystrokes("cmd-up home");
    for col in 1..=10 {
        cx.simulate_keystrokes("right");
        let selector = match col {
            1 => "editor-caret-0-0-1",
            2 => "editor-caret-0-0-2",
            3 => "editor-caret-0-0-3",
            4 => "editor-caret-0-0-4",
            5 => "editor-caret-0-0-5",
            6 => "editor-caret-0-0-6",
            7 => "editor-caret-0-0-7",
            8 => "editor-caret-0-0-8",
            9 => "editor-caret-0-0-9",
            10 => "editor-caret-0-0-10",
            _ => unreachable!(),
        };
        let caret = cx.debug_bounds(selector).expect("caret at current column");
        let text = cx
            .debug_bounds("editor-text-0-0")
            .expect("painted text run");
        let expected_x = text.origin.x + px(col as f32 * char_w);
        let delta = f32::from(caret.origin.x - expected_x);
        assert!(
            delta.abs() <= 1.0,
            "caret at column {col} is misaligned by {delta:.2}px"
        );
        let row = cx.debug_bounds("editor-row-0").expect("editor row");
        let y_delta = f32::from(caret.center().y - row.center().y);
        assert!(
            y_delta.abs() <= 1.0,
            "caret at column {col} is vertically off-center by {y_delta:.2}px"
        );
    }
    let _ = ide;
}

/// Moving a caret must not change the shaping of the text run it crosses.
#[gpui::test]
fn moving_the_caret_does_not_reshape_the_text_run(cx: &mut gpui::TestAppContext) {
    let (_ide, mut cx) = editor_with("xxxxxxxxxx", cx);
    let selector = "editor-text-0-0";
    let before = cx.debug_bounds(selector).expect("whole text run");

    for _ in 0..10 {
        cx.simulate_keystrokes("right");
        let during = cx.debug_bounds(selector).expect("same whole text run");
        assert_eq!(
            during.origin, before.origin,
            "the text run moved with the caret"
        );
        assert_eq!(
            during.size, before.size,
            "the text run was reshaped at the caret"
        );
    }
}
