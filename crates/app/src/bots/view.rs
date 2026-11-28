use std::sync::Arc;
use std::time::Duration;

use gpui::{
    div, prelude::*, px, AnyElement, Context, Div, EventEmitter, Render, SharedString, Window,
};
use notchling_kit::metric::{RADIUS_CARD, SIDE_PADDING};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{
    button, card, icon, label, scrollable, window_appearance, KitPart, KitStyled,
};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};
use notchling_locale as t;

use super::model::{
    level_word, outcome_ink, outcome_word, parked_line, project_dot, run_line, Board, ProjectCard,
    POLL_MS,
};
use super::wire;
use crate::acting::Request;
use crate::actions::Actions;
use crate::mac::gate;
use crate::phone::bridge::now_ms;
use crate::sheets::header::sheet_header;
use crate::sheets::view::Dismiss;

pub struct BotsView {
    actions: Option<Arc<Actions>>,
    fixed_now: Option<i64>,
    board: Option<Board>,
    error: Option<String>,
    note: Option<String>,
    busy: bool,
    quiet_open: bool,
}

impl EventEmitter<Dismiss> for BotsView {}

impl BotsView {
    pub fn live(actions: Arc<Actions>, cx: &mut Context<Self>) -> BotsView {
        let mut view = BotsView {
            actions: Some(actions),
            fixed_now: None,
            board: None,
            error: None,
            note: None,
            busy: false,
            quiet_open: false,
        };
        view.refresh(cx);
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(POLL_MS))
                .await;
            if this.update(cx, |view, cx| view.refresh(cx)).is_err() {
                break;
            }
        })
        .detach();
        view
    }

    pub fn fixed(board: Board, now_ms: i64, quiet_open: bool) -> BotsView {
        BotsView {
            actions: None,
            fixed_now: Some(now_ms),
            board: Some(board),
            error: None,
            note: None,
            busy: false,
            quiet_open,
        }
    }

    fn now(&self) -> i64 {
        self.fixed_now.unwrap_or_else(now_ms)
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(actions) = self.actions.clone() else {
            return;
        };
        if self.busy {
            return;
        }
        self.busy = true;
        cx.spawn(async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn(async move { wire::fetch(&|request| actions.read(request)) })
                .await;
            this.update(cx, |view, cx| {
                view.busy = false;
                match reply {
                    Ok(raw) => {
                        view.board = Some(Board::from_raw(&raw, now_ms()));
                        view.error = None;
                    }
                    Err(reason) => view.error = Some(reason),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn act(&mut self, request: Request, cx: &mut Context<Self>) {
        let Some(actions) = self.actions.clone() else {
            return;
        };
        self.note = None;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { actions.send(&request) })
                .await;
            this.update(cx, |view, cx| {
                view.note = result.err();
                view.busy = false;
                view.refresh(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn dot(ink: Ink, a: Appearance) -> Div {
        div()
            .flex_shrink_0()
            .size(px(8.0))
            .rounded_full()
            .fill(ink, a)
    }

    fn stop_all(&self, a: Appearance, cx: &mut Context<Self>) -> AnyElement {
        let live = self.actions.is_some() && self.board.as_ref().is_some_and(|b| !b.is_empty());
        let state = if live {
            PartState::Rest
        } else {
            PartState::Disabled
        };
        let stop = button(
            "bots-stop-all",
            t::bots::board_stop_all(),
            ButtonKind::Secondary,
            state,
            a,
        )
        .part("Stop All Button", a, cx)
        .when(live, |b| {
            b.on_click(cx.listener(|this, _, _, cx| this.act(wire::stop_all_request(), cx)))
        });
        gate::tip_text(stop, SharedString::from(t::bots::board_stop_all_tip()), a)
            .into_any_element()
    }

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
        div().child(gate::tip_text(b, SharedString::from(tip), a))
    }

    fn project_card(&self, project: &ProjectCard, a: Appearance, cx: &mut Context<Self>) -> Div {
        let now = self.now();
        let mut head = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(Self::dot(project_dot(project), a))
            .child(label(&project.name, TypeRole::Heading, Ink::Text, a));
        if let Some(organization) = &project.organization {
            head = head.child(label(
                &t::bots::board_organization(organization),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ));
        }
        if project.paused {
            head = head.child(label(
                t::bots::board_paused(),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ));
        }
        if project.waiting > 0 {
            head = head.child(label(
                &t::bots::board_waiting(project.waiting as i64),
                TypeRole::Meta,
                Ink::Needs,
                a,
            ));
        }
        head = head
            .child(div().flex_1())
            .child(self.project_buttons(project, a, cx));
        let bots = div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .children(project.bots.iter().map(|bot| {
                let mut row = div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(label(&bot.bot, TypeRole::Body, Ink::Text, a))
                    .child(label(
                        &level_word(&bot.level),
                        TypeRole::Meta,
                        Ink::TextMuted,
                        a,
                    ));
                if bot.paused {
                    row = row.child(label(
                        t::bots::board_paused(),
                        TypeRole::Meta,
                        Ink::TextFaint,
                        a,
                    ));
                }
                row
            }));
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
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(Self::dot(outcome_ink(outcome), a))
                            .child(label(outcome_word(outcome), TypeRole::Body, Ink::Text, a))
                            .child(label(
                                &run_line(run, now),
                                TypeRole::Meta,
                                Ink::TextMuted,
                                a,
                            ))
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
                        .child(Self::dot(Ink::Working, a))
                        .child(label(&row.title, TypeRole::Body, Ink::Text, a))
                        .child(label(
                            &parked_line(row, now),
                            TypeRole::Meta,
                            Ink::TextMuted,
                            a,
                        ))
                }))
        });
        card(a)
            .p(px(12.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(head)
            .child(bots)
            .child(runs)
            .children(parked)
    }

    fn quiet_fold(&self, board: &Board, a: Appearance, cx: &mut Context<Self>) -> Option<Div> {
        if board.quiet.is_empty() {
            return None;
        }
        let glyph = if self.quiet_open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        };
        let toggle = div()
            .id("bots-quiet")
            .flex()
            .items_center()
            .gap(px(6.0))
            .cursor_pointer()
            .child(icon(glyph, TypeRole::Meta.spec().size, Ink::TextMuted, a))
            .child(label(
                &t::bots::board_quiet(board.quiet.len() as i64),
                TypeRole::Section,
                Ink::TextFaint,
                a,
            ))
            .on_click(cx.listener(|this, _, _, cx| {
                this.quiet_open = !this.quiet_open;
                cx.notify();
            }));
        let mut fold = div().flex().flex_col().gap(px(10.0)).child(toggle);
        if self.quiet_open {
            for project in &board.quiet {
                fold = fold.child(self.project_card(project, a, cx));
            }
        }
        Some(fold)
    }

    fn body(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut body = div().flex().flex_col().gap(px(12.0));
        if let Some(reason) = &self.error {
            body = body.child(label(
                &t::bots::board_error(reason),
                TypeRole::Body,
                Ink::Expired,
                a,
            ));
        }
        if let Some(note) = &self.note {
            body = body.child(label(note, TypeRole::Body, Ink::Expired, a));
        }
        let Some(board) = &self.board else {
            return body.child(label(
                t::bots::board_loading(),
                TypeRole::Body,
                Ink::TextMuted,
                a,
            ));
        };
        if !board.on {
            body = body.child(card(a).px(px(12.0)).py(px(10.0)).child(label(
                t::bots::board_off(),
                TypeRole::Body,
                Ink::Needs,
                a,
            )));
        }
        if board.is_empty() {
            return body.child(label(
                t::bots::board_empty(),
                TypeRole::Body,
                Ink::TextMuted,
                a,
            ));
        }
        for project in &board.active {
            body = body.child(self.project_card(project, a, cx));
        }
        body.children(self.quiet_fold(board, a, cx))
    }
}

impl Render for BotsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let a = window_appearance(window);
        let stop = self.stop_all(a, cx);
        let body = self.body(a, cx);
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .rounded(px(RADIUS_CARD))
            .overflow_hidden()
            .fill(Ink::Window, a)
            .part("Bots Board", a, cx)
            .child(sheet_header(
                Icon::Cpu,
                t::bots::board_title(),
                vec![stop],
                a,
                cx,
            ))
            .child(div().flex_1().min_h(px(0.0)).child(scrollable(
                div().id("bots-body").p(px(SIDE_PADDING)).child(body),
            )))
    }
}

pub fn build_render(name: &str, cx: &mut gpui::App) -> Option<gpui::AnyView> {
    use super::renders::{board, shown, NOW_MS};
    let which = shown(name)?;
    Some(
        cx.new(|_| BotsView::fixed(board(which), NOW_MS, which.quiet_open()))
            .into(),
    )
}
