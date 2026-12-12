//! The showcase sample project: a multi-form program that uses every
//! control the toolbox offers. It is built here from code, written with
//! the real `Workspace::save_all`, and kept in `examples/showcase/`; a test
//! checks the checked-in files still match, so the sample can't rot.
//!
//! Regenerate it with:
//!
//! ```text
//! OXBASIC_WRITE_SHOWCASE=1 cargo test -p oxbasic_ide showcase
//! ```

use super::workspace::{to_lines, Doc, DocKind, Workspace};
use oxbasic_ui::{ControlKind, ControlSpec, FormSpec, Rect};

fn control(name: &str, kind: ControlKind, rect: (f32, f32, f32, f32)) -> ControlSpec {
    ControlSpec::new(name, kind, Rect::new(rect.0, rect.1, rect.2, rect.3))
}

fn captioned(
    name: &str,
    kind: ControlKind,
    caption: &str,
    rect: (f32, f32, f32, f32),
) -> ControlSpec {
    let mut c = control(name, kind, rect);
    c.caption = caption.into();
    c
}

fn items(name: &str, kind: ControlKind, rect: (f32, f32, f32, f32), list: &[&str]) -> ControlSpec {
    let mut c = control(name, kind, rect);
    c.items = list.iter().map(|s| s.to_string()).collect();
    if kind.has_text() {
        c.text = Some(String::new());
    }
    c
}

