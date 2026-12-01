//! Word wrap and multiple carets in the real code window: lines that wrap at the
//! window's edge, a click that lands in the right piece, carets added with
//! ⌘-click and ⌥⌘↓, and typing and deleting at all of them at once.

use super::*;

/// The IDE with `text` in its code window (the editor has the keyboard focus),
/// a window `width` pixels wide, and word wrap on or off.
fn editor_with(
    text: &str,
    width: f32,
    wrap: bool,
    cx: &mut gpui::TestAppContext,
) -> (Entity<Ide>, gpui::VisualTestContext) {
    let (ide, cx) = cx.add_window_view(|_, cx| Ide::new(None, None, cx));
    cx.simulate_resize(size(px(1200.0), px(800.0)));
    // the same shortcuts a user has (the app registers them at start-up)
    cx.update(|_, app| bind_shortcuts(app));
    ide.update(cx, |ide, cx| {
        ide.lines = text.split('\n').map(String::from).collect();
        ide.cursor = (0, 0);
        ide.wrap = wrap;
        ide.show_code_window(cx);
    });
    cx.run_until_parked();
    let handle = ide
        .read_with(cx, |ide, _| ide.code_window)
        .expect("code window");
    let mut code = gpui::VisualTestContext::from_window(handle, cx);
    code.simulate_resize(size(px(width), px(640.0)));
    code.run_until_parked();
    // more frames, so the editor knows its width and wraps at it
    for _ in 0..3 {
        ide.update(&mut code, |_, cx| cx.notify());
        code.run_until_parked();
    }
    let row = code.debug_bounds("editor-row-0").expect("row 0");
    code.simulate_click(row.center(), gpui::Modifiers::none());
    code.simulate_keystrokes("cmd-up");
    (ide, code)
}

fn text(ide: &Entity<Ide>, cx: &mut gpui::VisualTestContext) -> String {
    ide.read_with(cx, |ide, _| ide.lines.join("\n"))
}

fn cursor(ide: &Entity<Ide>, cx: &mut gpui::VisualTestContext) -> (usize, usize) {
    ide.read_with(cx, |ide, _| ide.cursor)
}

fn carets(ide: &Entity<Ide>, cx: &mut gpui::VisualTestContext) -> usize {
    ide.read_with(cx, |ide, _| 1 + ide.extra.len())
}

/// The window point of column `col` in the first piece of text row `row` (in
/// the editor's 14 px Menlo, 8.4 px a character, the code 8 px in from its box).
fn point_at(
    row: usize,
    seg: usize,
    col: usize,
    cx: &mut gpui::VisualTestContext,
) -> gpui::Point<gpui::Pixels> {
    // `debug_bounds` keeps the name for as long as the context lives
    let name: &'static str = Box::leak(
        if seg == 0 {
            format!("editor-code-{}", row)
        } else {
            format!("editor-code-{}-{}", row, seg)
        }
        .into_boxed_str(),
    );
    let Some(b) = cx.debug_bounds(name) else {
        panic!("{} is drawn", name);
    };
    gpui::point(b.origin.x + px(8.0 + 8.4 * col as f32 + 1.0), b.center().y)
}

/// Fifty words, so the line is far wider than any test window.
fn long_line() -> String {
    (0..50)
        .map(|i| format!("w{:02}", i))
        .collect::<Vec<_>>()
        .join(" ")
}

#[gpui::test]
fn without_wrap_a_long_line_is_one_row(cx: &mut gpui::TestAppContext) {
    let (_ide, mut cx) = editor_with(&format!("{}\nshort", long_line()), 700.0, false, cx);
    let cx = &mut cx;
    assert!(cx.debug_bounds("editor-row-0").is_some());
    assert!(
        cx.debug_bounds("editor-row-0-1").is_none(),
        "no second piece"
    );
    assert!(cx.debug_bounds("editor-row-1").is_some());
}

