use std::path::{Path, PathBuf};

use gpui::{div, prelude::*, px, AnyElement, Context, Entity, KeyDownEvent, Window};
use notchling_engine::file_edit::{self, Overwrite, Refused, Saved, Stamp};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button, label, KitStyled, TextEditor};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::page_panel::Shown;
use super::ChatView;
use crate::chat::file_panel::Body;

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
    Failed(String),
}

pub struct EditState {
    pub path: PathBuf,
    pub editor: Entity<TextEditor>,
    stamp: Stamp,
    original: String,
    pub secret: bool,
    pub note: Note,
    pub consent: Option<String>,
    revealed: bool,
}

impl EditState {
    pub fn unsaved(&self, cx: &gpui::App) -> bool {
        self.editor.read(cx).text() != self.original
    }

    pub fn values_hidden(&self) -> bool {
        self.secret && !self.revealed
    }
}

pub fn refusal(why: &Refused) -> &'static str {
    match why {
        Refused::TooBig(_) => t::chat::panel_edit_too_big(),
        Refused::Binary | Refused::Folder => t::chat::panel_edit_binary(),
        Refused::Missing | Refused::Unreadable(_) => t::chat::panel_edit_gone(),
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
        self.page.edit.as_ref().filter(|edit| edit.path == path)
    }

    pub fn edit_asked(
        &mut self,
        path: PathBuf,
        consent: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_page(
            crate::chat::page_panel::Opens::File(path.clone()),
            "",
            window,
            cx,
        );
        self.file_edit_path(path, Some(consent), window, cx);
    }

    pub(super) fn file_start_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.shown_file_path() else {
            return;
        };
        self.file_edit_path(path, None, window, cx);
    }

    pub(super) fn file_edit_path(
        &mut self,
        path: PathBuf,
        consent: Option<String>,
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
            if let Some(id) = old.consent {
                self.file_report_edit(id, false);
            }
        }
        let secret = opened.secret;
        let editor = cx.new(|cx| TextEditor::new("", MIN_ROWS, cx).newline_on_enter());
        editor.update(cx, |editor, cx| editor.set_text(&opened.text, cx));
        if !secret {
            editor.read(cx).focus(window);
        }
        self.page.edit = Some(EditState {
            path,
            editor,
            stamp: opened.stamp,
            original: opened.text,
            secret,
            note: Note::None,
            consent,
            revealed: false,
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
                if let Some(id) = edit.consent.take() {
                    self.file_report_edit(id, true);
                }
                self.refresh_file(cx);
            }
            Ok(Saved::ChangedOutside) => edit.note = Note::Changed,
            Err(why) => edit.note = Note::Failed(why),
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
            Err(why) => edit.note = Note::Failed(refusal(&why).to_owned()),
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
        match self.page.edit.as_mut() {
            Some(edit) if edit.secret => {
                edit.revealed = !edit.revealed;
                if edit.revealed {
                    edit.editor.read(cx).focus(window);
                }
            }
            _ => self.page.reveal = !self.page.reveal,
        }
        cx.notify();
    }

    pub(super) fn file_end_edit(&mut self, cx: &mut Context<Self>) {
        if let Some(edit) = self.page.edit.take() {
            if let Some(id) = edit.consent {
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
        Note::Failed(why) => Some(text(&t::chat::panel_edit_failed(why), Ink::Expired)),
        _ if edit.unsaved(cx) => Some(text(t::chat::panel_edit_unsaved(), Ink::TextMuted)),
        Note::Saved => Some(text(t::chat::panel_edit_saved(), Ink::Done)),
        Note::None => None,
    }
}

pub fn body(
    edit: &EditState,
    window_height: f32,
    a: Appearance,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let note = note_line(edit, a, cx);
    let shown: AnyElement = if edit.values_hidden() {
        let masked = file_edit::mask_values(edit.editor.read(cx).text());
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