/// Form1: one of each control, and the code that drives them.
fn main_form() -> FormSpec {
    use ControlKind::*;
    let mut f = FormSpec::new("Form1", "OxidizedBASIC Control Showcase", 620.0, 480.0);

    // -- left column: text -------------------------------------------------
    let mut title = captioned(
        "lblTitle",
        Label,
        "Control Showcase",
        (16.0, 12.0, 300.0, 26.0),
    );
    title.font.bold = true;
    title.font.size = 14.0;
    title.fore_color = Some(0x0A3D91);
    f.control(title);
    f.control(captioned(
        "lblName",
        Label,
        "Your name:",
        (16.0, 52.0, 80.0, 20.0),
    ));
    let mut name = control("txtName", TextBox, (100.0, 48.0, 190.0, 24.0));
    name.text = Some(String::new());
    f.control(name);
    f.control(captioned(
        "cmdGreet",
        CommandButton,
        "Greet",
        (300.0, 46.0, 90.0, 28.0),
    ));
    let mut greeting = captioned(
        "lblGreeting",
        Label,
        "Type a name and press Greet.",
        (16.0, 84.0, 374.0, 22.0),
    );
    greeting.color = Some(0xFFF6D6);
    f.control(greeting);

    // -- options: CheckBox and OptionButtons in a Frame ---------------------
    f.control(captioned(
        "fraStyle",
        Frame,
        "Greeting style",
        (16.0, 118.0, 180.0, 118.0),
    ));
    f.control(captioned(
        "chkShout",
        CheckBox,
        "Shout it",
        (28.0, 142.0, 150.0, 22.0),
    ));
    let mut formal = captioned(
        "optFormal",
        OptionButton,
        "Formal",
        (28.0, 170.0, 150.0, 22.0),
    );
    formal.value = 1;
    f.control(formal);
    f.control(captioned(
        "optCasual",
        OptionButton,
        "Casual",
        (28.0, 196.0, 150.0, 22.0),
    ));

    // -- lists --------------------------------------------------------------
    f.control(captioned(
        "lblColour",
        Label,
        "Colour:",
        (212.0, 124.0, 60.0, 20.0),
    ));
    f.control(items(
        "cboColour",
        ComboBox,
        (212.0, 146.0, 178.0, 24.0),
        &["Red", "Green", "Blue", "Gold"],
    ));
    f.control(captioned(
        "lblFruit",
        Label,
        "Fruit basket:",
        (16.0, 248.0, 100.0, 20.0),
    ));
    f.control(items(
        "lstFruit",
        ListBox,
        (16.0, 270.0, 180.0, 110.0),
        &["Apple", "Banana", "Cherry"],
    ));
    f.control(captioned(
        "cmdAdd",
        CommandButton,
        "Add fruit",
        (212.0, 270.0, 100.0, 28.0),
    ));
    f.control(captioned(
        "cmdRemove",
        CommandButton,
        "Remove",
        (320.0, 270.0, 70.0, 28.0),
    ));
    f.control(captioned(
        "cmdClear",
        CommandButton,
        "Clear list",
        (212.0, 306.0, 178.0, 28.0),
    ));

    // -- a control array: three buttons, one handler ------------------------
    f.control(captioned(
        "lblPick",
        Label,
        "Control array:",
        (410.0, 52.0, 120.0, 20.0),
    ));
    for i in 0..3 {
        let mut b = captioned(
            "cmdSwatch",
            CommandButton,
            &format!("Swatch {}", i + 1),
            (410.0 + 68.0 * i as f32, 76.0, 64.0, 28.0),
        );
        b.index = Some(i);
        f.control(b);
    }
    let mut swatch = control("picSwatch", PictureBox, (410.0, 118.0, 196.0, 118.0));
    swatch.color = Some(0xFFFFFF);
    f.control(swatch);

    // -- clock and status ---------------------------------------------------
    f.control(captioned(
        "lblClock",
        Label,
        "Clock:",
        (410.0, 248.0, 196.0, 22.0),
    ));
    f.control(captioned(
        "cmdClock",
        CommandButton,
        "Start / stop clock",
        (410.0, 274.0, 196.0, 28.0),
    ));
    let mut tick = control("tmrClock", Timer, (0.0, 0.0, 0.0, 0.0));
    tick.interval_ms = 1000;
    tick.enabled = false;
    tick.visible = false;
    f.control(tick);
    f.control(captioned(
        "cmdAbout",
        CommandButton,
        "About…",
        (410.0, 310.0, 96.0, 28.0),
    ));
    f.control(captioned(
        "cmdQuit",
        CommandButton,
        "Quit",
        (510.0, 310.0, 96.0, 28.0),
    ));
    let mut status = captioned("lblStatus", Label, "Ready", (16.0, 400.0, 590.0, 22.0));
    status.fore_color = Some(0x555555);
    f.control(status);
    // the drawing, file browser, tabs, graphics and lists forms each have
    // their own form, opened from here
    f.control(captioned(
        "cmdDrawing",
        CommandButton,
        "Drawing…",
        (16.0, 430.0, 140.0, 30.0),
    ));
    f.control(captioned(
        "cmdFiles",
        CommandButton,
        "Files…",
        (170.0, 430.0, 140.0, 30.0),
    ));
    f.control(captioned(
        "cmdTabs",
        CommandButton,
        "Tabs…",
        (324.0, 430.0, 140.0, 30.0),
    ));
    f.control(captioned(
        "cmdGraphics",
        CommandButton,
        "Graphics…",
        (410.0, 346.0, 96.0, 28.0),
    ));
    f.control(captioned(
        "cmdLists",
        CommandButton,
        "Lists…",
        (510.0, 346.0, 96.0, 28.0),
    ));
    // the menu bar: the application menu (About, a separator, Quit) and File
    // (Drawing, Files, Tabs). Help is not used.
    use oxbasic_ui::menu::MenuItem;
    let mut about = MenuItem::new("mnuAbout", "&About…", None);
    about.app_menu = true;
    f.menus.push(about);
    f.menus.push(MenuItem::new("mnuSep", "-", None));
    let mut quit = MenuItem::new("mnuQuit", "&Quit", None);
    quit.shortcut = "Ctrl+Q".into();
    quit.app_menu = true;
    f.menus.push(quit);
    let mut file = MenuItem::new("mnuFile", "&File", None);
    file.shortcut = String::new();
    f.menus.push(file);
    let mut drawing = MenuItem::new("mnuDrawing", "&Drawing…", Some(3));
    drawing.shortcut = "Ctrl+D".into();
    f.menus.push(drawing);
    let mut files = MenuItem::new("mnuFiles", "&Files…", Some(3));
    files.shortcut = "Ctrl+F".into();
    f.menus.push(files);
    let mut tabs_item = MenuItem::new("mnuTabs", "&Tabs…", Some(3));
    tabs_item.shortcut = "Ctrl+T".into();
    f.menus.push(tabs_item);
    let mut graphics = MenuItem::new("mnuGraphics", "&Graphics…", Some(3));
    graphics.shortcut = "Ctrl+G".into();
    f.menus.push(graphics);
    let mut lists = MenuItem::new("mnuLists", "&Lists…", Some(3));
    lists.shortcut = "Ctrl+L".into();
    f.menus.push(lists);
    f
}

