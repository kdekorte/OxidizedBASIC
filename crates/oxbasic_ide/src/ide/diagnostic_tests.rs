//! Syntax diagnostics in the real code window: a line that does not parse
//! is underlined, and its message shows in the status line while the caret
//! is on it.

use super::*;

/// The IDE with `text` in its code window (as the editor tests set it up).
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
    (ide, code)
}

#[gpui::test]
fn a_bad_line_is_found_and_drawn(cx: &mut gpui::TestAppContext) {
    // line 2 has an unclosed parenthesis
    let (ide, mut cx) = editor_with("Print 1\nPrint (2\nPrint 3", cx);
    let cx = &mut cx;
    ide.read_with(cx, |ide, _| {
        let d = code_model::diagnostic(&ide.lines).expect("an error on row 1");
        assert_eq!(d.row, 1);
    });
    // the bad row is drawn like the others
    assert!(cx.debug_bounds("editor-row-1").is_some());
}

#[gpui::test]
fn a_clean_module_has_no_diagnostic(cx: &mut gpui::TestAppContext) {
    let (ide, mut cx) = editor_with("Sub A()\n  Print 1\nEnd Sub", cx);
    let cx = &mut cx;
    ide.read_with(cx, |ide, _| {
        assert_eq!(code_model::diagnostic(&ide.lines), None);
    });
}

#[gpui::test]
fn a_misspelled_block_word_is_flagged_in_the_editor(cx: &mut gpui::TestAppContext) {
    // `Elsee` is a valid line for the parser (a sub call), so only the
    // unknown-name check can flag it
    let (ide, mut cx) = editor_with(
        "Sub Main()\n  If x = 1 Then\n    y = 1\n  Elsee\n    y = 2\n  End If\nEnd Sub",
        cx,
    );
    let cx = &mut cx;
    ide.read_with(cx, |ide, _| {
        let d = ide.current_diagnostic().expect("Elsee is an unknown name");
        assert_eq!(d.row, 3);
        assert_eq!(d.column, 2);
        assert!(d.message.contains("Elsee"), "{}", d.message);
    });
}

#[gpui::test]
fn a_correct_else_is_not_flagged_in_the_editor(cx: &mut gpui::TestAppContext) {
    let (ide, mut cx) = editor_with(
        "Sub Main()\n  If x = 1 Then\n    y = 1\n  Else\n    y = 2\n  End If\nEnd Sub",
        cx,
    );
    let cx = &mut cx;
    ide.read_with(cx, |ide, _| {
        assert_eq!(ide.current_diagnostic(), None);
    });
}

#[gpui::test]
fn a_misspelled_method_of_a_list_is_flagged_in_the_editor(cx: &mut gpui::TestAppContext) {
    let (ide, mut cx) = editor_with("Sub Main()\n  lstFruit.RemooveItem 2\nEnd Sub", cx);
    let cx = &mut cx;
    ide.update(cx, |ide, cx| {
        ide.form.control(ControlSpec::new(
            "lstFruit",
            ControlKind::ListBox,
            Rect::new(16.0, 40.0, 160.0, 100.0),
        ));
        cx.notify();
    });
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| {
        let d = ide
            .current_diagnostic()
            .expect("RemooveItem is not a ListBox member");
        assert_eq!(d.row, 1);
        assert!(d.message.contains("lstFruit.RemooveItem"), "{}", d.message);
    });
}

#[gpui::test]
fn a_real_list_method_is_not_flagged_in_the_editor(cx: &mut gpui::TestAppContext) {
    let (ide, mut cx) = editor_with("Sub Main()\n  lstFruit.RemoveItem 2\nEnd Sub", cx);
    let cx = &mut cx;
    ide.update(cx, |ide, cx| {
        ide.form.control(ControlSpec::new(
            "lstFruit",
            ControlKind::ListBox,
            Rect::new(16.0, 40.0, 160.0, 100.0),
        ));
        cx.notify();
    });
    cx.run_until_parked();
    ide.read_with(cx, |ide, _| {
        assert_eq!(ide.current_diagnostic(), None);
    });
}
