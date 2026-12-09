use gpui::{div, prelude::*, px, Context, Div, Entity, EventEmitter, Render, SharedString, Window};
use notchling_kit::metric::{RADIUS_CARD, SIDE_PADDING};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{
    button, editor_field, hsla, label, window_appearance, KitStyled, TextEditor, TextEditorEvent,
};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};
use notchling_local_api::ops;
use notchling_locale as t;
use serde_json::json;
use std::time::Duration;

use super::header::sheet_header;
use super::mcp_add::{presets, vault_names, Card, Fields, Form, Signin, Step};
use super::view::{Acts, Dismiss};
use crate::acting::{Control, Request};
use crate::mac::gate;

pub const WIDTH: f32 = 560.0;
const POLL: Duration = Duration::from_secs(2);

pub struct McpChanged;

pub struct McpAddView {
    card: Card,
    acts: Acts,
    name: Entity<TextEditor>,
    target: Entity<TextEditor>,
    args: Entity<TextEditor>,
    keys: Vec<Entity<TextEditor>>,
    poll: u64,
}

impl EventEmitter<Dismiss> for McpAddView {}
impl EventEmitter<McpChanged> for McpAddView {}

fn single(hint: &str, cx: &mut Context<McpAddView>) -> Entity<TextEditor> {
    cx.new(|cx| TextEditor::new(hint, 1, cx).single_line())
}

impl McpAddView {
    pub fn new(card: Card, acts: Acts, cx: &mut Context<Self>) -> McpAddView {
        let mut view = McpAddView::preview(card, acts, cx);
        view.ask_vault(cx);
        if let Step::SignIn(name, _) = view.card.step.clone() {
            view.start_login(name, cx);
        }
        view
    }

    pub fn preview(card: Card, acts: Acts, cx: &mut Context<Self>) -> McpAddView {
        let name = single("notion", cx);
        let target = single(t::chat::mcp_command_hint(), cx);
        let args = single(t::chat::mcp_args_hint(), cx);
        let mut view = McpAddView {
            card,
            acts,
            name,
            target,
            args,
            keys: Vec::new(),
            poll: 0,
        };
        for editor in [view.name.clone(), view.target.clone()] {
            cx.subscribe(&editor, |this, _, event: &TextEditorEvent, cx| {
                if matches!(event, TextEditorEvent::Submit) {
                    this.add_custom(cx);
                }
            })
            .detach();
        }
        for _ in 0..view.card.rows.len() {
            view.keys.push(single(t::chat::mcp_key_hint(), cx));
        }
        view
    }

    pub fn fill(&mut self, name: &str, target: &str, keys: &[&str], cx: &mut Context<Self>) {
        self.name.update(cx, |e, cx| e.set_text(name, cx));
        self.target.update(cx, |e, cx| e.set_text(target, cx));
        for (editor, key) in self.keys.iter().zip(keys) {
            editor.update(cx, |e, cx| e.set_text(key, cx));
        }
    }

    pub fn card(&self) -> &Card {
        &self.card
    }