/// frmDrawing: two scrollbars that set a shape's and a line's size, with a
/// readout that follows the thumbs. Opened from Form1's "Drawing…" button.
fn drawing_form() -> FormSpec {
    use ControlKind::*;
    let mut f = FormSpec::new("frmDrawing", "Scrollbars and Shape", 520.0, 360.0);
    f.control(captioned(
        "lblReadout",
        Label,
        "Drag a scrollbar.",
        (20.0, 16.0, 480.0, 22.0),
    ));
    // the horizontal bar sets the shape's width; the vertical one its height
    f.control(captioned(
        "lblWidth",
        Label,
        "Width",
        (20.0, 52.0, 120.0, 20.0),
    ));
    let mut across = control("hsbWidth", HScrollBar, (20.0, 74.0, 320.0, 17.0));
    across.scroll_min = 20;
    across.scroll_max = 300;
    across.value = 100;
    across.large_change = 20;
    f.control(across);
    f.control(captioned(
        "lblHeight",
        Label,
        "Height",
        (20.0, 104.0, 120.0, 20.0),
    ));
    let mut down = control("vsbHeight", VScrollBar, (20.0, 126.0, 17.0, 150.0));
    down.scroll_min = 20;
    down.scroll_max = 150;
    down.value = 60;
    down.large_change = 10;
    f.control(down);
    // the shape and the line sit to the right, clear of the scrollbars
    let mut box_shape = control("shpBox", Shape, (200.0, 126.0, 100.0, 60.0));
    box_shape.fore_color = Some(0x0A3D91);
    f.control(box_shape);
    let mut ruler = control("lneRule", Line, (200.0, 240.0, 240.0, 40.0));
    ruler.fore_color = Some(0x555555);
    f.control(ruler);
    // a Slider sets the shape's width (the same as the width bar), and a
    // ProgressBar shows that width across its range; the program fills it
    f.control(captioned(
        "lblSlider",
        Label,
        "Slider sets the width:",
        (20.0, 300.0, 200.0, 20.0),
    ));
    let mut slider = control("sldWidth", Slider, (20.0, 322.0, 200.0, 30.0));
    slider.scroll_min = 20;
    slider.scroll_max = 300;
    slider.value = 100;
    f.control(slider);
    let mut progress = control("prgWidth", ProgressBar, (240.0, 330.0, 240.0, 16.0));
    progress.scroll_min = 20;
    progress.scroll_max = 300;
    progress.value = 100;
    f.control(progress);
    f
}

