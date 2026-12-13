use gpui::{div, prelude::*, px, Context, Div, SharedString};
use notchling_kit::metric::{RADIUS_SM, SPACE};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button, hsla, label, sidebar_item, KitStyled};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::items::{cycle, cycle_state, RowAction, WorkBoard, WorkGroup, WorkRow};
use super::view::BotsView;

pub(super) fn dot(ink: Ink, a: Appearance) -> Div {
    div()
        .flex_shrink_0()
        .size(px(8.0))
        .rounded_full()
        .fill(ink, a)
}

pub(super) fn words_box(heading: &str, note: Option<&str>, text: &str, a: Appearance) -> Div {
    let mut head =
        div()
            .flex()
            .flex_col()
            .child(label(heading, TypeRole::Label, Ink::TextMuted, a));
    if let Some(note) = note {
        head = head.child(label(note, TypeRole::Meta, Ink::TextFaint, a));
    }
    div()
        .flex()
        .flex_col()
        .gap(px(SPACE[0]))
        .px(px(SPACE[1]))
        .py(px(SPACE[1]))
        .rounded(px(RADIUS_SM))
        .border(px(1.0))
        .border_color(hsla(Ink::Hairline.color(a)))
        .fill(Ink::Raised, a)
        .child(head)
        .child(label(text, TypeRole::Body, Ink::Text, a))
}

