//! Soft wrapping and the editor's visual rows. A line of code is one row of the
//! text, and on screen it is one or more *visual* rows: more than one when word
//! wrap is on and the line is longer than the window is wide. Folded rows are
//! not drawn at all. Everything here is plain data and has no GUI in it, so it
//! is tested headless; the editor uses one [`Layout`] to draw its rows, to turn a
//! click into a text position and to scroll the caret into view.

use super::editor::Pos;
use super::highlight::Tok;
use std::collections::HashSet;

/// The pieces a line is broken into for a window `cols` characters wide, as
/// `(start, end)` columns (`end` exclusive). An empty line is one empty piece.
///
/// A line is broken just after a space when it can be, so a word is not split;
/// the space may hang one column over the edge. A word longer than the window,
/// or text that is only spaces so far, is broken at the edge.
pub fn segments(line: &str, cols: usize) -> Vec<(usize, usize)> {
    let chars: Vec<char> = line.chars().collect();
    let len = chars.len();
    let cols = cols.max(1);
    let mut out = Vec::new();
    let mut start = 0;
    loop {
        if len - start <= cols {
            out.push((start, len));
            return out;
        }
        // the last place at or before the edge just after a space
        let mut end = start + cols;
        let mut p = (start + cols + 1).min(len);
        while p > start {
            if chars[p - 1] == ' ' && chars[start..p].iter().any(|c| *c != ' ') {
                end = p;
                break;
            }
            p -= 1;
        }
        if end >= len {
            out.push((start, len));
            return out;
        }
        out.push((start, end));
        start = end;
    }
}

/// One row as drawn: the part `[start, end)` of text row `row`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisualRow {
    /// The text row this is a piece of.
    pub row: usize,
    /// Which piece of the text row (0 for the first).
    pub seg: usize,
    pub start: usize,
    pub end: usize,
    /// This piece ends the text row (a caret may sit at `end`).
    pub last: bool,
}

/// The rows the editor draws, top to bottom.
#[derive(Debug, Clone, Default)]
pub struct Layout {
    pub rows: Vec<VisualRow>,
}

impl Layout {
    /// Lay `lines` out, leaving out `hidden` rows and breaking lines for a
    /// window `cols` characters wide (`None`: no wrapping).
    pub fn build(lines: &[String], hidden: &HashSet<usize>, cols: Option<usize>) -> Layout {
        let mut rows = Vec::with_capacity(lines.len());
        for (row, line) in lines.iter().enumerate() {
            if hidden.contains(&row) {
                continue;
            }
            let pieces = match cols {
                Some(c) => segments(line, c),
                None => vec![(0, line.chars().count())],
            };
            let n = pieces.len();
            for (seg, (start, end)) in pieces.into_iter().enumerate() {
                rows.push(VisualRow {
                    row,
                    seg,
                    start,
                    end,
                    last: seg + 1 == n,
                });
            }
        }
        Layout { rows }
    }

    /// The index of the visual row that shows `pos`: the last piece of its text
    /// row that starts at or before its column. `None` when the row is hidden.
    pub fn index_of(&self, pos: Pos) -> Option<usize> {
        let first = self.rows.partition_point(|r| r.row < pos.0);
        if self.rows.get(first)?.row != pos.0 {
            return None;
        }
        let mut i = first;
        while i + 1 < self.rows.len()
            && self.rows[i + 1].row == pos.0
            && self.rows[i + 1].start <= pos.1
        {
            i += 1;
        }
        Some(i)
    }
}

/// The tokens of a row cut to the columns `[from, to)`.
pub fn slice_tokens(tokens: &[(String, Tok)], from: usize, to: usize) -> Vec<(String, Tok)> {
    let mut out = Vec::new();
    let mut at = 0;
    for (text, kind) in tokens {
        let n = text.chars().count();
        let (a, b) = (at.max(from), (at + n).min(to));
        if a < b {
            out.push((text.chars().skip(a - at).take(b - a).collect(), *kind));
        }
        at += n;
    }
    out
}

