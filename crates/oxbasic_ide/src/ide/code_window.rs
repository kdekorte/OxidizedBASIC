//! The code window: the module's source in its own OS window, opened on
//! request (View Code, double-clicking a control in the designer). Like
//! VB's code window, its header holds two select boxes — the object list
//! (`(General)`, `Form`, then every control) and, beside it, the events
//! that object raises. Picking an event jumps to its handler, inserting a
//! `Private Sub <Object>_<Event>()` placeholder when it doesn't exist yet;
//! both lists follow the caret as you move through the code.
//!
//! The editor state (lines, caret, breakpoints) stays on the [`Ide`], so
//! the designer, the debugger and Save Code all see the same source; the
//! [`CodeWindow`] view only renders it.

use super::*;

/// The root view of the code window: a thin view over the IDE's state.
pub struct CodeWindow {
    pub(super) ide: Entity<Ide>,
    _observe: Subscription,
}

impl CodeWindow {
    pub(super) fn new(ide: Entity<Ide>, cx: &mut Context<Self>) -> CodeWindow {
        // Re-render whenever the IDE changes (edits, renames, debugger).
        let observe = cx.observe(&ide, |_, _, cx| cx.notify());
        CodeWindow {
            ide,
            _observe: observe,
        }
    }
}

impl Render for CodeWindow {
    fn render(&mut self, win: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.ide.read(cx).code_window_title();
        win.set_window_title(&title);
        self.ide
            .update(cx, |ide, cx| ide.render_code_window(win, cx))
    }
}

/// Code-window navigation: the object / event lists and the jump to (or
/// creation of) an event handler.
impl Ide {
    /// The object list: `(General)`, `Form`, then every control by name.
    pub(super) fn code_objects(&self) -> Vec<String> {
        let mut objects = vec![GENERAL.to_string(), "Form".to_string()];
        // a control array is one object, whatever its number of elements
        for c in &self.form.controls {
            if !objects.iter().any(|o| o.eq_ignore_ascii_case(&c.name)) {
                objects.push(c.name.clone());
            }
        }
        objects
    }

    /// Whether `object` names a control array (its controls have an Index).
    pub(super) fn is_control_array(&self, object: &str) -> bool {
        self.form
            .controls
            .iter()
            .any(|c| c.name.eq_ignore_ascii_case(object) && c.index.is_some())
    }

    /// The control kind behind an object list entry (`Form` for the form).
    pub(super) fn object_kind(&self, object: &str) -> Option<&'static str> {
        if object.eq_ignore_ascii_case("Form") {
            return Some("Form");
        }
        self.form
            .controls
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(object))
            .map(|c| c.kind.basic_name())
    }

    /// Split a handler name into an object list entry and its event, when
    /// the name is one: `Command1_Click` -> (`Command1`, `Click`).
    pub(super) fn split_handler(&self, proc_name: &str) -> Option<(String, &'static str)> {
        for object in self.code_objects().into_iter().skip(1) {
            let n = object.len();
            if proc_name.len() > n + 1
                && proc_name.is_char_boundary(n)
                && proc_name[..n].eq_ignore_ascii_case(&object)
                && proc_name.as_bytes()[n] == b'_'
            {
                let kind = self.object_kind(&object)?;
                let event = &proc_name[n + 1..];
                if let Some((e, _)) = event_signatures(kind)
                    .iter()
                    .find(|(e, _)| e.eq_ignore_ascii_case(event))
                {
                    return Some((object, *e));
                }
            }
        }
        None
    }

    /// What the two select boxes show for the caret's position: the object
    /// and the event (or procedure name) of the block the caret is in.
    pub(super) fn code_selection(&self) -> (String, String) {
        let procs = code_model::find_procedures(&self.lines);
        let (object, proc_label) = match code_model::proc_at(&procs, self.cursor.0) {
            Some(p) => match self.split_handler(&p.name) {
                Some((object, event)) => (object, event.to_string()),
                None => (GENERAL.to_string(), p.name.clone()),
            },
            None => (GENERAL.to_string(), DECLARATIONS.to_string()),
        };
        match &self.code_object {
            // A different object was picked but no event yet.
            Some(picked) if !picked.eq_ignore_ascii_case(&object) => {
                (picked.clone(), String::new())
            }
            _ => (object, proc_label),
        }
    }

    /// The procedure list for `object`: its events with whether code
    /// exists for each, or — for `(General)` — `(Declarations)` and the
    /// module's procedures that aren't event handlers.
    pub(super) fn code_events(&self, object: &str) -> Vec<(String, bool)> {
        let procs = code_model::find_procedures(&self.lines);
        if object == GENERAL {
            let mut items = vec![(DECLARATIONS.to_string(), true)];
            items.extend(
                procs
                    .iter()
                    .filter(|p| self.split_handler(&p.name).is_none())
                    .map(|p| (p.name.clone(), true)),
            );
            return items;
        }
        let Some(kind) = self.object_kind(object) else {
            return vec![];
        };
        event_signatures(kind)
            .iter()
            .map(|(event, _)| {
                let handler = format!("{}_{}", object, event);
                let exists = procs.iter().any(|p| p.name.eq_ignore_ascii_case(&handler));
                (event.to_string(), exists)
            })
            .collect()
    }
}