/// frmFiles: the file browser (volumes, folders, files) and the path of the
/// frmTabs: a TabControl with three pages, each holding its own controls: the
/// General page has a name box, the Options page check boxes and option
/// buttons, the Advanced page a range slider and a progress bar. Opened from
/// Form1's "Tabs…" button; the Next and Back buttons also move the pages.
fn tabs_form() -> FormSpec {
    use ControlKind::*;
    let mut f = FormSpec::new("frmTabs", "Tabs", 520.0, 360.0);
    let mut tabs = control("tabSettings", TabControl, (16.0, 16.0, 488.0, 260.0));
    tabs.tabs = vec!["General".into(), "Options".into(), "Advanced".into()];
    f.control(tabs);
    let tab = f.controls.len() - 1;

    // page 0, General
    f.control(captioned(
        "lblName",
        Label,
        "Your name:",
        (36.0, 56.0, 100.0, 20.0),
    ));
    let mut name = control("txtName", TextBox, (36.0, 80.0, 240.0, 24.0));
    name.text = Some(String::new());
    f.control(name);
    f.control(captioned(
        "lblPage",
        Label,
        "Page 1 of 3",
        (36.0, 120.0, 240.0, 20.0),
    ));

    // page 1, Options
    let mut shout = captioned("chkShout", CheckBox, "Shout it", (36.0, 56.0, 180.0, 22.0));
    shout.page = 1;
    f.control(shout);
    let mut formal = captioned(
        "optFormal",
        OptionButton,
        "Formal",
        (36.0, 88.0, 180.0, 22.0),
    );
    formal.page = 1;
    formal.value = 1;
    f.control(formal);
    let mut casual = captioned(
        "optCasual",
        OptionButton,
        "Casual",
        (36.0, 114.0, 180.0, 22.0),
    );
    casual.page = 1;
    f.control(casual);

    // page 2, Advanced
    f.control(captioned(
        "lblLevel",
        Label,
        "Level:",
        (36.0, 56.0, 120.0, 20.0),
    ));
    let last = f.controls.len() - 1;
    f.controls[last].page = 2;
    let mut level = control("sldLevel", Slider, (36.0, 80.0, 240.0, 30.0));
    level.scroll_min = 0;
    level.scroll_max = 10;
    level.value = 3;
    level.page = 2;
    f.control(level);
    let mut bar = control("prgLevel", ProgressBar, (36.0, 124.0, 240.0, 16.0));
    bar.scroll_min = 0;
    bar.scroll_max = 10;
    bar.value = 3;
    bar.page = 2;
    f.control(bar);

    // the page controls sit inside the TabControl, so its page shows them
    for (i, c) in f.controls.iter_mut().enumerate() {
        if i != tab && c.kind != TabControl && c.container.is_none() {
            c.container = Some("tabSettings".into());
        }
    }

    // the buttons outside the tabs move the pages and show the page's name
    f.control(captioned(
        "cmdBack",
        CommandButton,
        "< Back",
        (16.0, 290.0, 110.0, 28.0),
    ));
    f.control(captioned(
        "cmdNext",
        CommandButton,
        "Next >",
        (136.0, 290.0, 110.0, 28.0),
    ));
    f.control(captioned(
        "cmdClose",
        CommandButton,
        "Close",
        (392.0, 290.0, 112.0, 28.0),
    ));
    let mut status = captioned(
        "lblStatus",
        Label,
        "Use Next and Back, or click a tab.",
        (16.0, 326.0, 488.0, 20.0),
    );
    status.fore_color = Some(0x555555);
    f.control(status);
    f
}

