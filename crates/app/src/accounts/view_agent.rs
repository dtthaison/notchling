use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    div, prelude::*, px, Context, Div, Entity, KeyDownEvent, SharedString, Stateful, Subscription,
    Window,
};
use notchling_kit::metric::SIDE_PADDING;
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{
    button, card, editor_field, hsla, icon_button, label, scrollable, KitStyled, TextEditor,
    TextEditorEvent,
};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};
use notchling_locale as t;

use super::agent::{
    check_of, models_line, rows, Endpoint, EndpointRow, Field, Form, Mode, Source, Status, PRESETS,
};
use super::store::Snapshot;
use super::view::{AccountsView, NewSessionFor};
use super::view_rows::{segmented, Handler};
use crate::mac::gate;
use crate::sheets::header::close_button;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum AgentEvent {
    Add,
    Edit(String),
    NewSession(String),
    Test(String),
    Remove(String),
    Preset(String),
    Source(String),
    Focus(Field),
    Save,
    Close,
}

pub(super) struct Editors {
    map: HashMap<Field, (Entity<TextEditor>, Subscription)>,
    want: Cell<Option<Field>>,
}

#[derive(Default)]
pub(super) struct AgentUi {
    pub(super) form: Option<Form>,
    pub(super) editors: Option<Editors>,
    pub(super) testing: Option<String>,
    pub(super) saving: bool,
    pub(super) note: Option<String>,
}

const FORM_WIDTH: f32 = 480.0;
const LABEL_WIDTH: f32 = 64.0;

fn placeholder(field: Field) -> &'static str {
    match field {
        Field::Name => t::accounts::agent_name_placeholder(),
        Field::Url => t::accounts::agent_url_placeholder(),
        Field::Key => t::accounts::agent_key_placeholder(),
        Field::Entry => t::accounts::agent_entry_placeholder(),
    }
}

pub(super) fn preset_title(name: &str) -> String {
    match name {
        "ollama" => "Ollama".into(),
        "lmstudio" => "LM Studio".into(),
        "openrouter" => "OpenRouter".into(),
        "deepseek" => "DeepSeek".into(),
        "minimax" => "MiniMax".into(),
        _ => t::accounts::agent_preset_custom().to_owned(),
    }
}

fn dot(status: Status, a: Appearance) -> Div {
    let ink = match status {
        Status::Ok => Ink::Done,
        Status::Failed => Ink::Expired,
        Status::Untested => Ink::TextFaint,
    };
    div()
        .size(px(8.0))
        .flex_shrink_0()
        .rounded_full()
        .fill(ink, a)
}

pub(super) fn card_offers_new_session(in_sheet: bool) -> bool {
    in_sheet
}

fn endpoint_card(
    row: &EndpointRow,
    any_testing: bool,
    in_sheet: bool,
    a: Appearance,
    cx: &mut Context<AccountsView>,
    on: &Handler<AccountsView, AgentEvent>,
) -> Div {
    let act = |id: &str,
               title: &str,
               kind: ButtonKind,
               held: bool,
               event: AgentEvent,
               cx: &mut Context<AccountsView>| {
        let handler = on.clone();
        button(
            SharedString::from(format!("endpoint-{id}-{}", row.name)),
            title,
            kind,
            if held {
                PartState::Disabled
            } else {
                PartState::Rest
            },
            a,
        )
        .when(!held, |b| {
            b.on_click(cx.listener(move |this, _, _, cx| handler(this, event.clone(), cx)))
        })
    };
    let name = row.name.clone();
    let check_ink = if row.status == Status::Failed && !row.testing {
        Ink::Needs
    } else {
        Ink::TextMuted
    };
    card(a)
        .p(px(12.0))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(dot(row.status, a))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(label(&row.name, TypeRole::Heading, Ink::Text, a).elide()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .flex_shrink_0()
                        .when(card_offers_new_session(in_sheet), |d| {
                            d.child(act(
                                "new-session",
                                t::accounts::agent_new_session(),
                                ButtonKind::Primary,
                                row.testing,
                                AgentEvent::NewSession(name.clone()),
                                cx,
                            ))
                        })
                        .child(act(
                            "test",
                            t::accounts::agent_test(),
                            ButtonKind::Secondary,
                            any_testing,
                            AgentEvent::Test(name.clone()),
                            cx,
                        ))
                        .child(act(
                            "edit",
                            t::accounts::agent_edit(),
                            ButtonKind::Ghost,
                            row.testing,
                            AgentEvent::Edit(name.clone()),
                            cx,
                        ))
                        .child(act(
                            "remove",
                            t::accounts::agent_remove(),
                            ButtonKind::Ghost,
                            row.testing,
                            AgentEvent::Remove(name),
                            cx,
                        )),
                ),
        )
        .child(label(&row.address, TypeRole::Meta, Ink::TextMuted, a).elide())
        .child(label(&row.vault, TypeRole::Meta, Ink::TextMuted, a).elide())
        .child(label(&row.check, TypeRole::Meta, check_ink, a))
        .child(label(&row.models, TypeRole::Meta, Ink::TextFaint, a))
}