    fn ask_vault(&mut self, cx: &mut Context<Self>) {
        if self.card.step != Step::Form {
            return;
        }
        let actions = self.acts.actions.clone();
        cx.spawn(async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn(async move {
                    actions.read(&Request {
                        op: ops::VAULT_LIST,
                        args: json!({}),
                    })
                })
                .await;
            this.update(cx, |view, cx| {
                if let Ok(reply) = reply {
                    view.card.vault = vault_names(&reply);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn fields(&self, cx: &Context<Self>) -> Fields {
        Fields {
            name: self.name.read(cx).text().to_owned(),
            target: self.target.read(cx).text().to_owned(),
            args: self.args.read(cx).text().to_owned(),
            keys: self
                .keys
                .iter()
                .map(|k| k.read(cx).text().to_owned())
                .collect(),
        }
    }

    fn gate(&self) -> Control {
        self.acts.acting().control()
    }

    fn add_custom(&mut self, cx: &mut Context<Self>) {
        if !self.gate().enabled {
            return;
        }
        let fields = self.fields(cx);
        match self.card.add_request(&fields) {
            Ok(request) => self.add(fields.name.trim().to_owned(), request, cx),
            Err(message) => {
                self.card.error = Some(message);
                cx.notify();
            }
        }
    }

    fn add_preset(&mut self, id: &'static str, cx: &mut Context<Self>) {
        if !self.gate().enabled {
            return;
        }
        let request = self.card.preset_request(id);
        self.add(id.to_owned(), request, cx);
    }

    fn add(&mut self, name: String, request: Request, cx: &mut Context<Self>) {
        if !self.card.begin() {
            return;
        }
        let actions = self.acts.actions.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { actions.send(&request) })
                .await;
            this.update(cx, |view, cx| {
                match result {
                    Ok(reply) => {
                        view.card.added(&name, &reply);
                        cx.emit(McpChanged);
                        if matches!(view.card.step, Step::SignIn(..)) {
                            view.start_login(name, cx);
                        }
                    }
                    Err(message) => view.card.failed(message),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn start_login(&mut self, name: String, cx: &mut Context<Self>) {
        self.poll += 1;
        let turn = self.poll;
        let login = self.card.login_request(&name);
        let actions = self.acts.actions.clone();
        cx.spawn(async move |this, cx| {
            let started = {
                let actions = actions.clone();
                cx.background_executor()
                    .spawn(async move { actions.send(&login) })
                    .await
            };
            if let Err(message) = started {
                this.update(cx, |view, cx| {
                    view.card.polled(&Err(message));
                    cx.notify();
                })
                .ok();
                return;
            }
            loop {
                cx.background_executor().timer(POLL).await;
                let Ok(request) = this.update(cx, |view, _| {
                    (view.poll == turn).then(|| view.card.poll_request(&name))
                }) else {
                    return;
                };
                let Some(request) = request else {
                    return;
                };
                let reply = {
                    let actions = actions.clone();
                    cx.background_executor()
                        .spawn(async move { actions.read(&request) })
                        .await
                };
                let more = this
                    .update(cx, |view, cx| {
                        let more = view.poll == turn && view.card.polled(&reply);
                        if view.poll == turn && !more {
                            cx.emit(McpChanged);
                        }
                        cx.notify();
                        more
                    })
                    .unwrap_or(false);
                if !more {
                    return;
                }
            }
        })
        .detach();
    }

    fn row_add(&mut self, cx: &mut Context<Self>) {
        self.card.add_row();
        self.keys.push(single(t::chat::mcp_key_hint(), cx));
        cx.notify();
    }

    fn row_remove(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.keys.len() {
            self.keys.remove(index);
        }
        self.card.remove_row(index);
        cx.notify();
    }

    fn choice_button(
        id: String,
        title: &str,
        selected: bool,
        a: Appearance,
    ) -> gpui::Stateful<Div> {
        let kind = if selected {
            ButtonKind::Secondary
        } else {
            ButtonKind::Ghost
        };
        button(SharedString::from(id), title, kind, PartState::Rest, a)
    }

    fn row(title: &str, body: impl IntoElement, a: Appearance) -> Div {
        div()
            .flex()
            .items_start()
            .gap(px(8.0))
            .child(label(title, TypeRole::Meta, Ink::TextMuted, a).w(px(84.0)))
            .child(div().flex_1().min_w(px(0.0)).child(body))
    }

    fn presets_block(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let control = self.gate();
        let busy = self.card.step != Step::Form;
        let state = if control.enabled && !busy {
            PartState::Rest
        } else {
            PartState::Disabled
        };
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(label(
                t::chat::mcp_presets(),
                TypeRole::Section,
                Ink::TextFaint,
                a,
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.0))
                    .children(presets().into_iter().map(|(id, title, url)| {
                        let item = button(
                            SharedString::from(format!("mcp-preset-{id}")),
                            &title,
                            ButtonKind::Secondary,
                            state,
                            a,
                        );
                        gate::tip_text(item, SharedString::from(url), a).when(
                            control.enabled && !busy,
                            |b| {
                                b.on_click(
                                    cx.listener(move |this, _, _, cx| this.add_preset(id, cx)),
                                )
                            },
                        )
                    })),
            )
    }

    fn kind_row(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let items = [
            (
                Form::Command,
                "mcp-kind-command",
                t::chat::mcp_kind_command(),
            ),
            (
                Form::Address,
                "mcp-kind-address",
                t::chat::mcp_kind_address(),
            ),
        ];
        let body =
            div()
                .flex()
                .gap(px(4.0))
                .children(items.into_iter().map(|(form, id, title)| {
                    Self::choice_button(id.to_owned(), title, self.card.form == form, a).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.card.pick_form(form);
                            this.keys.clear();
                            cx.notify();
                        }),
                    )
                }));
        Self::row(t::chat::mcp_kind(), body, a)
    }

    fn pairs_block(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let (title, add) = match self.card.form {
            Form::Command => (t::chat::mcp_env(), t::chat::mcp_add_variable()),
            Form::Address => (t::chat::mcp_headers(), t::chat::mcp_add_header()),
        };
        let mut column = div().flex().flex_col().gap(px(8.0));
        for (index, row) in self.card.rows.iter().enumerate() {
            let editor = self.keys.get(index).cloned();
            let chips = self.card.vault.iter().enumerate().map(|(n, entry)| {
                let picked = row.vault.as_deref() == Some(entry.as_str());
                let entry = entry.clone();
                Self::choice_button(format!("mcp-vault-{index}-{n}"), &entry.clone(), picked, a)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.card.pick_vault(index, &entry);
                        cx.notify();
                    }))
            });
            let remove = notchling_kit::ui::icon_button(
                SharedString::from(format!("mcp-row-remove-{index}")),
                Icon::Close,
                ButtonKind::Ghost,
                PartState::Rest,
                a,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.row_remove(index, cx)));
            column = column.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .children(
                                editor.map(|e| div().flex_1().child(editor_field(&e, false, a))),
                            )
                            .child(remove),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(4.0))
                            .child(label(
                                t::chat::mcp_from_vault(),
                                TypeRole::Meta,
                                Ink::TextFaint,
                                a,
                            ))
                            .children(chips)
                            .when(self.card.vault.is_empty(), |d| {
                                d.child(label(
                                    t::chat::mcp_no_vault(),
                                    TypeRole::Meta,
                                    Ink::TextMuted,
                                    a,
                                ))
                            }),
                    ),
            );
        }
        column = column.child(
            div().flex().child(
                button("mcp-row-add", add, ButtonKind::Ghost, PartState::Rest, a)
                    .on_click(cx.listener(|this, _, _, cx| this.row_add(cx))),
            ),
        );
        Self::row(title, column, a)
    }

    fn place_row(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let body =
            div()
                .flex()
                .flex_wrap()
                .gap(px(4.0))
                .children(self.card.places().into_iter().map(|place| {
                    Self::choice_button(
                        format!("mcp-where-{}", place.scope().word()),
                        place.title(),
                        self.card.place == place,
                        a,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.card.pick_place(place);
                        cx.notify();
                    }))
                }));
        Self::row(t::chat::mcp_where(), body, a)
    }

    fn custom_block(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let (target_title, args_row) = match self.card.form {
            Form::Command => (t::chat::mcp_command(), true),
            Form::Address => (t::chat::mcp_url(), false),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(label(
                t::chat::mcp_custom(),
                TypeRole::Section,
                Ink::TextFaint,
                a,
            ))
            .child(Self::row(
                t::chat::mcp_name(),
                editor_field(&self.name, false, a),
                a,
            ))
            .child(self.kind_row(a, cx))
            .child(Self::row(
                target_title,
                editor_field(&self.target, false, a),
                a,
            ))
            .when(args_row, |d| {
                d.child(Self::row(
                    t::chat::mcp_args(),
                    editor_field(&self.args, false, a),
                    a,
                ))
            })
            .child(self.pairs_block(a, cx))
            .child(self.place_row(a, cx))
    }

    fn sign_in_block(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let Step::SignIn(name, state) = &self.card.step else {
            return div();
        };
        let again = matches!(state, Signin::Failed(_));
        let name = name.clone();
        div().flex().items_center().gap(px(8.0)).when(again, |d| {
            d.child(
                button(
                    "mcp-sign-in",
                    t::chat::mcp_sign_in(),
                    ButtonKind::Secondary,
                    PartState::Rest,
                    a,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.card.step = Step::SignIn(name.clone(), Signin::Waiting);
                    this.start_login(name.clone(), cx);
                    cx.notify();
                })),
            )
        })
    }

    fn notes(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let ink = if self.card.problem() {
            Ink::Needs
        } else {
            Ink::Text
        };
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .children(
                self.card
                    .error
                    .as_deref()
                    .map(|text| label(text, TypeRole::Meta, Ink::Needs, a)),
            )
            .children(
                self.card
                    .status()
                    .map(|text| label(&text, TypeRole::Body, ink, a)),
            )
            .child(self.sign_in_block(a, cx))
            .child(label(
                t::chat::mcp_note(),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ))
    }

    fn footer(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let fields = self.fields(cx);
        let gated = self.gate();
        let control = Control {
            enabled: gated.enabled && self.card.ready(&fields),
            tooltip: gated.tooltip,
        };
        let go = button(
            "mcp-add-go",
            t::chat::mcp_add_go(),
            ButtonKind::Primary,
            gate::state(control),
            a,
        );
        let go = gate::tip(go, control, a).when(control.enabled, |b| {
            b.on_click(cx.listener(|this, _, _, cx| this.add_custom(cx)))
        });
        div()
            .flex_shrink_0()
            .px(px(SIDE_PADDING))
            .py(px(12.0))
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .border_t(px(1.0))
            .border_color(hsla(Ink::Hairline.color(a)))
            .child(go)
    }
}

impl Render for McpAddView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let a = window_appearance(window);
        let form = self.card.step == Step::Form || self.card.step == Step::Adding;
        let body = div()
            .id("mcp-add-body")
            .max_h(px(560.0))
            .overflow_y_scroll()
            .p(px(SIDE_PADDING))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .when(form, |d| {
                d.child(self.presets_block(a, cx))
                    .child(self.custom_block(a, cx))
            })
            .child(self.notes(a, cx));
        div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .rounded(px(RADIUS_CARD))
            .overflow_hidden()
            .fill(Ink::Window, a)
            .child(sheet_header(
                Icon::Plugin,
                t::chat::mcp_add_title(),
                Vec::new(),
                a,
                cx,
            ))
            .child(body)
            .when(self.card.step == Step::Form, |d| {
                d.child(self.footer(a, cx))
            })
    }
}
