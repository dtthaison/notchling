use std::sync::Arc;

use gpui::{div, prelude::*, px, AnyView, Context, Div, Render, Window};
use notchling_kit::metric::SPACE;
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button, card, label, window_appearance, KitPart, KitStyled};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;
use serde_json::Value;

use super::model::{rows, stacks, summary, ChecksModel, Dot, EvalRow, LayerRow, Load};
use super::renders::{model as fixture, sets as sets_fixture, VIEWS};
use super::sets::{Approval, Doing, SetRow, SetsModel};
use super::wire;
use crate::acting::{Acting, Request};
use crate::actions::{Actions, SendFailure};
use crate::sheets::agents::Page;
use crate::sheets::settings_view::SettingsView;
use crate::sheets::view::Acts;

#[path = "rules_view.rs"]
mod rules_view;
const UPGRADES_EVERY_SECS: u64 = 10;

pub struct ChecksView {
    model: ChecksModel,
    sets: SetsModel,
    actions: Option<Arc<Actions>>,
    rules: rules_view::RulesPane,
}

fn approval_dot(approval: Approval) -> Dot {
    match approval {
        Approval::Approved => Dot::Good,
        Approval::Changed => Dot::Partial,
        Approval::NotApproved => Dot::Missing,
        Approval::Invalid => Dot::Muted,
    }
}

fn ink(dot: Dot) -> Ink {
    match dot {
        Dot::Good => Ink::Done,
        Dot::Partial => Ink::Working,
        Dot::Missing => Ink::Needs,
        Dot::Muted => Ink::TextFaint,
    }
}

fn dot(d: Dot, a: Appearance) -> Div {
    div()
        .flex_shrink_0()
        .size(px(6.0))
        .rounded_full()
        .fill(ink(d), a)
}

fn layer_card(row: &LayerRow, a: Appearance) -> Div {
    let mut section = card(a)
        .p(px(SPACE[2]))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(dot(row.dot, a))
                .child(label(row.title, TypeRole::Heading, Ink::Text, a))
                .child(label(row.id, TypeRole::Meta, Ink::TextFaint, a)),
        );
    for item in &row.items {
        let mut line = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(dot(item.dot, a))
            .child(label(&item.title, TypeRole::Label, Ink::Text, a));
        if let Some(note) = &item.note {
            line = line.child(label(note, TypeRole::Meta, Ink::TextMuted, a));
        }
        let mut block = div().flex().flex_col().gap(px(2.0)).child(line);
        for e in &item.evidence {
            block = block.child(div().pl(px(14.0)).child(label(
                e,
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            )));
        }
        section = section.child(block);
    }
    section
}

impl ChecksView {
    pub fn live(actions: Arc<Actions>, cx: &mut Context<Self>) -> ChecksView {
        let mut view = ChecksView {
            model: ChecksModel::default(),
            sets: SetsModel::default(),
            actions: Some(actions),
            rules: Default::default(),
        };
        view.refresh(cx);
        view
    }

    pub fn fixed(model: ChecksModel) -> ChecksView {
        ChecksView {
            model,
            sets: SetsModel::default(),
            actions: None,
            rules: Default::default(),
        }
    }

    pub fn with_sets(mut self, sets: SetsModel) -> ChecksView {
        self.sets = sets;
        self
    }

