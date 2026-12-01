//! Multiple carets. The editor keeps its first caret in `cursor` / `anchor`
//! and any others in `extra`; here a caret is one value, so a set of them can be
//! ordered, merged where they overlap, and edited together. Like the rest of
//! the text model this has no GUI in it, so it is tested headless.
//!
//! Editing at several carets is done on offsets: every edit is placed in the
//! original text, applied from the last to the first so the earlier ones keep
//! their places, and each caret's new place follows from the lengths the edits
//! before it added or removed.

use super::editor::{self, Pos, Range};

/// A caret and, when text is selected, the other end of the selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caret {
    pub cursor: Pos,
    pub anchor: Option<Pos>,
}

impl Caret {
    /// A caret with nothing selected.
    pub fn at(pos: Pos) -> Caret {
        Caret {
            cursor: pos,
            anchor: None,
        }
    }

    /// The selected text's range (empty when nothing is selected).
    pub fn range(&self) -> Range {
        match self.anchor {
            Some(a) => Range::between(a, self.cursor),
            None => Range::between(self.cursor, self.cursor),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.range().is_empty()
    }
}

/// `carets` in text order with each put inside `lines`, and those that overlap
/// merged into one. `primary` is the index of the caret that counts as the main
/// one; the result says where it ended up. A caret that was not merged keeps
/// its own direction (which end is the cursor).
pub fn normalize(lines: &[String], carets: &[Caret], primary: usize) -> (Vec<Caret>, usize) {
    if carets.is_empty() {
        return (vec![Caret::at((0, 0))], 0);
    }
    let mut items: Vec<(Caret, bool)> = carets
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let cursor = editor::clamp(lines, c.cursor);
            let anchor = c.anchor.map(|a| editor::clamp(lines, a));
            (Caret { cursor, anchor }, i == primary)
        })
        .collect();
    items.sort_by_key(|(c, _)| {
        let r = c.range();
        (r.start, r.end)
    });
    let mut out: Vec<(Caret, bool)> = Vec::with_capacity(items.len());
    for (c, is_primary) in items {
        if let Some((last, last_primary)) = out.last_mut() {
            let (a, b) = (last.range(), c.range());
            if b.start < a.end || b.start == a.start {
                let (start, end) = (a.start.min(b.start), a.end.max(b.end));
                *last = if start == end {
                    Caret::at(start)
                } else {
                    Caret {
                        cursor: end,
                        anchor: Some(start),
                    }
                };
                *last_primary |= is_primary;
                continue;
            }
        }
        out.push((c, is_primary));
    }
    let primary = out.iter().position(|(_, p)| *p).unwrap_or(out.len() - 1);
    (out.into_iter().map(|(c, _)| c).collect(), primary)
}

/// One replacement: the text in `range` becomes `text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub range: Range,
    pub text: String,
}

/// Where each text row starts, counted in characters with a line break after
/// every row.
fn row_starts(lines: &[String]) -> Vec<usize> {
    let mut at = 0;
    lines
        .iter()
        .map(|l| {
            let s = at;
            at += l.chars().count() + 1;
            s
        })
        .collect()
}

/// The positions of the character offsets `offsets` (which must be in order).
fn positions_of(lines: &[String], offsets: &[usize]) -> Vec<Pos> {
    let starts = row_starts(lines);
    let mut row = 0;
    offsets
        .iter()
        .map(|&o| {
            while row + 1 < starts.len() && starts[row + 1] <= o {
                row += 1;
            }
            let len = lines[row].chars().count();
            (row, (o - starts[row]).min(len))
        })
        .collect()
}

/// Apply `edits` to `lines`. They must be in text order and must not overlap
/// (as the carets [`normalize`] returns do). Returns, for each edit, the place
/// just after its new text in the edited lines.
pub fn apply_edits(lines: &mut Vec<String>, edits: &[Edit]) -> Vec<Pos> {
    if lines.is_empty() {
        lines.push(String::new());
    }
    let starts = row_starts(lines);
    let offset = |lines: &[String], p: Pos| {
        let p = editor::clamp(lines, p);
        starts[p.0] + p.1
    };
    // each edit's place in the original text, and its new text
    let planned: Vec<(usize, usize, usize, String, Range)> = edits
        .iter()
        .map(|e| {
            let r = Range::between(
                editor::clamp(lines, e.range.start),
                editor::clamp(lines, e.range.end),
            );
            let text = e.text.replace("\r\n", "\n").replace('\r', "\n");
            let len = text.chars().count();
            (offset(lines, r.start), offset(lines, r.end), len, text, r)
        })
        .collect();
    // from the last to the first, so the places of the earlier ones hold
    for (_, _, _, text, r) in planned.iter().rev() {
        editor::delete(lines, *r);
        if !text.is_empty() {
            editor::insert(lines, r.start, text);
        }
    }
    let mut shift: isize = 0;
    let mut after = Vec::with_capacity(planned.len());
    for (so, eo, len, _, _) in &planned {
        after.push((*so as isize + shift) as usize + len);
        shift += *len as isize - (*eo - *so) as isize;
    }
    positions_of(lines, &after)
}

