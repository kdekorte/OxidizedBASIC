//! The native file dialogs that a BASIC program opens with `OpenFileDialog`
//! and `SaveFileDialog`. The program waits on a channel while the UI shows the
//! picker; the choice is sent back there, filtered the way the program asked.
//! A cancelled dialog, or a choice the filter rejects, is `None` (VB's "").

use super::*;
use std::sync::mpsc::Sender;

/// Whether `path`'s file name matches one of the `;`-separated patterns in
/// `filter` (`*.bas;*.oxproj`), by the rule the runtime and the file lists
/// share. An empty filter accepts any file.
pub(super) fn matches_filter(path: &std::path::Path, filter: &str) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    oxbasic_runtime::pattern_matches(&name, filter)
}

/// Show the native picker for an open (`save` false) or save dialog, then
/// answer the program on `reply` with the chosen path, or `None`.
pub(super) fn show_file_dialog(
    filter: String,
    save: bool,
    reply: Sender<Option<String>>,
    cx: &mut App,
) {
    if save {
        let dir = std::env::current_dir().unwrap_or_default();
        let rx = cx.prompt_for_new_path(&dir, None);
        cx.spawn(async move |_cx| {
            let chosen = match rx.await {
                Ok(Ok(Some(path))) => Some(path),
                _ => None,
            };
            let _ = reply.send(answer(chosen, &filter));
        })
        .detach();
    } else {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |_cx| {
            let chosen = match rx.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            };
            let _ = reply.send(answer(chosen, &filter));
        })
        .detach();
    }
}

/// The path the program gets: the choice if the filter accepts it.
fn answer(chosen: Option<std::path::PathBuf>, filter: &str) -> Option<String> {
    chosen
        .filter(|p| matches_filter(p, filter))
        .map(|p| p.to_string_lossy().into_owned())
}

/// The labels of a `MsgBox` button set, in order, with the VB result each
/// button gives: the set is VB's low bits of `buttons` (0 OK, 1 OK-Cancel,
/// 2 Abort-Retry-Ignore, 3 Yes-No-Cancel, 4 Yes-No, 5 Retry-Cancel).
pub(super) fn message_box_buttons(buttons: i32) -> Vec<(&'static str, i32)> {
    match buttons & 0x7 {
        1 => vec![("OK", 1), ("Cancel", 2)],
        2 => vec![("Abort", 3), ("Retry", 4), ("Ignore", 5)],
        3 => vec![("Yes", 6), ("No", 7), ("Cancel", 2)],
        4 => vec![("Yes", 6), ("No", 7)],
        5 => vec![("Retry", 4), ("Cancel", 2)],
        _ => vec![("OK", 1)],
    }
}

/// Show a `MsgBox` as a native alert with the buttons of its set, then answer
/// the program on `reply` with VB's result for the button the user chose. The
/// alert is shown in the active window, and the program waits until the user
/// answers. With no window to show it in, the set's first button answers at once.
pub(super) fn show_message_box(prompt: String, buttons: i32, reply: Sender<i32>, cx: &mut App) {
    let choices = message_box_buttons(buttons);
    let Some(window) = cx.active_window() else {
        let _ = reply.send(choices[0].1);
        return;
    };
    let labels: Vec<&'static str> = choices.iter().map(|(label, _)| *label).collect();
    let results: Vec<i32> = choices.iter().map(|(_, code)| *code).collect();
    let _ = window.update(cx, |_, window, cx| {
        let rx = window.prompt(gpui::PromptLevel::Info, &prompt, None, &labels, cx);
        cx.spawn(async move |_cx| {
            // the user's answer is the index of the button, mapped to VB's result
            let chosen = rx.await.ok().and_then(|i| results.get(i).copied());
            let _ = reply.send(chosen.unwrap_or(results[0]));
        })
        .detach();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_button_set_lists_vbs_buttons_with_their_results() {
        // VB's result codes: OK 1, Cancel 2, Abort 3, Retry 4, Ignore 5, Yes 6, No 7
        let set = |b: i32| message_box_buttons(b);
        assert_eq!(set(0), vec![("OK", 1)]);
        assert_eq!(set(1), vec![("OK", 1), ("Cancel", 2)]);
        assert_eq!(set(2), vec![("Abort", 3), ("Retry", 4), ("Ignore", 5)]);
        assert_eq!(set(3), vec![("Yes", 6), ("No", 7), ("Cancel", 2)]);
        assert_eq!(set(4), vec![("Yes", 6), ("No", 7)]);
        assert_eq!(set(5), vec![("Retry", 4), ("Cancel", 2)]);
    }

    #[test]
    fn the_console_default_is_the_first_button_of_each_set() {
        // the IDE's fallback (no window) and the console answer the same button
        for b in [0, 1, 2, 3, 4, 5] {
            assert_eq!(
                oxbasic_runtime::message_box_default_answer(b),
                message_box_buttons(b)[0].1,
                "button set {b}"
            );
        }
    }

    #[test]
    fn a_filter_accepts_listed_extensions_only() {
        let bas = std::path::Path::new("/x/Game.BAS");
        assert!(matches_filter(bas, "*.bas;*.oxproj"));
        assert!(!matches_filter(
            std::path::Path::new("/x/notes.txt"),
            "*.bas;*.oxproj"
        ));
    }

    #[test]
    fn an_empty_filter_accepts_anything() {
        assert!(matches_filter(std::path::Path::new("/x/a.zip"), ""));
    }

    #[test]
    fn a_rejected_choice_is_none() {
        assert_eq!(answer(Some("/x/a.txt".into()), "*.bas"), None);
        assert_eq!(
            answer(Some("/x/a.bas".into()), "*.bas"),
            Some("/x/a.bas".to_string())
        );
        assert_eq!(answer(None, "*.bas"), None);
    }
}