    fn ask(
        &self,
        request: Request,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut ChecksView, Result<Value, SendFailure>) + 'static,
    ) {
        let Some(actions) = self.actions.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn(async move { actions.read_full(&request) })
                .await;
            this.update(cx, |view, cx| {
                done(view, reply);
                view.load_sets(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.model.load == Load::Idle {
            self.model.load = Load::Loading;
        }
        self.ask(wire::scorecards(), cx, |view, reply| match reply {
            Ok(reply) => view.model.set_cards(&reply),
            Err(failure) => view.model.failed(&failure.message),
        });
        self.ask(wire::gate_status(), cx, |view, reply| {
            if let Ok(reply) = reply {
                view.model.set_gate(&reply);
            }
        });
        self.ask(wire::mistakes(), cx, |view, reply| {
            if let Ok(reply) = reply {
                view.model.set_mistakes(&reply);
            }
        });
    }

    fn flip_gate(&mut self, cx: &mut Context<Self>) {
        let Some((project, on)) = self.model.begin_gate() else {
            return;
        };
        cx.notify();
        self.ask(wire::gate_set(&project, on), cx, |view, reply| {
            view.model.gated(reply.map_err(|f| f.message));
        });
    }

    fn flip_warm(&mut self, cx: &mut Context<Self>) {
        let Some((project, on)) = self.model.begin_warm() else {
            return;
        };
        cx.notify();
        self.ask(wire::warm_set(&project, on), cx, |view, reply| {
            view.model.gated(reply.map_err(|f| f.message));
        });
    }

    fn warm_row(
        &self,
        project: &str,
        state: PartState,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let text = if self.model.warm_is_on(project) {
            t::settings::checks_gate_warm_off()
        } else {
            t::settings::checks_gate_warm_on()
        };
        let mut flip = button("checks-gate-warm", text, ButtonKind::Secondary, state, a);
        if state == PartState::Rest {
            flip = flip.on_click(cx.listener(|this, _, _, cx| this.flip_warm(cx)));
        }
        let mut words = div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(label(
                t::settings::checks_gate_warm_title(),
                TypeRole::Label,
                Ink::Text,
                a,
            ))
            .child(label(
                t::settings::checks_gate_warm_note(),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ));
        if let Some(rate) = self.model.warm_rate_note(project) {
            words = words.child(label(&rate, TypeRole::Meta, Ink::TextFaint, a));
        }
        div()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(8.0))
            .pt(px(SPACE[2]))
            .child(words)
            .child(flip.flex_shrink_0())
    }

    fn gate_card(&self, project: &str, a: Appearance, cx: &mut Context<Self>) -> Div {
        let on = self.model.gate_is_on(project);
        let (text, kind) = if on {
            (t::settings::checks_gate_turn_off(), ButtonKind::Secondary)
        } else {
            (t::settings::checks_gate_turn_on(), ButtonKind::Primary)
        };
        let state = if self.model.gate_busy || self.actions.is_none() {
            PartState::Disabled
        } else {
            PartState::Rest
        };
        let mut flip = button("checks-gate", text, kind, state, a);
        if state == PartState::Rest {
            flip = flip.on_click(cx.listener(|this, _, _, cx| this.flip_gate(cx)));
        }
        let dot_kind = if on { Dot::Good } else { Dot::Muted };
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
                    .child(dot(dot_kind, a))
                    .child(label(
                        t::settings::checks_gate_title(),
                        TypeRole::Heading,
                        Ink::Text,
                        a,
                    )),
            )
            .child(label(
                &self.model.gate_intro(),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ));
        for line in self.model.gate_tools(project) {
            words = words.child(label(&line, TypeRole::Meta, Ink::TextFaint, a));
        }
        if let Some(note) = ChecksModel::gate_platform_note(cfg!(unix)) {
            words = words.child(label(note, TypeRole::Meta, Ink::Needs, a));
        }
        if on && self.model.needs_slot() {
            words = words.child(label(
                t::settings::checks_gate_needs_hook(),
                TypeRole::Meta,
                Ink::Needs,
                a,
            ));
        }
        let row = div()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(8.0))
            .child(words)
            .child(flip.flex_shrink_0());
        let gated = card(a).p(px(SPACE[2])).flex().flex_col().child(row);
        if on {
            gated.child(self.warm_row(project, state, a, cx))
        } else {
            gated
        }
    }

    fn mistakes_card(&self, project: &str, a: Appearance) -> Div {
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(label(
                t::settings::checks_mistakes_title(),
                TypeRole::Heading,
                Ink::Text,
                a,
            ))
            .child(label(
                t::settings::checks_mistakes_intro(),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ));
        let rows = self.model.mistakes_of(project);
        if rows.is_empty() {
            body = body.child(label(
                t::settings::checks_mistakes_none(),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ));
        }
        for row in rows {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(dot(row.dot, a))
                    .child(label(&row.fingerprint, TypeRole::Label, Ink::Text, a).elide())
                    .child(
                        label(&row.line, TypeRole::Meta, Ink::TextFaint, a)
                            .flex_1()
                            .min_w(px(0.0))
                            .elide(),
                    ),
            );
        }
        card(a).p(px(SPACE[2])).child(body)
    }

    fn load_upgrades(&mut self, project: String, cx: &mut Context<Self>) {
        let Some(actions) = self.actions.clone() else {
            return;
        };
        if !self.model.begin_upgrades(&project) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let request = wire::upgrades(&project);
            let reply = cx
                .background_executor()
                .spawn(async move { actions.read_full(&request) })
                .await;
            let again = this
                .update(cx, |view, cx| {
                    match reply {
                        Ok(reply) => view.model.set_upgrades(&project, &reply),
                        Err(e) => view.model.upgrades_failed(&project, &e.message),
                    }
                    cx.notify();
                    view.model.upgrades_moving() && view.project().as_deref() == Some(&project)
                })
                .unwrap_or(false);
            if again {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(UPGRADES_EVERY_SECS))
                    .await;
                this.update(cx, |view, cx| {
                    if view.project().as_deref() == Some(&project) {
                        view.load_upgrades(project, cx);
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    fn start_upgrade(&mut self, job: String, open: bool, cx: &mut Context<Self>) {
        let (Some(actions), Some(project)) =
            (self.actions.clone(), self.model.upgrades_for.clone())
        else {
            return;
        };
        self.model.upgrade_busy = true;
        self.model.upgrade_error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let request = if open {
                wire::upgrade_open(&project, &job)
            } else {
                wire::upgrade_start(&project, &job)
            };
            let sent = cx
                .background_executor()
                .spawn(async move { actions.send_full(&request) })
                .await;
            this.update(cx, |view, cx| {
                if let Err(e) = sent {
                    view.model.upgrades_failed(&project, &e.message);
                }
                view.load_upgrades(project, cx);
            })
            .ok();
        })
        .detach();
    }

    fn upgrades_card(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(label(
                t::settings::checks_upgrades_title(),
                TypeRole::Heading,
                Ink::Text,
                a,
            ))
            .child(label(
                t::settings::checks_upgrades_intro(),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ));
        if let Some(error) = &self.model.upgrade_error {
            body = body.child(label(error, TypeRole::Meta, Ink::TextMuted, a));
        }
        let shown = self.model.upgrades_for.is_some() && self.model.upgrades_for == self.project();
        if shown && self.model.upgrades.is_empty() {
            body = body.child(label(
                t::settings::checks_upgrades_none(),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ));
        }
        for row in &self.model.upgrades {
            let mut line = div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(dot(row.dot, a))
                .child(label(&row.job, TypeRole::Label, Ink::Text, a).flex_shrink_0())
                .child(
                    label(&row.line, TypeRole::Meta, Ink::TextFaint, a)
                        .flex_1()
                        .min_w(px(0.0))
                        .elide(),
                );
            if let Some(state) = row.state {
                line = line.child(label(state, TypeRole::Meta, Ink::TextMuted, a));
            }
            if let Some(error) = &row.error {
                line = line.child(label(error, TypeRole::Meta, Ink::TextFaint, a));
            }
            if let Some(pull) = &row.pull {
                line = line.child(label(pull, TypeRole::Meta, Ink::TextMuted, a));
            }
            if row.pullable {
                let state = if self.model.upgrade_busy || self.actions.is_none() {
                    PartState::Disabled
                } else {
                    PartState::Rest
                };
                let id = gpui::SharedString::from(format!("checks-upgrade-pull-{}", row.job));
                let mut open = button(
                    id,
                    t::settings::checks_upgrades_open_pull(),
                    ButtonKind::Secondary,
                    state,
                    a,
                );
                if state == PartState::Rest {
                    let job = row.job.clone();
                    open =
                        open.on_click(cx.listener(move |this, _, _, cx| {
                            this.start_upgrade(job.clone(), true, cx)
                        }));
                }
                line = line.child(open.flex_shrink_0());
            }
            if row.startable {
                let state = if self.model.upgrade_busy || self.actions.is_none() {
                    PartState::Disabled
                } else {
                    PartState::Rest
                };
                let id = gpui::SharedString::from(format!("checks-upgrade-{}", row.job));
                let mut start = button(
                    id,
                    t::settings::checks_upgrades_start(),
                    ButtonKind::Secondary,
                    state,
                    a,
                );
                if state == PartState::Rest {
                    let job = row.job.clone();
                    start = start.on_click(cx.listener(move |this, _, _, cx| {
                        this.start_upgrade(job.clone(), false, cx)
                    }));
                }
                line = line.child(start.flex_shrink_0());
            }
            body = body.child(line);
        }
        card(a).p(px(SPACE[2])).child(body)
    }

    fn project(&self) -> Option<String> {
        self.model
            .card()
            .map(|c| c.project.clone())
            .or_else(|| self.model.chosen.clone())
    }

    fn load_sets(&mut self, cx: &mut Context<Self>) {
        let Some(actions) = self.actions.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let Ok(Some(project)) = this.update(cx, |view, _| view.project()) else {
                return;
            };
            this.update(cx, |view, cx| {
                if view.model.wants_upgrades(&project) {
                    view.load_upgrades(project.clone(), cx);
                }
                view.load_rules(project.clone(), cx);
                view.sets.begin_load(&project);
                cx.notify();
            })
            .ok();
            let request = wire::config(&project);
            let reply = cx
                .background_executor()
                .spawn(async move { actions.read_full(&request) })
                .await;
            this.update(cx, |view, cx| {
                view.sets.loaded(&project, reply.map_err(|f| f.message));
                cx.notify();
            })
            .ok();
            let Ok(Some(actions)) = this.update(cx, |view, _| view.actions.clone()) else {
                return;
            };
            let request = wire::evals(&project);
            let reply = cx
                .background_executor()
                .spawn(async move { actions.read_full(&request) })
                .await;
            this.update(cx, |view, cx| {
                view.model.set_evals(&project, reply.map_err(|f| f.message));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn run_eval(&mut self, eval: String, cx: &mut Context<Self>) {
        let Some(actions) = self.actions.clone() else {
            return;
        };
        let Some(project) = self.project() else {
            return;
        };
        if !self.model.begin_eval() {
            return;
        }
        cx.notify();
        let request = wire::eval_run(&project, &eval);
        let eval_id = eval;
        cx.spawn(async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn(async move { actions.send_full(&request) })
                .await;
            this.update(cx, |view, cx| {
                view.model.eval_started(
                    reply.map_err(|f| super::model::eval_failure(&eval_id, f.data.as_ref())),
                );
                view.load_sets(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn eval_row(&self, i: usize, row: &EvalRow, a: Appearance, cx: &mut Context<Self>) -> Div {
        let state = if row.runnable && !self.model.eval_busy && self.actions.is_some() {
            PartState::Rest
        } else {
            PartState::Disabled
        };
        let mut run = button(
            ("checks-eval-run", i),
            t::settings::checks_evals_run(),
            ButtonKind::Secondary,
            state,
            a,
        );
        if state == PartState::Rest {
            let id = row.id.clone();
            run = run.on_click(cx.listener(move |this, _, _, cx| this.run_eval(id.clone(), cx)));
        }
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
                    .child(dot(row.dot, a))
                    .child(label(&row.id, TypeRole::Label, Ink::Text, a))
                    .child(label(&row.subject, TypeRole::Meta, Ink::TextFaint, a)),
            );
        if !row.line.is_empty() {
            words = words.child(label(&row.line, TypeRole::Meta, Ink::TextFaint, a));
        }
        div()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(8.0))
            .child(words)
            .child(run.flex_shrink_0())
    }

    fn evals_card(&self, project: &str, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(label(
                t::settings::checks_evals_title(),
                TypeRole::Heading,
                Ink::Text,
                a,
            ))
            .child(label(
                t::settings::checks_evals_intro(),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ));
        let rows = self.model.evals_of(project);
        if rows.is_empty() {
            body = body.child(label(
                t::settings::checks_evals_none(),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ));
        }
        for (i, row) in rows.iter().enumerate() {
            body = body.child(self.eval_row(i, row, a, cx));
        }
        if let Some(error) = &self.model.eval_error {
            body = body.child(label(error, TypeRole::Meta, Ink::Needs, a));
        }
        card(a).p(px(SPACE[2])).child(body)
    }

    fn act(&mut self, name: &str, doing: Doing, cx: &mut Context<Self>) {
        let Some(actions) = self.actions.clone() else {
            return;
        };
        let Some((project, set, hash)) = self.sets.begin(name, doing) else {
            return;
        };
        cx.notify();
        let request = match doing {
            Doing::Approving => wire::approve(&project, &set, &hash),
            Doing::Running => wire::run(&project, &set),
        };
        cx.spawn(async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn(async move { actions.send_full(&request) })
                .await;
            this.update(cx, |view, cx| {
                view.sets.finished(reply.map_err(|f| f.message));
                view.load_sets(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn set_card(&self, i: usize, set: &SetRow, a: Appearance, cx: &mut Context<Self>) -> Div {
        let doing = self.sets.doing(&set.name);
        let idle = self.sets.busy.is_none();
        let state = if set.approval == Approval::Invalid {
            set.error
                .as_deref()
                .map(|why| format!("{} · {why}", set.approval.word()))
                .unwrap_or_else(|| set.approval.word().to_owned())
        } else {
            set.approval.word().to_owned()
        };
        let mut buttons = div().flex().items_center().gap(px(6.0));
        if let Some(doing) = doing {
            let word = match doing {
                Doing::Approving => t::settings::checks_set_approving(),
                Doing::Running => t::settings::checks_set_running(),
            };
            buttons = buttons.child(label(word, TypeRole::Meta, Ink::TextMuted, a));
        }
        if set.can_approve() {
            let name = set.name.clone();
            let part = if idle {
                PartState::Rest
            } else {
                PartState::Disabled
            };
            let mut approve = button(
                ("checks-set-approve", i),
                t::settings::checks_set_approve(),
                ButtonKind::Primary,
                part,
                a,
            );
            if idle {
                approve = approve.on_click(
                    cx.listener(move |this, _, _, cx| this.act(&name, Doing::Approving, cx)),
                );
            }
            buttons = buttons.child(approve);
        }
        if set.can_run() {
            let name = set.name.clone();
            let part = if idle {
                PartState::Rest
            } else {
                PartState::Disabled
            };
            let mut run = button(
                ("checks-set-run", i),
                t::settings::checks_set_run(),
                ButtonKind::Secondary,
                part,
                a,
            );
            if idle {
                run = run.on_click(
                    cx.listener(move |this, _, _, cx| this.act(&name, Doing::Running, cx)),
                );
            }
            buttons = buttons.child(run);
        }
        let head = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(dot(approval_dot(set.approval), a))
            .child(label(&set.name, TypeRole::Heading, Ink::Text, a))
            .child(label(&state, TypeRole::Meta, Ink::TextMuted, a));
        let mut section = card(a)
            .p(px(SPACE[2]))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(head)
                    .child(buttons),
            );
        for step in &set.steps {
            section = section.child(div().pl(px(14.0)).child(label(
                step,
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            )));
        }
        let ink = match set.current_last() {
            Some(last) if !last.passed() => Ink::Needs,
            _ => Ink::TextMuted,
        };
        section.child(label(&set.last_line(), TypeRole::Label, ink, a))
    }

    fn sets_section(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut section = div().flex().flex_col().gap(px(8.0)).child(label(
            t::settings::checks_sets(),
            TypeRole::Heading,
            Ink::Text,
            a,
        ));
        if let Some(note) = &self.sets.note {
            section = section.child(label(note, TypeRole::Label, Ink::Needs, a));
        }
        if let Load::Failed(why) = &self.sets.load {
            return section.child(label(
                &t::settings::checks_sets_failed(why),
                TypeRole::Label,
                Ink::Needs,
                a,
            ));
        }
        if self.sets.sets.is_empty() && self.sets.load == Load::Ready && !self.sets.found {
            return section.child(label(
                t::settings::checks_sets_none(),
                TypeRole::Label,
                Ink::TextMuted,
                a,
            ));
        }
        for (i, set) in self.sets.sets.iter().enumerate() {
            section = section.child(self.set_card(i, set, a, cx));
        }
        section
    }

    fn rescan(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.model.begin_scan() else {
            return;
        };
        cx.notify();
        self.ask(wire::scan(&project), cx, |view, reply| {
            view.model.scanned(reply.map_err(|f| f.message));
        });
    }

    fn detached(&self) -> bool {
        matches!(&self.model.load, Load::Failed(why) if Some(why.as_str()) == Acting::Detached.message())
    }

    fn picker(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut row = div().flex().flex_wrap().gap(px(6.0));
        let chosen = self.model.chosen.clone();
        for (i, project) in self.model.projects().into_iter().enumerate() {
            let kind = if chosen.as_deref() == Some(project.as_str()) {
                ButtonKind::Primary
            } else {
                ButtonKind::Secondary
            };
            let name = project.rsplit('/').next().unwrap_or(&project).to_owned();
            let target = project.clone();
            row = row.child(
                button(("checks-project", i), &name, kind, PartState::Rest, a).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.model.choose(&target);
                        this.load_sets(cx);
                        cx.notify();
                    }),
                ),
            );
        }
        row
    }
}

impl Render for ChecksView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let a = window_appearance(window);
        let mut page = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(label(
                t::settings::checks_title(),
                TypeRole::Heading,
                Ink::Text,
                a,
            ))
            .child(label(
                t::settings::checks_intro(),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ));
        if let Load::Failed(why) = &self.model.load {
            let text = if self.detached() {
                t::settings::checks_detached().to_owned()
            } else {
                t::settings::checks_read_failed(why)
            };
            page = page.child(label(&text, TypeRole::Label, Ink::Needs, a));
        }
        let Some(card) = self.model.card().cloned() else {
            let text = if self.model.load == Load::Loading {
                t::settings::checks_scanning()
            } else {
                t::settings::checks_none()
            };
            return page
                .child(label(text, TypeRole::Label, Ink::TextMuted, a))
                .part("Checks Page", a, cx);
        };
        page = page.child(self.picker(a, cx));
        let state = if self.model.scanning {
            PartState::Disabled
        } else {
            PartState::Rest
        };
        let mut rescan = button(
            "checks-rescan",
            t::settings::checks_rescan(),
            ButtonKind::Secondary,
            state,
            a,
        );
        if !self.model.scanning {
            rescan = rescan.on_click(cx.listener(|this, _, _, cx| this.rescan(cx)));
        }
        let mut head = div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(label(&card.project, TypeRole::Heading, Ink::Text, a))
            .child(label(&summary(&card), TypeRole::Label, Ink::TextMuted, a))
            .child(label(&stacks(&card), TypeRole::Meta, Ink::TextFaint, a));
        if let Some(at) = &card.scanned_at {
            head = head.child(label(
                &t::settings::checks_scanned_at(at),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ));
        }
        if card.files_cut {
            head = head.child(label(
                t::settings::checks_cut(),
                TypeRole::Meta,
                Ink::Needs,
                a,
            ));
        }
        page = page.child(
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap(px(8.0))
                .child(head)
                .child(rescan),
        );
        page = page.child(self.rules_card(a, cx));
        page = page.child(self.gate_card(&card.project, a, cx));
        page = page.child(self.mistakes_card(&card.project, a));
        page = page.child(self.evals_card(&card.project, a, cx));
        page = page.child(self.upgrades_card(a, cx));
        if self.model.scanning {
            page = page.child(label(
                t::settings::checks_scanning(),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ));
        }
        page = page.child(self.sets_section(a, cx));
        for row in rows(&card) {
            page = page.child(layer_card(&row, a));
        }
        page.part("Checks Page", a, cx)
    }
}

pub fn build_render(name: &str, cx: &mut gpui::App) -> Option<AnyView> {
    if !VIEWS.iter().any(|v| v.name == name) {
        return None;
    }
    let acts = Acts {
        actions: Arc::new(Actions::fixed(Acting::Off)),
        sessions: None,
    };
    let checks = cx.new(|_| ChecksView::fixed(fixture()).with_sets(sets_fixture()));
    Some(
        cx.new(|_| {
            SettingsView::new(None, acts)
                .with_page(Page::Checks)
                .with_checks(checks)
        })
        .into(),
    )
}
