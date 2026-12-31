use notchling_locale as t;
use std::sync::Arc;

use gpui::{
    div, prelude::*, px, AnyElement, Context, Div, Entity, EventEmitter, PathPromptOptions, Render,
    SharedString, Stateful, Subscription, Window,
};
use notchling_kit::metric::{
    CONTROL, RADIUS_CARD, RADIUS_MD, SESSION_LINE_HEADING, SESSION_LINE_META, SESSION_ROW,
    SIDE_PADDING, SPINNER_SMALL, TOOL_ICON,
};
use notchling_kit::part::ButtonKind;
use notchling_kit::scrollbar::GUTTER;
use notchling_kit::ui::{
    button, card, hsla, icon, label, scrollable, spinner, tool_icon, window_appearance, KitStyled,
    TextEditor, TextEditorEvent, ToolMark,
};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};

use super::header::{close_button, sheet_header};
use super::new_session::{folder_title, parent_line, NewSession, Plan, Section, Stage};
use super::run_on_view::{code_column, run_on_column, tool_column};
use super::settings_view::switch;
use crate::accounts::store::Accounts;
use crate::acting::{Acting, Control};
use crate::actions::Actions;
use crate::mac::gate;
use crate::session_source::{Link, SessionSource};
use crate::switches::feed::SwitchFeed;

const HELD: f32 = 0.5;

pub struct Dismiss;

pub struct StartDraft {
    pub provider: String,
    pub folder: String,
    pub chrome: Option<bool>,
    pub account: Option<String>,
}

pub struct StartedJob {
    pub job: String,
    pub folder: String,
    pub config_dir: Option<String>,
}

pub struct StartedAgent {
    pub session: String,
    pub folder: String,
}

pub struct OpenAccountsAgent;

#[derive(Clone)]
pub struct AccountsHandle {
    pub store: Arc<Accounts>,
    pub feed: Arc<SwitchFeed>,
}

#[derive(Clone)]
pub struct Acts {
    pub actions: Arc<Actions>,
    pub sessions: Option<Arc<SessionSource>>,
}

impl Acts {
    pub fn acting(&self) -> Acting {
        self.actions.acting_over(self.link())
    }

    pub fn slow(&self) -> bool {
        self.actions.slow_over(self.link())
    }

    fn link(&self) -> Option<Link> {
        self.sessions.as_ref().map(|s| s.link())
    }
}

pub fn choice_row(
    id: impl Into<SharedString>,
    title: &str,
    detail: &str,
    picked: bool,
    a: Appearance,
) -> Stateful<Div> {
    let id: SharedString = id.into();
    div()
        .id(id)
        .w_full()
        .flex_shrink_0()
        .min_h(px(SESSION_ROW))
        .px(px(10.0))
        .rounded(px(RADIUS_MD))
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(2.0))
        .cursor_pointer()
        .when(picked, |r| r.fill(Ink::Selection, a))
        .when(!picked, |r| {
            r.hover(move |s| s.bg(hsla(Ink::Raised.color(a))))
        })
        .child(
            label(title, TypeRole::Label, Ink::Text, a)
                .line_height(px(SESSION_LINE_HEADING))
                .elide(),
        )
        .child(
            label(detail, TypeRole::Meta, Ink::TextFaint, a)
                .line_height(px(SESSION_LINE_META))
                .elide(),
        )
}

pub(super) fn column_title(text: &str, a: Appearance) -> Div {
    div().px(px(8.0)).pt(px(12.0)).pb(px(4.0)).child(label(
        text,
        TypeRole::Section,
        Ink::TextFaint,
        a,
    ))
}

fn section_title(section: Section, a: Appearance) -> Div {
    let tool = match section {
        Section::Claude => ToolMark::Claude,
        Section::Codex => ToolMark::Codex,
        Section::Antigravity => ToolMark::Antigravity,
        Section::Notchling => ToolMark::Notchling,
    };
    div()
        .px(px(8.0))
        .pt(px(12.0))
        .pb(px(4.0))
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(tool_icon(tool, TOOL_ICON, a))
        .child(label(section.title(), TypeRole::Section, Ink::TextFaint, a))
}

