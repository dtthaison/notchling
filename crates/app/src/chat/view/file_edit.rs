use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use gpui::{div, prelude::*, px, AnyElement, Context, Entity, KeyDownEvent, Window};
use notchling_engine::file_edit::{self, Failed, Overwrite, Refused, Saved, Stamp};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button, icon_button, label, KitStyled, TextEditor};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};
use notchling_locale as t;

use super::page_panel::Shown;
use super::ChatView;
use crate::chat::file_panel::Body;
use crate::chat::page_panel::Opens;
use crate::mac::gate;

const PAD: f32 = 16.0;
const LINE: f32 = 18.0;
const ABOVE: f32 = 150.0;
const MIN_ROWS: usize = 3;

pub fn editor_rows(window_height: f32) -> usize {
    (((window_height - ABOVE).max(0.0)) / LINE)
        .floor()
        .max(MIN_ROWS as f32) as usize
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    None,
    Saved,
    Changed,
    Failed(&'static str),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Leave {
    Show(Opens, String),
    Close,
    Done,
    Ask(PathBuf, String, bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskStep {
    Join,
    Prompt,
    Open,
}

pub struct EditState {
    pub path: PathBuf,
    pub editor: Entity<TextEditor>,
    stamp: Stamp,
    original: String,
    pub secret: bool,
    pub note: Note,
    pub consents: Vec<String>,
    pub leaving: Option<Leave>,
    pub draft: Option<String>,
}

impl EditState {
    pub fn unsaved(&self, cx: &gpui::App) -> bool {
        self.editor.read(cx).text() != self.original
    }
}

pub fn values_hidden(secret: bool, reveal: bool) -> bool {
    secret && !reveal
}

pub fn same_file(a: &Path, b: &Path) -> bool {
    a == b || file_edit::real_path(a) == file_edit::real_path(b)
}

pub fn on_ask(editing: Option<(&Path, bool)>, asked: &Path) -> AskStep {
    match editing {
        Some((path, _)) if same_file(path, asked) => AskStep::Join,
        Some((_, true)) => AskStep::Prompt,
        _ => AskStep::Open,
    }
}

pub fn join_consent(consents: &mut Vec<String>, id: String) {
    if !consents.contains(&id) {
        consents.push(id);
    }
}

pub fn refusal(why: &Refused) -> &'static str {
    match why {
        Refused::TooBig(_) => t::chat::panel_edit_too_big(),
        Refused::Binary | Refused::Folder => t::chat::panel_edit_binary(),
        Refused::Missing | Refused::Unreadable(_) => t::chat::panel_edit_gone(),
    }
}

pub fn failure(why: Failed) -> &'static str {
    match why {
        Failed::TooBig => t::chat::panel_edit_too_big(),
        Failed::NoFolder => t::chat::panel_edit_no_folder(),
        Failed::Io(ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem) => {
            t::chat::panel_edit_no_permission()
        }
        Failed::Io(_) => t::chat::panel_edit_write_failed(),
    }
}

pub fn can_edit(body: &Body) -> bool {
    matches!(
        body,
        Body::Text { cut: false, .. } | Body::Markdown { cut: false, .. } | Body::Jsonl(_)
    ) || matches!(body, Body::Code(code) if !code.cut)
}

pub fn shown_text(body: &Body) -> Option<&str> {
    match body {
        Body::Text { text, .. } | Body::Markdown { text, .. } => Some(text),
        Body::Code(code) => Some(&code.text),
        _ => None,
    }
}

impl ChatView {
    fn shown_file_path(&self) -> Option<PathBuf> {
        match self.page.shown.as_ref() {
            Some(Shown {
                file: Some(file), ..
            }) => Some(file.path.clone()),
            _ => None,
        }
    }

    pub(super) fn file_editing(&self, path: &Path) -> Option<&EditState> {
        self.page
            .edit
            .as_ref()
            .filter(|edit| same_file(&edit.path, path))
    }

    pub fn edit_asked(
        &mut self,
        path: PathBuf,
        consent: String,
        secret: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editing = self
            .page
            .edit
            .as_ref()
            .map(|edit| (edit.path.clone(), edit.unsaved(cx)));
        match on_ask(editing.as_ref().map(|(p, u)| (p.as_path(), *u)), &path) {
            AskStep::Join => {
                if let Some(edit) = self.page.edit.as_mut() {
                    join_consent(&mut edit.consents, consent);
                    edit.secret |= secret;
                    edit.leaving = None;
                    let shown = edit.path.clone();
                    if self.shown_file_path().as_deref() != Some(shown.as_path()) {
                        self.show_page(Opens::File(shown), "", window, cx);
                    }
                }
                cx.notify();
            }
            AskStep::Prompt => {
                self.file_may_leave(Leave::Ask(path, consent, secret), cx);
            }
            AskStep::Open => {
                self.show_page(Opens::File(path.clone()), "", window, cx);
                self.file_edit_path(path, Some(consent), secret, window, cx);
            }
        }
    }

    pub(super) fn file_may_leave(&mut self, then: Leave, cx: &mut Context<Self>) -> bool {
        let Some(edit) = self.page.edit.as_mut() else {
            return true;
        };
        if !edit.unsaved(cx) {
            return true;
        }
        edit.leaving = Some(then);
        cx.notify();
        false
    }

    fn file_go_on(&mut self, then: Leave, window: &mut Window, cx: &mut Context<Self>) {
        match then {
            Leave::Show(opens, url) => self.show_page(opens, &url, window, cx),
            Leave::Close => self.close_page(cx),
            Leave::Done => self.file_end_edit(cx),
            Leave::Ask(path, consent, secret) => self.edit_asked(path, consent, secret, window, cx),
        }
    }

    pub(super) fn file_done(&mut self, cx: &mut Context<Self>) {
        if self.file_may_leave(Leave::Done, cx) {
            self.file_end_edit(cx);
        }
    }

    fn file_leave_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(then) = self.page.edit.as_mut().and_then(|e| e.leaving.take()) else {
            return;
        };
        self.file_save_edit(Overwrite::IfUnchanged, cx);
        let saved = self.page.edit.as_ref().is_some_and(|e| !e.unsaved(cx));
        if saved {
            self.file_go_on(then, window, cx);
        }
    }

    fn file_leave_discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(then) = self.page.edit.as_mut().and_then(|e| e.leaving.take()) else {
            return;
        };
        self.file_revert_edit(cx);
        self.file_go_on(then, window, cx);
    }

    fn file_leave_keep(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(edit) = self.page.edit.as_mut() {
            edit.leaving = None;
            edit.editor.read(cx).focus(window);
        }
        cx.notify();
    }

    pub(super) fn file_window_closed(&mut self, cx: &gpui::App) {
        let Some(edit) = self.page.edit.take() else {
            return;
        };
        if edit.unsaved(cx) {
            if let Some(dir) = self.file_drafts_dir() {
                let _ = file_edit::save_draft(&dir, &edit.path, edit.editor.read(cx).text());
            }
        }
        for id in edit.consents {
            self.file_report_edit(id, false);
        }
    }

    fn file_drafts_dir(&self) -> Option<PathBuf> {
        self.page.draft_dir.clone().or_else(|| {
            self.root
                .fixture
                .is_none()
                .then(|| self.root.data_dir.clone())
        })
    }

    fn file_drop_draft(&self, path: &Path) {
        if let Some(dir) = self.file_drafts_dir() {
            file_edit::drop_draft(&dir, path);
        }
    }

    fn file_restore_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.page.edit.as_mut() else {
            return;
        };
        let Some(text) = edit.draft.take() else {
            return;
        };
        edit.editor
            .update(cx, |editor, cx| editor.set_text(&text, cx));
        edit.editor.read(cx).focus(window);
        let path = edit.path.clone();
        self.file_drop_draft(&path);
        cx.notify();
    }

    fn file_discard_draft(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = self.page.edit.as_mut() else {
            return;
        };
        edit.draft = None;
        let path = edit.path.clone();
        self.file_drop_draft(&path);
        cx.notify();
    }

    pub(super) fn file_start_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.shown_file_path() else {
            return;
        };
        self.file_edit_path(path, None, false, window, cx);
    }

    pub(super) fn file_edit_path(
        &mut self,
        path: PathBuf,
        consent: Option<String>,
        secret: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opened = match file_edit::open(&path) {
            Ok(opened) => opened,
            Err(why) => {
                if let Some(id) = consent {
                    self.file_report_edit(id, false);
                }
                self.tools.error = Some(refusal(&why).to_owned());
                cx.notify();
                return;
            }
        };
        if let Some(old) = self.page.edit.take() {
            for id in old.consents {
                self.file_report_edit(id, false);
            }
        }
        let secret = opened.secret || secret;
        let draft = self
            .file_drafts_dir()
            .and_then(|dir| file_edit::load_draft(&dir, &path));
        if draft.as_deref() == Some(opened.text.as_str()) {
            self.file_drop_draft(&path);
        }
        let draft = draft.filter(|text| *text != opened.text);
        let editor = cx.new(|cx| TextEditor::new("", MIN_ROWS, cx).newline_on_enter());
        editor.update(cx, |editor, cx| editor.set_text(&opened.text, cx));
        if !values_hidden(secret, self.page.reveal) {
            editor.read(cx).focus(window);
        }
        self.page.edit = Some(EditState {
            path,
            editor,
            stamp: opened.stamp,
            original: opened.text,
            secret,
            note: Note::None,
            consents: consent.into_iter().collect(),
            leaving: None,
            draft,
        });
        cx.notify();
    }

    pub(super) fn file_save_edit(&mut self, how: Overwrite, cx: &mut Context<Self>) {
        let Some(edit) = self.page.edit.as_mut() else {
            return;
        };
        let text = edit.editor.read(cx).text().to_owned();
        let path = edit.path.clone();
        match file_edit::save(&path, &text, &edit.stamp, how) {
            Ok(Saved::Saved(stamp)) => {
                edit.stamp = stamp;
                edit.original = text;
                edit.note = Note::Saved;
                edit.draft = None;
                for id in std::mem::take(&mut edit.consents) {
                    self.file_report_edit(id, true);
                }
                self.file_drop_draft(&path);
                self.refresh_file(cx);
            }
            Ok(Saved::ChangedOutside) => edit.note = Note::Changed,
            Err(why) => edit.note = Note::Failed(failure(why)),
        }
        cx.notify();
    }

    pub(super) fn file_reload_edit(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = self.page.edit.as_mut() else {
            return;
        };
        match file_edit::open(&edit.path) {
            Ok(opened) => {
                edit.stamp = opened.stamp;
                edit.original = opened.text;
                edit.note = Note::None;
                let text = edit.original.clone();
                edit.editor
                    .update(cx, |editor, cx| editor.set_text(&text, cx));
            }
            Err(why) => edit.note = Note::Failed(refusal(&why)),
        }
        cx.notify();
    }

    pub(super) fn file_revert_edit(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = self.page.edit.as_mut() else {
            return;
        };
        let text = edit.original.clone();
        edit.note = Note::None;
        edit.editor
            .update(cx, |editor, cx| editor.set_text(&text, cx));
        cx.notify();
    }

    pub(super) fn toggle_values(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page.reveal = !self.page.reveal;
        if let Some(edit) = self.page.edit.as_ref() {
            if self.page.reveal {
                edit.editor.read(cx).focus(window);
            }
        }
        cx.notify();
    }

    pub(super) fn file_end_edit(&mut self, cx: &mut Context<Self>) {
        if let Some(edit) = self.page.edit.take() {
            for id in edit.consents {
                self.file_report_edit(id, false);
            }
        }
        self.refresh_file(cx);
        cx.notify();
    }

    fn file_report_edit(&self, consent: String, saved: bool) {
        let feed = self.inbox.clone();
        std::thread::spawn(move || {
            let _ = feed.file_edit_done(&consent, saved);
        });
    }

    fn file_edit_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        if keys.modifiers.platform
            && !keys.modifiers.shift
            && !keys.modifiers.alt
            && !keys.modifiers.control
            && keys.key.eq_ignore_ascii_case("s")
        {
            self.file_save_edit(Overwrite::IfUnchanged, cx);
            cx.stop_propagation();
        }
    }
}

