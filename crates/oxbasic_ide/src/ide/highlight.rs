//! BASIC syntax highlighting tokenizer for the IDE code editor.
//!
//! Scans a source line into colored spans: keywords, strings, numbers,
//! comments, identifiers, and punctuation.

/// Syntax token kinds, mapped to colors by the renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tok {
    Keyword,
    Str,
    Num,
    Comment,
    Ident,
    Punct,
}

const KEYWORDS: &[&str] = &[
    "if",
    "then",
    "else",
    "elseif",
    "end",
    "select",
    "case",
    "for",
    "each",
    "in",
    "to",
    "step",
    "next",
    "do",
    "loop",
    "while",
    "until",
    "wend",
    "sub",
    "function",
    "exit",
    "dim",
    "static",
    "public",
    "private",
    "global",
    "const",
    "set",
    "call",
    "goto",
    "on",
    "error",
    "resume",
    "option",
    "explicit",
    "mod",
    "and",
    "or",
    "not",
    "xor",
    "eqv",
    "imp",
    "is",
    "like",
    "as",
    "new",
    "byval",
    "byref",
    "optional",
    "paramarray",
    "true",
    "false",
    "empty",
    "null",
    "nothing",
    "print",
    "rem",
];

/// Whether `word` is a reserved BASIC keyword (case-insensitive) — such
/// words can't name a control.
pub fn is_keyword(word: &str) -> bool {
    KEYWORDS.contains(&word.to_ascii_lowercase().as_str())
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Tokenize one source line into (text, kind) spans, from the Tree-sitter
/// grammar. A line the grammar can't parse on its own (a block's first or
/// last line, say, or one mid-edit) is coloured by [`tokenize_line_plain`],
/// so colouring never gets worse than the plain tokenizer.
pub fn tokenize_line(line: &str) -> Vec<(String, Tok)> {
    match grammar_tokens(line) {
        Some(toks) => toks,
        None => tokenize_line_plain(line),
    }
}

// The grammar's leaves for `line`, as spans, or `None` when the line has a
// syntax error or its leaves don't cover its text.
thread_local! {
    /// One Tree-sitter parser per thread, for the editor's colouring.
    static PARSER: std::cell::RefCell<tree_sitter::Parser> = std::cell::RefCell::new({
        let mut p = tree_sitter::Parser::new();
        p.set_language(&oxbasic_vb_grammar::LANGUAGE.into())
            .expect("the grammar loads");
        p
    });
}

fn grammar_tokens(line: &str) -> Option<Vec<(String, Tok)>> {
    if line.trim().is_empty() {
        return None;
    }
    // the grammar ends every line with a newline: parse the line with one, so
    // a line on its own is complete, then map the tokens back onto the line
    let source = format!("{line}\n");
    let tree = PARSER.with(|p| p.borrow_mut().parse(&source, None))?;
    let root = tree.root_node();
    if root.has_error() {
        return None;
    }

    // every leaf, in order; a gap between two leaves is whitespace
    let mut out: Vec<(String, Tok)> = Vec::new();
    let mut pos = 0usize;
    let mut cursor = root.walk();
    let mut stack = vec![root];
    let mut leaves = Vec::new();
    while let Some(node) = stack.pop() {
        if node.child_count() == 0 {
            leaves.push(node);
        } else {
            let mut kids: Vec<_> = node.children(&mut cursor).collect();
            kids.reverse();
            stack.extend(kids);
        }
    }
    for node in leaves {
        let (start, end) = (node.start_byte(), node.end_byte());
        if start < pos || end > line.len() {
            return None;
        }
        if start > pos {
            // whitespace (or a continuation) between tokens
            out.push((line[pos..start].to_string(), Tok::Punct));
        }
        let kind = leaf_kind(&node);
        out.push((line[start..end].to_string(), kind));
        pos = end;
    }
    if pos < line.len() {
        out.push((line[pos..].to_string(), Tok::Punct));
    }
    let joined: String = out.iter().map(|(t, _)| t.as_str()).collect();
    (joined == line).then_some(out)
}

/// The colour kind of one grammar leaf.
fn leaf_kind(node: &tree_sitter::Node) -> Tok {
    match node.kind() {
        "comment" | "apostrophe_comment" => Tok::Comment,
        "string" => Tok::Str,
        "number" | "date_literal" => Tok::Num,
        "identifier" => Tok::Ident,
        // a built-in type (Integer, String) is coloured as a keyword, as VB does
        "builtin_type" => Tok::Keyword,
        // keywords are anonymous leaves whose kind is the keyword's text
        k if k.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) => Tok::Keyword,
        _ => Tok::Punct,
    }
}

