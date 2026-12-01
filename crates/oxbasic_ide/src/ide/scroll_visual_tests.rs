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
    let top = -f32::from(ide.read_with(&mut cx, |ide, _| ide.editor_scroll.offset()).y);
    assert!(top.abs() < 0.5, "the view scrolled above the first row: {}", top);
}