fn service_lost_lane(failure: &crate::actions::SendFailure) -> Option<String> {
    let data = failure.data.as_ref()?;
    (data["reason"] == "daemon_auth")
        .then(|| data["lane"].as_str().map(str::to_owned))
        .flatten()
}

pub struct NewSessionView {
    pub model: NewSession,
    pub path: Entity<TextEditor>,
    pub text: Entity<TextEditor>,
    pub find_model: Entity<TextEditor>,
    acts: Acts,
    accounts: Option<AccountsHandle>,
    _path_events: Subscription,
    _text_events: Subscription,
    _model_events: Subscription,
}

impl EventEmitter<Dismiss> for NewSessionView {}
impl EventEmitter<StartDraft> for NewSessionView {}
impl EventEmitter<StartedJob> for NewSessionView {}
impl EventEmitter<StartedAgent> for NewSessionView {}
impl EventEmitter<OpenAccountsAgent> for NewSessionView {}

impl NewSessionView {
    pub fn new(
        model: NewSession,
        acts: Acts,
        accounts: Option<AccountsHandle>,
        cx: &mut Context<Self>,
    ) -> NewSessionView {
        let (typed_path, typed_text) = (model.target.path.clone(), model.target.text.clone());
        let path =
            cx.new(|cx| TextEditor::new(t::cluster::folder_placeholder(), 1, cx).single_line());
        path.update(cx, |editor, cx| editor.set_text(&typed_path, cx));
        let path_events = cx.subscribe(&path, |this, editor, event: &TextEditorEvent, cx| {
            if *event == TextEditorEvent::Changed {
                let typed = editor.read(cx).text().to_owned();
                if this.model.busy() {
                    if typed != this.model.target.path {
                        let kept = this.model.target.path.clone();
                        editor.update(cx, |editor, cx| editor.set_text(&kept, cx));
                    }
                    return;
                }
                this.model.set_path(&typed);
                cx.notify();
            }
        });
        let text = cx.new(|cx| TextEditor::new("", 1, cx).single_line());
        text.update(cx, |editor, cx| editor.set_text(&typed_text, cx));
        let text_events =
            cx.subscribe(
                &text,
                |this, editor, event: &TextEditorEvent, cx| match event {
                    TextEditorEvent::Changed => {
                        let typed = editor.read(cx).text().to_owned();
                        if this.model.busy() {
                            if typed != this.model.target.text {
                                let kept = this.model.target.text.clone();
                                editor.update(cx, |editor, cx| editor.set_text(&kept, cx));
                            }
                            return;
                        }
                        this.model.set_text(&typed);
                        cx.notify();
                    }
                    TextEditorEvent::Submit => this.start(cx),
                },
            );
        let find_model =
            cx.new(|cx| TextEditor::new(t::chat::sheet_agent_model_find(), 1, cx).single_line());
        let model_events = cx.subscribe(&find_model, |this, _, event, cx| {
            this.model_field_event(event, cx)
        });
        NewSessionView {
            model,
            path,
            text,
            find_model,
            acts,
            accounts,
            _path_events: path_events,
            _text_events: text_events,
            _model_events: model_events,
        }
    }

    pub(super) fn model_deps(&self) -> (Arc<Actions>, Option<Arc<Accounts>>) {
        let store = self.accounts.as_ref().map(|handle| handle.store.clone());
        (self.acts.actions.clone(), store)
    }