/// Tokenize one source line into (text, kind) spans with the plain line
/// tokenizer: the fallback for a line the grammar can't parse.
pub fn tokenize_line_plain(line: &str) -> Vec<(String, Tok)> {
    let mut out = Vec::new();
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let rest: String = chars[i..].iter().collect();
        // comment: apostrophe anywhere, or Rem at a word boundary
        if chars[i] == '\'' {
            out.push((rest, Tok::Comment));
            break;
        }
        if chars[i].is_ascii_alphabetic()
            && chars[i].to_ascii_lowercase() == 'r'
            && chars.len() >= i + 3
            && chars[i + 1].to_ascii_lowercase() == 'e'
            && chars[i + 2].to_ascii_lowercase() == 'm'
            && (i == 0 || !is_ident_char(chars[i - 1]))
            && (i + 3 >= chars.len() || !is_ident_char(chars[i + 3]))
        {
            out.push((rest, Tok::Comment));
            break;
        }
        if chars[i] == '"' {
            let mut j = i + 1;
            while j < chars.len() {
                if chars[j] == '"' {
                    if j + 1 < chars.len() && chars[j + 1] == '"' {
                        j += 2; // escaped ""
                        continue;
                    }
                    j += 1;
                    break;
                }
                j += 1;
            }
            let s: String = chars[i..j.min(chars.len())].iter().collect();
            out.push((s, Tok::Str));
            i = j.min(chars.len());
            continue;
        }
        if chars[i].is_ascii_digit()
            || (chars[i] == '.' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit())
        {
            let mut j = i;
            while j < chars.len() && (chars[j].is_ascii_digit() || chars[j] == '.') {
                j += 1;
            }
            // exponent / hex suffix
            if j < chars.len() && (chars[j] == 'e' || chars[j] == 'E') {
                j += 1;
                if j < chars.len() && (chars[j] == '+' || chars[j] == '-') {
                    j += 1;
                }
                while j < chars.len() && chars[j].is_ascii_digit() {
                    j += 1;
                }
            }
            let s: String = chars[i..j].iter().collect();
            out.push((s, Tok::Num));
            i = j;
            continue;
        }
        if chars[i].is_ascii_alphabetic() || chars[i] == '_' {
            let mut j = i;
            while j < chars.len() && is_ident_char(chars[j]) {
                j += 1;
            }
            let word: String = chars[i..j].iter().collect();
            let kind = if KEYWORDS.contains(&word.to_ascii_lowercase().as_str()) {
                Tok::Keyword
            } else {
                Tok::Ident
            };
            out.push((word, kind));
            i = j;
            continue;
        }
        // punctuation / whitespace runs
        let mut j = i;
        while j < chars.len()
            && !chars[j].is_ascii_alphanumeric()
            && chars[j] != '_'
            && chars[j] != '"'
            && chars[j] != '\''
        {
            j += 1;
        }
        let s: String = chars[i..j.max(i + 1)].iter().collect();
        out.push((s, Tok::Punct));
        i = j.max(i + 1);
    }
    out
}
/// Tokenize a whole module at once, one token list per row, from one parse of
/// the whole text. A block's first and last lines (`Sub`, `End If`) only mean
/// something inside the block, so they are coloured by the grammar here rather
/// than the fallback tokenizer. A row the grammar still cannot colour (a
/// syntax error on it) falls back to [`tokenize_line_plain`].
pub fn tokenize_module(lines: &[String]) -> Vec<Vec<(String, Tok)>> {
    if lines.is_empty() {
        return Vec::new();
    }
    let source = lines.join("\n") + "\n";
    let tree = PARSER.with(|p| p.borrow_mut().parse(&source, None));
    let error_at = |row: usize| -> Option<Vec<(String, Tok)>> {
        grammar_tokens_in(tree.as_ref()?, lines, row)
    };
    let errors = tree
        .as_ref()
        .map(|t| error_rows(&t.root_node()))
        .unwrap_or_default();
    (0..lines.len())
        .map(|row| {
            if errors.contains(&row) {
                tokenize_line_plain(&lines[row])
            } else {
                error_at(row).unwrap_or_else(|| tokenize_line_plain(&lines[row]))
            }
        })
        .collect()
}

