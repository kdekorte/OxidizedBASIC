//! Keyboard and mouse input for the code editor: moving the caret,
//! selecting with Shift and the mouse, editing, the clipboard (⌘X ⌘C ⌘V)
//! and undo/redo (⌘Z ⇧⌘Z). The text operations themselves are in
//! [`super::editor`]; this file connects them to the `Ide`'s `lines`,
//! `cursor`, `anchor` and `history`.

use super::editor::{self, EditKind, Pos, Range, State};
use super::*;

impl Ide {
    /// Completion candidates for the current word, including names declared
    /// in this project. Kept cheap and recomputed from the current source.
    pub(super) fn completion_at_cursor(&self) -> Option<completion::Match> {
        if self.completion_hidden {
            return None;
        }
        if !self.extra.is_empty() || self.selection().is_some() {
            return None;
        }
        let controls = self
            .form
            .controls
            .iter()
            .map(|control| (control.name.clone(), control.kind.basic_name().to_string()))
            .chain(std::iter::once((
                self.form.name.clone(),
                "Form".to_string(),
            )))
            .collect::<Vec<_>>();
        completion::members_at_cursor(&self.lines, self.cursor, &controls).or_else(|| {
            let names = completion::project_names(
                &self.lines,
                &self.form.name,
                &controls
                    .iter()
                    .map(|(name, _)| name.clone())
                    .collect::<Vec<_>>(),
                &self.workspace.docs,
            );
            completion::at_cursor(&self.lines, self.cursor, names)
        })
    }

    /// Parameter and quick-documentation hint for the call surrounding the
    /// caret, if the call has known signature metadata.
    pub(super) fn call_hint_at_cursor(&self) -> Option<completion::CallHint> {
        if !self.extra.is_empty() || self.selection().is_some() {
            return None;
        }
        let controls = self
            .form
            .controls
            .iter()
            .map(|control| (control.name.clone(), control.kind.basic_name().to_string()))
            .chain(std::iter::once((
                self.form.name.clone(),
                "Form".to_string(),
            )))
            .collect::<Vec<_>>();
        completion::call_hint_at_cursor(&self.lines, self.cursor, &controls)
    }

    pub(super) fn documentation_at_cursor(&self) -> Option<completion::Documentation> {
        if !self.extra.is_empty() || self.selection().is_some() {
            return None;
        }
        let controls = self
            .form
            .controls
            .iter()
            .map(|control| (control.name.clone(), control.kind.basic_name().to_string()))
            .chain(std::iter::once((
                self.form.name.clone(),
                "Form".to_string(),
            )))
            .collect::<Vec<_>>();
        completion::documentation_at_cursor(&self.lines, self.cursor, &controls)
    }

    /// Replace the partial identifier with the selected suggestion as one
    /// undoable edit.
    pub(super) fn accept_completion(&mut self, index: usize) -> bool {
        let Some(found) = self.completion_at_cursor() else {
            return false;
        };
        let Some(item) = found.items.get(index) else {
            return false;
        };
        self.extra.clear();
        self.anchor = Some((self.cursor.0, found.start));
        self.cursor = (self.cursor.0, found.end);
        self.type_text(&item.label);
        self.completion_hidden = false;
        self.completion_index = 0;
        true
    }

    pub(super) fn line_len(&self, row: usize) -> usize {
        self.lines.get(row).map(|l| l.chars().count()).unwrap_or(0)
    }

    /// The selected range, if anything is selected.
    pub(super) fn selection(&self) -> Option<Range> {
        let a = self.anchor?;
        let r = Range::between(a, self.cursor);
        (!r.is_empty()).then_some(r)
    }

    /// The selected text, if any.
    pub(super) fn selected_text(&self) -> Option<String> {
        self.selection().map(|r| editor::text_in(&self.lines, r))
    }

    fn state(&self) -> State {
        State {
            lines: self.lines.clone(),
            cursor: self.cursor,
            extra: self.extra.clone(),
        }
    }

    /// Record the text as it is now, before an edit of `kind`.
    pub(super) fn begin_edit(&mut self, kind: EditKind) {
        let before = self.state();
        self.history.record(before, kind);
    }

