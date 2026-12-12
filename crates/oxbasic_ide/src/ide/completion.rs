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
    Property,
    Method,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallHint {
    pub label: String,
    pub detail: String,
    pub active_parameter: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Documentation {
    pub signature: String,
    pub detail: String,
}

/// Documentation for the member immediately under or before the caret.
pub fn documentation_at_cursor(
    lines: &[String],
    cursor: (usize, usize),
    controls: &[(String, String)],
) -> Option<Documentation> {
    let line = lines.get(cursor.0)?;
    let chars: Vec<char> = line.chars().collect();
    let col = cursor.1.min(chars.len());
    if in_literal_or_comment(line, col) {
        return None;
    }
    let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut start = col;
    while start > 0 && is_ident(chars[start - 1]) {
        start -= 1;
    }
    let mut end = col;
    while end < chars.len() && is_ident(chars[end]) {
        end += 1;
    }
    if start == end {
        return None;
    }
    let name: String = chars[start..end].iter().collect();
    let qualified = if start > 0 && chars[start - 1] == '.' {
        let mut object_start = start - 1;
        while object_start > 0 && is_ident(chars[object_start - 1]) {
            object_start -= 1;
        }
        let object: String = chars[object_start..start - 1].iter().collect();
        controls
            .iter()
            .find(|(control, _)| control.eq_ignore_ascii_case(&object))
            .map(|(_, kind)| {
                super::code_model::control_members(kind)
                    .iter()
                    .any(|member| member.eq_ignore_ascii_case(&name))
            })
            .unwrap_or(false)
    } else {
        true
    };
    qualified.then(|| member_documentation(&name)).flatten()
}

/// Member suggestions after `control.` or while typing a member name.
pub fn members_at_cursor(
    lines: &[String],
    cursor: (usize, usize),
    controls: &[(String, String)],
) -> Option<Match> {
    let line = lines.get(cursor.0)?;
    let chars: Vec<char> = line.chars().collect();
    let col = cursor.1.min(chars.len());
    let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut start = col;
    let mut end = col;
    while start > 0 && is_ident(chars[start - 1]) {
        start -= 1;
    }
    while end < chars.len() && is_ident(chars[end]) {
        end += 1;
    }
    if in_literal_or_comment(line, col) || start == 0 || chars[start - 1] != '.' {
        return None;
    }
    let object_end = start - 1;
    let mut object_start = object_end;
    while object_start > 0 && is_ident(chars[object_start - 1]) {
        object_start -= 1;
    }
    if object_start == object_end {
        return None;
    }
    let object: String = chars[object_start..object_end].iter().collect();
    let runtime_members: &[&str] = match object.to_ascii_lowercase().as_str() {
        "screen" => &["width", "height", "twipsperpixelx", "twipsperpixely"],
        "app" => &["path", "exename", "major", "minor", "revision"],
        _ => &[],
    };
    if !runtime_members.is_empty() {
        let prefix: String = chars[start..col].iter().collect();
        let items = runtime_members
            .iter()
            .filter(|member| {
                member.len() > prefix.len()
                    && member
                        .get(..prefix.len())
                        .is_some_and(|p| p.eq_ignore_ascii_case(&prefix))
            })
            .map(|member| Item {
                label: title_member(member),
                kind: Kind::Property,
            })
            .collect::<Vec<_>>();
        return (!items.is_empty()).then_some(Match { items, start, end });
    }
    let kind = controls
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(&object))
        .map(|(_, kind)| kind.as_str())?;
    let prefix: String = chars[start..col].iter().collect();
    let common_fallback = [
        "backcolor",
        "caption",
        "container",
        "enabled",
        "font",
        "font.bold",
        "font.italic",
        "font.name",
        "font.size",
        "font.strikethrough",
        "font.underline",
        "fontbold",
        "fontitalic",
        "fontname",
        "fontsize",
        "fontstrikethru",
        "fontunderline",
        "forecolor",
        "height",
        "left",
        "mouseicon",
        "mousepointer",
        "move",
        "name",
        "setfocus",
        "tabindex",
        "tabstop",
        "tooltiptext",
        "top",
        "visible",
        "width",
        "zorder",
    ];
    let member_names = super::code_model::control_members(kind);
    let members: Vec<&str> = if kind_members_known(kind) {
        member_names
    } else {
        common_fallback.to_vec()
    };
    let items = members
        .into_iter()
        .filter(|name| {
            name.len() > prefix.len()
                && name
                    .get(..prefix.len())
                    .is_some_and(|p| p.eq_ignore_ascii_case(&prefix))
        })
        .map(|name| Item {
            label: title_member(name),
            kind: if member_documentation(name).is_some_and(|doc| doc.signature.contains('(')) {
                Kind::Method
            } else {
                Kind::Property
            },
        })
        .collect::<Vec<_>>();
    (!items.is_empty()).then_some(Match { items, start, end })
}