fn form_row(title: &str, body: impl IntoElement, a: Appearance) -> Div {
    div()
        .flex()
        .items_start()
        .gap(px(10.0))
        .child(
            div()
                .w(px(LABEL_WIDTH))
                .flex_shrink_0()
                .pt(px(6.0))
                .flex()
                .justify_end()
                .child(label(title, TypeRole::Meta, Ink::TextMuted, a)),
        )
        .child(div().flex_1().min_w(px(0.0)).child(body))
}

impl AccountsView {
    pub(super) fn agent_prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(form), Some(editors)) = (self.agent.form.as_ref(), self.agent.editors.as_ref())
        else {
            return;
        };
        if let Some(field) = editors.want.take() {
            if let Some((editor, _)) = editors.map.get(&field) {
                editor.read(cx).focus(window);
            }
        }
        for field in Field::ALL {
            if let Some((editor, _)) = editors.map.get(&field) {
                if editor.read(cx).text() != form.text(field) {
                    let text = form.text(field).to_owned();
                    editor.update(cx, |editor, cx| editor.set_text(&text, cx));
                }
            }
        }
    }

    pub(super) fn open_endpoint_form(&mut self, form: Form, cx: &mut Context<Self>) {
        let mut map = HashMap::new();
        for field in Field::ALL {
            let editor = cx.new(|cx| {
                let editor = TextEditor::new(placeholder(field), 1, cx).single_line();
                if field == Field::Key {
                    editor.masked()
                } else {
                    editor
                }
            });
            let text = form.text(field).to_owned();
            editor.update(cx, |editor, cx| editor.set_text(&text, cx));
            let events =
                cx.subscribe(
                    &editor,
                    move |this, _, event: &TextEditorEvent, cx| match event {
                        TextEditorEvent::Changed => this.agent_edited(field, cx),
                        TextEditorEvent::Submit => this.agent_event(AgentEvent::Save, cx),
                    },
                );
            map.insert(field, (editor, events));
        }
        let want = Cell::new(Some(form.focus));
        self.agent.editors = Some(Editors { map, want });
        self.agent.form = Some(form);
        self.agent.saving = false;
        cx.notify();
    }

    fn agent_edited(&mut self, field: Field, cx: &mut Context<Self>) {
        let (Some(form), Some(editors)) = (self.agent.form.as_mut(), self.agent.editors.as_ref())
        else {
            return;
        };
        let Some((editor, _)) = editors.map.get(&field) else {
            return;
        };
        let text = editor.read(cx).text().to_owned();
        if form.set_text(field, &text) {
            form.focus = field;
            cx.notify();
        }
    }

    fn agent_close(&mut self, cx: &mut Context<Self>) {
        if self.agent.saving {
            return;
        }
        self.agent.form = None;
        self.agent.editors = None;
        self.agent.saving = false;
        cx.notify();
    }

    pub(super) fn agent_key(
        &mut self,
        event: &KeyDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.agent.form.is_none() {
            return;
        }
        let k = &event.keystroke;
        if k.key == "escape" {
            self.agent_close(cx);
            cx.stop_propagation();
            return;
        }
        if k.key != "tab" || k.modifiers.platform || k.modifiers.control || k.modifiers.alt {
            return;
        }
        let (Some(form), Some(editors)) = (self.agent.form.as_mut(), self.agent.editors.as_ref())
        else {
            return;
        };
        if form.result.is_some() {
            return;
        }
        for field in Field::ALL {
            if let Some((editor, _)) = editors.map.get(&field) {
                if editor.read(cx).is_focused(window) {
                    form.focus = field;
                }
            }
        }
        if k.modifiers.shift {
            form.focus_previous();
        } else {
            form.focus_next();
        }
        editors.want.set(Some(form.focus));
        cx.stop_propagation();
        cx.notify();
    }

    fn agent_detached(&mut self, cx: &mut Context<Self>) -> bool {
        if self.store.is_live() {
            return false;
        }
        let why = crate::acting::DETACHED_MESSAGE.to_owned();
        match self.agent.form.as_mut() {
            Some(form) => form.error = Some(why),
            None => self.agent.note = Some(why),
        }
        cx.notify();
        true
    }

    pub(super) fn agent_event(&mut self, event: AgentEvent, cx: &mut Context<Self>) {
        match event {
            AgentEvent::Add => {
                let existing = self.store.snapshot().endpoints;
                self.agent.note = None;
                self.open_endpoint_form(Form::add(&existing), cx);
            }
            AgentEvent::Edit(name) => {
                let found = self
                    .store
                    .snapshot()
                    .endpoints
                    .into_iter()
                    .find(|e: &Endpoint| e.name == name);
                if let Some(found) = found {
                    self.agent.note = None;
                    self.open_endpoint_form(Form::edit(&found), cx);
                }
            }
            AgentEvent::NewSession(name) => {
                cx.emit(NewSessionFor { endpoint: name });
            }
            AgentEvent::Test(name) => self.test_endpoint(name, cx),
            AgentEvent::Remove(name) => self.ask_remove_endpoint(name, cx),
            AgentEvent::Preset(name) => {
                if let Some(form) = self.agent.form.as_mut() {
                    if form.set_preset(&name) {
                        cx.notify();
                    }
                }
            }
            AgentEvent::Source(id) => {
                let want = self.agent.form.as_mut().and_then(|form| {
                    let source = Source::parse(&id)?;
                    form.set_source(source).then_some(form.focus)
                });
                if let (Some(field), Some(editors)) = (want, self.agent.editors.as_ref()) {
                    editors.want.set(Some(field));
                    cx.notify();
                }
            }
            AgentEvent::Focus(field) => {
                if let Some(form) = self.agent.form.as_mut() {
                    form.focus = field;
                }
                if let Some(editors) = self.agent.editors.as_ref() {
                    editors.want.set(Some(field));
                }
                cx.notify();
            }
            AgentEvent::Save => self.save_endpoint(cx),
            AgentEvent::Close => self.agent_close(cx),
        }
    }

    fn test_endpoint(&mut self, name: String, cx: &mut Context<Self>) {
        if self.agent.testing.is_some() || self.agent_detached(cx) {
            return;
        }
        self.agent.note = None;
        self.agent.testing = Some(name.clone());
        let store = self.store.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { store.test_endpoint(&name) })
                .await;
            this.update(cx, |view, cx| {
                view.agent.testing = None;
                if let Err(e) = result {
                    view.agent.note = Some(e);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn remove_endpoint_now(&mut self, name: String, cx: &mut Context<Self>) {
        if self.agent_detached(cx) {
            return;
        }
        self.agent.note = None;
        let store = self.store.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { store.remove_endpoint(&name) })
                .await;
            this.update(cx, |view, cx| {
                if let Err(e) = result {
                    view.agent.note = Some(e);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn save_endpoint(&mut self, cx: &mut Context<Self>) {
        let Some((ready, args)) = self
            .agent
            .form
            .as_ref()
            .map(|form| (form.can_save(), form.args()))
        else {
            return;
        };
        if self.agent.saving || !ready || self.agent_detached(cx) {
            return;
        }
        self.agent.saving = true;
        let store = self.store.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { store.save_endpoint(args) })
                .await;
            this.update(cx, |view, cx| {
                view.agent.saving = false;
                if let Some(form) = view.agent.form.as_mut() {
                    match result {
                        Ok(saved) => {
                            form.wipe_key();
                            form.result = Some(saved);
                        }
                        Err(e) => form.error = Some(e),
                    }
                }
                if view.agent.form.as_ref().is_some_and(|f| f.result.is_some()) {
                    if let Some((editor, _)) = view
                        .agent
                        .editors
                        .as_ref()
                        .and_then(|e| e.map.get(&Field::Key))
                    {
                        editor.update(cx, |editor, cx| editor.set_text("", cx));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn agent_page(
        &self,
        s: &Snapshot,
        bar: Div,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let on: Handler<Self, AgentEvent> = Rc::new(|this, event, cx| this.agent_event(event, cx));
        let shown = rows(&s.endpoints, self.agent.testing.as_deref());
        let mut list = div()
            .id("accounts-list")
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .p(px(SIDE_PADDING))
            .flex()
            .flex_col()
            .gap(px(10.0));
        if shown.is_empty() {
            list = list.child(
                label(
                    t::accounts::agent_empty(),
                    TypeRole::Body,
                    Ink::TextMuted,
                    a,
                )
                .pt(px(20.0)),
            );
        }
        for row in &shown {
            list = list.child(endpoint_card(
                row,
                self.agent.testing.is_some(),
                self.in_sheet,
                a,
                cx,
                &on,
            ));
        }
        if let Some(note) = &self.agent.note {
            list = list.child(label(note, TypeRole::Meta, Ink::Needs, a));
        }
        let add = {
            let handler = on.clone();
            button(
                "add-endpoint",
                t::accounts::agent_add(),
                ButtonKind::Primary,
                PartState::Rest,
                a,
            )
            .on_click(cx.listener(move |this, _, _, cx| handler(this, AgentEvent::Add, cx)))
        };
        let footer = div()
            .flex_shrink_0()
            .px(px(SIDE_PADDING))
            .py(px(12.0))
            .flex()
            .items_center()
            .gap(px(12.0))
            .border_t(px(1.0))
            .border_color(hsla(Ink::Hairline.color(a)))
            .child(label(t::accounts::agent_note(), TypeRole::Meta, Ink::TextMuted, a).flex_1())
            .child(add);
        div()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .child(bar)
            .child(scrollable(list))
            .child(footer)
            .into_any_element()
    }

    fn text_field(
        &self,
        field: Field,
        window: &Window,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let editor = &self.agent.editors.as_ref()?.map.get(&field)?.0;
        let focused = editor.read(cx).is_focused(window);
        let element = editor_field(editor, focused, a).w_full();
        Some(
            div()
                .id(SharedString::from(format!("endpoint-field-{field:?}")))
                .w_full()
                .cursor_text()
                .child(element)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.agent_event(AgentEvent::Focus(field), cx)
                })),
        )
    }

    pub(super) fn endpoint_overlay(
        &self,
        window: &Window,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let form = self.agent.form.as_ref()?;
        let on: Handler<Self, AgentEvent> = Rc::new(|this, event, cx| this.agent_event(event, cx));
        let mut body = div().flex().flex_col().gap(px(12.0));
        let mut footer_text = form.error.clone().or_else(|| form.problem());
        let mut action = {
            let handler = on.clone();
            let control = crate::acting::Control {
                enabled: form.can_save() && !self.agent.saving,
                tooltip: None,
            };
            button(
                "endpoint-save",
                t::accounts::agent_save(),
                ButtonKind::Primary,
                gate::state(control),
                a,
            )
            .when(control.enabled, |b| {
                b.on_click(cx.listener(move |this, _, _, cx| handler(this, AgentEvent::Save, cx)))
            })
        };
        if let Some(saved) = &form.result {
            let check = check_of(saved.endpoint.probe.as_ref());
            let ink = if check.status == Status::Failed {
                Ink::Needs
            } else {
                Ink::TextMuted
            };
            body = body
                .child(label(
                    t::accounts::agent_saved(),
                    TypeRole::Body,
                    Ink::Text,
                    a,
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(dot(check.status, a))
                        .child(label(&check.line, TypeRole::Body, ink, a).flex_1()),
                )
                .child(label(
                    &models_line(&saved.endpoint.models),
                    TypeRole::Meta,
                    Ink::TextFaint,
                    a,
                ));
            footer_text = None;
            let handler = on.clone();
            action = button(
                "endpoint-done",
                t::accounts::agent_done(),
                ButtonKind::Primary,
                PartState::Rest,
                a,
            )
            .on_click(cx.listener(move |this, _, _, cx| handler(this, AgentEvent::Close, cx)));
        } else {
            match form.mode {
                Mode::Add => {
                    if let Some(field) = self.text_field(Field::Name, window, a, cx) {
                        body = body.child(form_row(t::accounts::agent_field_name(), field, a));
                    }
                }
                Mode::Edit => {
                    body = body.child(form_row(
                        t::accounts::agent_field_name(),
                        label(&form.name, TypeRole::Body, Ink::Text, a).pt(px(6.0)),
                        a,
                    ));
                }
            }
            let presets: Vec<(String, String)> = PRESETS
                .iter()
                .map(|p| (p.name.to_owned(), preset_title(p.name)))
                .collect();
            let pick_preset: Handler<Self, String> = {
                let on = on.clone();
                Rc::new(move |this, key, cx| on(this, AgentEvent::Preset(key), cx))
            };
            body = body.child(form_row(
                t::accounts::agent_field_preset(),
                segmented(
                    "endpoint-preset",
                    &presets,
                    &form.preset,
                    a,
                    cx,
                    pick_preset,
                )
                .flex_wrap(),
                a,
            ));
            if let Some(field) = self.text_field(Field::Url, window, a, cx) {
                body = body.child(form_row(t::accounts::agent_field_url(), field, a));
            }
            let sources: Vec<(String, String)> = form
                .sources()
                .into_iter()
                .map(|s| (s.id().to_owned(), s.title().to_owned()))
                .collect();
            let pick_source: Handler<Self, String> = {
                let on = on.clone();
                Rc::new(move |this, key, cx| on(this, AgentEvent::Source(key), cx))
            };
            let mut key = div().flex().flex_col().gap(px(8.0)).child(segmented(
                "endpoint-source",
                &sources,
                form.source.id(),
                a,
                cx,
                pick_source,
            ));
            let input = match form.source {
                Source::Key => self.text_field(Field::Key, window, a, cx),
                Source::Entry => self.text_field(Field::Entry, window, a, cx),
                Source::None | Source::Keep => None,
            };
            key = key.children(input);
            body = body.child(form_row(t::accounts::agent_field_key(), key, a));
            if self.agent.saving {
                footer_text = Some(t::accounts::agent_saving().to_owned());
            }
        }
        let ink = if self.agent.saving {
            Ink::TextMuted
        } else {
            Ink::Needs
        };
        let hint = footer_text.filter(|_| form.result.is_none());
        let close = if self.agent.saving {
            icon_button(
                "endpoint-close",
                Icon::Close,
                ButtonKind::Ghost,
                PartState::Disabled,
                a,
            )
        } else {
            close_button("endpoint-close", a, cx, |this: &mut Self, _, cx| {
                this.agent_event(AgentEvent::Close, cx)
            })
        };
        Some(
            div()
                .absolute()
                .size_full()
                .occlude()
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    this.agent_key(event, window, cx)
                }))
                .flex()
                .items_center()
                .justify_center()
                .bg(hsla(Ink::Shadow.color(a)))
                .child(
                    card(a)
                        .w(px(FORM_WIDTH))
                        .max_w(gpui::relative(0.94))
                        .p(px(20.0))
                        .flex()
                        .flex_col()
                        .gap(px(14.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    label(form.title(), TypeRole::Heading, Ink::Text, a).flex_1(),
                                )
                                .child(close),
                        )
                        .child(body)
                        .child(
                            div()
                                .pt(px(4.0))
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    label(hint.as_deref().unwrap_or(""), TypeRole::Meta, ink, a)
                                        .flex_1()
                                        .min_w(px(0.0)),
                                )
                                .child(action),
                        ),
                ),
        )
    }
}

#[cfg(test)]
#[path = "view_agent_tests.rs"]
mod tests;
