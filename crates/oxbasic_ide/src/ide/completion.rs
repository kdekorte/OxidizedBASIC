//! Lightweight, source-aware completion for the BASIC code editor.
//!
//! This intentionally works on the editor's current text rather than requiring
//! a complete parse: suggestions remain available while a procedure is being
//! typed or the surrounding module has a syntax error.

use super::{highlight, workspace};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Keyword,
    Function,
    Constant,
    Symbol,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub label: String,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    pub items: Vec<Item>,
    /// Character-column range of the identifier to replace.
    pub start: usize,
    pub end: usize,
}

const KEYWORDS: &[&str] = &[
    "And",
    "As",
    "ByRef",
    "ByVal",
    "Call",
    "Case",
    "Class",
    "Const",
    "Date",
    "DefBool",
    "DefCur",
    "DefDate",
    "DefDbl",
    "DefInt",
    "DefLng",
    "DefObj",
    "DefSng",
    "DefStr",
    "DefVar",
    "DefVrnt",
    "Dim",
    "Do",
    "Each",
    "Else",
    "ElseIf",
    "Empty",
    "End",
    "Enum",
    "Eqv",
    "Erase",
    "Error",
    "Exit",
    "False",
    "For",
    "Friend",
    "Function",
    "Global",
    "GoSub",
    "GoTo",
    "If",
    "Imp",
    "In",
    "Is",
    "Let",
    "Like",
    "Loop",
    "Me",
    "Mod",
    "New",
    "Next",
    "Not",
    "Nothing",
    "Null",
    "On",
    "Option",
    "Optional",
    "Or",
    "ParamArray",
    "Private",
    "Print",
    "Public",
    "ReDim",
    "Rem",
    "Resume",
    "Return",
    "Select",
    "Set",
    "Static",
    "Step",
    "Stop",
    "Sub",
    "Then",
    "To",
    "True",
    "Type",
    "Until",
    "Wend",
    "While",
    "With",
    "Xor",
    "Integer",
    "Long",
    "Byte",
    "Single",
    "Double",
    "Currency",
    "String",
    "Boolean",
    "Variant",
    "Object",
];

const FUNCTIONS: &[&str] = &[
    "Abs",
    "Sqr",
    "Int",
    "Fix",
    "Sgn",
    "Sin",
    "Cos",
    "Tan",
    "Atn",
    "Exp",
    "Log",
    "Rnd",
    "Randomize",
    "Hex",
    "Oct",
    "Len",
    "Left",
    "Right",
    "Mid",
    "UCase",
    "LCase",
    "Trim",
    "LTrim",
    "RTrim",
    "InStr",
    "InStrRev",
    "Replace",
    "Space",
    "String",
    "StrReverse",
    "Chr",
    "Asc",
    "CStr",
    "Str",
    "Val",
    "Format",
    "Round",
    "Choose",
    "Switch",
    "Timer",
    "EOF",
    "Loc",
    "LOF",
    "FreeFile",
    "Split",
    "Join",
    "StrComp",
    "CInt",
    "CLng",
    "CDbl",
    "CSng",
    "CBool",
    "CCur",
    "CVar",
    "CDate",
    "IsNumeric",
    "IsArray",
    "IsEmpty",
    "IsNull",
    "IsDate",
    "VarType",
    "TypeName",
    "Array",
    "UBound",
    "LBound",
    "Now",
    "Date",
    "Time",
    "Year",
    "Month",
    "Day",
    "Hour",
    "Minute",
    "Second",
    "Weekday",
    "DateSerial",
    "TimeSerial",
    "DateValue",
    "DateAdd",
    "MsgBox",
    "InputBox",
    "OpenFileDialog",
    "SaveFileDialog",
    "Beep",
    "DoEvents",
    "IIf",
    "RGB",
    "LoadPicture",
];

const CONSTANTS: &[&str] = &[
    "True",
    "False",
    "Empty",
    "Null",
    "Nothing",
    "vbCrLf",
    "vbCr",
    "vbLf",
    "vbNewLine",
    "vbTab",
    "vbNullString",
    "vbNullChar",
    "vbOKOnly",
    "vbOKCancel",
    "vbYesNo",
    "vbYesNoCancel",
    "vbQuestion",
    "vbInformation",
    "vbExclamation",
    "vbCritical",
    "vbTrue",
    "vbFalse",
    "vbUnchecked",
    "vbChecked",
    "vbGrayed",
    "vbBlack",
    "vbRed",
    "vbGreen",
    "vbYellow",
    "vbBlue",
    "vbMagenta",
    "vbCyan",
    "vbWhite",
    "vbDefault",
    "vbArrow",
    "vbHourglass",
    "vbCrosshair",
    "vbIBeam",
    "vbSizeAll",
    "vbUpArrow",
    "vbHand",
];