/// frmCanvas: the drawing surfaces, in three tab pages — the pen and fill
/// settings with the shapes they draw (and `Print` text), the `ScaleMode`
/// coordinates, and drawing on the form itself, a Frame and an Image.
/// Opened from Form1's "Graphics…" button.
fn canvas_form() -> FormSpec {
    use ControlKind::*;
    let mut f = FormSpec::new("frmCanvas", "Graphics", 520.0, 440.0);
    let mut tabs = control("tabDraw", TabControl, (16.0, 16.0, 488.0, 340.0));
    tabs.tabs = vec!["Pen & Fill".into(), "Scale".into(), "Surfaces".into()];
    f.control(tabs);
    let tab = f.controls.len() - 1;

    // page 0, Pen & Fill: the samples on the left, the settings on the right
    f.control(captioned(
        "lblPenHelp",
        Label,
        "Set the pen and the fill, then draw the samples.",
        (36.0, 56.0, 440.0, 20.0),
    ));
    let mut art = control("picArt", PictureBox, (36.0, 84.0, 300.0, 240.0));
    art.color = Some(0xFFFFFF);
    f.control(art);
    f.control(captioned(
        "lblPenWidth",
        Label,
        "DrawWidth",
        (348.0, 84.0, 140.0, 18.0),
    ));
    let mut pen = control("hsbPenWidth", HScrollBar, (348.0, 104.0, 140.0, 17.0));
    pen.scroll_min = 1;
    pen.scroll_max = 10;
    pen.value = 3;
    f.control(pen);
    f.control(captioned(
        "lblPenStyle",
        Label,
        "DrawStyle",
        (348.0, 130.0, 140.0, 18.0),
    ));
    f.control(items(
        "cboStyle",
        ComboBox,
        (348.0, 150.0, 140.0, 22.0),
        &[
            "Solid",
            "Dash",
            "Dot",
            "Dash-Dot",
            "Dash-Dot-Dot",
            "Invisible",
            "Inside solid",
        ],
    ));
    f.control(captioned(
        "lblPenFill",
        Label,
        "FillStyle",
        (348.0, 178.0, 140.0, 18.0),
    ));
    f.control(items(
        "cboFill",
        ComboBox,
        (348.0, 198.0, 140.0, 22.0),
        &[
            "Solid",
            "Transparent",
            "Horizontal",
            "Vertical",
            "Upward",
            "Downward",
            "Cross",
            "Diagonal cross",
        ],
    ));
    f.control(captioned(
        "lblPenColour",
        Label,
        "FillColor",
        (348.0, 226.0, 140.0, 18.0),
    ));
    f.control(items(
        "cboFillCol",
        ComboBox,
        (348.0, 246.0, 140.0, 22.0),
        &["White", "Red", "Green", "Blue", "Yellow"],
    ));
    f.control(captioned(
        "cmdSample",
        CommandButton,
        "Draw samples",
        (348.0, 278.0, 140.0, 26.0),
    ));
    f.control(captioned(
        "cmdPenText",
        CommandButton,
        "Print text",
        (348.0, 310.0, 140.0, 26.0),
    ));

    // page 1, Scale: the same coordinates in whichever units
    let mut help = captioned(
        "lblScaleHelp",
        Label,
        "The same coordinates in every ScaleMode.",
        (36.0, 56.0, 440.0, 20.0),
    );
    help.page = 1;
    f.control(help);
    let mut scale_combo = items(
        "cboScale",
        ComboBox,
        (36.0, 82.0, 160.0, 22.0),
        &[
            "Twips",
            "Points",
            "Pixels",
            "Characters",
            "Millimeters",
            "Centimeters",
            "Inches",
        ],
    );
    scale_combo.page = 1;
    f.control(scale_combo);
    let mut draw = captioned(
        "cmdScaleDraw",
        CommandButton,
        "Draw",
        (210.0, 80.0, 90.0, 24.0),
    );
    draw.page = 1;
    f.control(draw);
    let mut print_size = captioned(
        "cmdScalePrint",
        CommandButton,
        "Print the size",
        (310.0, 80.0, 120.0, 24.0),
    );
    print_size.page = 1;
    f.control(print_size);
    let mut pad = control("picScale", PictureBox, (36.0, 116.0, 440.0, 196.0));
    pad.color = Some(0xFFFFFF);
    pad.page = 1;
    f.control(pad);
    let mut out = captioned("lblScaleOut", Label, "", (36.0, 320.0, 440.0, 20.0));
    out.page = 1;
    f.control(out);

    // page 2, Surfaces: the form itself, a Frame and an Image
    let mut help = captioned(
        "lblSurfHelp",
        Label,
        "Line, Circle, Print and Cls on the form, a Frame and an Image.",
        (36.0, 56.0, 440.0, 20.0),
    );
    help.page = 2;
    f.control(help);
    let mut frame = captioned("fraPad", Frame, "A Frame", (36.0, 84.0, 210.0, 170.0));
    frame.page = 2;
    f.control(frame);
    let mut image = control("imgPad", Image, (262.0, 84.0, 210.0, 170.0));
    image.picture = "logo.png".into();
    image.page = 2;
    f.control(image);
    for (name, caption, x) in [
        ("cmdFormDraw", "Draw on form", 36.0),
        ("cmdFrameDraw", "Draw on Frame", 186.0),
        ("cmdImageDraw", "Draw on Image", 336.0),
    ] {
        let mut b = captioned(name, CommandButton, caption, (x, 262.0, 140.0, 26.0));
        b.page = 2;
        f.control(b);
    }
    let mut clear = captioned(
        "cmdSurfClear",
        CommandButton,
        "Clear all three",
        (36.0, 294.0, 140.0, 26.0),
    );
    clear.page = 2;
    f.control(clear);

    // the page controls sit inside the TabControl, so its page shows them
    for (i, c) in f.controls.iter_mut().enumerate() {
        if i != tab && c.kind != TabControl && c.container.is_none() {
            c.container = Some("tabDraw".into());
        }
    }

    // outside the tabs: a status line, the Close button, and the strip the
    // "Draw on form" demo draws in
    let mut status = captioned(
        "lblCanvasStatus",
        Label,
        "Ready",
        (16.0, 366.0, 360.0, 20.0),
    );
    status.fore_color = Some(0x555555);
    f.control(status);
    f.control(captioned(
        "cmdClose",
        CommandButton,
        "Close",
        (392.0, 378.0, 112.0, 28.0),
    ));
    f
}

