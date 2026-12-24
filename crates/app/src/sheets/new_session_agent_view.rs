use gpui::{div, prelude::*, px, AnyElement, Context, Div, Stateful, Window};
use notchling_kit::metric::{CONTROL, RADIUS_MD};
use notchling_kit::ui::{hsla, label, KitStyled, TextEditorEvent};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::new_session_agent::AgentMode;
use super::settings_view::switch;
use super::view::{column_title, NewSessionView};
use crate::acting::Request;
use crate::cluster::view::field_box;

fn pick_row(id: String, title: &str, picked: bool, a: Appearance) -> Stateful<Div> {
    div()
        .id(gpui::SharedString::from(id))
        .w_full()
        .flex_shrink_0()
        .min_h(px(CONTROL))
        .px(px(10.0))
        .rounded(px(RADIUS_MD))
        .flex()
        .items_center()
        .cursor_pointer()
        .when(picked, |r| r.fill(Ink::Selection, a))
        .when(!picked, |r| {
            r.hover(move |s| s.bg(hsla(Ink::Raised.color(a))))
        })
        .child(label(title, TypeRole::Label, Ink::Text, a).elide())
}

fn meta_line(id: &'static str, text: &str, ink: Ink, a: Appearance) -> AnyElement {
    div()
        .id(id)
        .px(px(10.0))
        .child(label(text, TypeRole::Meta, ink, a))
        .into_any_element()
}

fn model_part(
    view: &NewSessionView,
    a: Appearance,
    window: &Window,
    cx: &mut Context<NewSessionView>,
) -> Vec<AnyElement> {
    let model = &view.model;
    let field = &model.agent.field;
    let mut rows: Vec<AnyElement> = Vec::new();
    rows.push(column_title(t::chat::sheet_agent_model(), a).into_any_element());
    if model.agent_models().is_empty() {
        let text = t::chat::sheet_agent_no_models();
        rows.push(meta_line("agent-no-models", text, Ink::Needs, a));
    }
    rows.push(
        field_box(
            &view.find_model,
            view.find_model.read(cx).is_focused(window),
            a,
        )
        .into_any_element(),
    );
    let found = model.model_rows();
    let enter = found.enter;
    for i in found.rows {
        let Some(name) = model.agent_models().get(i) else {
            continue;
        };
        rows.push(
            pick_row(
                format!("agent-model-{i}"),
                name,
                model.agent.model == Some(i),
                a,
            )
            .when(enter == Some(i) && model.agent.model != enter, |r| {
                r.fill(Ink::Raised, a)
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.model.pick_model(i);
                this.show_typed_model(cx);
                cx.notify();
            }))
            .into_any_element(),
        );
    }
    if found.more > 0 {
        let text = t::chat::sheet_agent_model_more(found.more as u64);
        rows.push(meta_line("agent-models-more", &text, Ink::TextFaint, a));
    }
    if let Some(name) = field.checking.clone().or(found.unlisted) {
        let detail = match (&field.checking, model.agent_endpoint()) {
            (Some(_), Some(endpoint)) => t::chat::sheet_agent_model_checking(endpoint),
            _ => t::chat::sheet_agent_model_use_detail().to_owned(),
        };
        rows.push(
            super::view::choice_row(
                "agent-model-typed",
                &t::chat::sheet_agent_model_use(&name),
                &detail,
                field.checking.is_some(),
                a,
            )
            .when(enter.is_none() && field.checking.is_none(), |r| {
                r.fill(Ink::Raised, a)
            })
            .on_click(cx.listener(|this, _, _, cx| this.check_model(cx)))
            .into_any_element(),
        );
    }
    if let Some(said) = &field.said {
        rows.push(meta_line("agent-model-said", said, Ink::Needs, a));
    }
    rows
}

impl NewSessionView {
    pub(super) fn show_typed_model(&self, cx: &mut Context<Self>) {
        let typed = self.model.agent.field.typed.clone();
        self.find_model.update(cx, |editor, cx| {
            if editor.text() != typed {
                editor.set_text(&typed, cx);
            }
        });
    }

    pub(super) fn model_field_event(&mut self, event: &TextEditorEvent, cx: &mut Context<Self>) {
        match event {
            TextEditorEvent::Changed => {
                let typed = self.find_model.read(cx).text().to_owned();
                if typed != self.model.agent.field.typed {
                    self.model.type_model(&typed);
                    self.show_typed_model(cx);
                }
            }
            TextEditorEvent::Submit => {
                let request = self.model.enter_model();
                self.ask_endpoint(request, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn check_model(&mut self, cx: &mut Context<Self>) {
        let request = self.model.check_model();
        self.ask_endpoint(request, cx);
        cx.notify();
    }

    fn ask_endpoint(&mut self, request: Option<Request>, cx: &mut Context<Self>) {
        self.show_typed_model(cx);
        let Some(request) = request else {
            return;
        };
        let named = |key: &str| request.args[key].as_str().unwrap_or_default().to_owned();
        let (endpoint, name) = (named("name"), named("model"));
        let (actions, store) = self.model_deps();
        cx.spawn(async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn(async move {
                    let reply = actions.send(&request);
                    if let Some(store) = store {
                        store.refresh_endpoints();
                    }
                    reply
                })
                .await;
            this.update(cx, |view, cx| {
                view.model.model_checked(&endpoint, &name, reply);
                view.show_typed_model(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

pub(super) fn options(
    view: &NewSessionView,
    a: Appearance,
    window: &Window,
    cx: &mut Context<NewSessionView>,
) -> Vec<AnyElement> {
    let model = &view.model;
    if !model.agent_selected() {
        return Vec::new();
    }
    let mut rows = model_part(view, a, window, cx);
    rows.push(column_title(t::chat::sheet_agent_mode(), a).into_any_element());
    for mode in AgentMode::ALL {
        rows.push(
            super::view::choice_row(
                format!("agent-mode-{}", mode.id()),
                mode.title(),
                mode.detail(),
                model.agent.mode == mode,
                a,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.model.set_mode(mode);
                cx.notify();
            }))
            .into_any_element(),
        );
    }
    if let Some(warning) = model.full_warning() {
        rows.push(
            div()
                .px(px(10.0))
                .child(label(warning, TypeRole::Meta, Ink::Needs, a))
                .into_any_element(),
        );
    }
    rows.push(
        div()
            .id("agent-network")
            .w_full()
            .flex_shrink_0()
            .min_h(px(CONTROL))
            .px(px(10.0))
            .pt(px(8.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .child(label(
                        t::chat::sheet_agent_network(),
                        TypeRole::Label,
                        Ink::Text,
                        a,
                    ))
                    .child(label(
                        t::chat::sheet_agent_network_detail(),
                        TypeRole::Meta,
                        Ink::TextFaint,
                        a,
                    )),
            )
            .child(
                switch("agent-network-switch".into(), model.agent.network, a).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.model.toggle_network();
                        cx.notify();
                    }),
                ),
            )
            .into_any_element(),
    );
    rows
}