/// Jumping to handlers.
impl Ide {
    /// Pick an entry in the object list. `(General)` goes to the
    /// declarations; an object with code goes to its first handler, as VB
    /// does; otherwise its default event handler opens (inserting the
    /// placeholder) so the procedure list matches what's on screen.
    pub(super) fn pick_object(&mut self, object: &str) {
        self.code_menu = None;
        if object == GENERAL {
            self.pick_event(GENERAL, DECLARATIONS);
            return;
        }
        let Some(kind) = self.object_kind(object) else {
            return;
        };
        let event = self
            .code_events(object)
            .into_iter()
            .find(|(_, exists)| *exists)
            .map(|(e, _)| e)
            .or_else(|| default_event(kind).map(|e| e.to_string()))
            .unwrap_or_default();
        self.pick_event(object, &event);
    }

    /// Pick `event` of `object` (or a `(General)` procedure): move the
    /// caret to its handler, inserting the placeholder when there is none.
    pub(super) fn pick_event(&mut self, object: &str, event: &str) {
        self.code_menu = None;
        self.code_object = None;
        self.reveal_cursor = true;
        // a jump to a handler is to one place
        self.extra.clear();
        if object == GENERAL {
            let procs = code_model::find_procedures(&self.lines);
            self.cursor = match procs.iter().find(|p| p.name == event) {
                Some(p) => code_model::body_position(&self.lines, p),
                None => (0, 0),
            };
            return;
        }
        let Some(kind) = self.object_kind(object) else {
            return;
        };
        // Use the object's spelling as the list shows it.
        let object = self
            .code_objects()
            .into_iter()
            .find(|o| o.eq_ignore_ascii_case(object))
            .unwrap_or_else(|| object.to_string());
        let params = event_params(kind, event).unwrap_or("");
        // a control array's handlers are told which element raised them
        let params = match (self.is_control_array(&object), params) {
            (false, p) => p.to_string(),
            (true, "") => "Index As Integer".to_string(),
            (true, p) => format!("Index As Integer, {}", p),
        };
        let handler = format!("{}_{}", object, event);
        let before = self.lines.clone();
        let cursor_before = self.cursor;
        let (row, col, inserted) = code_model::ensure_handler(&mut self.lines, &handler, &params);
        if inserted {
            // the new placeholder undoes as one step
            let after = std::mem::replace(&mut self.lines, before);
            self.cursor = cursor_before;
            self.begin_ide_edit();
            self.lines = after;
        }
        self.anchor = None;
        self.extra.clear();
        self.cursor = (row, col);
        if inserted {
            self.status = format!("added {} placeholder", handler);
        }
    }