fn note_line(edit: &EditState, a: Appearance, cx: &mut Context<ChatView>) -> Option<AnyElement> {
    let text = |words: &str, ink: Ink| label(words, TypeRole::Meta, ink, a).into_any_element();
    if edit.leaving.is_some() {
        return Some(leave_prompt(a, cx));
    }
    if edit.draft.is_some() {
        return Some(draft_prompt(a, cx));
    }
    match &edit.note {
        Note::Changed => Some(
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(8.0))
                .child(text(t::chat::panel_edit_changed(), Ink::Needs))
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(
                            button(
                                "file-edit-overwrite",
                                t::chat::panel_edit_overwrite(),
                                ButtonKind::Secondary,
                                PartState::Rest,
                                a,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.file_save_edit(Overwrite::Anyway, cx)
                            })),
                        )
                        .child(
                            button(
                                "file-edit-reload",
                                t::chat::panel_edit_reload(),
                                ButtonKind::Secondary,
                                PartState::Rest,
                                a,
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.file_reload_edit(cx))),
                        ),
                )
                .into_any_element(),
        ),
        Note::Failed(why) => Some(text(why, Ink::Expired)),
        _ if edit.unsaved(cx) => Some(text(t::chat::panel_edit_unsaved(), Ink::TextMuted)),
        Note::Saved => Some(text(t::chat::panel_edit_saved(), Ink::Done)),
        Note::None => None,
    }
}