/// The rows a tree's error or missing nodes sit on.
fn error_rows(root: &tree_sitter::Node) -> Vec<usize> {
    let mut rows = Vec::new();
    let mut stack = vec![*root];
    while let Some(node) = stack.pop() {
        if node.is_error() || node.is_missing() {
            rows.push(node.start_position().row);
        }
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            if child.has_error() || child.is_missing() {
                stack.push(child);
            }
        }
    }
    rows
}

/// The leaves of `tree` that lie on `row`, as the row's spans, covering the
/// row's text exactly; `None` when they don't.
fn grammar_tokens_in(
    tree: &tree_sitter::Tree,
    lines: &[String],
    row: usize,
) -> Option<Vec<(String, Tok)>> {
    let line = lines.get(row)?;
    if line.trim().is_empty() {
        return None;
    }
    // byte offset of the row's start in the whole text
    let row_start: usize = lines[..row].iter().map(|l| l.len() + 1).sum();
    let mut leaves = Vec::new();
    let mut stack = vec![tree.root_node()];
    while let Some(node) = stack.pop() {
        if node.child_count() == 0 {
            if node.start_position().row == row && node.end_position().row == row {
                leaves.push(node);
            }
        } else {
            let mut cursor = node.walk();
            let mut kids: Vec<_> = node.children(&mut cursor).collect();
            kids.reverse();
            stack.extend(kids);
        }
    }
    leaves.sort_by_key(|n| n.start_byte());
    let mut out: Vec<(String, Tok)> = Vec::new();
    let mut pos = 0usize;
    for node in leaves {
        let start = node.start_byte().checked_sub(row_start)?;
        let end = node.end_byte().checked_sub(row_start)?;
        if start < pos || end > line.len() {
            return None;
        }
        if start > pos {
            out.push((line[pos..start].to_string(), Tok::Punct));
        }
        out.push((line[start..end].to_string(), leaf_kind(&node)));
        pos = end;
    }
    if pos < line.len() {
        out.push((line[pos..].to_string(), Tok::Punct));
    }
    let joined: String = out.iter().map(|(t, _)| t.as_str()).collect();
    (joined == *line).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenizes_a_line() {
        let toks = tokenize_line("If x >= 10 Then Print \"hi\" ' note");
        let kinds: Vec<Tok> = toks.iter().map(|(_, k)| *k).collect();
        assert_eq!(kinds[0], Tok::Keyword); // If
        let joined: String = toks.iter().map(|(t, _)| t.clone()).collect();
        assert_eq!(joined, "If x >= 10 Then Print \"hi\" ' note");
        assert!(kinds.contains(&Tok::Str));
        assert_eq!(*kinds.last().unwrap(), Tok::Comment);
    }

    #[test]
    fn rem_comment_and_numbers() {
        let toks = tokenize_line("Rem old");
        assert_eq!(toks.len(), 1);
        assert_eq!(toks[0].1, Tok::Comment);
        let toks = tokenize_line("x = 3.5");
        assert!(toks.iter().any(|(t, k)| *k == Tok::Num && t == "3.5"));
    }

    /// The kinds of `line`'s tokens, with the text of each, for the tests below.
    fn kinds(line: &str) -> Vec<(String, Tok)> {
        tokenize_line(line)
    }

    #[test]
    fn the_grammar_colours_a_keyword_in_any_case() {
        let toks = kinds("dIM who As String");
        assert!(
            toks.contains(&("dIM".to_string(), Tok::Keyword)),
            "{:?}",
            toks
        );
        assert!(
            toks.contains(&("As".to_string(), Tok::Keyword)),
            "{:?}",
            toks
        );
        assert!(
            toks.contains(&("who".to_string(), Tok::Ident)),
            "{:?}",
            toks
        );
    }

    #[test]
    fn the_drawing_statements_are_keywords() {
        let pset = kinds("PSet (3, 4), 0");
        assert!(
            pset.contains(&("PSet".to_string(), Tok::Keyword)),
            "{:?}",
            pset
        );
        let circle = kinds("Circle (50, 50), 20");
        assert!(
            circle.contains(&("Circle".to_string(), Tok::Keyword)),
            "{:?}",
            circle
        );
        let line = kinds("Line (0, 0)-(10, 10)");
        assert!(
            line.contains(&("Line".to_string(), Tok::Keyword)),
            "{:?}",
            line
        );
    }

    #[test]
    fn a_line_variable_is_not_a_drawing_statement() {
        // `Line` is also a variable name: an assignment keeps it an identifier
        let toks = kinds("Line = 5");
        assert!(
            toks.contains(&("Line".to_string(), Tok::Ident)),
            "{:?}",
            toks
        );
    }

    #[test]
    fn a_method_line_with_step_is_coloured() {
        let toks = kinds("Picture1.Line -Step(5, 5)");
        assert!(
            toks.contains(&("Line".to_string(), Tok::Keyword)),
            "{:?}",
            toks
        );
        assert!(
            toks.contains(&("Step".to_string(), Tok::Keyword)),
            "{:?}",
            toks
        );
    }

    #[test]
    fn the_grammar_keeps_the_whole_line_and_its_spacing() {
        let line = "lbl.Caption = \"a\" & b";
        let joined: String = kinds(line).iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(joined, line, "every character is in some token");
        let toks = kinds(line);
        assert!(
            toks.contains(&("\"a\"".to_string(), Tok::Str)),
            "{:?}",
            toks
        );
        assert!(
            toks.contains(&("Caption".to_string(), Tok::Ident)),
            "{:?}",
            toks
        );
    }

    #[test]
    fn a_line_with_an_apostrophe_comment_is_a_comment_at_its_end() {
        let toks = kinds("x = 1 ' a note");
        assert_eq!(
            toks.last().map(|(_, k)| *k),
            Some(Tok::Comment),
            "{:?}",
            toks
        );
    }

    #[test]
    fn a_line_the_grammar_cannot_parse_falls_back_to_the_plain_tokenizer() {
        // a block's first line on its own is a syntax error, so the plain
        // tokenizer colours it: Sub is a keyword there too
        let toks = kinds("Sub Form_Load()");
        assert_eq!(toks[0], ("Sub".to_string(), Tok::Keyword));
        assert_eq!(toks, tokenize_line_plain("Sub Form_Load()"));
    }
}