#[gpui::test]
fn with_wrap_a_long_line_continues_on_the_next_rows(cx: &mut gpui::TestAppContext) {
    let (ide, mut cx) = editor_with(&format!("{}\nshort", long_line()), 700.0, true, cx);
    let cx = &mut cx;
    let cols = ide
        .read_with(cx, |ide, _| ide.wrap_cols)
        .expect("the width is measured");
    assert!(
        (60..=90).contains(&cols),
        "a 700 px window holds about 70 columns: {}",
        cols
    );
    let first = cx.debug_bounds("editor-row-0").expect("piece 0");
    let second = cx
        .debug_bounds("editor-row-0-1")
        .expect("the line continues");
    assert!(second.origin.y > first.origin.y, "below the first piece");
    assert!(first.size.width <= px(700.0), "no wider than the window");
    // the next text row is drawn after the last piece of this one
    let short = cx.debug_bounds("editor-row-1").expect("row 1");
    assert!(short.origin.y > second.origin.y);
}

#[gpui::test]
fn a_click_in_a_continuation_lands_on_that_part_of_the_line(cx: &mut gpui::TestAppContext) {
    let (ide, mut cx) = editor_with(&format!("{}\nshort", long_line()), 700.0, true, cx);
    let cx = &mut cx;
    let start = ide.read_with(cx, |ide, _| ide.editor_layout().rows[1].start);
    assert!(start > 0, "the second piece starts part way along the line");
    let at = point_at(0, 1, 5, cx);
    cx.simulate_click(at, gpui::Modifiers::none());
    assert_eq!(cursor(&ide, cx), (0, start + 5));
}

#[gpui::test]
fn the_down_arrow_moves_by_text_rows_and_typing_lands_where_the_caret_is(
    cx: &mut gpui::TestAppContext,
) {
    let (ide, mut cx) = editor_with(&format!("{}\nshort", long_line()), 700.0, true, cx);
    let cx = &mut cx;
    cx.simulate_keystrokes("down");
    assert_eq!(cursor(&ide, cx).0, 1, "a text row, not a drawn one");
    cx.simulate_keystrokes("cmd-up");
    cx.simulate_input("Z");
    assert!(text(&ide, cx).starts_with("Zw00 w01"));
}

#[gpui::test]
fn turning_wrap_off_puts_the_line_back_on_one_row(cx: &mut gpui::TestAppContext) {
    let (ide, mut cx) = editor_with(&long_line(), 700.0, true, cx);
    let cx = &mut cx;
    assert!(cx.debug_bounds("editor-row-0-1").is_some());
    ide.update(cx, |ide, cx| ide.toggle_word_wrap(cx));
    assert!(ide.read_with(cx, |ide, _| !ide.wrap));
    assert_eq!(
        ide.read_with(cx, |ide, _| ide.editor_layout().rows.len()),
        1
    );
    // the window draws it again on the next frames: the content is one row tall
    // (the debug bounds of an element that has gone are not cleared by GPUI)
    for _ in 0..3 {
        ide.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    }
    let content = cx
        .debug_bounds("editor-content")
        .expect("the editor's content");
    assert!(
        content.size.height < px(ROW_H * 2.0),
        "one row: {:?}",
        content.size
    );
    // and the choice is kept for the next run
    let kept = ide.read_with(cx, |ide, _| settings_store::load(&ide.settings_file));
    assert!(!kept.word_wrap);
    ide.update(cx, |ide, cx| ide.toggle_word_wrap(cx));
    let kept = ide.read_with(cx, |ide, _| settings_store::load(&ide.settings_file));
    assert!(kept.word_wrap);
}

#[gpui::test]
fn a_find_match_and_the_caret_scroll_into_view_in_a_wrapped_line(cx: &mut gpui::TestAppContext) {
    let body = (0..40).map(|_| long_line()).collect::<Vec<_>>().join("\n");
    let (ide, mut cx) = editor_with(&body, 700.0, true, cx);
    let cx = &mut cx;
    // the caret on the last row: the viewport follows it down
    cx.simulate_keystrokes("cmd-down");
    cx.run_until_parked();
    let last = ide.read_with(cx, |ide, _| ide.editor_layout().rows.len());
    assert!(last > 80, "forty lines of two or more pieces: {}", last);
    let offset = ide.read_with(cx, |ide, _| f32::from(ide.editor_scroll.offset().y));
    assert!(offset < -1000.0, "scrolled well down: {}", offset);
}