/// A selection's columns on a text row (`to` is `None` when it runs on past the
/// end of the row, line break included) cut to one visual row and moved to that
/// piece's own columns.
pub fn clip_selection(
    sel: (usize, Option<usize>),
    vr: &VisualRow,
) -> Option<(usize, Option<usize>)> {
    let (a, b) = sel;
    // it starts after this piece (the line break counts only for the last one)
    if a > vr.end || (a == vr.end && !(vr.last && b.is_none())) {
        return None;
    }
    // it ends before this piece
    if matches!(b, Some(bb) if bb <= vr.start) {
        return None;
    }
    let from = a.max(vr.start) - vr.start;
    let to = match b {
        None if vr.last => None,
        None => Some(vr.end - vr.start),
        Some(bb) => Some(bb.min(vr.end) - vr.start),
    };
    Some((from, to))
}

/// The caret's column in one visual row, when it is in it. A caret at the
/// boundary between two pieces belongs to the second; one at the end of the
/// text row belongs to its last piece.
pub fn clip_caret(col: usize, vr: &VisualRow) -> Option<usize> {
    (col >= vr.start && (col < vr.end || (vr.last && col <= vr.end))).then(|| col - vr.start)
}

/// A find match `(from, to, is_current)` cut to one visual row.
pub fn clip_found(m: (usize, usize, bool), vr: &VisualRow) -> Option<(usize, usize, bool)> {
    let (a, b) = (m.0.max(vr.start), m.1.min(vr.end));
    (a < b).then(|| (a - vr.start, b - vr.start, m.2))
}