#[cfg(test)]
mod grammar_used_tests {
    use super::*;

    #[test]
    fn a_statement_line_is_coloured_by_the_grammar() {
        // the plain tokenizer would also colour these, so the test checks the
        // grammar's own result: a parse that the grammar accepts
        for line in [
            "x = 1",
            "Print \"hi\"",
            "lbl.Caption = \"a\" & b",
            "Dim n As Integer",
        ] {
            assert!(
                grammar_tokens(line).is_some(),
                "the grammar didn't take {:?}",
                line
            );
        }
    }

    #[test]
    fn a_block_line_on_its_own_falls_back() {
        // End Sub only means something inside its procedure
        assert!(grammar_tokens("End Sub").is_none());
        assert!(grammar_tokens("Sub Form_Load()").is_none());
    }

    #[test]
    fn a_bare_else_line_is_a_keyword_not_a_command() {
        // the `Else` of a block If, on its own line, is coloured as a keyword
        let toks = tokenize_line("    Else");
        let kw: Vec<&str> = toks
            .iter()
            .filter(|(_, k)| *k == Tok::Keyword)
            .map(|(t, _)| t.as_str())
            .collect();
        assert!(
            kw.iter().any(|t| t.eq_ignore_ascii_case("Else")),
            "{:?}",
            toks
        );
        assert!(toks
            .iter()
            .all(|(t, k)| !(t.eq_ignore_ascii_case("Else") && *k == Tok::Ident)));
    }