#[gpui::test]
fn a_command_click_adds_a_caret_and_typing_goes_to_both(cx: &mut gpui::TestAppContext) {
    let (ide, mut cx) = editor_with("one\ntwo\nthree", 900.0, false, cx);
    let cx = &mut cx;
    assert_eq!(carets(&ide, cx), 1);
    // the caret is at the start of row 0; ⌘-click the start of row 2
    let at = point_at(2, 0, 0, cx);
    cx.simulate_click(at, gpui::Modifiers::command());
    assert_eq!(carets(&ide, cx), 2);
    cx.simulate_input("X");
    assert_eq!(text(&ide, cx), "Xone\ntwo\nXthree");
    // a second ⌘-click on a caret takes it away
    let at = point_at(2, 0, 1, cx);
    cx.simulate_click(at, gpui::Modifiers::command());
    assert_eq!(carets(&ide, cx), 1, "the caret at (2, 1) was removed");
}

#[gpui::test]
fn option_command_down_adds_a_caret_on_the_next_row_in_the_same_column(
    cx: &mut gpui::TestAppContext,
) {
    let (ide, mut cx) = editor_with("abcd\nab\nabcdef", 900.0, false, cx);
    let cx = &mut cx;
    cx.simulate_keystrokes("right right right");
    cx.simulate_keystrokes("cmd-alt-down");
    // the second row is shorter: the caret goes to its end (column 2)
    assert_eq!(carets(&ide, cx), 2);
    cx.simulate_keystrokes("cmd-alt-down");
    assert_eq!(carets(&ide, cx), 3);
    cx.simulate_input("!");
    // each new caret is added below the last one, in the last one's column
    assert_eq!(text(&ide, cx), "abc!d\nab!\nab!cdef");
    cx.simulate_keystrokes("escape");
    assert_eq!(carets(&ide, cx), 1, "Escape drops the extra carets");
}

#[gpui::test]
fn deleting_and_new_lines_work_at_every_caret(cx: &mut gpui::TestAppContext) {
    let (ide, mut cx) = editor_with("aaa\nbbb\nccc", 900.0, false, cx);
    let cx = &mut cx;
    // a caret after the second character of each of the three rows
    cx.simulate_keystrokes("right right");
    cx.simulate_keystrokes("cmd-alt-down cmd-alt-down");
    assert_eq!(carets(&ide, cx), 3);
    cx.simulate_keystrokes("backspace");
    assert_eq!(
        text(&ide, cx),
        "aa\nbb\ncc",
        "one character gone from each row"
    );
    cx.simulate_keystrokes("delete");
    assert_eq!(text(&ide, cx), "a\nb\nc", "and one more, after each caret");
    cx.simulate_keystrokes("enter");
    assert_eq!(text(&ide, cx), "a\n\nb\n\nc\n", "a new line at each caret");
    // one undo puts back all three
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(text(&ide, cx), "a\nb\nc");
}

#[gpui::test]
fn copy_paste_and_cut_use_every_selection(cx: &mut gpui::TestAppContext) {
    let (ide, mut cx) = editor_with("one two\nthree four", 900.0, false, cx);
    let cx = &mut cx;
    // "one" on row 0 and "three" on row 1, each selected by its own caret
    ide.update(cx, |ide, cx| {
        ide.cursor = (0, 3);
        ide.anchor = Some((0, 0));
        ide.extra = vec![multi::Caret {
            cursor: (1, 5),
            anchor: Some((1, 0)),
        }];
        cx.notify();
    });
    cx.simulate_keystrokes("cmd-c");
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some("one\nthree"),
        "each selection, one under another"
    );
    cx.simulate_keystrokes("cmd-x");
    assert_eq!(text(&ide, cx), " two\n four");
    assert_eq!(carets(&ide, cx), 2);
    // two lines on the clipboard and two carets: one line to each
    cx.simulate_keystrokes("cmd-v");
    assert_eq!(text(&ide, cx), "one two\nthree four");
}