/// Suggestions for the identifier immediately before `cursor`, if any.
pub fn at_cursor(
    lines: &[String],
    cursor: (usize, usize),
    extra_names: impl IntoIterator<Item = String>,
) -> Option<Match> {
    let line = lines.get(cursor.0)?;
    let chars: Vec<char> = line.chars().collect();
    let col = cursor.1.min(chars.len());
    if col == 0 || in_literal_or_comment(line, col) {
        return None;
    }
    let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    if !is_ident(chars[col - 1]) {
        return None;
    }
    let mut start = col - 1;
    while start > 0 && is_ident(chars[start - 1]) {
        start -= 1;
    }
    let mut end = col;
    while end < chars.len() && is_ident(chars[end]) {
        end += 1;
    }
    let prefix: String = chars[start..col].iter().collect();
    // A one-letter prefix is far too noisy in BASIC (and would make common
    // cursor-navigation keys feel like completion commands).
    if prefix.chars().count() < 2 {
        return None;
    }

    let mut items = Vec::new();
    for (values, kind) in [
        (KEYWORDS, Kind::Keyword),
        (FUNCTIONS, Kind::Function),
        (CONSTANTS, Kind::Constant),
    ] {
        for label in values {
            push_match(&mut items, label, kind, &prefix);
        }
    }

    // Identifiers present in the module are useful local symbols. The
    // tokenizer keeps names in strings/comments out of this set.
    for source_line in lines {
        for (token, token_kind) in highlight::tokenize_line(source_line) {
            if token_kind == highlight::Tok::Ident {
                push_match(&mut items, &token, Kind::Symbol, &prefix);
            }
        }
    }
    for name in extra_names {
        push_match(&mut items, &name, Kind::Symbol, &prefix);
    }
    items.sort_by(|a, b| {
        a.label
            .to_ascii_lowercase()
            .cmp(&b.label.to_ascii_lowercase())
            .then_with(|| a.label.cmp(&b.label))
    });
    items.truncate(8);
    (!items.is_empty()).then_some(Match { items, start, end })
}

fn push_match(items: &mut Vec<Item>, label: &str, kind: Kind, prefix: &str) {
    if label.len() <= prefix.len()
        || !label
            .get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        || items
            .iter()
            .any(|item| item.label.eq_ignore_ascii_case(label))
    {
        return;
    }
    items.push(Item {
        label: label.to_string(),
        kind,
    });
}

/// Ignore completion in a string or comment; this also handles unfinished
/// string literals while the user is still typing them.
fn in_literal_or_comment(line: &str, column: usize) -> bool {
    let mut char_pos = 0;
    for (text, kind) in highlight::tokenize_line(line) {
        let end = char_pos + text.chars().count();
        if char_pos < column && column <= end {
            return matches!(kind, highlight::Tok::Str | highlight::Tok::Comment);
        }
        char_pos = end;
    }
    false
}

/// The non-local names visible to code in the active form/module.
pub fn project_names(
    lines: &[String],
    form_name: &str,
    controls: &[String],
    docs: &[workspace::Doc],
) -> Vec<String> {
    let mut names = vec![form_name.to_string()];
    names.extend(controls.iter().cloned());
    names.extend(
        super::code_model::find_procedures(lines)
            .into_iter()
            .map(|p| p.name),
    );
    for doc in docs {
        names.extend(
            super::code_model::find_procedures(&doc.lines)
                .into_iter()
                .map(|p| p.name),
        );
        names.push(doc.name.clone());
        names.push(doc.form.name.clone());
        names.extend(doc.form.controls.iter().map(|control| control.name.clone()));
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(str::to_string).collect()
    }

    #[test]
    fn suggests_case_insensitive_keywords_and_builtins() {
        let found = at_cursor(&lines("  pri"), (0, 5), Vec::new()).unwrap();
        assert!(found.items.iter().any(|item| item.label == "Print"));
        assert_eq!((found.start, found.end), (2, 5));

        let found = at_cursor(&lines("  msg"), (0, 5), Vec::new()).unwrap();
        assert!(found.items.iter().any(|item| item.label == "MsgBox"));
    }

    #[test]
    fn suggests_existing_identifiers_and_ignores_comments_and_strings() {
        let found = at_cursor(&lines("Dim total\ntot"), (1, 3), Vec::new()).unwrap();
        assert!(found.items.iter().any(|item| item.label == "total"));
        assert!(at_cursor(&lines("' pri"), (0, 5), Vec::new()).is_none());
        assert!(at_cursor(&lines("Print \"pri"), (0, 10), Vec::new()).is_none());
    }

    #[test]
    fn includes_extra_project_names_and_replaces_the_whole_identifier() {
        let found = at_cursor(&lines("  helper"), (0, 5), vec!["HelloWorld".into()]).unwrap();
        assert!(found.items.iter().any(|item| item.label == "HelloWorld"));
        assert_eq!((found.start, found.end), (2, 8));
    }
}