    /// Show the code window at `object`'s `event` handler (creating its
    /// placeholder if needed); `None` for `event` uses the object's default
    /// event — what double-clicking a control in the designer does.
    pub(super) fn open_event(&mut self, object: &str, event: Option<&str>, cx: &mut Context<Self>) {
        let Some(kind) = self.object_kind(object) else {
            return;
        };
        let event = event
            .map(|e| e.to_string())
            .or_else(|| default_event(kind).map(|e| e.to_string()))
            .unwrap_or_default();
        self.pick_event(object, &event);
        self.show_code_window(cx);
    }

    /// Open the default event of control `idx`, or of the form (`None`).
    pub(super) fn open_default_event(&mut self, idx: Option<usize>, cx: &mut Context<Self>) {
        self.commit_pending_rename();
        let object = match idx.and_then(|i| self.form.controls.get(i)) {
            Some(c) => c.name.clone(),
            None => "Form".to_string(),
        };
        self.open_event(&object, None, cx);
    }

    pub(super) fn code_window_title(&self) -> String {
        let file = self.workspace.active_doc().file_label();
        format!("{} ({}) — Code", self.form.name, file)
    }
}

/// Opening and focusing the code window.
impl Ide {
    /// Bring up the code window (opening it the first time) with the
    /// editor focused. The window is opened from a deferred callback: GPUI
    /// draws a new window synchronously, and the code window's first draw
    /// reads this `Ide`, which is still mutably borrowed here.
    pub(super) fn show_code_window(&mut self, cx: &mut Context<Self>) {
        self.reveal_cursor = true;
        let ide = cx.entity();
        let existing = self.code_window;
        let focus = self.editor_focus.clone();
        cx.defer(move |cx| {
            if let Some(handle) = existing {
                let alive = handle
                    .update(cx, |_, win, cx| {
                        win.activate_window();
                        win.focus(&focus, cx);
                    })
                    .is_ok();
                if alive {
                    return;
                }
            }
            let bounds = Bounds::centered(None, size(px(820.), px(600.)), cx);
            let weak = ide.downgrade();
            let on_close = weak.clone();
            let opened = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(gpui::TitlebarOptions {
                        title: Some(SharedString::from("Code")),
                        // its header is the title bar, as in the main window
                        appears_transparent: true,
                        traffic_light_position: Some(super::toolbar::traffic_lights()),
                    }),
                    window_min_size: Some(size(px(560.), px(260.))),
                    ..Default::default()
                },
                move |win, cx| {
                    // Closing the window only hides the code; it stays in
                    // the IDE for the next View Code.
                    win.on_window_should_close(cx, move |_win, cx| {
                        if let Some(ide) = on_close.upgrade() {
                            ide.update(cx, |ide, cx| {
                                ide.code_window = None;
                                ide.code_menu = None;
                                cx.notify();
                            });
                        }
                        true
                    });
                    win.focus(&focus, cx);
                    cx.new(|cx| CodeWindow::new(ide.clone(), cx))
                },
            );
            cx.spawn(async move |cx| match opened.await {
                Ok(handle) => {
                    let any: AnyWindowHandle = handle.into();
                    if let Some(ide) = weak.upgrade() {
                        ide.update(cx, |ide, cx| {
                            ide.code_window = Some(any);
                            cx.notify();
                        });
                    }
                }
                Err(e) => {
                    if let Some(ide) = weak.upgrade() {
                        ide.update(cx, |ide, cx| {
                            ide.status = format!("could not open the code window: {}", e);
                            cx.notify();
                        });
                    }
                }
            })
            .detach();
        });
    }

    /// Close the code window (e.g. View Object).
    pub(super) fn hide_code_window(&mut self, cx: &mut Context<Self>) {
        self.code_menu = None;
        if let Some(handle) = self.code_window.take() {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, win, _| win.remove_window());
            });
        }
    }
}

