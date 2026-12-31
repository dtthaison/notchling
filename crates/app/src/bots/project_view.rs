use gpui::{div, prelude::*, px, Context, Div, SharedString};
use notchling_kit::metric::SPACE;
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button, card, label, sidebar_entry, KitStyled};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::issue_pick;
use super::items_view::dot;
use super::model::{
    grant_line, level_word, outcome_ink, outcome_word, parked_line, project_dot, run_line, BotRow,
    ProjectCard,
};
use super::reviews::{finding_line, precision_line, rateable, summary_line, ReviewRow, Reviews};
use super::verdicts::{verdict_facts, verdict_line, verdict_note, Verdicts};
use super::view::BotsView;
use super::wire;
use crate::mac::gate;

impl BotsView {
    fn project_buttons(&self, project: &ProjectCard, a: Appearance, cx: &mut Context<Self>) -> Div {
        let name = project.name.clone();
        let live = self.actions.is_some();
        let state = if live {
            PartState::Rest
        } else {
            PartState::Disabled
        };
        let (id, title, tip, request) = if project.paused {
            (
                format!("bots-resume-{name}"),
                t::bots::board_resume(),
                t::bots::board_resume_tip(),
                wire::resume_request(&name),
            )
        } else {
            (
                format!("bots-stop-{name}"),
                t::bots::board_stop(),
                t::bots::board_stop_tip(),
                wire::stop_request(&name),
            )
        };
        let b = button(SharedString::from(id), title, ButtonKind::Ghost, state, a)
            .when(live, |b| {
                b.on_click(cx.listener(move |this, _, _, cx| this.act(request.clone(), cx)))
            });
        let set_repo = button(
            SharedString::from(format!("bots-repo-{name}")),
            t::bots::board_set_repo(),
            ButtonKind::Ghost,
            state,
            a,
        )
        .when(live, |b| {
            let project = name.clone();
            b.on_click(
                cx.listener(move |this, _, window, cx| this.open_repo_form(&project, window, cx)),
            )
        });
        let notice = project
            .repository_notice()
            .map(|text| label(text, TypeRole::Meta, Ink::Needs, a).min_w_0());
        div().flex().flex_col().gap(px(6.0)).children(notice).child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(4.0))
                .child(gate::tip_text(
                    set_repo,
                    SharedString::from(t::bots::board_set_repo_tip()),
                    a,
                ))
                .child(gate::tip_text(b, SharedString::from(tip), a)),
        )
    }

    fn issue_policy(&self, project: &ProjectCard, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut choices = div().flex().flex_col().gap(px(2.0)).child(label(
            t::bots::issue_policy_title(),
            TypeRole::Section,
            Ink::TextFaint,
            a,
        ));
        for (key, title) in issue_pick::options() {
            let name = project.name.clone();
            let picked = project.issue_policy.as_str() == key;
            let choice = sidebar_entry(
                SharedString::from(format!("bots-issue-{name}-{key}")),
                &title,
                None,
                picked,
                a,
            )
            .when(self.actions.is_some(), |b| {
                b.on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(request) = issue_pick::request(&name, &key) {
                        this.act(request, cx);
                    }
                }))
            });
            choices = choices.child(choice);
        }
        choices.child(label(
            issue_pick::tip(project.issue_policy),
            TypeRole::Meta,
            Ink::TextMuted,
            a,
        ))
    }

    pub(super) fn project_details(
        &self,
        project: &ProjectCard,
        bot: &BotRow,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut details = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(label(&bot.bot, TypeRole::Heading, Ink::Text, a))
            .child(label(
                &level_word(&bot.level),
                TypeRole::Body,
                Ink::TextMuted,
                a,
            ));
        if let Some(ends) = bot.ends_ms {
            details = details.child(label(
                &grant_line(ends, self.now()),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ));
        }
        if let Some(place) = &bot.checks_run {
            details = details.child(label(place, TypeRole::Meta, Ink::TextMuted, a));
        }
        if bot.paused {
            details = details.child(label(
                t::bots::board_paused(),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ));
        }
        details = details
            .child(
                label(
                    t::bots::work_project(),
                    TypeRole::Section,
                    Ink::TextFaint,
                    a,
                )
                .pt(px(8.0)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(dot(project_dot(project), a))
                    .child(
                        label(&project.name, TypeRole::Heading, Ink::Text, a)
                            .flex_1()
                            .min_w_0()
                            .elide(),
                    ),
            );
        if let Some(organization) = &project.organization {
            details = details.child(label(
                &t::bots::board_organization(organization),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ));
        }
        if project.waiting > 0 {
            details = details.child(label(
                &t::bots::board_waiting(project.waiting as i64),
                TypeRole::Meta,
                Ink::Needs,
                a,
            ));
        }
        details
            .child(self.project_buttons(project, a, cx))
            .child(self.issue_policy(project, a, cx).pt(px(8.0)))
    }

    fn schedule(bot: &BotRow, a: Appearance) -> Div {
        let schedule = div().flex().flex_col().gap(px(SPACE[0])).child(label(
            t::bots::board_schedule(),
            TypeRole::Label,
            Ink::TextFaint,
            a,
        ));
        let note = match &bot.schedule {
            None => Some(t::bots::board_schedule_unavailable()),
            Some(rows) if rows.is_empty() => Some(t::bots::board_schedule_empty()),
            Some(_) => None,
        };
        schedule
            .children(note.map(|text| label(text, TypeRole::Meta, Ink::TextMuted, a)))
            .children(bot.schedule.iter().flatten().map(|row| {
                div()
                    .flex()
                    .flex_col()
                    .child(label(&row.recipe, TypeRole::Body, Ink::Text, a))
                    .children(
                        std::iter::once(row.when.as_str())
                            .chain(row.next.as_deref())
                            .chain(row.last.as_deref())
                            .map(|text| label(text, TypeRole::Meta, Ink::TextMuted, a)),
                    )
            }))
    }

    fn review_buttons(
        &self,
        project: &str,
        row: &ReviewRow,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut out = div().flex().gap(px(4.0));
        if let Some(url) = row.review_url.clone() {
            let id = format!("bots-open-review-{project}-{}-{}", row.pull, row.short_head);
            out = out.child(
                button(
                    SharedString::from(id),
                    t::bots::board_review_open(),
                    ButtonKind::Ghost,
                    PartState::Rest,
                    a,
                )
                .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url))),
            );
        }
        if let Some(useful) = row.feedback {
            let word = if useful {
                t::bots::board_review_rated_useful()
            } else {
                t::bots::board_review_rated_not_useful()
            };
            return out.child(label(word, TypeRole::Meta, Ink::TextMuted, a));
        }
        let live = self.actions.is_some() && rateable(row);
        let state = if live {
            PartState::Rest
        } else {
            PartState::Disabled
        };
        for (useful, title) in [
            (true, t::bots::board_review_useful()),
            (false, t::bots::board_review_not_useful()),
        ] {
            let request = wire::feedback_request(project, row, useful);
            let id = format!(
                "bots-rate-{project}-{}-{}-{useful}",
                row.pull, row.short_head
            );
            out = out.child(
                button(SharedString::from(id), title, ButtonKind::Ghost, state, a).when(
                    live,
                    |b| {
                        b.on_click(cx.listener(move |this, _, _, cx| this.act(request.clone(), cx)))
                    },
                ),
            );
        }
        out
    }

    fn reviews_section(
        &self,
        project: &str,
        reviews: &Reviews,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut section = div().flex().flex_col().gap(px(6.0)).child(label(
            t::bots::board_reviews(),
            TypeRole::Section,
            Ink::TextFaint,
            a,
        ));
        if reviews.rows.is_empty() {
            return section.child(label(
                t::bots::board_no_reviews(),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ));
        }
        section = section.child(label(
            &precision_line(reviews),
            TypeRole::Meta,
            Ink::TextMuted,
            a,
        ));
        for row in &reviews.rows {
            let mut one = div().flex().flex_col().gap(px(2.0)).child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .flex_wrap()
                    .child(label(&summary_line(row), TypeRole::Body, Ink::Text, a))
                    .child(self.review_buttons(project, row, a, cx)),
            );
            if !row.findings.is_empty() {
                one = one.child(label(
                    t::bots::board_review_model(),
                    TypeRole::Meta,
                    Ink::TextFaint,
                    a,
                ));
            }
            for finding in &row.findings {
                one = one.child(label(
                    &finding_line(finding),
                    TypeRole::Meta,
                    Ink::TextMuted,
                    a,
                ));
            }
            if row.more {
                one = one.child(label(
                    t::bots::board_review_more(),
                    TypeRole::Meta,
                    Ink::TextFaint,
                    a,
                ));
            }
            section = section.child(one);
        }
        section
    }

    fn verdicts_section(&self, verdicts: &Verdicts, a: Appearance) -> Div {
        let section = div().flex().flex_col().gap(px(6.0)).child(label(
            t::bots::verify_verdicts(),
            TypeRole::Section,
            Ink::TextFaint,
            a,
        ));
        if verdicts.rows.is_empty() {
            return section.child(label(
                t::bots::verify_no_verdicts(),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ));
        }
        section.children(verdicts.rows.iter().map(|row| {
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(label(&verdict_line(row), TypeRole::Body, Ink::Text, a))
                .children(
                    verdict_note(row).map(|note| label(&note, TypeRole::Meta, Ink::TextMuted, a)),
                )
                .child(
                    div().flex().flex_wrap().gap(px(8.0)).children(
                        verdict_facts(row)
                            .iter()
                            .map(|fact| label(fact, TypeRole::Meta, Ink::TextMuted, a)),
                    ),
                )
        }))
    }

    pub(super) fn project_page(
        &self,
        project: &ProjectCard,
        bot: &BotRow,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let now = self.now();
        let runs = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(label(
                t::bots::board_runs(),
                TypeRole::Section,
                Ink::TextFaint,
                a,
            ))
            .children(if project.runs.is_empty() {
                vec![label(
                    t::bots::board_no_runs(),
                    TypeRole::Meta,
                    Ink::TextMuted,
                    a,
                )]
            } else {
                project
                    .runs
                    .iter()
                    .map(|run| {
                        let outcome = run.outcome.as_deref();
                        let line = div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(dot(outcome_ink(outcome), a))
                            .child(label(outcome_word(outcome), TypeRole::Body, Ink::Text, a))
                            .child(label(
                                &run_line(run, now),
                                TypeRole::Meta,
                                Ink::TextMuted,
                                a,
                            ));
                        let note = run
                            .note
                            .as_deref()
                            .map(|note| label(note, TypeRole::Meta, Ink::TextFaint, a));
                        div().flex().flex_col().child(line).children(note)
                    })
                    .collect()
            });
        let parked = (!project.parked.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(label(
                    t::bots::board_parked(),
                    TypeRole::Section,
                    Ink::TextFaint,
                    a,
                ))
                .children(project.parked.iter().map(|row| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(dot(Ink::Working, a))
                        .child(
                            label(&row.title, TypeRole::Body, Ink::Text, a)
                                .flex_1()
                                .min_w_0(),
                        )
                        .child(label(
                            &parked_line(row, now),
                            TypeRole::Meta,
                            Ink::TextMuted,
                            a,
                        ))
                }))
        });
        let section = |body: Div| card(a).p(px(12.0)).child(body);
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(section(Self::schedule(bot, a)))
            .child(label(&project.name, TypeRole::Heading, Ink::Text, a).pt(px(4.0)))
            .child(section(runs))
            .children(parked.map(section))
            .child(section(self.reviews_section(
                &project.name,
                &project.reviews,
                a,
                cx,
            )))
            .child(section(self.verdicts_section(&project.verdicts, a)))
    }
}