/// frmLists: the ListBox extras — `Sorted`, `ItemData`, `TopIndex` and
/// `Columns`. Opened from Form1's "Lists…" button.
fn lists_form() -> FormSpec {
    use ControlKind::*;
    let mut f = FormSpec::new("frmLists", "Lists", 520.0, 360.0);
    f.control(captioned(
        "lblSortHelp",
        Label,
        "Sorted: each fruit lands in order (case-insensitive).",
        (16.0, 14.0, 300.0, 32.0),
    ));
    let mut sorted = items(
        "lstSorted",
        ListBox,
        (16.0, 48.0, 180.0, 140.0),
        &["Cherry", "Apple", "Banana"],
    );
    sorted.sorted = true;
    f.control(sorted);
    f.control(captioned(
        "cmdSortAdd",
        CommandButton,
        "Add fruit",
        (210.0, 48.0, 104.0, 26.0),
    ));
    f.control(captioned(
        "cmdSortFlip",
        CommandButton,
        "Sort on / off",
        (210.0, 82.0, 104.0, 26.0),
    ));
    f.control(captioned(
        "lblDataHelp",
        Label,
        "ItemData: a Long beside each row (its price).",
        (330.0, 14.0, 174.0, 32.0),
    ));
    f.control(items(
        "lstData",
        ListBox,
        (330.0, 48.0, 174.0, 120.0),
        &["Apple", "Bread", "Cheese", "Dates", "Eggplant"],
    ));
    f.control(captioned(
        "cmdTagRows",
        CommandButton,
        "Tag rows",
        (330.0, 176.0, 80.0, 24.0),
    ));
    f.control(captioned(
        "cmdScroll",
        CommandButton,
        "TopIndex +3",
        (424.0, 176.0, 80.0, 24.0),
    ));
    f.control(captioned(
        "lblColsHelp",
        Label,
        "Columns: the rows flow down, then across; TopIndex scrolls them.",
        (16.0, 204.0, 488.0, 32.0),
    ));
    let mut cols = items(
        "lstCols",
        ListBox,
        (16.0, 238.0, 488.0, 84.0),
        &[
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ],
    );
    cols.columns = 2;
    f.control(cols);
    let mut status = captioned("lblListsStatus", Label, "Ready", (16.0, 330.0, 488.0, 20.0));
    status.fore_color = Some(0x555555);
    f.control(status);
    f
}

