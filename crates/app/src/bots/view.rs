use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    div, prelude::*, px, AnyElement, Context, Div, Entity, EventEmitter, Render, SharedString,
    Subscription, Window,
};
use notchling_kit::metric::{RADIUS_CARD, SIDE_PADDING, SPACE};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{
    button, card, editor_field, icon, label, scrollable, window_appearance, KitPart, KitStyled,
    TextEditor, TextEditorEvent,
};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};
use notchling_locale as t;

use super::assistant_view::{AssistantView, Back};
use super::issue_pick;
use super::items::{Filter, WorkBoard};
use super::model::{
    grant_line, level_word, outcome_ink, outcome_word, parked_line, project_dot, run_line, Board,
    BotRow, ProjectCard, POLL_MS,
};
use super::repo_form::{check, request as repo_request, FormError};
use super::reviews::{finding_line, precision_line, rateable, summary_line, ReviewRow, Reviews};
use super::room::RoomState;
use super::verdicts::{verdict_facts, verdict_line, verdict_note, Verdicts};
use super::wire;
use crate::accounts::view_rows::{segmented_full, Handler};
use crate::acting::Request;
use crate::actions::Actions;
use crate::mac::gate;
use crate::phone::bridge::now_ms;
use crate::sheets::header::{sheet_header, sheet_header_closing};
use crate::sheets::view::Dismiss;

struct RepoForm {
    project: String,
    repo: Entity<TextEditor>,
    root: Entity<TextEditor>,
    error: Option<FormError>,
    _events: Vec<Subscription>,
}

