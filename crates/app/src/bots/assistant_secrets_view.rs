use gpui::{div, prelude::*, px, Context, Div};
use notchling_kit::part::ButtonKind;
use notchling_kit::ui::{card, label};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::assistant_secrets::{
    pending_line, revoke_request, rule_ink, rule_lines, secrets, secrets_request,
};
use super::assistant_view::AssistantView;

fn boxed(a: Appearance) -> Div {
    card(a)
        .px(px(12.0))
        .py(px(10.0))
        .flex()
        .flex_col()
        .gap(px(4.0))
}

fn title(text: &str, a: Appearance) -> Div {
    label(text, TypeRole::Section, Ink::TextFaint, a)
}

impl AssistantView {
    pub(super) fn load_secrets(&mut self, cx: &mut Context<Self>) {
        let (Some(actions), Some(page)) = (self.actions.clone(), self.page.as_ref()) else {
            return;
        };
        let request = secrets_request(&page.bot);
        cx.spawn(async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn(async move { actions.read(&request) })
                .await;
            this.update(cx, |view, cx| {
                view.secrets = reply.ok().map(|v| secrets(&v));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn secrets_section(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let Some(found) = &self.secrets else {
            return div();
        };
        let mut out = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .pt(px(8.0))
            .child(title(t::bots::secrets_uses_title(), a));
        if found.rules.is_empty() {
            out = out.child(boxed(a).child(label(
                t::bots::secrets_empty(),
                TypeRole::Body,
                Ink::TextMuted,
                a,
            )));
        }
        let now = self.now();
        let offset = notchling_engine::pages::clock::local_offset_secs(now as f64 / 1000.0);
        for rule in &found.rules {
            let entry = rule.entry.clone();
            let revoke = self.action_button(
                format!(
                    "bots-assistant-secret-revoke-{}-{}",
                    rule.entry, rule.connector
                ),
                t::bots::secrets_revoke(),
                ButtonKind::Secondary,
                true,
                a,
                cx,
                move |this| this.page.as_ref().map(|p| revoke_request(&p.bot, &entry)),
            );
            let mut text = div()
                .flex_1()
                .min_w(px(160.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(Self::dot(rule_ink(rule), a))
                        .child(label(&rule.entry, TypeRole::Label, Ink::Text, a)),
                );
            let day = |at: i64| {
                crate::chat::message_meta::date_text(
                    now as f64 / 1000.0,
                    at as f64 / 1000.0,
                    offset,
                )
            };
            text = text.child(label(
                &rule_lines(rule, now, &day).join(" · "),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ));
            if rule.tainted {
                text = text.child(label(
                    t::bots::secrets_tainted(),
                    TypeRole::Meta,
                    Ink::Expired,
                    a,
                ));
            }
            out = out.child(
                boxed(a).child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_start()
                        .gap(px(8.0))
                        .child(text)
                        .child(revoke),
                ),
            );
        }
        if !found.pending.is_empty() {
            let mut b = boxed(a);
            for p in &found.pending {
                b = b.child(label(&pending_line(p), TypeRole::Body, Ink::Needs, a));
            }
            out = out
                .child(title(t::bots::secrets_pending_title(), a))
                .child(b);
        }
        if !found.owned.is_empty() {
            let mut b = boxed(a);
            for entry in &found.owned {
                b = b.child(label(entry, TypeRole::Body, Ink::Text, a));
            }
            out = out.child(title(t::bots::secrets_owned_title(), a)).child(b);
        }
        out
    }
}