fn kind_members_known(kind: &str) -> bool {
    matches!(
        kind.to_ascii_lowercase().as_str(),
        "listbox"
            | "combobox"
            | "picturebox"
            | "datagrid"
            | "textbox"
            | "checkbox"
            | "optionbutton"
            | "image"
            | "timer"
            | "hscrollbar"
            | "vscrollbar"
            | "progressbar"
            | "slider"
            | "shape"
            | "line"
            | "tabcontrol"
            | "dirlistbox"
            | "filelistbox"
            | "volumelistbox"
    )
}

fn title_member(name: &str) -> String {
    let canonical = match name {
        "setfocus" => "SetFocus",
        "additem" => "AddItem",
        "removeitem" => "RemoveItem",
        "loadpicture" => "LoadPicture",
        "tooltiptext" => "ToolTipText",
        "mousepointer" => "MousePointer",
        "mouseicon" => "MouseIcon",
        "tabindex" => "TabIndex",
        "tabstop" => "TabStop",
        "twipsperpixelx" => "TwipsPerPixelX",
        "twipsperpixely" => "TwipsPerPixelY",
        "exename" => "EXEName",
        "forecolor" => "ForeColor",
        "backcolor" => "BackColor",
        "font.name" => "Font.Name",
        "font.size" => "Font.Size",
        "font.bold" => "Font.Bold",
        "font.italic" => "Font.Italic",
        "font.underline" => "Font.Underline",
        "font.strikethrough" => "Font.Strikethrough",
        "selstart" => "SelStart",
        "sellength" => "SelLength",
        "seltext" => "SelText",
        "smallchange" => "SmallChange",
        "largechange" => "LargeChange",
        "filename" => "FileName",
        "tabcaption" => "TabCaption",
        "toprow" => "TopRow",
        "leftcol" => "LeftCol",
        "fixedrows" => "FixedRows",
        "fixedcols" => "FixedCols",
        _ => return title_member_words(name),
    };
    canonical.to_string()
}

