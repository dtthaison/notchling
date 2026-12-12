use gpui::{div, prelude::*, px, Context, Div, Window};
use notchling_kit::part::ButtonKind;
use notchling_kit::ui::{button, card, editor_field, label};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::action_cards::{
    answers, decide_request, editable_text, edited_payload, headline, judge_line, meta,
    revoke_request, table_rows, Answer, Shown,
};
use super::assistant::Page;
use super::assistant_tabs::{boxed, section, wrap};
use super::assistant_view::AssistantView;

fn field(name: &str, value: &str, a: Appearance) -> Div {
    div()
        .flex()
        .gap(px(8.0))
        .child(
            div()
                .w(px(64.0))
                .child(label(name, TypeRole::Meta, Ink::TextFaint, a)),
        )
        .child(wrap(value, TypeRole::Body, Ink::Text, a))
}

fn cell(text: &str, role: TypeRole, ink: Ink, a: Appearance) -> Div {
    div()
        .flex_1()
        .min_w(px(60.0))
        .child(label(text, role, ink, a))
}

fn shown_thing(shown: &Shown, a: Appearance) -> Div {
    match shown {
        Shown::Mail {
            to,
            cc,
            subject,
            body,
        } => {
            let mut mail = div().flex().flex_col().gap(px(4.0)).child(field(
                t::bots::assistant_action_mail_to(),
                &to.join(", "),
                a,
            ));
            if !cc.is_empty() {
                mail = mail.child(field(
                    t::bots::assistant_action_mail_cc(),
                    &cc.join(", "),
                    a,
                ));
            }
            mail.child(field(t::bots::assistant_action_mail_subject(), subject, a))
                .child(card(a).px(px(10.0)).py(px(8.0)).child(wrap(
                    body,
                    TypeRole::Body,
                    Ink::Text,
                    a,
                )))
        }
        Shown::Table { columns, rows } => {
            let head = div().flex().gap(px(8.0)).children(
                columns
                    .iter()
                    .map(|c| cell(c, TypeRole::Meta, Ink::TextFaint, a)),
            );
            let mut table = div().flex().flex_col().gap(px(4.0)).child(head);
            for row in rows.iter().take(table_rows(shown)) {
                table = table.child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .children(row.iter().map(|c| cell(c, TypeRole::Body, Ink::Text, a))),
                );
            }
            table
        }
        Shown::Text(text) => div().child(wrap(text, TypeRole::Body, Ink::Text, a)),
        Shown::Hidden => div(),
    }
}

fn kind_of(answer: Answer) -> ButtonKind {
    match answer {
        Answer::AllowOnce => ButtonKind::Primary,
        Answer::Deny => ButtonKind::Ghost,
        _ => ButtonKind::Secondary,
    }
}

impl AssistantView {
    pub(super) fn actions_tab(
        &self,
        page: &Page,
        window: &Window,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let shelf = &page.approvals;
        let mut out = div().flex().flex_col().gap(px(8.0));
        if shelf.cards.is_empty() {
            out = out.child(boxed(a).child(label(
                t::bots::assistant_actions_empty(),
                TypeRole::Body,
                Ink::TextMuted,
                a,
            )));
        }
        for c in &shelf.cards {
            let mut buttons = div().flex().flex_wrap().gap(px(6.0));
            for answer in answers(c) {
                let card_id = c.id.clone();
                let id = format!("bots-assistant-action-{}-{}", answer.key(), c.id);
                if answer == Answer::Edit {
                    let start = editable_text(&c.shown).unwrap_or_default().to_string();
                    let live = self.actions.is_some();
                    buttons = buttons.child(
                        button(
                            gpui::SharedString::from(id),
                            answer.word(),
                            kind_of(answer),
                            self.state(true),
                            a,
                        )
                        .when(live, |b| {
                            b.on_click(cx.listener(move |this, _, _, cx| {
                                this.editing = Some(card_id.clone());
                                this.action_draft = start.clone();
                                let text = start.clone();
                                this.action_text.update(cx, |e, cx| e.set_text(&text, cx));
                                cx.notify();
                            }))
                        }),
                    );
                    continue;
                }
                buttons = buttons.child(self.action_button(
                    id,
                    answer.word(),
                    kind_of(answer),
                    true,
                    a,
                    cx,
                    move |this| {
                        let p = this.page.as_ref()?;
                        let card = p.approvals.cards.iter().find(|x| x.id == card_id)?;
                        Some(decide_request(&p.bot, card, answer, ""))
                    },
                ));
            }
            let mut body = boxed(a)
                .child(label(&headline(c), TypeRole::Label, Ink::Text, a))
                .child(label(
                    &meta(c).join(" · "),
                    TypeRole::Meta,
                    Ink::TextFaint,
                    a,
                ))
                .child(shown_thing(&c.shown, a));
            if !c.plan.is_empty() {
                body = body.child(field(t::bots::assistant_action_plan(), &c.plan, a));
            }
            if let Some(line) = judge_line(c) {
                body = body.child(label(&line, TypeRole::Meta, Ink::TextFaint, a));
            }
            if self.editing.as_deref() == Some(c.id.as_str()) {
                let focused = self.action_text.read(cx).is_focused(window);
                let save_id = c.id.clone();
                body = body
                    .child(editor_field(&self.action_text, focused, a).w_full())
                    .child(div().flex().justify_end().child(self.action_button(
                        format!("bots-assistant-action-save-{}", c.id),
                        t::bots::assistant_action_save(),
                        ButtonKind::Primary,
                        true,
                        a,
                        cx,
                        move |this| {
                            let p = this.page.as_ref()?;
                            let card = p.approvals.cards.iter().find(|x| x.id == save_id)?;
                            edited_payload(&card.shown, &this.action_draft)?;
                            Some(decide_request(
                                &p.bot,
                                card,
                                Answer::Edit,
                                &this.action_draft,
                            ))
                        },
                    )));
            }
            out = out.child(body.child(buttons));
        }
        if !shelf.grants.is_empty() {
            let mut grants = boxed(a).child(section(t::bots::assistant_actions_grants(), a));
            for g in &shelf.grants {
                let gone = g.id.clone();
                let revoke = self.action_button(
                    format!("bots-assistant-grant-revoke-{}", g.id),
                    t::bots::assistant_action_revoke(),
                    ButtonKind::Ghost,
                    true,
                    a,
                    cx,
                    move |this| this.page.as_ref().map(|p| revoke_request(&p.bot, &gone)),
                );
                grants = grants.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(wrap(
                            &format!("{} · {} · {}", g.class, g.tool, g.target),
                            TypeRole::Body,
                            Ink::Text,
                            a,
                        ))
                        .child(revoke),
                );
            }
            out = out.child(grants);
        }
        out
    }
}