/// The text of every selection, joined with line breaks, or `None` when
/// nothing is selected.
pub fn selected_text(lines: &[String], carets: &[Caret]) -> Option<String> {
    let parts: Vec<String> = carets
        .iter()
        .filter(|c| !c.is_empty())
        .map(|c| editor::text_in(lines, c.range()))
        .collect();
    (!parts.is_empty()).then(|| parts.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(s: &str) -> Vec<String> {
        s.split('\n').map(String::from).collect()
    }

    fn at(r: usize, c: usize) -> Caret {
        Caret::at((r, c))
    }

    fn sel(a: Pos, b: Pos) -> Caret {
        Caret {
            cursor: b,
            anchor: Some(a),
        }
    }

    #[test]
    fn carets_are_put_in_text_order_and_inside_the_text() {
        let l = lines("abc\nde");
        let (out, primary) = normalize(&l, &[at(1, 1), at(0, 9), at(0, 1)], 0);
        assert_eq!(out, vec![at(0, 1), at(0, 3), at(1, 1)]);
        assert_eq!(primary, 2, "the caret that was first is still the main one");
    }

    #[test]
    fn two_carets_in_one_place_become_one() {
        let l = lines("abcdef");
        let (out, _) = normalize(&l, &[at(0, 2), at(0, 2), at(0, 4)], 0);
        assert_eq!(out, vec![at(0, 2), at(0, 4)]);
    }

    #[test]
    fn overlapping_selections_merge_and_touching_ones_stay_apart() {
        let l = lines("abcdefghij");
        let (out, primary) = normalize(&l, &[sel((0, 1), (0, 5)), sel((0, 3), (0, 8))], 1);
        assert_eq!(out, vec![sel((0, 1), (0, 8))]);
        assert_eq!(primary, 0);
        let (out, _) = normalize(&l, &[sel((0, 1), (0, 3)), sel((0, 3), (0, 5))], 0);
        assert_eq!(out.len(), 2, "they share only an edge");
        // a caret inside a selection is taken into it
        let (out, _) = normalize(&l, &[sel((0, 1), (0, 6)), at(0, 3)], 0);
        assert_eq!(out, vec![sel((0, 1), (0, 6))]);
    }

    #[test]
    fn typing_at_three_carets_on_one_line_keeps_each_in_place() {
        let mut l = lines("abc abc abc");
        let edits: Vec<Edit> = [0, 4, 8]
            .iter()
            .map(|&c| Edit {
                range: Range::between((0, c), (0, c)),
                text: "XY".into(),
            })
            .collect();
        let after = apply_edits(&mut l, &edits);
        assert_eq!(l, lines("XYabc XYabc XYabc"));
        assert_eq!(after, vec![(0, 2), (0, 8), (0, 14)]);
    }

    #[test]
    fn replacing_selections_of_different_lengths() {
        let mut l = lines("one two three");
        let edits = vec![
            Edit {
                range: Range::between((0, 0), (0, 3)),
                text: "1".into(),
            },
            Edit {
                range: Range::between((0, 4), (0, 7)),
                text: "22".into(),
            },
            Edit {
                range: Range::between((0, 8), (0, 13)),
                text: "".into(),
            },
        ];
        let after = apply_edits(&mut l, &edits);
        assert_eq!(l, lines("1 22 "));
        assert_eq!(after, vec![(0, 1), (0, 4), (0, 5)]);
    }

    #[test]
    fn edits_on_several_lines_and_a_line_break_in_the_text() {
        let mut l = lines("aa\nbb\ncc");
        let edits = vec![
            Edit {
                range: Range::between((0, 1), (0, 1)),
                text: "\n".into(),
            },
            Edit {
                range: Range::between((1, 2), (1, 2)),
                text: "!".into(),
            },
            Edit {
                range: Range::between((2, 0), (2, 0)),
                text: "x\ny".into(),
            },
        ];
        let after = apply_edits(&mut l, &edits);
        assert_eq!(l, lines("a\na\nbb!\nx\nycc"));
        assert_eq!(after, vec![(1, 0), (2, 3), (4, 1)]);
    }

    #[test]
    fn deleting_across_a_line_break_joins_the_lines() {
        let mut l = lines("ab\ncd\nef");
        let edits = vec![
            Edit {
                range: Range::between((0, 1), (1, 1)),
                text: "".into(),
            },
            Edit {
                range: Range::between((2, 1), (2, 2)),
                text: "".into(),
            },
        ];
        let after = apply_edits(&mut l, &edits);
        assert_eq!(l, lines("ad\ne"));
        assert_eq!(after, vec![(0, 1), (1, 1)]);
    }

    #[test]
    fn the_selected_text_of_every_caret_is_joined() {
        let l = lines("one two three");
        let carets = [sel((0, 0), (0, 3)), at(0, 5), sel((0, 8), (0, 13))];
        assert_eq!(selected_text(&l, &carets).as_deref(), Some("one\nthree"));
        assert_eq!(selected_text(&l, &[at(0, 1)]), None);
    }
}