/// Rendering the code window.
impl Ide {
    pub(super) fn render_code_window(
        &mut self,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (object, event) = self.code_selection();
        let events = self.code_events(&object);
        let objects = self.code_objects();
        let menu = self.code_menu;
        let completions = self.completion_at_cursor();
        let completion_selected = self.completion_index;
        let call_hint = self.call_hint_at_cursor();
        let documentation = self.documentation_at_cursor();

        let header = div()
            .flex_none()
            .h(px(super::toolbar::TOOLBAR_H))
            // room for the traffic lights
            .pl(px(CODE_SELECT_LEFT))
            .pr_3()
            .flex()
            .items_center()
            .gap_2()
            .bg(rgb(TOOLBAR))
            .border_b_1()
            .border_color(rgb(BORDER))
            .on_mouse_down(
                gpui::MouseButton::Left,
                |ev: &MouseDownEvent, win: &mut Window, _cx| {
                    if ev.click_count == 2 {
                        win.titlebar_double_click();
                    }
                },
            )
            .child(self.select_box("code-object", CodeMenu::Object, object.clone(), cx))
            .child(self.select_box(
                "code-event",
                CodeMenu::Event,
                if event.is_empty() {
                    "(choose an event)".to_string()
                } else {
                    event.clone()
                },
                cx,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(rgb(DIM))
                    .text_xs()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(SharedString::from(match self.current_diagnostic() {
                        // with the caret on the error, its message shows here
                        Some(d) if d.row == self.cursor.0 => {
                            format!("Syntax error: {} (line {})", d.message, d.row + 1)
                        }
                        _ => self.status.clone(),
                    })),
            );

        // The open list floats over the editor, under its select box.
        let popup = match menu {
            Some(CodeMenu::Object) => Some(
                self.select_list(
                    "code-object-list",
                    CODE_SELECT_LEFT,
                    objects
                        .iter()
                        .map(|o| (o.clone(), o.eq_ignore_ascii_case(&object), false))
                        .collect(),
                    |this, item| this.pick_object(&item),
                    cx,
                ),
            ),
            Some(CodeMenu::Event) => {
                let obj = object.clone();
                Some(
                    self.select_list(
                        "code-event-list",
                        CODE_SELECT_LEFT + SELECT_W + 8.0,
                        events
                            .iter()
                            .map(|(e, exists)| (e.clone(), *e == event, *exists && obj != GENERAL))
                            .collect(),
                        move |this, item| this.pick_event(&obj, &item),
                        cx,
                    ),
                )
            }
            None => None,
        };

        let completion_popup = completions.map(|found| {
            let layout = self.editor_layout();
            let visual_row = layout.index_of(self.cursor).unwrap_or(self.cursor.0);
            let col = self.cursor.1;
            let offset = self.editor_scroll.offset();
            let bounds = self.editor_scroll.bounds();
            let left = (f32::from(bounds.origin.x)
                + CODE_X
                + col as f32 * self.char_w
                + f32::from(offset.x))
            .max(f32::from(bounds.origin.x) + 4.0);
            let top = (f32::from(bounds.origin.y)
                + visual_row as f32 * ROW_H
                + f32::from(offset.y)
                + ROW_H)
                .min(f32::from(bounds.origin.y + bounds.size.height) - 12.0);
            let mut suggestions = div()
                .id("completion-suggestions")
                .debug_selector(|| "completion-suggestions".into())
                .flex_1()
                .min_h_0()
                .max_h(px(140.0))
                .overflow_y_scroll()
                .track_scroll(&self.completion_scroll)
                .py_1();
            // Keep the selected row in view as the arrow keys move through
            // the list (the scroll takes effect when the list is laid out).
            if !found.items.is_empty() {
                self.completion_scroll
                    .scroll_to_item(completion_selected.min(found.items.len() - 1));
            }
            for (i, item) in found.items.iter().enumerate() {
                let label = item.label.clone();
                let kind = match item.kind {
                    completion::Kind::Keyword => "keyword",
                    completion::Kind::Function => "function",
                    completion::Kind::Constant => "constant",
                    completion::Kind::Symbol => "name",
                    completion::Kind::Property => "property",
                    completion::Kind::Method => "method",
                };
                let selected = i == completion_selected;
                let row = div()
                    .id((SharedString::from("completion-item"), i))
                    .debug_selector(move || format!("completion-item-{}", i))
                    .h_6()
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .whitespace_nowrap()
                    .bg(rgb(if selected { SEL_BG } else { WINDOW_BG }))
                    .hover(|style| style.bg(rgb(SEL_BG)))
                    .child(SharedString::from(label))
                    .child(
                        div()
                            .flex_1()
                            .text_right()
                            .text_color(rgb(DIM))
                            .text_xs()
                            .child(kind),
                    )
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this: &mut Ide, _ev: &MouseDownEvent, _win, cx| {
                            if this.accept_completion(i) {
                                this.reveal_cursor = true;
                            }
                            cx.notify();
                        }),
                    );
                suggestions = suggestions.child(row);
            }

            let selected_doc = found
                .items
                .get(completion_selected)
                .and_then(|item| {
                    completion::member_documentation(&item.label).or_else(|| {
                        completion::member_documentation(&item.label.to_ascii_lowercase())
                    })
                })
                .or_else(|| documentation.clone());
            let help = selected_doc.map(|doc| {
                div()
                    .id("completion-help")
                    .debug_selector(|| "completion-help".into())
                    .flex_none()
                    .mx_2()
                    .mt_1()
                    .pt_2()
                    .pb_2()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .text_color(rgb(FG))
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(doc.signature),
                    )
                    .child(div().text_color(rgb(DIM)).text_xs().child(doc.detail))
            });

            let mut list = div()
                .id("completion-list")
                .debug_selector(|| "completion-list".into())
                .occlude()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(230.0))
                .max_h(px(196.0))
                .flex()
                .flex_col()
                .overflow_hidden()
                .rounded_md()
                .bg(rgb(WINDOW_BG))
                .border_1()
                .border_color(rgb(BORDER))
                .shadow_md()
                .child(suggestions);
            if let Some(help) = help {
                list = list.child(help);
            }
            deferred(list).with_priority(2).into_any_element()
        });

        let call_hint_popup = call_hint.map(|hint| {
            let layout = self.editor_layout();
            let visual_row = layout.index_of(self.cursor).unwrap_or(self.cursor.0);
            let bounds = self.editor_scroll.bounds();
            let offset = self.editor_scroll.offset();
            let left = (f32::from(bounds.origin.x)
                + CODE_X
                + self.cursor.1 as f32 * self.char_w
                + f32::from(offset.x))
            .max(f32::from(bounds.origin.x) + 4.0);
            let top = (f32::from(bounds.origin.y)
                + visual_row as f32 * ROW_H
                + f32::from(offset.y)
                + ROW_H)
                .min(f32::from(bounds.origin.y + bounds.size.height) - 12.0);
            div()
                .id("call-hint")
                .debug_selector(|| "call-hint".into())
                .occlude()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(310.0))
                .p_2()
                .rounded_md()
                .bg(rgb(WINDOW_BG))
                .border_1()
                .border_color(rgb(BORDER))
                .shadow_md()
                .child(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(hint.label),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(ACCENT))
                        .child(format!("Argument {}", hint.active_parameter + 1)),
                )
                .child(div().text_color(rgb(DIM)).text_xs().child(hint.detail))
                .into_any_element()
        });

        self.measure_wrap_columns(win);

        if self.reveal_cursor {
            self.reveal_cursor = false;
            self.scroll_cursor_into_view(win);
        }

        let mut root = div()
            .id("code-window")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(WINDOW_BG))
            .text_color(rgb(FG))
            .text_sm()
            .font_family(".AppleSystemUIFont")
            .on_action(cx.listener(|this, _: &Quit, win, cx| {
                this.quit(win, cx);
            }))
            .on_action(cx.listener(|this, _: &SaveProject, win, cx| {
                if this.workspace.file.is_some() {
                    if let Err(e) = this.save_project() {
                        this.status = format!("save failed: {}", e);
                    }
                    cx.notify();
                } else {
                    this.save_project_as(win, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SaveCode, _win, cx| {
                this.save_code();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &EditUndo, win, cx| {
                this.edit_action(win, cx, |ide, _| ide.undo());
            }))
            .on_action(cx.listener(|this, _: &EditRedo, win, cx| {
                this.edit_action(win, cx, |ide, _| ide.redo());
            }))
            .on_action(cx.listener(|this, _: &EditCut, win, cx| {
                this.edit_action(win, cx, |ide, cx| ide.cut(cx));
            }))
            .on_action(cx.listener(|this, _: &EditCopy, win, cx| {
                this.edit_action(win, cx, |ide, cx| {
                    ide.copy(cx);
                });
            }))
            .on_action(cx.listener(|this, _: &EditPaste, win, cx| {
                this.edit_action(win, cx, |ide, cx| ide.paste(cx));
            }))
            .on_action(cx.listener(|this, _: &EditFind, win, cx| {
                this.open_find(false, win, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &EditReplace, win, cx| {
                this.open_find(true, win, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &EditFindNext, _win, cx| {
                this.find_step(true);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &EditFindPrevious, _win, cx| {
                this.find_step(false);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &EditSelectAll, win, cx| {
                this.edit_action(win, cx, |ide, _| ide.select_all());
            }))
            .on_action(cx.listener(|this, _: &RunProgram, _win, cx| {
                this.run_program(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &StepProgram, _win, cx| {
                this.step_program(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &StepIntoProgram, _win, cx| {
                this.step_into_program(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &StopProgram, _win, cx| {
                this.stop_program(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ViewObject, _win, cx| {
                this.hide_code_window(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleWordWrap, _win, cx| {
                this.toggle_word_wrap(cx);
            }))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _win, cx| {
                this.update_scrollbar_drag(ev, cx);
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _ev: &gpui::MouseUpEvent, _win, _cx| {
                    this.scrollbar_drag = None;
                }),
            )
            .child(header)
            .children(self.find.as_ref().map(|_| self.render_find_bar(win, cx)))
            .child(div().flex_1().min_h_0().child(self.render_editor(cx)));
        if let Some(popup) = popup {
            root = root.child(popup);
        }
        if let Some(popup) = completion_popup {
            root = root.child(popup);
        }
        if let Some(popup) = call_hint_popup {
            root = root.child(deferred(popup).with_priority(2));
        }
        root.into_any_element()
    }

    /// One of the header's select boxes, showing `value`; clicking it
    /// opens (or closes) its list.
    fn select_box(
        &self,
        id: &'static str,
        which: CodeMenu,
        value: String,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let open = self.code_menu == Some(which);
        div()
            .id(id)
            .debug_selector(move || id.to_string())
            .w(px(SELECT_W))
            .flex_none()
            .h_7()
            .px_2()
            .flex()
            .items_center()
            .gap_1()
            .rounded_md()
            .bg(rgb(WINDOW_BG))
            .border_1()
            .border_color(rgb(if open { ACCENT } else { BORDER }))
            .cursor_pointer()
            .hover(|s| s.border_color(rgb(ACCENT)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(SharedString::from(value)),
            )
            .child(select_chevron(format!("{id}-arrow")))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this: &mut Ide, _ev: &MouseDownEvent, _win, cx| {
                    cx.stop_propagation();
                    this.code_menu = if this.code_menu == Some(which) {
                        None
                    } else {
                        Some(which)
                    };
                    cx.notify();
                }),
            )
    }
}

/// The select boxes' lists and caret scrolling.
impl Ide {
    /// A select box's open list, `left` px from the header's left edge.
    /// Each item is `(label, selected, has_code)`; items with code are bold
    /// (VB's cue for "this event has a handler"). A click outside closes it.
    fn select_list(
        &self,
        id: &'static str,
        left: f32,
        items: Vec<(String, bool, bool)>,
        on_pick: impl Fn(&mut Ide, String) + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut list = div()
            .id(id)
            .debug_selector(move || id.to_string())
            .occlude()
            .absolute()
            .top(px(40.0))
            .left(px(left))
            .w(px(SELECT_W))
            .max_h(px(360.0))
            .overflow_y_scroll()
            .py_1()
            .rounded_md()
            .bg(rgb(WINDOW_BG))
            .border_1()
            .border_color(rgb(BORDER))
            .shadow_md()
            .on_mouse_down_out(
                cx.listener(|this: &mut Ide, _ev: &MouseDownEvent, _win, cx| {
                    this.code_menu = None;
                    cx.notify();
                }),
            );
        for (i, (label, selected, has_code)) in items.into_iter().enumerate() {
            let pick = on_pick.clone();
            let item = label.clone();
            let mut row = div()
                .id((SharedString::from(id), i))
                .debug_selector(move || format!("{}-{}", id, item))
                .h_6()
                .px_2()
                .flex()
                .items_center()
                .cursor_pointer()
                .whitespace_nowrap()
                .hover(|s| s.bg(rgb(ACCENT)).text_color(rgb(WINDOW_BG)))
                .child(SharedString::from(label.clone()))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this: &mut Ide, _ev: &MouseDownEvent, win, cx| {
                        cx.stop_propagation();
                        pick(this, label.clone());
                        win.focus(&this.editor_focus, cx);
                        cx.notify();
                    }),
                );
            if selected {
                row = row.bg(rgb(SEL_BG));
            }
            if has_code {
                row = row.font_weight(gpui::FontWeight::BOLD);
            }
            list = list.child(row);
        }
        deferred(list).with_priority(1).into_any_element()
    }

    /// The width of one character of the editor's font as it is drawn: Menlo at
    /// `text_sm` (0.875 rem). Asked of the window's own text style it would be a
    /// full rem, wider than the text on screen, and a click would land further
    /// along the line than it was made.
    pub(super) fn editor_char_width(win: &mut Window) -> f32 {
        let ts = win.text_system();
        let font_id = ts.resolve_font(&gpui::font("Menlo"));
        let size = win.rem_size() * 0.875;
        ts.advance(font_id, size, 'M')
            .map(|s| f32::from(s.width))
            .unwrap_or(8.0)
            .max(1.0)
    }

    /// How many characters fit across the editor, for word wrap: its width,
    /// less the fold marker, gutter and padding, over the width of one
    /// character of the editor's font. Kept in `wrap_cols`; when it changes the
    /// next frame wraps at the new width.
    pub(super) fn measure_wrap_columns(&mut self, win: &mut Window) {
        let width = f32::from(self.editor_scroll.bounds().size.width);
        if width <= 0.0 {
            // not laid out yet: the first frame draws without wrapping
            return;
        }
        let advance = Self::editor_char_width(win);
        self.char_w = advance;
        // the scrollbar overlay takes a few pixels on the right
        let room = (width - CODE_X - 12.0).max(advance);
        let cols = ((room / advance).floor() as usize).max(8);
        if self.wrap_cols != Some(cols) {
            self.wrap_cols = Some(cols);
        }
    }

    /// Scroll the editor so the caret's row is visible. The row is counted
    /// among the rows as drawn, so a folded block above it and the pieces of
    /// wrapped lines are accounted for. The view moves as little as it can:
    /// a row coming into view from below is set at the bottom of the view,
    /// and one from above keeps three rows of context over it; either way
    /// the view never scrolls past the end of the rows (no blank space
    /// below the text, no bounce).
    pub(super) fn scroll_cursor_into_view(&mut self, _win: &mut Window) {
        let handle = &self.editor_scroll;
        let viewport = f32::from(handle.bounds().size.height);
        let layout = self.editor_layout();
        let visual = layout.index_of(self.cursor).unwrap_or(self.cursor.0);
        let row_top = visual as f32 * ROW_H;
        let content_h = layout.rows.len() as f32 * ROW_H;
        let mut offset = handle.offset();
        let top = -f32::from(offset.y);
        let wanted = if viewport <= 0.0 {
            // Not laid out yet (the window is opening): aim for the row
            // and let layout clamp it.
            Some((row_top - 3.0 * ROW_H).max(0.0))
        } else if row_top < top {
            Some((row_top - 3.0 * ROW_H).max(0.0))
        } else if row_top + ROW_H > top + viewport {
            Some(row_top + ROW_H - viewport)
        } else {
            None
        };
        let Some(mut new_top) = wanted else {
            return;
        };
        if viewport > 0.0 {
            new_top = new_top.clamp(0.0, (content_h - viewport).max(0.0));
        }
        offset.y = px(-new_top);
        handle.set_offset(offset);
    }
}