pub struct HeaderTools {
    pub secret: bool,
    pub tools: Vec<AnyElement>,
}

pub fn header_tools(
    view: &ChatView,
    shown: &Shown,
    html_page: bool,
    a: Appearance,
    cx: &mut Context<ChatView>,
) -> HeaderTools {
    let tool = |id: &'static str, shape: Icon, tip: &'static str| {
        gate::tip_text(
            icon_button(id, shape, ButtonKind::Ghost, PartState::Rest, a),
            tip.into(),
            a,
        )
        .flex_shrink_0()
    };
    let editing = shown.file.as_ref().and_then(|f| view.file_editing(&f.path));
    let secret = shown
        .file
        .as_ref()
        .is_some_and(|f| file_edit::is_secret(&f.path));
    let hidden = values_hidden(secret, view.page.reveal);
    let mut tools = Vec::new();
    if secret {
        let (shape, tip) = if hidden {
            (Icon::Eye, t::chat::panel_show_values())
        } else {
            (Icon::EyeOff, t::chat::panel_hide_values())
        };
        tools.push(
            tool("page-panel-values", shape, tip)
                .on_click(cx.listener(|this, _, window, cx| this.toggle_values(window, cx)))
                .into_any_element(),
        );
    }
    if editing.is_some() {
        tools.push(
            tool("page-panel-revert", Icon::Resume, t::chat::panel_revert())
                .on_click(cx.listener(|this, _, _, cx| this.file_revert_edit(cx)))
                .into_any_element(),
        );
        tools.push(
            tool("page-panel-save", Icon::Check, t::chat::panel_save())
                .on_click(
                    cx.listener(|this, _, _, cx| this.file_save_edit(Overwrite::IfUnchanged, cx)),
                )
                .into_any_element(),
        );
        tools.push(
            tool(
                "page-panel-edit-done",
                Icon::Done,
                t::chat::panel_edit_done(),
            )
            .on_click(cx.listener(|this, _, _, cx| this.file_done(cx)))
            .into_any_element(),
        );
    } else if shown
        .file
        .as_ref()
        .is_some_and(|f| !html_page && shown.diff.is_none() && can_edit(&f.loaded.body))
    {
        tools.push(
            tool("page-panel-edit", Icon::Edit, t::chat::panel_edit())
                .on_click(cx.listener(|this, _, window, cx| this.file_start_edit(window, cx)))
                .into_any_element(),
        );
    }
    HeaderTools { secret, tools }
}