    /// Before the IDE itself changes the code (an event handler added from
    /// the object/event boxes, a rename): make it one undoable step and drop
    /// the selection, which the change may have moved under.
    pub(super) fn begin_ide_edit(&mut self) {
        self.begin_edit(EditKind::Other);
        self.anchor = None;
    }

    /// Every caret, the first (`cursor` / `anchor`) and the extra ones, in
    /// text order. The index says which one is the first.
    fn all_carets(&self) -> (Vec<multi::Caret>, usize) {
        let mut all = vec![multi::Caret {
            cursor: self.cursor,
            anchor: self.anchor,
        }];
        all.extend(self.extra.iter().copied());
        multi::normalize(&self.lines, &all, 0)
    }

    /// Put `carets` back: `primary` becomes `cursor` / `anchor`, the rest
    /// `extra`.
    fn set_carets(&mut self, carets: Vec<multi::Caret>, primary: usize) {
        let (carets, primary) = multi::normalize(&self.lines, &carets, primary);
        self.cursor = carets[primary].cursor;
        self.anchor = carets[primary].anchor;
        self.extra = carets
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != primary)
            .map(|(_, c)| *c)
            .collect();
    }

    /// Whether more than one caret is in the text.
    pub(super) fn has_extra_carets(&self) -> bool {
        !self.extra.is_empty()
    }

    /// Drop the extra carets (Escape, a plain click, a move with one caret).
    pub(super) fn clear_extra_carets(&mut self) {
        self.extra.clear();
    }

    /// Apply one edit per caret, made by `make` from the caret and the text,
    /// and leave every caret just after its new text. `make` returns `None`
    /// for a caret that has nothing to do (Backspace at the very start): it
    /// stays where it is, moved by the edits before it. A caret whose edit
    /// would overlap the one before it is dropped. Returns whether anything
    /// changed.
    fn edit_each(
        &mut self,
        kind: EditKind,
        make: impl Fn(usize, &[String], &multi::Caret) -> Option<multi::Edit>,
    ) -> bool {
        let (carets, primary) = self.all_carets();
        let planned: Vec<(multi::Edit, bool)> = carets
            .iter()
            .enumerate()
            .map(|(i, c)| match make(i, &self.lines, c) {
                Some(e) => (e, true),
                None => (
                    multi::Edit {
                        range: c.range(),
                        text: String::new(),
                    },
                    false,
                ),
            })
            .collect();
        if !planned.iter().any(|(_, real)| *real) {
            return false;
        }
        // (index of the caret, its edit); an overlapping one is dropped
        let mut kept: Vec<(usize, &multi::Edit)> = Vec::new();
        for (i, (e, _)) in planned.iter().enumerate() {
            if kept
                .last()
                .is_some_and(|(_, last)| e.range.start < last.range.end)
            {
                continue;
            }
            kept.push((i, e));
        }
        self.begin_edit(kind);
        let list: Vec<multi::Edit> = kept.iter().map(|(_, e)| (*e).clone()).collect();
        let after = multi::apply_edits(&mut self.lines, &list);
        let mut placed: Vec<multi::Caret> = Vec::with_capacity(kept.len());
        let mut primary_at = 0;
        for (k, (i, _)) in kept.iter().enumerate() {
            if *i == primary {
                primary_at = k;
            }
            placed.push(multi::Caret::at(after[k]));
        }
        self.set_carets(placed, primary_at);
        true
    }

    /// Type `text` at the caret, replacing the selection.
    pub(super) fn type_text(&mut self, text: &str) {
        // typing a run of letters is one undo step, at one caret or several
        let kind = if self.any_selection() || text.contains('\n') {
            EditKind::Other
        } else {
            EditKind::Type
        };
        let text = text.to_string();
        self.edit_each(kind, |_, _, c| {
            Some(multi::Edit {
                range: c.range(),
                text: text.clone(),
            })
        });
    }

    /// Whether any caret has text selected.
    fn any_selection(&self) -> bool {
        self.all_carets().0.iter().any(|c| !c.is_empty())
    }

    /// Backspace: the selection, or the character before the caret (joining
    /// with the line above at the start of a line), at every caret.
    fn backspace(&mut self) {
        let kind = if self.any_selection() {
            EditKind::Other
        } else {
            EditKind::Erase
        };
        self.edit_each(kind, |_, lines, c| {
            if !c.is_empty() {
                return Some(multi::Edit {
                    range: c.range(),
                    text: String::new(),
                });
            }
            let (row, col) = c.cursor;
            let start = if col > 0 {
                (row, col - 1)
            } else if row > 0 {
                (row - 1, lines[row - 1].chars().count())
            } else {
                return None;
            };
            Some(multi::Edit {
                range: Range::between(start, c.cursor),
                text: String::new(),
            })
        });
    }

    /// Delete: the selection, or the character after the caret (joining
    /// with the line below at the end of a line), at every caret.
    fn delete_forward(&mut self) {
        let kind = if self.any_selection() {
            EditKind::Other
        } else {
            EditKind::Erase
        };
        self.edit_each(kind, |_, lines, c| {
            if !c.is_empty() {
                return Some(multi::Edit {
                    range: c.range(),
                    text: String::new(),
                });
            }
            let (row, col) = c.cursor;
            let end = if col < lines[row].chars().count() {
                (row, col + 1)
            } else if row + 1 < lines.len() {
                (row + 1, 0)
            } else {
                return None;
            };
            Some(multi::Edit {
                range: Range::between(c.cursor, end),
                text: String::new(),
            })
        });
    }

    /// Enter: a new line, indented like this one (one level more after a
    /// block opener such as `Then` or `Do`), at every caret.
    fn newline(&mut self) {
        self.edit_each(EditKind::Other, |_, lines, c| {
            // the line as it will be once the selection is gone
            let r = c.range();
            let head: String = lines[r.start.0].chars().take(r.start.1).collect();
            let tail: String = lines[r.end.0].chars().skip(r.end.1).collect();
            let line = format!("{}{}", head, tail);
            let indent: String = line.chars().take_while(|ch| *ch == ' ').collect();
            let trimmed = line.trim_end();
            let extra = if trimmed.ends_with("Then") || trimmed.ends_with("Do") {
                "  "
            } else {
                ""
            };
            Some(multi::Edit {
                range: r,
                text: format!("\n{}{}", indent, extra),
            })
        });
    }

    /// ⌘C: copy the selection (of every caret, one under another) to the
    /// clipboard. Returns whether anything was copied.
    pub(super) fn copy(&mut self, cx: &mut App) -> bool {
        let Some(text) = multi::selected_text(&self.lines, &self.all_carets().0) else {
            return false;
        };
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        true
    }

    /// ⌘X: copy the selection, then delete it.
    pub(super) fn cut(&mut self, cx: &mut App) {
        if self.copy(cx) {
            self.edit_each(EditKind::Other, |_, _, c| {
                (!c.is_empty()).then(|| multi::Edit {
                    range: c.range(),
                    text: String::new(),
                })
            });
        }
    }

    /// ⌘V: insert the clipboard's text, replacing the selection. With several
    /// carets and as many lines on the clipboard, each caret gets one line;
    /// otherwise each gets all of the text.
    pub(super) fn paste(&mut self, cx: &mut App) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let parts: Vec<String> = text.split('\n').map(String::from).collect();
        let one_each = self.has_extra_carets() && parts.len() == self.all_carets().0.len();
        self.edit_each(EditKind::Other, |i, _, c| {
            let t = if one_each {
                parts[i].clone()
            } else {
                text.clone()
            };
            Some(multi::Edit {
                range: c.range(),
                text: t,
            })
        });
    }

    /// ⌘Z: step back.
    pub(super) fn undo(&mut self) {
        if let Some(s) = self.history.undo(self.state()) {
            self.restore(s);
        }
    }

    /// ⇧⌘Z: step forward again.
    pub(super) fn redo(&mut self) {
        if let Some(s) = self.history.redo(self.state()) {
            self.restore(s);
        }
    }

    fn restore(&mut self, s: State) {
        self.lines = s.lines;
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        self.cursor = editor::clamp(&self.lines, s.cursor);
        self.anchor = None;
        self.extra = s.extra;
    }

    /// ⌘A: select everything.
    pub(super) fn select_all(&mut self) {
        let r = editor::all(&self.lines);
        self.anchor = Some(r.start);
        self.cursor = r.end;
        self.history.break_step();
    }

    /// Run an Edit-menu command on the code, when the code editor has the
    /// focus (it is the only text the Edit menu works on so far).
    pub(super) fn edit_action(
        &mut self,
        win: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Ide, &mut App),
    ) {
        if !self.editor_focus.is_focused(win) {
            return;
        }
        f(self, cx);
        self.reveal_cursor = true;
        cx.notify();
    }
}