impl BotsView {
    fn filter_buttons(&self, work: &WorkBoard, a: Appearance, cx: &mut Context<Self>) -> Div {
        let project = match &self.filter.project {
            Some(name) => t::bots::work_filter_project(name),
            None => t::bots::work_filter_projects().to_owned(),
        };
        let state = match self.filter.state {
            Some(shown) => t::bots::work_filter_state(shown.word()),
            None => t::bots::work_filter_states().to_owned(),
        };
        let bot = match &self.filter.bot {
            Some(name) => t::bots::work_filter_bot(name),
            None => t::bots::work_filter_bots().to_owned(),
        };
        let projects = work.projects();
        let bots = work.bots();
        let ghost = |id: &'static str, text: String| {
            button(
                SharedString::from(id),
                text.as_str(),
                ButtonKind::Ghost,
                PartState::Rest,
                a,
            )
        };
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.0))
            .child(
                ghost("bots-work-filter-project", project).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.filter.project = cycle(&projects, this.filter.project.as_ref());
                        cx.notify();
                    },
                )),
            )
            .child(ghost("bots-work-filter-state", state).on_click(cx.listener(
                |this, _, _, cx| {
                    this.filter.state = cycle_state(this.filter.state);
                    cx.notify();
                },
            )))
            .child(ghost("bots-work-filter-bot", bot).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.filter.bot = cycle(&bots, this.filter.bot.as_ref());
                    cx.notify();
                },
            )))
    }

    fn work_buttons(&self, row: &WorkRow, a: Appearance, cx: &mut Context<Self>) -> Div {
        let live = self.actions.is_some();
        let state = if live {
            PartState::Rest
        } else {
            PartState::Disabled
        };
        let mut out = div().flex().flex_shrink_0().gap(px(4.0));
        for action in row.actions() {
            let id = SharedString::from(format!("bots-work-{}-{}", action.key(), row.id));
            let item = row.id.clone();
            let one = button(id, action.word(), ButtonKind::Ghost, state, a).when(live, |b| {
                b.on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    match action {
                        RowAction::OpenPlan => this.open_room(&item, cx),
                        other => this.work_act(other, &item, cx),
                    }
                }))
            });
            out = out.child(one);
        }
        out
    }

    fn work_row(&self, row: &WorkRow, a: Appearance, cx: &mut Context<Self>) -> impl IntoElement {
        let now = self.now();
        let mut head = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(dot(row.shown.ink(), a));
        if let Some(issue) = row.issue_line() {
            head = head.child(label(&issue, TypeRole::Meta, Ink::TextMuted, a));
        }
        if !row.agent_title {
            head = head.child(div().flex_1().min_w(px(0.0)).child(label(
                &row.title,
                TypeRole::Body,
                Ink::Text,
                a,
            )));
        } else {
            head = head.child(div().flex_1());
        }
        head = head.child(label(&row.in_state(now), TypeRole::Meta, Ink::TextMuted, a));
        if row.held {
            head = head.child(label(t::bots::work_held(), TypeRole::Meta, Ink::Needs, a));
        }
        let mut facts = div().flex().flex_wrap().items_center().gap(px(8.0));
        facts = facts.child(label(&row.project, TypeRole::Meta, Ink::TextFaint, a));
        if let Some(bot) = &row.bot {
            facts = facts.child(label(bot, TypeRole::Meta, Ink::TextMuted, a));
        }
        if let (Some(step), Some(word)) = (row.step, row.step_line()) {
            let ink = match super::build::step_ink(step) {
                Ink::Needs => Ink::Needs,
                _ => Ink::TextMuted,
            };
            facts = facts.child(label(word, TypeRole::Meta, ink, a));
        }
        if let Some(tasks) = row.tasks_line() {
            facts = facts.child(label(&tasks, TypeRole::Meta, Ink::TextMuted, a));
        }
        let foot = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(facts)
            .child(self.work_buttons(row, a, cx));
        let id = row.id.clone();
        div()
            .id(SharedString::from(format!("bots-work-row-{}", row.id)))
            .cursor_pointer()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .py(px(6.0))
            .child(head)
            .children(row.agent_title.then(|| {
                words_box(
                    t::bots::work_by_agent(),
                    Some(t::consent::card_untrusted_note()),
                    &row.title,
                    a,
                )
            }))
            .child(foot)
            .on_click(cx.listener(move |this, _, _, cx| this.open_room(&id, cx)))
    }

    fn work_group(&self, group: &WorkGroup<'_>, a: Appearance, cx: &mut Context<Self>) -> Div {
        let heading = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(dot(group.group.ink(), a))
            .child(label(
                group.group.word(),
                TypeRole::Section,
                Ink::TextFaint,
                a,
            ))
            .child(label(
                &group.rows.len().to_string(),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ));
        let mut out = div().flex().flex_col().gap(px(2.0)).child(heading);
        for row in &group.rows {
            out = out.child(self.work_row(row, a, cx));
        }
        out
    }

    pub(super) fn work_details(&self, a: Appearance, cx: &mut Context<Self>) -> Option<Div> {
        let work = self.work.as_ref().filter(|w| !w.is_empty())?;
        let mut body = div().flex().flex_col().gap(px(4.0)).child(label(
            t::bots::work_filter_projects(),
            TypeRole::Section,
            Ink::TextMuted,
            a,
        ));
        for (index, project) in work.projects().into_iter().enumerate() {
            let picked = self.filter.project.as_ref() == Some(&project);
            let count = work.rows.iter().filter(|r| r.project == project).count();
            let item = sidebar_item(
                SharedString::from(format!("bots-work-project-{index}")),
                &project,
                count,
                picked,
                a,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.filter.project = (!picked).then(|| project.clone());
                cx.notify();
            }));
            body = body.child(item);
        }
        Some(body)
    }

    pub(super) fn work_section(&self, a: Appearance, cx: &mut Context<Self>) -> Option<Div> {
        let work = self.work.as_ref()?;
        let now = self.now();
        let mut head = div().flex().flex_col().gap(px(4.0)).child(label(
            t::bots::work_title(),
            TypeRole::Heading,
            Ink::Text,
            a,
        ));
        let top = work.top_line();
        if !top.is_empty() {
            head = head.child(label(&top, TypeRole::Meta, Ink::TextMuted, a));
        }
        let mut section = div().flex().flex_col().gap(px(10.0)).child(head);
        if work.is_empty() {
            return Some(section.child(label(
                t::bots::work_nothing(),
                TypeRole::Body,
                Ink::TextMuted,
                a,
            )));
        }
        section = section.child(self.filter_buttons(work, a, cx));
        let groups = work.groups(&self.filter, now);
        if groups.is_empty() {
            return Some(section.child(label(
                t::bots::work_none(),
                TypeRole::Body,
                Ink::TextMuted,
                a,
            )));
        }
        for group in &groups {
            section = section.child(self.work_group(group, a, cx));
        }
        Some(section)
    }
}
