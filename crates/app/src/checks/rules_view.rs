use gpui::{div, prelude::*, px, Context, Div};
use notchling_kit::metric::SPACE;
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button, card, label};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::ChecksView;
use crate::checks::model::Dot;
use crate::checks::rules::{self as model, Refusal, RuleRow, Rules};
use crate::checks::wire;

#[derive(Default)]
pub struct RulesPane {
    pub for_project: Option<String>,
    pub rules: Option<Rules>,
    pub busy: bool,
    pub error: Option<String>,
    pub refusal: Option<Refusal>,
}

impl ChecksView {
    pub(super) fn load_rules(&mut self, project: String, cx: &mut Context<Self>) {
        let Some(actions) = self.actions.clone() else {
            return;
        };
        if self.rules.for_project.as_deref() != Some(project.as_str()) {
            self.rules = RulesPane {
                for_project: Some(project.clone()),
                ..RulesPane::default()
            };
        }
        cx.spawn(async move |this, cx| {
            let request = wire::rules(&project);
            let reply = cx
                .background_executor()
                .spawn(async move { actions.read_full(&request) })
                .await;
            this.update(cx, |view, cx| {
                if view.rules.for_project.as_deref() != Some(project.as_str()) {
                    return;
                }
                match reply {
                    Ok(reply) => {
                        view.rules.rules = model::parse(&reply);
                        view.rules.error = None;
                    }
                    Err(e) => view.rules.error = Some(e.message),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn flip_rule(&mut self, id: String, on: bool, cx: &mut Context<Self>) {
        let Some(project) = self.rules.for_project.clone() else {
            return;
        };
        let request = wire::rule_set(&project, &id, !on, on);
        self.send_rule(id, request, cx);
    }

    fn renew_rule(&mut self, id: String, bot: String, cx: &mut Context<Self>) {
        let Some(project) = self
            .rules
            .rules
            .as_ref()
            .and_then(|r| r.bot_project.clone())
        else {
            return;
        };
        let request = wire::bot_renew(&project, &bot);
        self.send_rule(id, request, cx);
    }

    fn send_rule(&mut self, id: String, request: crate::acting::Request, cx: &mut Context<Self>) {
        let Some(actions) = self.actions.clone() else {
            return;
        };
        self.rules.busy = true;
        self.rules.error = None;
        self.rules.refusal = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let sent = cx
                .background_executor()
                .spawn(async move { actions.send_full(&request) })
                .await;
            this.update(cx, |view, cx| {
                view.rules.busy = false;
                if let Err(e) = sent {
                    view.rules.refusal = Some(Refusal {
                        rule: id,
                        message: e.message,
                    });
                }
                view.refresh(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn rule_row(&self, i: usize, row: &RuleRow, a: Appearance, cx: &mut Context<Self>) -> Div {
        let dot = if row.broken {
            Dot::Missing
        } else if row.on {
            Dot::Good
        } else {
            Dot::Muted
        };
        let mut words = div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(super::dot(dot, a))
                    .child(label(
                        model::title(&row.id).unwrap_or_default(),
                        TypeRole::Label,
                        Ink::Text,
                        a,
                    )),
            )
            .child(label(
                model::detail(&row.id).unwrap_or_default(),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ));
        if let Some(line) = model::feature_line(&row.feature) {
            words = words.child(label(&line, TypeRole::Meta, Ink::TextFaint, a));
        }
        if let Some(broken) = row.broken_line() {
            words = words.child(label(broken, TypeRole::Meta, Ink::Needs, a));
        }
        for tool in &row.tools {
            words = words.child(label(
                &model::tool_line(tool),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ));
        }
        if let Some(refused) = model::refusal_for(self.rules.refusal.as_ref(), &row.id) {
            words = words.child(label(refused, TypeRole::Meta, Ink::Needs, a));
        }
        let mut line = div()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(8.0))
            .pt(px(6.0))
            .child(words);
        let state = if self.rules.busy || self.actions.is_none() {
            PartState::Disabled
        } else {
            PartState::Rest
        };
        if let Some(bot) = row.renew.clone() {
            let mut renew = button(
                ("checks-rule-renew", i),
                t::settings::checks_rules_renew(),
                ButtonKind::Secondary,
                state,
                a,
            );
            if state == PartState::Rest {
                let id = row.id.clone();
                renew =
                    renew.on_click(cx.listener(move |this, _, _, cx| {
                        this.renew_rule(id.clone(), bot.clone(), cx)
                    }));
            }
            line = line.child(renew.flex_shrink_0());
        }
        if row.switchable() {
            let text = if row.on {
                t::settings::checks_gate_turn_off()
            } else {
                t::settings::checks_gate_turn_on()
            };
            let mut flip = button(("checks-rule", i), text, ButtonKind::Secondary, state, a);
            if state == PartState::Rest {
                let id = row.id.clone();
                let on = row.on;
                flip = flip.on_click(
                    cx.listener(move |this, _, _, cx| this.flip_rule(id.clone(), on, cx)),
                );
            }
            line = line.child(flip.flex_shrink_0());
        }
        line
    }

    pub(super) fn rules_card(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(label(
                t::settings::checks_rules_title(),
                TypeRole::Heading,
                Ink::Text,
                a,
            ))
            .child(label(
                t::settings::checks_rules_intro(),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ));
        match &self.rules.rules {
            Some(rules) => {
                for (i, row) in rules.rows.iter().enumerate() {
                    body = body.child(self.rule_row(i, row, a, cx));
                }
            }
            None => {
                body = body.child(label(
                    t::settings::checks_rules_none(),
                    TypeRole::Meta,
                    Ink::TextMuted,
                    a,
                ));
            }
        }
        body = body.child(label(
            t::settings::checks_rules_hard(),
            TypeRole::Meta,
            Ink::TextMuted,
            a,
        ));
        if let Some(error) = &self.rules.error {
            body = body.child(label(error, TypeRole::Meta, Ink::Needs, a));
        }
        card(a).p(px(SPACE[2])).child(body)
    }
}