/// file picked. Opened from Form1's "Files…" button.
fn files_form() -> FormSpec {
    use ControlKind::*;
    let mut f = FormSpec::new("frmFiles", "Browse Files", 620.0, 360.0);
    f.control(captioned(
        "lblVolumes",
        Label,
        "Volumes",
        (20.0, 16.0, 160.0, 20.0),
    ));
    f.control(control(
        "volVolume",
        VolumeListBox,
        (20.0, 40.0, 160.0, 200.0),
    ));
    f.control(captioned(
        "lblFolders",
        Label,
        "Folders",
        (200.0, 16.0, 160.0, 20.0),
    ));
    let mut folders = control("dirFolder", DirListBox, (200.0, 40.0, 160.0, 200.0));
    folders.path = "/Volumes".into();
    f.control(folders);
    f.control(captioned(
        "lblFiles",
        Label,
        "Files (*.bas;*.oxproj)",
        (380.0, 16.0, 220.0, 20.0),
    ));
    let mut files = control("filFile", FileListBox, (380.0, 40.0, 220.0, 200.0));
    files.pattern = "*.bas;*.oxproj".into();
    f.control(files);
    f.control(captioned(
        "lblChosen",
        Label,
        "Pick a file to see its full path.",
        (20.0, 270.0, 580.0, 22.0),
    ));
    f
}

/// frmAbout: opened from Form1, with its own labels and buttons.
fn about_form() -> FormSpec {
    use ControlKind::*;
    let mut f = FormSpec::new("frmAbout", "About the Showcase", 460.0, 350.0);
    let mut head = captioned("lblHead", Label, "OxidizedBASIC", (20.0, 16.0, 420.0, 28.0));
    head.font.bold = true;
    head.font.size = 16.0;
    f.control(head);
    f.control(captioned(
        "lblVersion",
        Label,
        "(set by Form1)",
        (20.0, 56.0, 420.0, 22.0),
    ));
    let mut note = captioned("lblNote", Label, "", (20.0, 84.0, 420.0, 22.0));
    note.fore_color = Some(0x0A3D91);
    f.control(note);
    f.control(captioned(
        "lblScreen",
        Label,
        "",
        (20.0, 112.0, 420.0, 22.0),
    ));
    f.control(captioned(
        "lblApp",
        Label,
        "",
        (20.0, 140.0, 420.0, 22.0),
    ));
    f.control(captioned(
        "lblEnvironment",
        Label,
        "",
        (20.0, 168.0, 420.0, 22.0),
    ));
    f.control(captioned(
        "lblClock",
        Label,
        "",
        (20.0, 196.0, 420.0, 22.0),
    ));
    f.control(captioned(
        "lblNow",
        Label,
        "",
        (20.0, 224.0, 420.0, 22.0),
    ));
    f.control(captioned(
        "cmdHide",
        CommandButton,
        "Hide",
        (20.0, 290.0, 100.0, 30.0),
    ));
    f.control(captioned(
        "cmdClose",
        CommandButton,
        "Close",
        (340.0, 290.0, 100.0, 30.0),
    ));
    f
}