/// Where a word-wise move (⌥← ⌥→) lands.
fn word_step(lines: &[String], pos: Pos, forward: bool) -> Pos {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let (row, col) = pos;
    let line: Vec<char> = lines[row].chars().collect();
    if forward {
        if col >= line.len() {
            return if row + 1 < lines.len() {
                (row + 1, 0)
            } else {
                pos
            };
        }
        let mut i = col;
        while i < line.len() && !is_word(line[i]) {
            i += 1;
        }
        while i < line.len() && is_word(line[i]) {
            i += 1;
        }
        (row, i)
    } else {
        if col == 0 {
            return if row > 0 {
                (row - 1, lines[row - 1].chars().count())
            } else {
                pos
            };
        }
        let mut i = col;
        while i > 0 && !is_word(line[i - 1]) {
            i -= 1;
        }
        while i > 0 && is_word(line[i - 1]) {
            i -= 1;
        }
        (row, i)
    }
}

impl Ide {
    /// Move the caret to `to`. With Shift the selection grows to it (from
    /// the caret); without, any selection is dropped.
    fn move_to(&mut self, to: Pos, extend: bool) {
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
        } else {
            self.anchor = None;
        }
        self.cursor = editor::clamp(&self.lines, to);
        self.history.break_step();
    }

    /// Move every caret by the arrow key `key`, each by its own position (so
    /// carets that land in one place become one). With Shift each selection
    /// grows; without, each is dropped.
    fn move_all(&mut self, key: &str, m: &gpui::Modifiers) {
        let (carets, primary) = self.all_carets();
        let mut moved = Vec::with_capacity(carets.len());
        for c in &carets {
            let to = self.arrow_target_from(key, m, c).unwrap_or(c.cursor);
            let to = editor::clamp(&self.lines, to);
            moved.push(if m.shift {
                multi::Caret {
                    cursor: to,
                    anchor: Some(c.anchor.unwrap_or(c.cursor)),
                }
            } else {
                multi::Caret::at(to)
            });
        }
        self.set_carets(moved, primary);
        self.history.break_step();
    }

    /// ⌥⌘↓ / ⌥⌘↑: add a caret on the row below (or above) the last (first) one,
    /// in the same column, or at the end of a shorter row. Does nothing at the
    /// edge of the text.
    fn add_caret_vertically(&mut self, down: bool) {
        let (carets, primary) = self.all_carets();
        let edge = if down {
            carets.last().map(|c| c.cursor)
        } else {
            carets.first().map(|c| c.cursor)
        };
        let Some((row, col)) = edge else { return };
        let to = if down {
            if row + 1 >= self.lines.len() {
                return;
            }
            row + 1
        } else {
            if row == 0 {
                return;
            }
            row - 1
        };
        let mut all = carets;
        all.push(multi::Caret::at((to, col.min(self.line_len(to)))));
        self.set_carets(all, primary);
        self.history.break_step();
    }

    /// Where an arrow key (or Home/End) moves the caret. A plain ← or →
    /// with a selection collapses it to that side instead.
    fn arrow_target(&self, key: &str, m: &gpui::Modifiers) -> Option<Pos> {
        let c = multi::Caret {
            cursor: self.cursor,
            anchor: self.anchor,
        };
        self.arrow_target_from(key, m, &c)
    }

    /// [`Self::arrow_target`] for any caret.
    fn arrow_target_from(
        &self,
        key: &str,
        m: &gpui::Modifiers,
        caret: &multi::Caret,
    ) -> Option<Pos> {
        let (row, col) = caret.cursor;
        let last = self.lines.len().saturating_sub(1);
        if !m.shift && !m.alt && !m.platform && !caret.is_empty() {
            let r = caret.range();
            match key {
                "left" | "up" => return Some(r.start),
                "right" | "down" => return Some(r.end),
                _ => {}
            }
        }
        let cursor = caret.cursor;
        Some(match key {
            // ⌘← / ⌘→ go to the line's ends, ⌥ moves by a word
            "left" if m.platform => (row, 0),
            "right" if m.platform => (row, self.line_len(row)),
            "left" if m.alt => word_step(&self.lines, cursor, false),
            "right" if m.alt => word_step(&self.lines, cursor, true),
            "left" if col > 0 => (row, col - 1),
            "left" if row > 0 => (row - 1, self.line_len(row - 1)),
            "left" => (0, 0),
            "right" if col < self.line_len(row) => (row, col + 1),
            "right" if row < last => (row + 1, 0),
            "right" => cursor,
            // ⌘↑ / ⌘↓ go to the text's ends
            "up" if m.platform => (0, 0),
            "down" if m.platform => (last, self.line_len(last)),
            "up" if row > 0 => (row - 1, col.min(self.line_len(row - 1))),
            "up" => (0, 0),
            "down" if row < last => (row + 1, col.min(self.line_len(row + 1))),
            "down" => (last, self.line_len(last)),
            "home" => (row, 0),
            "end" => (row, self.line_len(row)),
            "pageup" => (row.saturating_sub(20), col),
            "pagedown" => ((row + 20).min(last), col),
            _ => return None,
        })
    }

    /// A key pressed in the editor. Returns whether it was handled.
    pub(super) fn editor_key(&mut self, ev: &KeyDownEvent, cx: &mut App) -> bool {
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        let key = ks.key.as_str();
        if !m.platform && !m.control {
            if let Some(found) = self.completion_at_cursor() {
                match key {
                    "up" if !found.items.is_empty() => {
                        self.completion_index = self
                            .completion_index
                            .saturating_sub(1)
                            .min(found.items.len() - 1);
                        return true;
                    }
                    "down" if !found.items.is_empty() => {
                        self.completion_index =
                            (self.completion_index + 1).min(found.items.len() - 1);
                        return true;
                    }
                    "enter" | "tab" => return self.accept_completion(self.completion_index),
                    "escape" => {
                        self.completion_hidden = true;
                        return true;
                    }
                    _ => {}
                }
            }
        }
        // Any ordinary edit or caret movement starts a fresh completion
        // session. Escape alone keeps the list hidden until that next action.
        if key != "escape" {
            self.completion_hidden = false;
            self.completion_index = 0;
        }
        // the editing shortcuts
        if m.platform && !m.control {
            match key {
                "z" if m.shift => self.redo(),
                "z" => self.undo(),
                "y" => self.redo(),
                "x" => self.cut(cx),
                "c" => {
                    self.copy(cx);
                }
                "v" => self.paste(cx),
                "a" => self.select_all(),
                "left" | "right" | "up" | "down" => {
                    // ⌥⌘↑ / ⌥⌘↓ add a caret above or below instead of moving
                    if m.alt && matches!(key, "up" | "down") {
                        self.add_caret_vertically(key == "down");
                    } else {
                        self.move_all(key, m);
                    }
                }
                _ => return false,
            }
            return true;
        }
        if m.control {
            return false;
        }
        if self.arrow_target(key, m).is_some() {
            self.move_all(key, m);
            return true;
        }
        match key {
            "enter" => self.newline(),
            "backspace" => self.backspace(),
            "delete" => self.delete_forward(),
            "tab" => self.type_text("  "),
            "space" => self.type_text(" "),
            // Escape drops the extra carets first, then the selection
            "escape" => {
                if self.has_extra_carets() {
                    self.clear_extra_carets();
                } else {
                    self.anchor = None;
                }
            }
            _ => match typed_text(ev) {
                Some(s) => self.type_text(&s),
                None => return false,
            },
        }
        true
    }
}
/// The mouse in the editor.
impl Ide {
    /// The text position under `pos` (window coordinates), measuring the
    /// line in the editor's monospaced font.
    pub(super) fn pos_at(&self, pos: gpui::Point<gpui::Pixels>, win: &mut Window) -> Option<Pos> {
        if self.lines.is_empty() {
            return None;
        }
        let bounds = self.editor_scroll.bounds();
        let offset = self.editor_scroll.offset();
        let y = f32::from(pos.y - bounds.origin.y - offset.y);
        let x = f32::from(pos.x - bounds.origin.x - offset.x) - CODE_X;
        // above the text: its start; below: its end
        if y < 0.0 {
            return Some((0, 0));
        }
        let last = self.lines.len() - 1;
        // the rows as drawn: folded blocks leave rows out and word wrap adds them
        let layout = self.editor_layout();
        let Some(visual) = layout.rows.get((y / ROW_H) as usize) else {
            return Some((last, self.line_len(last)));
        };
        let row = visual.row;
        let ts = win.text_system();
        let font_id = ts.resolve_font(&gpui::font("Menlo"));
        let size = win.rem_size() * 0.875;
        let mut acc = 0.0;
        let mut col = visual.start;
        for ch in self.lines[row]
            .chars()
            .skip(visual.start)
            .take(visual.end - visual.start)
        {
            let w = ts
                .advance(font_id, size, ch)
                .map(|s| f32::from(s.width))
                .unwrap_or(8.0);
            if acc + w / 2.0 > x {
                break;
            }
            acc += w;
            col += 1;
        }
        // a click past the last character of a piece that wraps on lands before
        // the break, not after it (after it is the next piece's first column)
        if !visual.last && col >= visual.end {
            col = visual.end.saturating_sub(1).max(visual.start);
        }
        Some((row, col))
    }