#[gpui::test]
fn one_undo_puts_back_a_typing_at_every_caret(cx: &mut gpui::TestAppContext) {
    let (ide, mut cx) = editor_with("a\nb\nc", 900.0, false, cx);
    let cx = &mut cx;
    cx.simulate_keystrokes("cmd-alt-down cmd-alt-down");
    cx.simulate_input("xy");
    assert_eq!(text(&ide, cx), "xya\nxyb\nxyc");
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(text(&ide, cx), "a\nb\nc");
    // the extra carets are back too, so redo and typing still reach all three
    assert_eq!(carets(&ide, cx), 3);
}

#[gpui::test]
fn arrow_keys_move_every_caret_and_carets_that_meet_become_one(cx: &mut gpui::TestAppContext) {
    let (ide, mut cx) = editor_with("ab\nab", 900.0, false, cx);
    let cx = &mut cx;
    cx.simulate_keystrokes("cmd-alt-down");
    assert_eq!(carets(&ide, cx), 2);
    cx.simulate_keystrokes("right");
    cx.simulate_input("Z");
    assert_eq!(text(&ide, cx), "aZb\naZb", "both moved");
    // Home on both rows is two carets in two places; Up from the lower one
    // lands on the upper one's row and column
    cx.simulate_keystrokes("home");
    cx.simulate_keystrokes("up");
    assert_eq!(carets(&ide, cx), 1, "two carets in one place are one");
}

#[gpui::test]
fn a_plain_click_and_typing_go_back_to_one_caret(cx: &mut gpui::TestAppContext) {
    let (ide, mut cx) = editor_with("one\ntwo", 900.0, false, cx);
    let cx = &mut cx;
    cx.simulate_keystrokes("cmd-alt-down");
    assert_eq!(carets(&ide, cx), 2);
    let at = point_at(0, 0, 2, cx);
    cx.simulate_click(at, gpui::Modifiers::none());
    assert_eq!(carets(&ide, cx), 1);
    assert_eq!(cursor(&ide, cx), (0, 2));
}

#[gpui::test]
fn wrap_and_a_fold_together_leave_the_right_rows(cx: &mut gpui::TestAppContext) {
    let src = format!("Sub A()\n  x = \"{}\"\nEnd Sub\nlast", long_line());
    let (ide, mut cx) = editor_with(&src, 700.0, true, cx);
    let cx = &mut cx;
    let before = ide.read_with(cx, |ide, _| ide.editor_layout().rows.len());
    assert!(before > 4, "the long line wraps: {}", before);
    ide.update(cx, |ide, _| {
        ide.toggle_fold(0);
    });
    let after = ide.read_with(cx, |ide, _| ide.editor_layout().rows.clone());
    let texts: Vec<usize> = after.iter().map(|r| r.row).collect();
    assert_eq!(
        texts,
        vec![0, 2, 3],
        "the folded body (and all its pieces) is left out"
    );
}

#[gpui::test]
fn find_and_a_view_menu_key_go_back_to_one_caret_and_toggle_wrap(cx: &mut gpui::TestAppContext) {
    let (ide, mut cx) = editor_with("one two\none three", 900.0, false, cx);
    let cx = &mut cx;
    cx.simulate_keystrokes("cmd-alt-down");
    assert_eq!(carets(&ide, cx), 2);
    // the object / event boxes move the caret to a handler: one caret again
    ide.update(cx, |ide, _| ide.pick_event("(General)", "Nothing"));
    assert_eq!(carets(&ide, cx), 1);
    // ⌥⌘W toggles word wrap
    assert!(ide.read_with(cx, |ide, _| !ide.wrap));
    cx.simulate_keystrokes("cmd-alt-w");
    assert!(ide.read_with(cx, |ide, _| ide.wrap), "turned on by the key");
    cx.simulate_keystrokes("cmd-alt-w");
    assert!(ide.read_with(cx, |ide, _| !ide.wrap), "and off again");
}