/// Where a syntax error's underline starts in one visual row (it runs from its
/// column to the end of the text row).
pub fn clip_error(col: usize, vr: &VisualRow) -> Option<usize> {
    (col < vr.end).then(|| col.saturating_sub(vr.start))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(s: &str) -> Vec<String> {
        s.split('\n').map(String::from).collect()
    }

    #[test]
    fn a_short_or_empty_line_is_one_piece() {
        assert_eq!(segments("abc", 10), vec![(0, 3)]);
        assert_eq!(segments("", 10), vec![(0, 0)]);
        assert_eq!(segments("0123456789", 10), vec![(0, 10)]);
    }

    #[test]
    fn a_long_word_is_broken_at_the_edge() {
        assert_eq!(
            segments(&"x".repeat(25), 10),
            vec![(0, 10), (10, 20), (20, 25)]
        );
    }

    #[test]
    fn a_line_breaks_after_a_space_so_words_stay_whole() {
        // the space after bbbb hangs one column over the edge of 9
        assert_eq!(segments("aaaa bbbb cccc", 9), vec![(0, 10), (10, 14)]);
        assert_eq!(
            segments("aaaa bbbb cccc", 8),
            vec![(0, 5), (5, 10), (10, 14)]
        );
    }

    #[test]
    fn leading_spaces_are_not_a_piece_of_their_own() {
        assert_eq!(segments("      abcdefghij", 8), vec![(0, 8), (8, 16)]);
    }

    #[test]
    fn a_trailing_space_over_the_edge_makes_no_empty_last_piece() {
        assert_eq!(segments("abcde ", 5), vec![(0, 6)]);
    }

    #[test]
    fn the_pieces_cover_the_line_exactly_for_any_width() {
        let text = "Print \"hello world\" & x ' and a long trailing comment goes here";
        let chars: Vec<char> = text.chars().collect();
        for cols in 1..80 {
            let segs = segments(text, cols);
            assert_eq!(segs[0].0, 0);
            assert_eq!(segs.last().unwrap().1, chars.len());
            for w in segs.windows(2) {
                assert_eq!(w[0].1, w[1].0, "no gap or overlap at {} columns", cols);
            }
            for (s, e) in &segs {
                assert!(e > s, "an empty piece at {} columns", cols);
                // only a hanging space may pass the edge, and only by one
                assert!(e - s <= cols + 1, "{} columns: {}..{}", cols, s, e);
                if e - s == cols + 1 {
                    assert_eq!(chars[e - 1], ' ');
                }
            }
        }
    }

    #[test]
    fn a_layout_leaves_out_hidden_rows_and_numbers_the_pieces() {
        let l = lines("a\nbbbbbbbbbbbb\nc");
        let hidden: HashSet<usize> = [0].into_iter().collect();
        let lay = Layout::build(&l, &hidden, Some(5));
        let shown: Vec<(usize, usize, usize, usize, bool)> = lay
            .rows
            .iter()
            .map(|r| (r.row, r.seg, r.start, r.end, r.last))
            .collect();
        assert_eq!(
            shown,
            vec![
                (1, 0, 0, 5, false),
                (1, 1, 5, 10, false),
                (1, 2, 10, 12, true),
                (2, 0, 0, 1, true)
            ]
        );
    }

    #[test]
    fn without_wrapping_every_visible_row_is_one_piece() {
        let l = lines(&format!("{}\nb", "x".repeat(300)));
        let lay = Layout::build(&l, &HashSet::new(), None);
        assert_eq!(lay.rows.len(), 2);
        assert_eq!((lay.rows[0].start, lay.rows[0].end), (0, 300));
    }

    #[test]
    fn a_position_is_found_in_its_piece_and_a_hidden_row_has_none() {
        let l = lines("bbbbbbbbbbbb\nc");
        let hidden: HashSet<usize> = [1usize].into_iter().collect();
        let lay = Layout::build(&l, &hidden, Some(5));
        assert_eq!(lay.index_of((0, 0)), Some(0));
        assert_eq!(lay.index_of((0, 4)), Some(0));
        // the boundary column belongs to the next piece
        assert_eq!(lay.index_of((0, 5)), Some(1));
        assert_eq!(lay.index_of((0, 12)), Some(2));
        assert_eq!(lay.index_of((1, 0)), None);
        assert_eq!(lay.index_of((9, 0)), None);
    }

    #[test]
    fn tokens_are_cut_to_a_range_of_columns() {
        let toks = vec![
            ("Print".to_string(), Tok::Keyword),
            (" ".to_string(), Tok::Punct),
            ("\"hi\"".to_string(), Tok::Str),
        ];
        assert_eq!(
            slice_tokens(&toks, 3, 8),
            vec![
                ("nt".to_string(), Tok::Keyword),
                (" ".to_string(), Tok::Punct),
                ("\"h".to_string(), Tok::Str)
            ]
        );
        assert!(slice_tokens(&toks, 20, 30).is_empty());
    }

    fn vr(start: usize, end: usize, last: bool) -> VisualRow {
        VisualRow {
            row: 0,
            seg: 0,
            start,
            end,
            last,
        }
    }

    #[test]
    fn a_selection_is_cut_to_each_piece_it_crosses() {
        let (first, middle, last) = (vr(0, 10, false), vr(10, 20, false), vr(20, 25, true));
        let sel = (5, Some(22));
        assert_eq!(clip_selection(sel, &first), Some((5, Some(10))));
        assert_eq!(clip_selection(sel, &middle), Some((0, Some(10))));
        assert_eq!(clip_selection(sel, &last), Some((0, Some(2))));
        // from column 12 on past the line break: the break shows on the last piece only
        let sel = (12, None);
        assert_eq!(clip_selection(sel, &first), None);
        assert_eq!(clip_selection(sel, &middle), Some((2, Some(10))));
        assert_eq!(clip_selection(sel, &last), Some((0, None)));
        // only the line break of a row selected
        assert_eq!(clip_selection((25, None), &last), Some((5, None)));
        assert_eq!(clip_selection((25, None), &middle), None);
    }

    #[test]
    fn a_caret_belongs_to_one_piece() {
        let (first, last) = (vr(0, 10, false), vr(10, 14, true));
        assert_eq!(clip_caret(3, &first), Some(3));
        assert_eq!(clip_caret(10, &first), None);
        assert_eq!(clip_caret(10, &last), Some(0));
        assert_eq!(clip_caret(14, &last), Some(4), "the end of the text row");
        assert_eq!(clip_caret(15, &last), None);
        assert_eq!(clip_caret(0, &vr(0, 0, true)), Some(0), "an empty row");
    }

    #[test]
    fn matches_and_errors_are_cut_to_a_piece() {
        let second = vr(10, 20, false);
        assert_eq!(clip_found((8, 14, true), &second), Some((0, 4, true)));
        assert_eq!(clip_found((0, 5, false), &second), None);
        assert_eq!(clip_error(12, &second), Some(2));
        assert_eq!(
            clip_error(4, &second),
            Some(0),
            "an error that began earlier runs through"
        );
        assert_eq!(clip_error(25, &second), None);
    }
}