pub struct BotsView {
    pub(super) actions: Option<Arc<Actions>>,
    fixed_now: Option<i64>,
    board: Option<Board>,
    error: Option<String>,
    pub(super) note: Option<String>,
    pub(super) busy: bool,
    quiet_open: bool,
    repo_form: Option<RepoForm>,
    pub(super) work: Option<WorkBoard>,
    pub(super) filter: Filter,
    pub(super) room: Option<RoomState>,
    pub(super) reply: Option<Entity<TextEditor>>,
    pub(super) reply_events: Vec<Subscription>,
    pub(super) sent: u32,
    assistant: Option<(Entity<AssistantView>, Subscription)>,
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
            repo_form: None,
            work: None,
            filter: Filter::default(),
            room: None,
            reply: None,
            reply_events: Vec::new(),
            sent: 0,
            assistant: None,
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
            repo_form: None,
            work: None,
            filter: Filter::default(),
            room: None,
            reply: None,
            reply_events: Vec::new(),
            sent: 0,
            assistant: None,
        }
    }

    pub(super) fn now(&self) -> i64 {
        self.fixed_now.unwrap_or_else(now_ms)
    }

    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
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
                        view.work = raw.work.as_ref().map(WorkBoard::from_reply);
                        view.error = None;
                    }
                    Err(reason) => view.error = Some(reason),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        self.refresh_room(cx);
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

    fn open_repo_form(&mut self, project: &str, window: &mut Window, cx: &mut Context<Self>) {
        let editor = |placeholder: &'static str, cx: &mut Context<Self>| {
            cx.new(|cx| TextEditor::new(placeholder, 1, cx).single_line())
        };
        let repo = editor(t::bots::board_repo_placeholder(), cx);
        let root = editor(t::bots::board_root_placeholder(), cx);
        let mut events = Vec::new();
        for which in [&repo, &root] {
            events.push(
                cx.subscribe(which, |this, _, event: &TextEditorEvent, cx| match event {
                    TextEditorEvent::Submit => this.save_repo_form(cx),
                    TextEditorEvent::Changed => {
                        if let Some(form) = this.repo_form.as_mut() {
                            form.error = None;
                        }
                        cx.notify();
                    }
                }),
            );
        }
        repo.read(cx).focus(window);
        self.repo_form = Some(RepoForm {
            project: project.to_owned(),
            repo,
            root,
            error: None,
            _events: events,
        });
        cx.notify();
    }

    fn save_repo_form(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.repo_form.as_mut() else {
            return;
        };
        let repo = form.repo.read(cx).text().to_owned();
        let root = form.root.read(cx).text().to_owned();
        match check(&repo, &root) {
            Err(error) => {
                form.error = Some(error);
                cx.notify();
            }
            Ok((repo, root)) => {
                let request = repo_request(&form.project, &repo, &root);
                self.repo_form = None;
                self.act(request, cx);
            }
        }
    }

    fn repo_form_body(
        &self,
        window: &Window,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let form = self.repo_form.as_ref()?;
        let field = |name: &'static str, editor: &Entity<TextEditor>| {
            let focused = editor.read(cx).is_focused(window);
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(label(name, TypeRole::Section, Ink::TextFaint, a))
                .child(editor_field(editor, focused, a).w_full())
        };
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(label(
                &t::bots::board_repo_for(&form.project),
                TypeRole::Body,
                Ink::TextMuted,
                a,
            ))
            .child(field(t::bots::board_repo_label(), &form.repo))
            .child(field(t::bots::board_root_label(), &form.root));
        if let Some(error) = form.error {
            body = body.child(label(error.word(), TypeRole::Body, Ink::Expired, a));
        }
        let save = button(
            "bots-repo-save",
            t::bots::board_repo_save(),
            ButtonKind::Primary,
            PartState::Rest,
            a,
        )
        .on_click(cx.listener(|this, _, _, cx| this.save_repo_form(cx)));
        let cancel = button(
            "bots-repo-cancel",
            t::bots::board_repo_cancel(),
            ButtonKind::Secondary,
            PartState::Rest,
            a,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.repo_form = None;
            cx.notify();
        }));
        Some(body.child(div().flex().gap(px(8.0)).child(save).child(cancel)))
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
        div()
            .flex()
            .items_center()
            .min_w_0()
            .gap(px(4.0))
            .children(notice)
            .child(gate::tip_text(
                set_repo,
                SharedString::from(t::bots::board_set_repo_tip()),
                a,
            ))
            .child(gate::tip_text(b, SharedString::from(tip), a))
    }

    fn issue_policy(&self, project: &ProjectCard, a: Appearance, cx: &mut Context<Self>) -> Div {
        let name = project.name.clone();
        let pick: Handler<BotsView, String> = Rc::new(move |this, key, cx| {
            if this.actions.is_some() {
                if let Some(request) = issue_pick::request(&name, &key) {
                    this.act(request, cx);
                }
            }
        });
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(label(
                t::bots::issue_policy_title(),
                TypeRole::Section,
                Ink::TextFaint,
                a,
            ))
            .child(segmented_full(
                &format!("bots-issue-{}", project.name),
                &issue_pick::options(),
                project.issue_policy.as_str(),
                a,
                cx,
                pick,
            ))
            .child(label(
                issue_pick::tip(project.issue_policy),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ))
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
        if let Some(useful) = row.feedback {
            let word = if useful {
                t::bots::board_review_rated_useful()
            } else {
                t::bots::board_review_rated_not_useful()
            };
            return div().child(label(word, TypeRole::Meta, Ink::TextMuted, a));
        }
        let live = self.actions.is_some() && rateable(row);
        let state = if live {
            PartState::Rest
        } else {
            PartState::Disabled
        };
        let mut out = div().flex().gap(px(4.0));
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
                    .child(label(&summary_line(row), TypeRole::Body, Ink::Text, a))
                    .child(div().flex_1())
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
                    div().flex().gap(px(8.0)).children(
                        verdict_facts(row)
                            .iter()
                            .map(|fact| label(fact, TypeRole::Meta, Ink::TextMuted, a)),
                    ),
                )
        }))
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
                if let Some(ends) = bot.ends_ms {
                    row = row.child(label(
                        &grant_line(ends, now),
                        TypeRole::Meta,
                        Ink::TextFaint,
                        a,
                    ));
                }
                if bot.paused {
                    row = row.child(label(
                        t::bots::board_paused(),
                        TypeRole::Meta,
                        Ink::TextFaint,
                        a,
                    ));
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SPACE[0]))
                    .child(row)
                    .child(Self::schedule(bot, a))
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
            .child(self.issue_policy(project, a, cx))
            .child(runs)
            .children(parked)
            .child(self.reviews_section(&project.name, &project.reviews, a, cx))
            .child(self.verdicts_section(&project.verdicts, a))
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

    pub fn open_actions(&mut self, cx: &mut Context<Self>) {
        self.open_assistant(cx);
        if let Some((page, _)) = &self.assistant {
            page.update(cx, |p, cx| {
                p.show_tab(super::assistant_page::Tab::Actions, cx)
            });
        }
    }

    fn open_assistant(&mut self, cx: &mut Context<Self>) {
        let Some(actions) = self.actions.clone() else {
            return;
        };
        let page = cx.new(|cx| AssistantView::live(actions, cx));
        let back = cx.subscribe(&page, |this, _, _: &Back, cx| {
            this.assistant = None;
            cx.notify();
        });
        self.assistant = Some((page, back));
        cx.notify();
    }

    fn assistant_row(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let live = self.actions.is_some();
        let state = if live {
            PartState::Rest
        } else {
            PartState::Disabled
        };
        let open = button(
            "bots-assistant-open",
            t::bots::assistant_open(),
            ButtonKind::Secondary,
            state,
            a,
        )
        .when(live, |b| {
            b.on_click(cx.listener(|this, _, _, cx| this.open_assistant(cx)))
        });
        card(a)
            .px(px(12.0))
            .py(px(10.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(label(
                        t::bots::assistant_title(),
                        TypeRole::Heading,
                        Ink::Text,
                        a,
                    ))
                    .child(label(
                        t::bots::assistant_open_note(),
                        TypeRole::Meta,
                        Ink::TextMuted,
                        a,
                    )),
            )
            .child(open)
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
        body = body.child(self.assistant_row(a, cx));
        if let Some(work) = self.work_section(a, cx) {
            body = body.child(work);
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
        if let Some((page, _)) = &self.assistant {
            return div().size_full().child(page.clone());
        }
        let a = window_appearance(window);
        let in_room = self.room.is_some();
        let header = if in_room {
            sheet_header_closing(
                Icon::Cpu,
                t::bots::board_title(),
                Vec::new(),
                a,
                cx,
                |this: &mut BotsView, _, cx| this.close_room(cx),
            )
        } else {
            let stop = self.stop_all(a, cx);
            sheet_header(Icon::Cpu, t::bots::board_title(), vec![stop], a, cx)
        };
        let body = if in_room {
            self.room_page(window, a, cx)
        } else {
            match self.repo_form_body(window, a, cx) {
                Some(form) => form,
                None => self.body(a, cx),
            }
        };
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .rounded(px(RADIUS_CARD))
            .overflow_hidden()
            .fill(Ink::Window, a)
            .part("Bots Board", a, cx)
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .flex()
                    .flex_col()
                    .child(scrollable(
                        div()
                            .id("bots-body")
                            .debug_selector(|| "bots-body".to_owned())
                            .flex_1()
                            .min_h(px(0.0))
                            .overflow_y_scroll()
                            .p(px(SIDE_PADDING))
                            .child(body),
                    )),
            )
    }
}

pub fn build_render(name: &str, cx: &mut gpui::App) -> Option<gpui::AnyView> {
    use super::renders::{board, shown, NOW_MS};
    let Some(which) = shown(name) else {
        return super::renders_work::build(name, cx)
            .or_else(|| super::renders_build::build(name, cx))
            .or_else(|| super::assistant_view::build_render(name, cx));
    };
    Some(
        cx.new(|_| BotsView::fixed(board(which), NOW_MS, which.quiet_open()))
            .into(),
    )
}