    fn module(src: &str) -> Vec<String> {
        src.split('\n').map(String::from).collect()
    }

    #[test]
    fn a_block_header_and_footer_are_coloured_by_the_grammar() {
        // `End Sub` on its own is not a grammar line on its own; in the module
        // its `End` is read as the block's keyword
        let l = module("Sub Main()\n  x = 1\nEnd Sub");
        let rows = tokenize_module(&l);
        assert_eq!(rows.len(), 3);
        let footer = &rows[2];
        assert!(
            footer.iter().any(|(t, k)| t == "End" && *k == Tok::Keyword),
            "{:?}",
            footer
        );
    }

    #[test]
    fn every_row_covers_its_text_exactly() {
        let l = module(
            "Sub A()\n  If x Then\n    y = \"s\" ' note\n  Else\n    y = 2\n  End If\nEnd Sub",
        );
        for (row, toks) in tokenize_module(&l).iter().enumerate() {
            let joined: String = toks.iter().map(|(t, _)| t.as_str()).collect();
            assert_eq!(joined, l[row], "row {}", row);
        }
    }

    #[test]
    fn a_row_with_a_syntax_error_still_gets_colours() {
        let l = module("Sub A()\n  Print (2\nEnd Sub");
        let rows = tokenize_module(&l);
        assert_eq!(rows.len(), 3);
        let joined: String = rows[1].iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(joined, l[1]);
    }

    #[test]
    fn a_bare_else_in_a_block_is_a_keyword_in_the_module() {
        let l = module("If x Then\n  y = 1\nElse\n  y = 2\nEnd If");
        let rows = tokenize_module(&l);
        assert!(rows[2]
            .iter()
            .any(|(t, k)| t == "Else" && *k == Tok::Keyword));
    }

    #[test]
    fn select_case_with_ranges_and_comparisons_is_coloured_by_the_grammar() {
        let l = module(
            "Sub A()\n  Select Case x\n  Case 1 To 5\n    y = 1\n  Case Is > 9\n    y = 2\n  Case Else\n    y = 3\n  End Select\nEnd Sub",
        );
        let rows = tokenize_module(&l);
        // the Case lines are not errors: their keywords are keyword-coloured
        assert!(
            rows[2].iter().any(|(t, k)| t == "To" && *k == Tok::Keyword),
            "{:?}",
            rows[2]
        );
        assert!(
            rows[4].iter().any(|(t, k)| t == "Is" && *k == Tok::Keyword),
            "{:?}",
            rows[4]
        );
        for (row, toks) in rows.iter().enumerate() {
            let joined: String = toks.iter().map(|(t, _)| t.as_str()).collect();
            assert_eq!(joined, l[row], "row {}", row);
        }
    }
}