    /// The rows the editor draws: the visible text rows (those of a folded
    /// block are left out), each broken into pieces when word wrap is on.
    pub(super) fn editor_layout(&self) -> wrap::Layout {
        let folds = code_model::find_folds(&self.lines);
        let hidden = code_model::hidden_rows(&folds, &self.folded);
        let cols = if self.wrap { self.wrap_cols } else { None };
        wrap::Layout::build(&self.lines, &hidden, cols)
    }

    /// A press in the editor: place the caret (Shift extends the
    /// selection), a double click selects a word, a triple click the line.
    pub(super) fn editor_mouse_down(&mut self, ev: &MouseDownEvent, win: &mut Window) {
        let Some(pos) = self.pos_at(ev.position, win) else {
            return;
        };
        self.history.break_step();
        // ⌘-click adds a caret where it lands; a second ⌘-click on a caret
        // takes it away again
        if ev.modifiers.platform && !ev.modifiers.shift && ev.click_count == 1 {
            let (mut all, primary) = self.all_carets();
            if let Some(i) = all.iter().position(|c| c.cursor == pos && all.len() > 1) {
                all.remove(i);
                let primary = primary.min(all.len() - 1);
                self.set_carets(all, primary);
            } else {
                all.push(multi::Caret {
                    cursor: pos,
                    anchor: Some(pos),
                });
                let at = all.len() - 1;
                self.set_carets(all, at);
                self.selecting = true;
            }
            return;
        }
        // any other press goes back to a single caret
        self.clear_extra_carets();
        match ev.click_count {
            2 => {
                let w = editor::word_at(&self.lines, pos);
                self.anchor = Some(w.start);
                self.cursor = w.end;
            }
            n if n >= 3 => {
                let row = pos.0;
                self.anchor = Some((row, 0));
                // the whole line, its line break included
                self.cursor = if row + 1 < self.lines.len() {
                    (row + 1, 0)
                } else {
                    (row, self.line_len(row))
                };
            }
            _ if ev.modifiers.shift => self.move_to(pos, true),
            _ => {
                self.anchor = Some(pos);
                self.cursor = pos;
                self.selecting = true;
            }
        }
    }

    /// The pointer moved: while the button is held, drag the selection
    /// out to it. Returns whether the selection changed.
    pub(super) fn editor_mouse_drag(&mut self, ev: &MouseMoveEvent, win: &mut Window) -> bool {
        if !self.selecting {
            return false;
        }
        if !ev.dragging() {
            self.selecting = false;
            return false;
        }
        match self.pos_at(ev.position, win) {
            Some(pos) if pos != self.cursor => {
                self.cursor = pos;
                if self.has_extra_carets() {
                    // the dragged caret may have run into another: merge them
                    let (all, primary) = self.all_carets();
                    self.set_carets(all, primary);
                }
                true
            }
            _ => false,
        }
    }
}