fn title_member_words(name: &str) -> String {
    name.split('.')
        .map(|part| {
            let mut chars = part.chars();
            chars
                .next()
                .map(|first| first.to_ascii_uppercase().to_string() + chars.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(".")
}

/// Compact signatures and descriptions for callable or commonly inspected
/// members. The longer control reference remains the full source of docs.
pub fn member_documentation(name: &str) -> Option<Documentation> {
    let key = name.to_ascii_lowercase();
    let (signature, detail) = match key.as_str() {
        "additem" => (
            "AddItem(item As String [, index As Long])",
            "Adds an item to a ListBox, ComboBox, or DataGrid.",
        ),
        "removeitem" => (
            "RemoveItem(index As Long)",
            "Removes the item or row at the given zero-based index.",
        ),
        "clear" => ("Clear()", "Removes all items or rows."),
        "setfocus" => ("SetFocus()", "Moves keyboard focus to this control."),
        "move" => (
            "Move(left [, top [, width [, height]]])",
            "Moves and optionally resizes the control.",
        ),
        "zorder" => (
            "ZOrder([position])",
            "Changes stacking order; 0 brings forward and 1 sends backward.",
        ),
        "cls" => ("Cls()", "Clears a PictureBox's drawing surface."),
        "textmatrix" => (
            "TextMatrix(row As Long, col As Long) As String",
            "Gets or sets a DataGrid cell.",
        ),
        "colwidth" => (
            "ColWidth(col As Long) As Single",
            "Gets or sets a DataGrid column width.",
        ),
        "rowheight" => (
            "RowHeight(row As Long) As Single",
            "Gets or sets a DataGrid row height.",
        ),
        "list" => (
            "List(index As Long) As String",
            "Gets or sets the item at a zero-based list index.",
        ),
        "selected" => (
            "Selected(index As Long) As Boolean",
            "Gets or sets whether a list item is selected.",
        ),
        "selstart" => (
            "SelStart As Long",
            "Caret position in a TextBox or ComboBox, counted in characters.",
        ),
        "sellength" => ("SelLength As Long", "Length of the selected text."),
        "seltext" => ("SelText As String", "Gets or replaces the selected text."),
        "loadpicture" => (
            "LoadPicture(file As String) As Picture",
            "Loads an image file for a PictureBox or Image.",
        ),
        "msgbox" => (
            "MsgBox(prompt As String [, buttons As Integer]) As Integer",
            "Shows a message dialog and returns the chosen button.",
        ),
        "inputbox" => (
            "InputBox(prompt As String) As String",
            "Prompts for one line of text.",
        ),
        "instr" => (
            "InStr([start,] string, find) As Long",
            "Returns the 1-based position of a substring, or 0.",
        ),
        "replace" => (
            "Replace(string, find, replacement) As String",
            "Returns the string with every matching substring replaced.",
        ),
        "format" => (
            "Format(value, pattern) As String",
            "Formats a number or date using a named or picture format.",
        ),
        "dateadd" => (
            "DateAdd(interval, number, date) As Date",
            "Adds an interval to a date.",
        ),
        "jsonparse" => ("JsonParse(text As String) As Variant", "Parses JSON text."),
        "jsonstringify" => (
            "JsonStringify(value As Variant) As String",
            "Serializes a JSON-compatible value as compact JSON.",
        ),
        "jsonget" => (
            "JsonGet(object As Variant, key As String) As Variant",
            "Gets a case-sensitive JSON property; a missing key returns Null.",
        ),
        "jsonat" => (
            "JsonAt(array As Variant, index As Long) As Variant",
            "Gets an array value by zero-based index; an absent item returns Null.",
        ),
        "jsonhas" => (
            "JsonHas(object As Variant, key As String) As Boolean",
            "Tests whether a case-sensitive JSON object key exists.",
        ),
        "jsonkeys" => (
            "JsonKeys(object As Variant) As Array",
            "Returns an object's keys in ordinal order.",
        ),
        "jsonlength" => (
            "JsonLength(objectOrArray As Variant) As Long",
            "Counts object properties or array elements.",
        ),
        "jsontype" => (
            "JsonType(value As Variant) As String",
            "Returns object, array, string, number, boolean, or null.",
        ),
        "round" => (
            "Round(number [, digits]) As Number",
            "Rounds to decimal places; midpoint values round to even.",
        ),
        "left" => (
            "Left(string, length) As String",
            "Returns the leftmost characters.",
        ),
        "right" => (
            "Right(string, length) As String",
            "Returns the rightmost characters.",
        ),
        "mid" => (
            "Mid(string, start [, length]) As String",
            "Returns characters from a 1-based position.",
        ),
        "rgb" => (
            "RGB(red, green, blue) As Long",
            "Combines red, green, and blue values into a color.",
        ),
        "array" => (
            "Array(value, ...) As Array",
            "Creates an array of the supplied values.",
        ),
        "split" => (
            "Split(string [, delimiter]) As Array",
            "Splits a string into an array of pieces.",
        ),
        "join" => (
            "Join(array [, delimiter]) As String",
            "Joins array elements into one string.",
        ),
        "date" => ("Date As Date", "Today's date."),
        "time" => ("Time As Date", "The current time of day."),
        "now" => ("Now As Date", "The current date and time."),
        "environ" => (
            "Environ(name As String) As String",
            "Returns the value of a process environment variable, or an empty string if it is unset.",
        ),
        "width" => ("Screen.Width As Long", "Primary display width in twips."),
        "height" => ("Screen.Height As Long", "Primary display height in twips."),
        "twipsperpixelx" => (
            "Screen.TwipsPerPixelX As Single",
            "Horizontal twips per logical display pixel.",
        ),
        "twipsperpixely" => (
            "Screen.TwipsPerPixelY As Single",
            "Vertical twips per logical display pixel.",
        ),
        "path" => ("App.Path As String", "Folder containing the running executable."),
        "exename" => ("App.EXEName As String", "Name of the running executable."),
        "major" => ("App.Major As Integer", "Major application version."),
        "minor" => ("App.Minor As Integer", "Minor application version."),
        "revision" => ("App.Revision As Integer", "Application revision version."),
        _ => return property_documentation(&key),
    };
    Some(Documentation {
        signature: signature.into(),
        detail: detail.into(),
    })
}

/// The active call at the caret, with its signature and zero-based argument
/// index. Nested calls and commas in strings are accounted for.
pub fn call_hint_at_cursor(
    lines: &[String],
    cursor: (usize, usize),
    controls: &[(String, String)],
) -> Option<CallHint> {
    let line = lines.get(cursor.0)?;
    let chars: Vec<char> = line.chars().collect();
    let col = cursor.1.min(chars.len());
    if in_comment(line, col) {
        return None;
    }
    let mut depth = 0usize;
    let mut open = None;
    let mut argument = 0usize;
    let mut in_string = false;
    for i in (0..col).rev() {
        match chars[i] {
            '"' => in_string = !in_string,
            _ if in_string => {}
            ')' => depth += 1,
            '(' if depth > 0 => depth -= 1,
            '(' => {
                open = Some(i);
                break;
            }
            ',' if depth == 0 => argument += 1,
            _ => {}
        }
    }
    let open = open?;
    let mut end = open;
    while end > 0 && chars[end - 1].is_whitespace() {
        end -= 1;
    }
    let mut start = end;
    while start > 0
        && (chars[start - 1].is_ascii_alphanumeric()
            || chars[start - 1] == '_'
            || chars[start - 1] == '.')
    {
        start -= 1;
    }
    let name: String = chars[start..end].iter().collect();
    if name.is_empty() {
        return None;
    }
    let doc = if let Some((object, member)) = name.rsplit_once('.') {
        let kind = controls
            .iter()
            .find(|(control, _)| control.eq_ignore_ascii_case(object))
            .map(|(_, kind)| kind.as_str())?;
        let valid = super::code_model::control_members(kind)
            .iter()
            .any(|known| known.eq_ignore_ascii_case(member));
        if !valid {
            return None;
        }
        member_documentation(member)?
    } else {
        member_documentation(&name)?
    };
    Some(CallHint {
        label: doc.signature,
        detail: doc.detail,
        active_parameter: argument,
    })
}

fn in_comment(line: &str, column: usize) -> bool {
    let mut char_pos = 0;
    for (text, kind) in highlight::tokenize_line(line) {
        let end = char_pos + text.chars().count();
        if char_pos < column && column <= end {
            return kind == highlight::Tok::Comment;
        }
        char_pos = end;
    }
    false
}

fn property_documentation(key: &str) -> Option<Documentation> {
    let (ty, detail) = match key {
        "caption" => ("String", "Text displayed by a caption-bearing control."),
        "text" => ("String", "Text held by a TextBox, ComboBox, or list-like control."),
        "left" | "top" | "width" | "height" => ("Single", "Control position or size, in form pixels."),
        "enabled" => ("Boolean", "Whether the control accepts input."),
        "visible" => ("Boolean", "Whether the control is shown."),
        "name" => ("String", "The control's BASIC identifier."),
        "index" => ("Integer", "The element index of a control array."),
        "value" => ("Variant", "The control's current value."),
        "listcount" => ("Long", "The number of items in a list."),
        "listindex" => ("Long", "The selected item index, or -1 if none."),
        "interval" => ("Long", "Timer interval in milliseconds."),
        "url" => ("String", "HTTPS URL for an HttpRequest."),
        "method" => ("String", "HttpRequest method: GET or POST."),
        "requesttext" => ("String", "UTF-8 body sent with a POST request."),
        "headers" => ("String", "Custom HTTP headers, one Name: Value pair per line."),
        "responsetext" => ("String", "UTF-8 response body from the last request."),
        "statuscode" => ("Long", "HTTP status code; HTTP error statuses still raise Complete."),
        "errordescription" => ("String", "Transport or request error description."),
        "busy" => ("Boolean", "True while an HttpRequest is in progress."),
        "path" => ("String", "The folder shown by a directory or file list."),
        "pattern" => ("String", "The file-name pattern used by a FileListBox."),
        "filename" => ("String", "The selected file's full path."),
        "jsonparse" => ("Variant", "Parse JSON text into dynamic Variant values."),
        "jsonstringify" => ("String", "Serialize a JSON-compatible Variant as compact JSON."),
        "jsonget" => ("Variant", "Get a case-sensitive JSON object property; missing keys return Null."),
        "jsonat" => ("Variant", "Get a JSON array item by zero-based index; out-of-range returns Null."),
        "jsonhas" => ("Boolean", "Test whether a JSON object has a case-sensitive key."),
        "jsonkeys" => ("Array", "Return the case-sensitive keys of a JSON object."),
        "jsonlength" => ("Long", "Count properties in a JSON object or elements in an array."),
        "jsontype" => ("String", "Return the JSON type of a parsed value."),
        "tab" => ("Integer", "The selected TabControl page index."),
        "tabs" => ("Integer", "The number of pages in a TabControl."),
        "tabcaption" => ("String", "The selected page's caption."),
        "rows" | "cols" => ("Long", "The DataGrid's row or column count."),
        "textmatrix" => ("String", "The contents of a DataGrid cell."),
        "picture" => ("Picture", "The picture loaded in this control."),
        "font.name" => ("String", "Font family name."),
        "font.size" => ("Single", "Font size in points."),
        "font.bold" | "font.italic" | "font.underline" => ("Boolean", "Font style setting."),
        "tabindex" | "selstart" | "sellength" | "multiselect" | "min" | "max"
        | "smallchange" | "largechange" | "fixedrows" | "fixedcols" | "row" | "col"
        | "toprow" | "leftcol" | "shape" | "fillstyle" | "orientation" | "maxlength"
        | "selcount" => ("Long", "Numeric control setting or state; see the control reference for valid ranges."),
        "tabstop" | "locked" | "editable" | "multiline" | "autosize" | "stretch" | "diagonal" => {
            ("Boolean", "Gets or sets this control setting.")
        }
        "style" | "scrollbars" | "mousepointer" => {
            ("Integer", "Gets or sets the control setting; see the control reference for valid values.")
        }
        "tooltiptext" | "fontname" | "fontsize" => ("String", "Gets or sets this control's text setting."),
        "forecolor" | "backcolor" => ("Long", "A VB color value, including RGB(...) and vb color constants."),
        "container" => ("Object", "The Frame or PictureBox containing this control, or the form."),
        "mouseicon" => ("Picture", "The custom mouse icon shown when MousePointer is vbCustom."),
        "font" => ("Font", "The control's font object; use Font.Name, Font.Size, Font.Bold, etc."),
        "fontbold" | "fontitalic" | "fontunderline" | "fontstrikethru" => {
            ("Boolean", "Font style setting (legacy flat-name alias).")
        }
        "list" | "selected" | "colwidth" | "rowheight" => {
            ("Variant", "Indexed member; see the control reference for index arguments and behavior.")
        }
        "currentx" | "currenty" => ("Single", "Current drawing position in the PictureBox."),
        "point" => ("Long", "Point(x, y) returns the PSet colour at a PictureBox pixel, or -1 if unset/outside."),
        _ => return Some(Documentation {
            signature: format!("{} As Variant", title_member(key)),
            detail: "Control member. See docs/controls.md for kind-specific behavior and value constraints.".into(),
        }),
    };
    Some(Documentation {
        signature: format!("{} As {}", title_member(key), ty),
        detail: detail.into(),
    })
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
    "Environ",
    "EOF",
    "Loc",
    "LOF",
    "FreeFile",
    "Dir",
    "FileLen",
    "FileDateTime",
    "CurDir",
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
    "JsonParse",
    "JsonStringify",
    "JsonGet",
    "JsonAt",
    "JsonHas",
    "JsonKeys",
    "JsonLength",
    "JsonType",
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

        let found = at_cursor(&lines("  jsonp"), (0, 7), Vec::new()).unwrap();
        assert!(found.items.iter().any(|item| item.label == "JsonParse"));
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

    #[test]
    fn member_completion_uses_the_named_control_kind_and_has_docs() {
        let source = lines("Text1.Sel");
        let controls = vec![("Text1".into(), "TextBox".into())];
        let found = members_at_cursor(&source, (0, 9), &controls).unwrap();
        assert!(found.items.iter().any(|item| item.label == "SelStart"));
        assert!(found.items.iter().any(|item| item.label == "SelText"));
        assert!(found.items.iter().all(|item| item.kind == Kind::Property));
        let doc = member_documentation("SelStart").unwrap();
        assert!(doc.signature.contains("Long"));
        assert!(!doc.detail.is_empty());

        let list = members_at_cursor(
            &lines("List1."),
            (0, 6),
            &[("List1".into(), "ListBox".into())],
        )
        .unwrap();
        assert!(list.items.iter().any(|item| item.label == "AddItem"));

        let screen = members_at_cursor(&lines("Screen.Tw"), (0, 9), &[]).unwrap();
        assert!(screen
            .items
            .iter()
            .any(|item| item.label == "TwipsPerPixelX"));
        let app = members_at_cursor(&lines("App.Rev"), (0, 7), &[]).unwrap();
        assert!(app.items.iter().any(|item| item.label == "Revision"));
        assert!(member_documentation("Environ").is_some());
    }

    #[test]
    fn call_hints_track_arguments_and_resolve_control_methods() {
        let basic =
            call_hint_at_cursor(&lines("MsgBox(\"hello\", vbOKCancel)"), (0, 22), &[]).unwrap();
        assert!(basic.label.starts_with("MsgBox(prompt"));
        assert_eq!(basic.active_parameter, 1);

        let method = call_hint_at_cursor(
            &lines("List1.AddItem(\"apple\", 2)"),
            (0, 24),
            &[("List1".into(), "ListBox".into())],
        )
        .unwrap();
        assert!(method.label.starts_with("AddItem(item"));
        assert_eq!(method.active_parameter, 1);
    }
}
