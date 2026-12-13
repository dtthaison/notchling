use std::sync::Arc;
use std::time::Duration;

use gpui::{
    div, prelude::*, px, AnyElement, Context, Div, Entity, EventEmitter, Render, SharedString,
    Subscription, Window,
};
use notchling_kit::metric::{RADIUS_CARD, SIDE_PADDING};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{
    button, editor_field, icon_button, label, scrollable, sheet_columns, window_appearance,
    KitPart, KitStyled, SheetPart, TextEditor, TextEditorEvent,
};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};
use notchling_locale as t;

use super::assistant::{self, Personal};
use super::assistant_view::AssistantView;
use super::browse::Selection;
use super::items::{Filter, WorkBoard};
use super::model::{Board, Raw, POLL_MS};
use super::repo_form::{check, request as repo_request, FormError};
use super::room::RoomState;
use super::wire;
use crate::acting::Request;
use crate::actions::Actions;
use crate::mac::gate;
use crate::phone::bridge::now_ms;
use crate::sheets::header::{sheet_header, sheet_header_closing};
use crate::sheets::layout;
use crate::sheets::view::Dismiss;

const STOP_ALL_GAP: f32 = 16.0;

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
    pub(super) board: Option<Board>,
    pub(super) personal: Personal,
    pub(super) selected: Selection,
    pub(super) search: Entity<TextEditor>,
    _search_events: Subscription,
    sidebar_open: bool,
    error: Option<String>,
    pub(super) note: Option<String>,
    pub(super) busy: bool,
    pub(super) quiet_open: bool,
    repo_form: Option<RepoForm>,
    pub(super) work: Option<WorkBoard>,
    pub(super) filter: Filter,
    pub(super) room: Option<RoomState>,
    pub(super) reply: Option<Entity<TextEditor>>,
    pub(super) reply_events: Vec<Subscription>,
    pub(super) sent: u32,
    pub(super) assistant: Option<(Entity<AssistantView>, Subscription)>,
}

impl EventEmitter<Dismiss> for BotsView {}