    fn send(
        &mut self,
        request: crate::acting::Request,
        done: fn(&mut NewSession, Result<(), String>) -> Option<crate::acting::Request>,
        cx: &mut Context<Self>,
    ) {
        let actions = self.acts.actions.clone();
        let (agent, worker) = (self.model.agent_selected(), self.model.on_worker());
        let claude =
            (!agent && !worker && request.op == crate::acting::ops::SESSION_NEW).then(|| {
                let folder = request.args["folder"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                let config_dir = request.args["config_dir"].as_str().map(str::to_owned);
                (folder, config_dir)
            });
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { actions.send_full(&request) })
                .await;
            let reply = result.as_ref().ok().cloned();
            let lost = result.as_ref().err().and_then(service_lost_lane);
            let result = result.map(|_| ()).map_err(|failure| failure.message);
            this.update(cx, |view, cx| {
                if let (Some(lane), false) = (lost, worker || agent) {
                    view.model.service_lost(lane);
                    cx.notify();
                    return;
                }
                if let (Some((folder, config_dir)), Some(reply)) = (claude, &reply) {
                    if let Some(job) = reply["jobId"].as_str() {
                        cx.emit(StartedJob {
                            job: job.to_owned(),
                            folder,
                            config_dir,
                        });
                    }
                }
                if let (true, Some(reply)) = (agent, &reply) {
                    if let Some(session) = reply.get("session").and_then(|s| s.as_str()) {
                        let folder = reply.get("folder").and_then(|f| f.as_str());
                        cx.emit(StartedAgent {
                            session: session.to_owned(),
                            folder: folder.unwrap_or_default().to_owned(),
                        });
                    }
                }
                if let (true, Some(reply)) = (worker, &reply) {
                    view.model.dispatched(reply);
                } else if let Some(next) = done(&mut view.model, result) {
                    view.send(
                        next,
                        |m, r| {
                            m.started(r);
                            None
                        },
                        cx,
                    );
                }
                if view.model.stage == Stage::Started {
                    cx.emit(Dismiss);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn detect_source(&mut self, cx: &mut Context<Self>) {
        let Some(request) = self.model.source_request() else {
            return;
        };
        let Some(folder) = request.args["folder"].as_str().map(str::to_owned) else {
            return;
        };
        let actions = self.acts.actions.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { actions.send(&request) })
                .await;
            this.update(cx, |view, cx| {
                if let Ok(reply) = &result {
                    view.model.set_source(&folder, reply);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        if matches!(self.model.stage, Stage::Sent(_)) {
            cx.emit(Dismiss);
            return;
        }
        if !self.model.start_control(self.acts.acting()).enabled {
            return;
        }
        if self.model.restart_pending() {
            if let Some(request) = self.model.restart_step() {
                self.send(request, |m, r| m.restarted(r), cx);
            }
            cx.notify();
            return;
        }
        let confirm = self.model.confirming();
        match self.model.plan() {
            Some(Plan::Request(request)) => self.send(
                request,
                |m, r| {
                    m.started(r);
                    None
                },
                cx,
            ),
            Some(Plan::Lane { account }) => self.make_lane(account, cx),
            Some(Plan::Draft {
                provider,
                account,
                switch,
                folder,
                chrome,
                lane,
            }) => {
                if switch {
                    self.switch_then_draft(provider, account, confirm, folder, chrome, cx);
                } else {
                    self.model.stage = Stage::Started;
                    cx.emit(StartDraft {
                        provider,
                        folder,
                        chrome,
                        account: lane,
                    });
                    cx.emit(Dismiss);
                }
            }
            None => {}
        }
        cx.notify();
    }

    fn make_lane(&mut self, account: String, cx: &mut Context<Self>) {
        let Some(handle) = self.accounts.clone() else {
            self.model
                .lane_made(Err(t::chat::sheet_no_accounts_lane().into()));
            return;
        };
        cx.spawn(async move |this, cx| {
            let made = cx
                .background_executor()
                .spawn(async move {
                    handle
                        .store
                        .create_lane(&handle.feed.switches(), &account)
                        .map(|lane| lane.path)
                })
                .await;
            this.update(cx, |view, cx| {
                if let Some(request) = view.model.lane_made(made) {
                    view.send(
                        request,
                        |m, r| {
                            m.started(r);
                            None
                        },
                        cx,
                    );
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn switch_then_draft(
        &mut self,
        provider: String,
        account: String,
        confirm: bool,
        folder: String,
        chrome: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        let Some(handle) = self.accounts.clone() else {
            self.model
                .switched(Err(t::chat::sheet_no_accounts_switch().into()));
            return;
        };
        let id = provider.clone();
        cx.spawn(async move |this, cx| {
            let switched = cx
                .background_executor()
                .spawn(async move {
                    handle
                        .store
                        .switch_provider(&handle.feed.switches(), &id, &account, confirm)
                })
                .await;
            this.update(cx, |view, cx| {
                if view.model.switched(switched) {
                    cx.emit(StartDraft {
                        provider,
                        folder,
                        chrome,
                        account: None,
                    });
                    cx.emit(Dismiss);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn trust(&mut self, cx: &mut Context<Self>) {
        if !self.acts.acting().control().enabled {
            return;
        }
        if let Some(request) = self.model.trust() {
            self.send(request, |m, r| m.trusted(r), cx);
        }
    }

    pub(super) fn add_endpoint(&mut self, cx: &mut Context<Self>) {
        if !self.model.busy() {
            cx.emit(OpenAccountsAgent);
        }
    }

    pub(super) fn choose_folder(&mut self, cx: &mut Context<Self>) -> bool {
        if self.model.busy() {
            return false;
        }
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t::chat::sheet_choose().into()),
            directory: None,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                if let Some(path) = paths.first() {
                    let path = path.to_string_lossy().into_owned();
                    this.update(cx, |view, cx| {
                        view.model.add_folder(&path);
                        view.detect_source(cx);
                        cx.notify();
                    })
                    .ok();
                }
            }
        })
        .detach();
        true
    }

    fn accounts(&self, a: Appearance, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut rows = Vec::new();
        let mut section: Option<Section> = None;
        for (i, account) in self.model.accounts.iter().enumerate() {
            if section != Some(account.section) {
                section = Some(account.section);
                rows.push(section_title(account.section, a).into_any_element());
            }
            let row = choice_row(
                format!("account-{i}"),
                &account.title,
                &account.detail,
                self.model.account == Some(i),
                a,
            );
            if let Some(why) = self.model.account_refused(i) {
                let held = Control {
                    enabled: false,
                    tooltip: Some(why),
                };
                rows.push(gate::tip(row.opacity(HELD), held, a).into_any_element());
                continue;
            }
            let row = row.on_click(cx.listener(move |this, _, _, cx| {
                this.model.pick_account(i);
                this.show_typed_model(cx);
                cx.notify();
            }));
            rows.push(row.into_any_element());
        }
        if self.model.agent.offered {
            if section != Some(Section::Notchling) {
                rows.push(section_title(Section::Notchling, a).into_any_element());
            }
            rows.push(
                choice_row(
                    "add-endpoint",
                    t::chat::sheet_agent_add_endpoint(),
                    if self.model.endpoints_missing() {
                        t::chat::sheet_agent_no_endpoints()
                    } else {
                        t::chat::sheet_agent_add_detail()
                    },
                    false,
                    a,
                )
                .on_click(cx.listener(|this, _, _, cx| this.add_endpoint(cx)))
                .into_any_element(),
            );
        }
        div()
            .id("accounts")
            .w(px(230.0))
            .flex_shrink_0()
            .h_full()
            .overflow_y_scroll()
            .pl(px(8.0))
            .pr(px(GUTTER))
            .pt(px(4.0))
            .pb(px(12.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .border_r(px(1.0))
            .border_color(hsla(Ink::Hairline.color(a)))
            .child(column_title(t::chat::sheet_account(), a))
            .children(rows)
    }

    fn folder_rows(&self, a: Appearance, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let folders = &self.model.folders;
        let mut rows: Vec<AnyElement> = folders
            .iter()
            .enumerate()
            .map(|(i, path)| {
                choice_row(
                    format!("folder-{i}"),
                    &folder_title(path, folders),
                    &parent_line(path, &self.model.home),
                    self.model.folder == Some(i),
                    a,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.model.pick_folder(i);
                    this.detect_source(cx);
                    cx.notify();
                }))
                .into_any_element()
            })
            .collect();
        rows.push(
            div()
                .id("choose-folder")
                .min_h(px(CONTROL))
                .flex()
                .items_center()
                .px(px(10.0))
                .rounded(px(RADIUS_MD))
                .cursor_pointer()
                .hover(move |s| s.bg(hsla(Ink::Raised.color(a))))
                .child(label(
                    t::chat::sheet_choose_folder(),
                    TypeRole::Label,
                    Ink::AccentText,
                    a,
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.choose_folder(cx);
                }))
                .into_any_element(),
        );
        rows
    }

    fn folders(&self, a: Appearance, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let rows = self.folder_rows(a, cx);
        div()
            .id("folders")
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .overflow_y_scroll()
            .pl(px(8.0))
            .pr(px(GUTTER))
            .pt(px(4.0))
            .pb(px(12.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(column_title(t::chat::sheet_folder(), a))
            .children(rows)
            .children(super::new_session_agent_view::options(self, a, window, cx))
    }

    fn footer(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let control = self.model.start_control(self.acts.acting());
        let failed = matches!(
            self.model.stage,
            Stage::Failed(_) | Stage::Untrusted | Stage::ServiceLost(_)
        ) || self.model.on_worker()
            && self.model.node_row().is_some_and(|r| r.reason.is_some());
        let line = label(
            &self.model.footer(),
            TypeRole::Meta,
            if failed { Ink::Needs } else { Ink::TextMuted },
            a,
        )
        .flex_1()
        .min_w(px(0.0))
        .line_clamp(2);
        let title = match &self.model.stage {
            Stage::Confirm { button, .. } => button.clone(),
            Stage::ServiceLost(_) | Stage::ConfirmRestart(_) => {
                t::chat::lane_service_restart().to_owned()
            }
            Stage::Sent(_) => t::cluster::sent_done().to_owned(),
            _ => t::chat::sheet_start().to_owned(),
        };
        let start = button(
            "start-session",
            &title,
            ButtonKind::Primary,
            gate::state(control),
            a,
        );
        let start = gate::tip(start, control, a).when(control.enabled, |b| {
            b.on_click(cx.listener(|this, _, _, cx| this.start(cx)))
        });
        div()
            .flex_shrink_0()
            .px(px(SIDE_PADDING))
            .py(px(12.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .border_t(px(1.0))
            .border_color(hsla(Ink::Hairline.color(a)))
            .children(
                self.model
                    .busy()
                    .then(|| spinner("start-spin", SPINNER_SMALL, Ink::Working, a)),
            )
            .children(self.model.chrome_offered().then(|| {
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(label(
                        t::chat::sheet_use_chrome(),
                        TypeRole::Label,
                        Ink::Text,
                        a,
                    ))
                    .child(
                        switch("new-session-chrome".into(), self.model.chrome, a).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.model.toggle_chrome();
                                cx.notify();
                            }),
                        ),
                    )
            }))
            .child(line)
            .child(start)
    }

    fn trust_pop_up(&self, a: Appearance, cx: &mut Context<Self>) -> Option<Div> {
        let folder = self.model.untrusted_folder()?.to_owned();
        let control = match self.model.stage {
            Stage::Trusting => Control {
                enabled: false,
                tooltip: None,
            },
            _ => self.acts.acting().control(),
        };
        let trust = button(
            "trust-folder",
            t::chat::sheet_trust_start(),
            ButtonKind::Primary,
            gate::state(control),
            a,
        );
        let trust = gate::tip(trust, control, a).when(control.enabled, |b| {
            b.on_click(cx.listener(|this, _, _, cx| this.trust(cx)))
        });
        let close = close_button("trust-close", a, cx, |this: &mut Self, _, cx| {
            this.model.cancel_trust();
            cx.notify();
        });
        let note = control
            .tooltip
            .map(|why| label(why, TypeRole::Meta, Ink::TextMuted, a));
        Some(
            div()
                .absolute()
                .size_full()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(hsla(Ink::Shadow.color(a)))
                .child(
                    card(a)
                        .w(px(400.0))
                        .p(px(20.0))
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(icon(
                                            Icon::Permission,
                                            TypeRole::Heading.spec().size,
                                            Ink::AccentText,
                                            a,
                                        ))
                                        .child(label(
                                            t::chat::sheet_trust_title(),
                                            TypeRole::Heading,
                                            Ink::Text,
                                            a,
                                        )),
                                )
                                .child(close),
                        )
                        .child(label(
                            &self.model.trust_note(&folder),
                            TypeRole::Body,
                            Ink::TextMuted,
                            a,
                        ))
                        .children(note)
                        .child(
                            div()
                                .pt(px(6.0))
                                .flex()
                                .justify_end()
                                .gap(px(8.0))
                                .child(trust),
                        ),
                ),
        )
    }
}

impl Render for NewSessionView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let a = window_appearance(window);
        let worker = self.model.on_worker();
        let folder_rows = if worker {
            self.folder_rows(a, cx)
        } else {
            Vec::new()
        };
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .rounded(px(RADIUS_CARD))
            .overflow_hidden()
            .fill(Ink::Window, a)
            .child(sheet_header(
                Icon::Sessions,
                t::chat::sheet_new_session(),
                Vec::new(),
                a,
                cx,
            ))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .flex()
                    .children(
                        self.model
                            .run_on
                            .offered()
                            .then(|| run_on_column(self, a, cx)),
                    )
                    .child(if worker {
                        tool_column(self, a, cx)
                    } else {
                        self.accounts(a, cx)
                    })
                    .child(scrollable(if worker {
                        code_column(self, folder_rows, a, window, cx)
                    } else {
                        self.folders(a, window, cx)
                    })),
            )
            .child(self.footer(a, cx))
            .children(self.trust_pop_up(a, cx))
    }
}

pub fn build_render(name: &str, cx: &mut gpui::App) -> Option<gpui::AnyView> {
    use super::renders::{
        acting, banners, client, hooks, models_refreshed, new_session, page, shown, sidecar,
        skills_models, tool, values, Shown,
    };
    use super::settings_view::{BannersView, SettingsView};
    let which = shown(name)?;
    let acts = Acts {
        actions: Arc::new(Actions::fixed(acting(which))),
        sessions: None,
    };
    Some(match which {
        Shown::Banner => cx.new(|_| BannersView { banners: banners() }).into(),
        Shown::ChromeOn | Shown::ChromeOff | Shown::ChromeNotConnected => {
            let sheet = super::renders::chrome_sheet(which)?;
            cx.new(|_| super::chrome_view::ChromeView::new(sheet))
                .into()
        }
        Shown::ReloadCard | Shown::ReloadWaiting | Shown::ReloadTerminal => {
            let card = super::renders::reload_card(which)?;
            cx.new(|_| super::reload_view::ReloadView::new(card)).into()
        }
        Shown::ContinueOn | Shown::ContinueOnCodex => {
            let card = super::renders::continue_card(which)?;
            cx.new(|_| super::continue_view::ContinueView::new(card, acts))
                .into()
        }
        Shown::McpAdd
        | Shown::McpAddCommand
        | Shown::McpAddSignIn
        | Shown::McpAddSignedIn
        | Shown::McpAddSignFailed => {
            let card = super::renders::mcp_card(which)?;
            cx.new(|cx| {
                let mut view = super::mcp_add_view::McpAddView::preview(card, acts, cx);
                if let Some((name, target, keys)) = super::renders::mcp_fill(which) {
                    view.fill(name, target, keys, cx);
                }
                view
            })
            .into()
        }
        Shown::DetailsMcpServers => crate::chat::view::mcp_section::preview(cx),
        Shown::NewSession
        | Shown::NewSessionWorker
        | Shown::NewSessionAgent
        | Shown::NewSessionAgentFull
        | Shown::TrustFolderAgent
        | Shown::TrustFolder => cx
            .new(|cx| NewSessionView::new(new_session(which), acts, None, cx))
            .into(),
        _ => cx
            .new(|cx| {
                let view = SettingsView::new(None, acts)
                    .with_hooks(hooks(which))
                    .with_page(page(which))
                    .with_tool(tool(which))
                    .with_values(values(which))
                    .with_query(super::renders::query(which))
                    .with_sidecar(sidecar(which));
                let view = if which == Shown::SettingsCluster {
                    view.with_cluster(Arc::new(crate::cluster::feed::ClusterFeed::fixed(
                        super::renders::cluster_model(),
                    )))
                } else {
                    view
                };
                let view = if which == Shown::SettingsGithubSwitches {
                    let fixed = crate::autonomy::view::AutonomyView::fixed(
                        crate::autonomy::renders::github_switches_model(),
                    );
                    view.with_autonomy_fixed(cx.new(|_| fixed))
                } else {
                    view
                };
                let view = match super::renders::semantic_status(which) {
                    Some(status) => view.with_semantic(status),
                    None => view,
                };
                let view = match skills_models(which) {
                    Some((skills, models)) => view
                        .with_skills(skills, models)
                        .with_models_result(models_refreshed(which)),
                    None => view,
                };
                match client(which) {
                    Some(part) => view.with_client(part),
                    None => view,
                }
            })
            .into(),
    })
}