/// The showcase as a workspace: two forms and a module, with the code in
/// `examples/showcase/*.bas`.
pub fn showcase(code: impl Fn(&str) -> String) -> Workspace {
    let mut forms = [
        ("Form1", main_form()),
        ("frmAbout", about_form()),
        ("frmDrawing", drawing_form()),
        ("frmFiles", files_form()),
        ("frmTabs", tabs_form()),
        ("frmCanvas", canvas_form()),
        ("frmLists", lists_form()),
    ];
    let mut docs = Vec::new();
    for (name, form) in forms.iter_mut() {
        docs.push(Doc::saved(
            DocKind::Form,
            name,
            None,
            None,
            form.clone(),
            to_lines(&code(name)),
        ));
    }
    docs.push(Doc::saved(
        DocKind::Module,
        "Module1",
        None,
        None,
        FormSpec::new("Module1", "Module1", 0.0, 0.0),
        to_lines(&code("Module1")),
    ));
    let mut w = Workspace::new_project();
    w.name = "showcase".into();
    w.startup = "Form1".into();
    w.docs = docs;
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::ide::program::combine;

    use std::path::PathBuf;

    /// `examples/showcase/` in the repository.
    fn dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/showcase")
    }

    /// The code the sample ships with (`<name>.bas`).
    fn shipped_code(name: &str) -> String {
        std::fs::read_to_string(dir().join(format!("{}.bas", name)))
            .unwrap_or_else(|e| panic!("examples/showcase/{}.bas: {}", name, e))
    }

    /// Write the sample (layouts, project file) next to its code when
    /// `OXBASIC_WRITE_SHOWCASE=1`; the `.bas` files are written by hand.
    #[test]
    fn regenerate_when_asked() {
        if std::env::var("OXBASIC_WRITE_SHOWCASE").ok().as_deref() != Some("1") {
            return;
        }
        let mut w = showcase(shipped_code);
        w.save_all(&dir().join("showcase.oxproj")).unwrap();
    }

    #[test]
    fn the_checked_in_project_opens_and_matches_the_generator() {
        let file = dir().join("showcase.oxproj");
        let opened = Workspace::open(&file).expect("examples/showcase/showcase.oxproj opens");
        let built = showcase(shipped_code);
        assert_eq!(opened.name, "showcase");
        assert_eq!(opened.startup, "Form1");
        let names =
            |w: &Workspace| -> Vec<String> { w.docs.iter().map(|d| d.name.clone()).collect() };
        assert_eq!(names(&opened), names(&built));
        for (a, b) in opened.docs.iter().zip(&built.docs) {
            assert_eq!(a.lines, b.lines, "{}'s code", a.name);
            assert_eq!(
                a.form.to_oxform(),
                b.form.to_oxform(),
                "{}'s layout",
                a.name
            );
        }
    }

    #[test]
    fn it_uses_every_kind_of_control() {
        let w = showcase(shipped_code);
        let mut kinds: Vec<ControlKind> = w
            .docs
            .iter()
            .flat_map(|d| d.form.controls.iter().map(|c| c.kind))
            .collect();
        kinds.sort_by_key(|k| k.basic_name());
        kinds.dedup();
        let want = [
            ControlKind::CommandButton,
            ControlKind::Label,
            ControlKind::TextBox,
            ControlKind::Frame,
            ControlKind::ListBox,
            ControlKind::ComboBox,
            ControlKind::PictureBox,
            ControlKind::Image,
            ControlKind::Timer,
            ControlKind::CheckBox,
            ControlKind::OptionButton,
            ControlKind::HScrollBar,
            ControlKind::VScrollBar,
            ControlKind::Shape,
            ControlKind::Line,
            ControlKind::VolumeListBox,
            ControlKind::DirListBox,
            ControlKind::FileListBox,
        ];
        for k in want {
            assert!(kinds.contains(&k), "the showcase has no {:?}", k);
        }
    }

    #[test]
    fn its_controls_have_distinct_names_and_array_indexes() {
        let w = showcase(shipped_code);
        for d in w.docs.iter().filter(|d| d.kind == DocKind::Form) {
            let mut seen: Vec<(String, Option<i32>)> = Vec::new();
            for c in &d.form.controls {
                let key = (c.name.to_ascii_lowercase(), c.index);
                assert!(!seen.contains(&key), "{}: duplicate {:?}", d.name, key);
                seen.push(key);
            }
            // nothing sits outside the form
            for c in d
                .form
                .controls
                .iter()
                .filter(|c| c.kind != ControlKind::Timer)
            {
                assert!(
                    c.rect.left + c.rect.width <= d.form.width
                        && c.rect.top + c.rect.height <= d.form.height,
                    "{}.{} is outside the form",
                    d.name,
                    c.name
                );
            }
        }
    }

    #[test]
    fn the_combined_program_parses() {
        let w = showcase(shipped_code);
        let program = combine(&w.docs);
        oxbasic_parser::parse(&program.source)
            .unwrap_or_else(|e| panic!("the showcase's code doesn't parse: {}", e));
    }
}