impl BotsView {
    pub fn live(actions: Arc<Actions>, cx: &mut Context<Self>) -> BotsView {
        let mut view = Self::new(cx);
        view.actions = Some(actions);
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

    pub(super) fn fixed(
        board: Board,
        now_ms: i64,
        quiet_open: bool,
        cx: &mut Context<Self>,
    ) -> BotsView {
        let mut view = Self::new(cx);
        view.board = Some(board);
        view.fixed_now = Some(now_ms);
        view.quiet_open = quiet_open;
        view
    }

    fn new(cx: &mut Context<Self>) -> BotsView {
        let search = cx.new(|cx| TextEditor::new(t::bots::work_search(), 1, cx).single_line());
        let events = cx.subscribe(&search, |_, _, _: &TextEditorEvent, cx| cx.notify());
        BotsView {
            actions: None,
            fixed_now: None,
            board: None,
            personal: Personal::default(),
            selected: Selection::Work,
            search,
            _search_events: events,
            sidebar_open: false,
            quiet_open: false,
            error: None,
            note: None,
            busy: false,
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
        let list_personal = self.assistant.is_none();
        cx.spawn(async move |this, cx| {
            let (reply, personal) = cx
                .background_executor()
                .spawn(async move {
                    let personal = if list_personal {
                        actions
                            .read(&assistant::list_request())
                            .ok()
                            .map(|v| assistant::personal(&v))
                    } else {
                        None
                    };
                    (wire::fetch(&|request| actions.read(request)), personal)
                })
                .await;
            this.update(cx, |view, cx| {
                view.busy = false;
                if let Some(list) = personal.filter(|_| view.assistant.is_none()) {
                    view.personal = list;
                }
                match reply {
                    Ok(raw) => view.apply(&raw, cx),
                    Err(reason) => view.error = Some(reason),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        self.refresh_room(cx);
    }

    pub(super) fn apply(&mut self, raw: &Raw, cx: &mut Context<Self>) {
        let first = self.board.is_none();
        self.board = Some(Board::from_raw(raw, now_ms()));
        if let Some(work) = &raw.work {
            self.work = Some(WorkBoard::from_reply(work));
        }
        self.error = None;
        if first
            && self.selected == Selection::Work
            && self.work.as_ref().is_none_or(WorkBoard::is_empty)
        {
            self.select_first(cx);
        }
    }

    pub(super) fn act(&mut self, request: Request, cx: &mut Context<Self>) {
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

    pub(super) fn open_repo_form(
        &mut self,
        project: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        Some(body.child(div().flex().justify_end().child(save)))
    }

    fn stop_all(&self, a: Appearance, cx: &mut Context<Self>) -> AnyElement {
        let live = self.actions.is_some() && self.board.as_ref().is_some_and(|b| !b.is_empty());
        let state = if live {
            PartState::Rest
        } else {
            PartState::Disabled
        };
        let stop = icon_button("bots-stop-all", Icon::Stop, ButtonKind::Ghost, state, a)
            .part("Stop All Button", a, cx)
            .when(live, |b| {
                b.on_click(cx.listener(|this, _, _, cx| this.act(wire::stop_all_request(), cx)))
            });
        gate::tip_text(stop, SharedString::from(t::bots::board_stop_all_tip()), a)
            .into_any_element()
    }

    pub fn open_actions(&mut self, cx: &mut Context<Self>) {
        self.select(Selection::Personal(None), cx);
        if let Some((page, _)) = &self.assistant {
            page.update(cx, |p, cx| {
                p.show_tab(super::assistant_page::Tab::Actions, cx)
            });
        }
    }

    fn select_first(&mut self, cx: &mut Context<Self>) {
        let project = self.board.as_ref().and_then(|b| b.active.first());
        let selection = project
            .and_then(|p| {
                Some(Selection::Project {
                    project: p.name.clone(),
                    bot: p.bots.first()?.bot.clone(),
                })
            })
            .unwrap_or_else(|| {
                Selection::Personal(assistant::assistant(&self.personal).map(|b| b.key()))
            });
        self.select(selection, cx);
    }

    pub(super) fn select(&mut self, selection: Selection, cx: &mut Context<Self>) {
        self.sidebar_open = false;
        if self.selected != selection {
            self.assistant = None;
            self.selected = selection;
            if let Selection::Personal(key) = &self.selected {
                let target = key.clone();
                if let Some(actions) = self.actions.clone() {
                    self.attach(cx.new(|cx| AssistantView::live(actions, target, cx)), cx);
                } else {
                    let name = if key.is_some() {
                        "bots-assistant-conversation"
                    } else {
                        "bots-assistant-none"
                    };
                    if let Some(shown) = super::renders_assistant::shown(name) {
                        self.attach_fixed(shown, cx);
                    }
                }
            }
        }
        cx.notify();
    }

    pub(super) fn attach(&mut self, page: Entity<AssistantView>, cx: &mut Context<Self>) {
        let events = cx.observe(&page, |this, page, cx| {
            let view = page.read(cx);
            if let Some(personal) = &view.personal {
                this.personal.clone_from(personal);
            }
            let shown = view.page.as_ref().map(|p| p.bot.key());
            this.selected = Selection::Personal(view.target.clone().or(shown));
            cx.notify();
        });
        self.assistant = Some((page, events));
    }

    fn attach_fixed(&mut self, shown: super::renders_assistant::Shown, cx: &mut Context<Self>) {
        self.personal.clone_from(&shown.personal);
        self.selected = Selection::Personal(shown.page.as_ref().map(|p| p.bot.key()));
        let now = self.now();
        self.attach(cx.new(|cx| AssistantView::fixed(shown, now, cx)), cx);
    }

    fn header(&self, compact: bool, a: Appearance, cx: &mut Context<Self>) -> Div {
        if self.room.is_some() {
            return sheet_header_closing(
                Icon::Cpu,
                t::bots::work_title(),
                Vec::new(),
                a,
                cx,
                |this: &mut BotsView, _, cx| this.close_room(cx),
            );
        }
        if self.repo_form.is_some() {
            return sheet_header_closing(
                Icon::Cpu,
                t::bots::board_repo_title(),
                Vec::new(),
                a,
                cx,
                |this: &mut BotsView, _, cx| {
                    this.repo_form = None;
                    cx.notify();
                },
            );
        }
        let mut buttons = vec![div()
            .mr(px(STOP_ALL_GAP))
            .child(self.stop_all(a, cx))
            .into_any_element()];
        if compact {
            let tip = if self.sidebar_open {
                t::chat::hide_sidebar()
            } else {
                t::chat::show_sidebar()
            };
            buttons.push(
                gate::tip_text(
                    icon_button(
                        "bots-toggle-sidebar",
                        Icon::PanelLeft,
                        ButtonKind::Ghost,
                        PartState::Rest,
                        a,
                    ),
                    SharedString::from(tip),
                    a,
                )
                .debug_selector(|| "bots-toggle-sidebar".into())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.sidebar_open = !this.sidebar_open;
                    cx.notify();
                }))
                .into_any_element(),
            );
        }
        let live = self.actions.is_some() && !self.busy;
        let state = if live {
            PartState::Rest
        } else {
            PartState::Disabled
        };
        buttons.push(
            gate::tip_text(
                icon_button("bots-refresh", Icon::Resume, ButtonKind::Ghost, state, a),
                SharedString::from(t::bots::work_refresh()),
                a,
            )
            .when(live, |b| {
                b.on_click(cx.listener(|this, _, _, cx| {
                    this.refresh(cx);
                    if let Some((page, _)) = &this.assistant {
                        page.update(cx, |p, cx| p.refresh(cx));
                    }
                    cx.notify();
                }))
            })
            .into_any_element(),
        );
        sheet_header(Icon::Cpu, t::bots::board_title(), buttons, a, cx)
    }

    fn content(
        &self,
        window: &Window,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> (Div, Option<Div>) {
        if let Some((page, _)) = &self.assistant {
            return page.update(cx, |p, cx| p.content(window, a, cx));
        }
        let message = |text: &str| (label(text, TypeRole::Body, Ink::TextMuted, a), None);
        let Some(board) = &self.board else {
            return message(t::bots::board_loading());
        };
        if self.selected == Selection::Work {
            if let Some(section) = self.work_section(a, cx) {
                return (section, self.work_details(a, cx));
            }
        }
        if let Some((project, bot)) = self.selected.project(board) {
            return (
                self.project_page(project, bot, a, cx),
                Some(self.project_details(project, bot, a, cx)),
            );
        }
        message(if board.is_empty() {
            t::bots::board_empty()
        } else {
            t::bots::work_missing()
        })
    }

    fn columns(
        &self,
        panes: layout::Columns,
        window: &Window,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        if self.room.is_some() {
            return scroll_body("bots-room", &self.selected, self.room_page(window, a, cx));
        }
        if let Some(form) = self.repo_form_body(window, a, cx) {
            return scroll_body("bots-repo-form", &self.selected, form);
        }
        if panes.sidebar.is_none() && self.sidebar_open {
            return self.sidebar(window, a, cx);
        }
        let sidebar = panes.sidebar.map(|width| SheetPart {
            width,
            body: self.sidebar(window, a, cx).into_any_element(),
        });
        let (content, details) = self.content(window, a, cx);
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
        if self.board.as_ref().is_some_and(|b| !b.on) {
            body = body.child(label(t::bots::board_off(), TypeRole::Body, Ink::Needs, a));
        }
        let panel = match (panes.details, details) {
            (Some(width), Some(details)) => Some(SheetPart {
                width,
                body: scroll_body("bots-details", &self.selected, details)
                    .part("Bots Details Panel", a, cx)
                    .into_any_element(),
            }),
            (None, Some(details)) => {
                body = body.child(details);
                None
            }
            _ => None,
        };
        let id = if self.assistant.is_some() {
            "bots-assistant-body"
        } else {
            "bots-body"
        };
        let main = scroll_body(id, &self.selected, body.child(content)).into_any_element();
        sheet_columns(sidebar, main, panel, a)
    }
}

fn scroll_body(name: &'static str, page: &Selection, body: Div) -> Div {
    div()
        .flex_1()
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .child(scrollable(
            div()
                .id(SharedString::from(format!("{name}:{page:?}")))
                .debug_selector(move || name.to_owned())
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scroll()
                .p(px(SIDE_PADDING))
                .child(body),
        ))
}

impl Render for BotsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let a = window_appearance(window);
        let width = f32::from(window.viewport_size().width).min(layout::THREE_PART.0);
        let panes = layout::columns(width, true, true);
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .rounded(px(RADIUS_CARD))
            .overflow_hidden()
            .fill(Ink::Window, a)
            .part("Bots Board", a, cx)
            .child(self.header(panes.sidebar.is_none(), a, cx))
            .child(self.columns(panes, window, a, cx))
    }
}

pub fn build_render(name: &str, cx: &mut gpui::App) -> Option<gpui::AnyView> {
    use super::renders::{board, shown, Shown, NOW_MS, SEARCH};
    if let Some(personal) = super::renders_assistant::shown(name) {
        return Some(
            cx.new(|cx| {
                let mut view = BotsView::fixed(board(Shown::Busy), NOW_MS, false, cx);
                view.attach_fixed(personal, cx);
                view
            })
            .into(),
        );
    }
    let Some(which) = shown(name) else {
        return super::renders_work::build(name, cx)
            .or_else(|| super::renders_build::build(name, cx));
    };
    Some(
        cx.new(|cx| {
            let mut view = BotsView::fixed(board(which), NOW_MS, which.quiet_open(), cx);
            if which != Shown::Empty {
                if let Some(sample) = super::renders_assistant::shown("bots-assistant-conversation")
                {
                    view.personal = sample.personal;
                }
                view.work = Some(WorkBoard::from_reply(&super::renders_work::work_list()));
                view.select(
                    Selection::Project {
                        project: "notchling".into(),
                        bot: "reviewer".into(),
                    },
                    cx,
                );
            }
            if name == "bots-board-search" {
                view.search
                    .update(cx, |editor, cx| editor.set_text(SEARCH, cx));
            }
            view
        })
        .into(),
    )
}