fn draft_prompt(a: Appearance, cx: &mut Context<ChatView>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(8.0))
        .child(label(
            t::chat::panel_edit_draft(),
            TypeRole::Meta,
            Ink::Needs,
            a,
        ))
        .child(
            div()
                .flex()
                .gap(px(8.0))
                .child(
                    button(
                        "file-edit-draft-restore",
                        t::chat::panel_edit_draft_restore(),
                        ButtonKind::Primary,
                        PartState::Rest,
                        a,
                    )
                    .on_click(
                        cx.listener(|this, _, window, cx| this.file_restore_draft(window, cx)),
                    ),
                )
                .child(
                    button(
                        "file-edit-draft-discard",
                        t::chat::panel_edit_leave_discard(),
                        ButtonKind::Secondary,
                        PartState::Rest,
                        a,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.file_discard_draft(cx))),
                ),
        )
        .into_any_element()
}

fn leave_prompt(a: Appearance, cx: &mut Context<ChatView>) -> AnyElement {
    let choice = |id: &'static str, words: &'static str, kind: ButtonKind| {
        button(id, words, kind, PartState::Rest, a)
    };
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(8.0))
        .child(label(
            t::chat::panel_edit_leave(),
            TypeRole::Meta,
            Ink::Needs,
            a,
        ))
        .child(
            div()
                .flex()
                .gap(px(8.0))
                .child(
                    choice(
                        "file-edit-leave-save",
                        t::chat::panel_edit_leave_save(),
                        ButtonKind::Primary,
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.file_leave_save(window, cx))),
                )
                .child(
                    choice(
                        "file-edit-leave-discard",
                        t::chat::panel_edit_leave_discard(),
                        ButtonKind::Secondary,
                    )
                    .on_click(
                        cx.listener(|this, _, window, cx| this.file_leave_discard(window, cx)),
                    ),
                )
                .child(
                    choice(
                        "file-edit-leave-keep",
                        t::chat::panel_edit_leave_keep(),
                        ButtonKind::Secondary,
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.file_leave_keep(window, cx))),
                ),
        )
        .into_any_element()
}

pub fn body(
    edit: &EditState,
    reveal: bool,
    window_height: f32,
    a: Appearance,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let note = note_line(edit, a, cx);
    let shown: AnyElement = if values_hidden(edit.secret, reveal) {
        let masked = file_edit::masked(&edit.path, edit.editor.read(cx).text());
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(label(
                t::chat::panel_edit_show_to_edit(),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ))
            .child(super::markdown::plain(
                "file-edit-masked",
                &super::markdown::Sel::File,
                masked.trim_end(),
                a,
            ))
            .into_any_element()
    } else {
        let rows = editor_rows(window_height);
        edit.editor
            .update(cx, |editor, cx| editor.set_max_lines(rows, cx));
        edit.editor.clone().into_any_element()
    };
    div()
        .flex_1()
        .min_h(px(0.0))
        .overflow_hidden()
        .on_key_down(cx.listener(ChatView::file_edit_key))
        .child(
            div()
                .w_full()
                .p(px(PAD))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .children(note)
                .child(
                    div()
                        .w_full()
                        .kit_type(TypeRole::Mono)
                        .line_height(px(LINE))
                        .ink(Ink::Text, a)
                        .child(shown),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
#[path = "file_edit_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "file_edit_flow_tests.rs"]
mod flow_tests;
