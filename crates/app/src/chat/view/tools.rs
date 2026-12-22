use notchling_locale as t;
use std::collections::{HashMap, HashSet};

use gpui::{App, AppContext, Context, Entity, FocusHandle, Focusable, Global, Subscription};

#[derive(Clone, Default)]
struct SavedDrafts(HashMap<String, String>);

impl Global for SavedDrafts {}
use notchling_engine::catalog::{ModelInfo, Tool as CatalogTool};
use notchling_engine::contract::channel::{self, Channel};
use notchling_engine::contract::Tool as RowTool;
use notchling_engine::tools::agy::ConfigOption;
use notchling_engine::tools::codex::models;
use notchling_engine::transcript::model::Conversation;
use serde_json::Value;

use super::outbox_rows::{begin, Editing};
use super::sending::HeldReply;
use super::ChatView;
use crate::acting::{Acting, Control, Request};
use crate::actions::SendFailure;
use crate::chat::claude_picker::{self, Hint, Kind};
use crate::chat::data::{Session, Tool};
use crate::chat::outbox::{
    deliver, drop_covered, forget, hidden_by_bubbles, hidden_queued, unbubbled_entries, Bubble,
};
use crate::chat::outgoing::Outgoing;
use crate::chat::prompts::is_dialog;
use crate::chat::remote::BringBack;
use crate::chat::remote_control::Action;
use crate::chat::rows::{tail_rows, Row};
use crate::chat::run_command::RunHow;
use crate::chat::send_gate::{Job, SendGate};
use crate::phone::bridge::now_ms;
use crate::tools::acp_permission::{held_prompt, HeldPrompt};
use crate::tools::agent_state::{HostState, Track};
use crate::tools::codex_picker::CodexPicker;
use crate::tools::fetch_gate::FetchGate;
use crate::tools::live::{Follow, ToolLive};
use crate::tools::open_gate::OpenGate;
use crate::tools::requests::{
    agy_open, agy_set_option, is_draft, permission_answer, sent_row, sent_state, AgyConversation,
    Pick, Sent,
};
use notchling_kit::ui::{TextEditor, TextEditorEvent};

const RETRY_AFTER_STOP_MS: u64 = 1_500;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picker {
    pub menu: String,
    pub more: bool,
}

pub const REMOTE_IN_KEY: &str = "antigravityRemoteIn";

fn stored(root: &crate::chat::data::DataRoot, key: Option<&str>) -> String {
    if root.fixture.is_some() {
        return String::new();
    }
    notchling_engine::settings::Settings::open(&root.data_dir.join("settings.json"))
        .ok()
        .and_then(|s| s.get_str(key?))
        .unwrap_or_default()
}

pub fn channel_in(root: &crate::chat::data::DataRoot) -> String {
    stored(root, channel::setting_key(RowTool::Antigravity))
}

pub fn remote_in(root: &crate::chat::data::DataRoot) -> String {
    stored(root, Some(REMOTE_IN_KEY))
}

pub struct ChatTools {
    pub live: ToolLive,
    pub drafts: HashMap<String, String>,
    pub preview_sending: bool,
    pub gate: SendGate<HeldReply>,
    pub error: Option<String>,
    pub unknown_slash: Option<(String, String, bool)>,
    pub agy_channel: String,
    pub agy_remote_in: String,
    pub agy_note: Option<(String, &'static str)>,
    pub editing: Option<Editing>,
    pub edit_round: u64,
    pub hold_sent_ms: i64,
    pub picks: HashMap<String, Pick>,
    pub chrome: HashMap<String, bool>,
    pub agy: Option<AgyConversation>,
    pub agy_fetched: Option<(String, u64)>,
    pub fetches: FetchGate,
    pub agy_config: Vec<ConfigOption>,
    pub agy_app: bool,
    pub notchling: Option<(String, HostState)>,
    pub notchling_track: Track,
    pub opens: OpenGate,
    pub queued: HashMap<String, Vec<String>>,
    pub outgoing: HashMap<String, Vec<Outgoing>>,
    pub starting: HashMap<String, String>,
    pub adopted: HashMap<String, String>,
    pub answered: HashSet<String>,
    pub picker: Option<Picker>,
    pub codex_models: Option<Vec<models::Model>>,
    pub model_hints: HashMap<String, Hint>,
    pub effort_hints: HashMap<String, Hint>,
    pub stopping: Option<(String, i64)>,
    pub bring_back: Option<(String, BringBack)>,
    pub retrying: Option<(String, i64)>,
    pub editor: Entity<TextEditor>,
    pub focus: FocusHandle,
    _editor_events: Subscription,
}

impl ChatTools {
    pub fn new(cx: &mut Context<ChatView>) -> ChatTools {
        let editor = cx.new(|cx| {
            TextEditor::new(t::chat::reply_placeholder(), super::composer::MAX_LINES, cx)
        });
        let focus = editor.read(cx).focus_handle(cx);
        let events = cx.subscribe(
            &editor,
            |this, _, event: &TextEditorEvent, cx| match event {
                TextEditorEvent::Changed => this.draft_changed(cx),
                TextEditorEvent::Submit => this.send_text(cx),
            },
        );
        ChatTools {
            live: ToolLive::default(),
            drafts: cx
                .try_global::<SavedDrafts>()
                .map(|d| d.0.clone())
                .unwrap_or_default(),
            preview_sending: false,
            gate: SendGate::default(),
            error: None,
            unknown_slash: None,
            agy_channel: String::new(),
            agy_remote_in: String::new(),
            agy_note: None,
            editing: None,
            edit_round: 0,
            hold_sent_ms: 0,
            picks: HashMap::new(),
            chrome: HashMap::new(),
            agy: None,
            agy_fetched: None,
            fetches: FetchGate::default(),
            agy_config: Vec::new(),
            agy_app: false,
            notchling: None,
            notchling_track: Track::default(),
            opens: OpenGate::default(),
            queued: HashMap::new(),
            outgoing: HashMap::new(),
            starting: HashMap::new(),
            adopted: HashMap::new(),
            answered: HashSet::new(),
            picker: None,
            codex_models: None,
            model_hints: HashMap::new(),
            effort_hints: HashMap::new(),
            stopping: None,
            bring_back: None,
            retrying: None,
            editor,
            focus,
            _editor_events: events,
        }
    }

    pub fn with_channel(mut self, id: String) -> ChatTools {
        self.agy_channel = id;
        self
    }

    pub fn with_remote_in(mut self, value: String) -> ChatTools {
        self.agy_remote_in = value;
        self
    }

    pub fn take_channel(&mut self, key: &str, value: &Value) -> bool {
        if key == REMOTE_IN_KEY {
            self.agy_remote_in = value.as_str().unwrap_or_default().to_owned();
            return true;
        }
        if channel::setting_key(RowTool::Antigravity) != Some(key) {
            return false;
        }
        self.agy_channel = value.as_str().unwrap_or_default().to_owned();
        true
    }

    pub fn agy_channel(&self) -> &'static dyn Channel {
        channel::chosen(RowTool::Antigravity, Some(&self.agy_channel))
    }

    pub fn draft(&self, id: &str) -> &str {
        self.drafts.get(id).map(String::as_str).unwrap_or("")
    }

    fn delivered(&mut self, row: &str, text: &str, now_ms: i64, outbox: Option<&str>) {
        if let Some(list) = self.outgoing.get_mut(row) {
            deliver(list, text, now_ms, outbox);
        }
    }

    pub(super) fn forget_outbox(&mut self, id: &str) {
        for list in self.outgoing.values_mut() {
            forget(list, id);
        }
    }

    fn take_outgoing(&mut self, row: &str, text: &str) {
        if let Some(list) = self.outgoing.get_mut(row) {
            if let Some(i) = list.iter().position(|o| o.text == text) {
                list.remove(i);
            }
        }
    }
}

impl ChatView {
    pub(super) fn outgoing_entries(&self, bubbles: &[Bubble]) -> Vec<(String, Option<String>)> {
        let now = now_ms();
        let entries: Vec<(String, Option<String>)> = self
            .selected
            .as_deref()
            .and_then(|row| self.tools.outgoing.get(row))
            .map(|list| {
                list.iter()
                    .filter(|o| o.keep(&self.conversation, now))
                    .map(|o| (o.text.clone(), o.boxed.clone()))
                    .collect()
            })
            .unwrap_or_default();
        unbubbled_entries(entries, bubbles)
    }

    pub(super) fn tail_rows_for(&self, shown: &Conversation) -> Vec<Row> {
        if self.open_subagent.is_some() {
            return tail_rows(&shown.queued, None, &[], &[], false);
        }
        let hidden = match (&self.outbox_preview, self.selected_session()) {
            (None, Some(session)) => {
                hidden_queued(&shown.queued, &self.source.outbox_rows(&session.agent))
            }
            _ => None,
        };
        let outboxed = self
            .selected_session()
            .is_some_and(|s| !is_draft(&s.agent.id));
        let bubbles = self.outbox_bubbles();
        let queue: Vec<String> = if self.outbox_preview.is_some() {
            Vec::new()
        } else {
            let folded = hidden_by_bubbles(&shown.queued, &bubbles);
            shown
                .queued
                .iter()
                .enumerate()
                .filter(|(at, _)| !folded.contains(at))
                .map(|(_, text)| text.clone())
                .collect()
        };
        let hidden = hidden.and_then(|at| {
            let folded = hidden_by_bubbles(&shown.queued, &bubbles);
            let before = folded.iter().filter(|f| **f < at).count();
            (!folded.contains(&at)).then_some(at - before)
        });
        let entries = self.outgoing_entries(&bubbles);
        let texts: Vec<String> = entries.iter().map(|(text, _)| text.clone()).collect();
        let mut tail = tail_rows(&queue, hidden, &bubbles, &texts, outboxed);
        if outboxed {
            let first = tail.len().saturating_sub(entries.len());
            for (row, (_, id)) in tail[first..].iter_mut().zip(&entries) {
                if let (
                    Row::User {
                        outbox: Some(bubble),
                        ..
                    },
                    Some(id),
                ) = (row, id)
                {
                    bubble.id = id.clone();
                }
            }
        }
        if let Some(live) = self.shell_live_row(shown) {
            tail.insert(0, live);
        }
        tail
    }

    pub(super) fn outbox_bubbles(&self) -> Vec<Bubble> {
        let mut bubbles = match (&self.outbox_preview, self.selected_session()) {
            (Some(preview), _) => preview.clone(),
            (None, Some(session)) => self
                .source
                .outbox_bubbles(&session.agent, &self.conversation),
            (None, None) => Vec::new(),
        };
        if !self.dialog_card_shown() {
            crate::chat::outbox::offer_terminal(&mut bubbles);
        }
        self.explain_busy(&mut bubbles);
        bubbles
    }

    pub(super) fn acting(&self, cx: &mut Context<Self>) -> Acting {
        self.acts(cx).acting()
    }

    pub(super) fn acting_in(&self, cx: &App) -> Acting {
        self.acts_in(cx).acting()
    }

    fn draft_changed(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.selected.clone() else {
            return;
        };
        let text = self.tools.editor.read(cx).text().to_owned();
        self.tools.agy_note = None;
        self.tools.unknown_slash = None;
        self.slash_typed(&text);
        self.save_draft(&id, &text, cx);
        if text.is_empty() {
            self.tools.drafts.remove(&id);
        } else {
            self.tools.drafts.insert(id, text);
        }
        self.share_drafts(cx);
        self.redraw_chrome(cx);
    }

    pub(super) fn put_draft(&mut self, id: &str, text: String, cx: &mut Context<Self>) {
        self.save_draft(id, &text, cx);
        if text.is_empty() {
            self.tools.drafts.remove(id);
        } else {
            self.tools.drafts.insert(id.to_owned(), text);
        }
        self.share_drafts(cx);
        if self.selected.as_deref() == Some(id) {
            self.show_draft(cx);
        }
    }

    pub(super) fn share_drafts(&self, cx: &mut Context<Self>) {
        cx.set_global(SavedDrafts(self.tools.drafts.clone()));
    }

    pub(super) fn save_draft(&self, id: &str, text: &str, _cx: &mut Context<Self>) {
        if let Some(dir) = self.drafts_dir() {
            let _ = crate::chat::drafts::put(&dir, id, text);
        }
    }

    fn drafts_dir(&self) -> Option<std::path::PathBuf> {
        self.root
            .fixture
            .is_none()
            .then(|| self.root.data_dir.clone())
    }

    pub(super) fn restore_drafts(&mut self, cx: &mut Context<Self>) {
        if cx.has_global::<SavedDrafts>() {
            return;
        }
        let Some(dir) = self.drafts_dir() else {
            return;
        };
        self.tools.drafts = crate::chat::drafts::load(&dir);
        self.share_drafts(cx);
    }

    pub(super) fn show_draft(&mut self, cx: &mut Context<Self>) {
        let text = self
            .selected
            .as_deref()
            .map(|id| self.tools.draft(id).to_owned())
            .unwrap_or_default();
        self.tools
            .editor
            .update(cx, |editor, cx| editor.set_text(&text, cx));
    }

    pub(super) fn composer_control(&self, cx: &mut Context<Self>) -> Control {
        let gate = self.acting(cx).control();
        let Some(session) = self.selected_session() else {
            return Control {
                enabled: false,
                tooltip: None,
            };
        };
        if let Some(control) = self.remote_control(&session.agent.id, Action::Reply) {
            return control;
        }
        if super::tool::adapter(session).hand_off(self).is_some() {
            return Control {
                enabled: true,
                tooltip: None,
            };
        }
        match super::tool::adapter(session).refusal(self, session) {
            Some(why) if why == t::chat::agy_busy() && !gate.enabled => gate,
            Some(why) => Control {
                enabled: false,
                tooltip: Some(why),
            },
            None => gate,
        }
    }

    pub(super) fn selected_working(&self) -> bool {
        self.selected_session().is_some_and(|s| {
            self.tools.live.is_working(&s.agent.id) || super::tool::adapter(s).working(s)
        })
    }

    pub(super) fn selected_held_working(&self) -> bool {
        self.selected_session()
            .is_some_and(|s| s.tool == Tool::Antigravity)
            && self.tools.agy.as_ref().is_some_and(|a| a.held_working())
    }

    pub(super) fn stopping(&self) -> bool {
        let Some((row, at)) = &self.tools.stopping else {
            return false;
        };
        self.selected.as_deref() == Some(row.as_str())
            && crate::chat::activity::is_stopping(Some(*at), self.selected_working(), now_ms())
    }

    pub(super) fn send_text(&mut self, cx: &mut Context<Self>) {
        if !self.composer_control(cx).enabled {
            return;
        }
        let Some(session) = self.selected_session().cloned() else {
            return;
        };
        let files = self.reply_files(&session.agent.id);
        let text = crate::chat::drops::with_attachments(self.tools.editor.read(cx).text(), &files);
        if self.tools.starting.contains_key(&session.agent.id) {
            if !text.is_empty() {
                self.keep_in_box(&session.agent.id, t::chat::reply_session_starting(), cx);
            }
            return;
        }
        self.dispatch(session, text, true, cx);
    }

    pub(super) fn run_available(&self, cx: &App) -> bool {
        let Some(session) = self.selected_session() else {
            return false;
        };
        if self.remote_refused(&session.agent.id, Action::Slash) {
            return false;
        }
        let takes_replies = self.acting_in(cx) == Acting::On
            && super::tool::adapter(session)
                .refusal(self, session)
                .is_none();
        crate::chat::run_command::available(
            session.tool,
            takes_replies,
            self.open_subagent.is_some(),
        )
    }

    pub(super) fn run_command(&mut self, command: &str, how: RunHow, cx: &mut Context<Self>) {
        if !self.run_available(cx) {
            return;
        }
        if how == RunHow::Terminal {
            self.open_command_terminal(command, cx);
            return;
        }
        let Some(session) = self.selected_session().cloned() else {
            return;
        };
        if self.tools.gate.flying(&session.agent.id, &[Job::Reply])
            || self.tools.starting.contains_key(&session.agent.id)
        {
            return;
        }
        self.dispatch(
            session,
            crate::chat::run_command::message(command),
            false,
            cx,
        );
    }

    fn dispatch(&mut self, session: Session, text: String, from_box: bool, cx: &mut Context<Self>) {
        let id = session.agent.id.clone();
        if text.is_empty() {
            return;
        }
        if text.trim_start().starts_with('/') && self.refuse_selected(Action::Slash, cx) {
            return;
        }
        if from_box && self.hold_unknown_slash(&session, &text, cx) {
            return;
        }
        let tool = super::tool::adapter(&session);
        let editing = self
            .tools
            .editing
            .clone()
            .filter(|e| from_box && e.chat_row == id);
        if from_box && editing.is_none() && self.tools.gate.flying(&id, &[Job::Reply]) {
            if tool.handles_here(&session, &text) {
                self.keep_in_box(&id, t::chat::session_action_busy(), cx);
            } else {
                self.hold_reply(session, text, cx);
            }
            return;
        }
        if tool.intercept(self, &session, &text, cx) {
            return;
        }
        if editing.as_ref().is_some_and(|e| e.sending) {
            self.keep_in_box(&id, t::chat::session_action_busy(), cx);
            return;
        }
        let send = self.reply_request(&session, &text);
        let begun = begin(editing.as_ref(), send, &text);
        if let Some(editing) = editing {
            self.submit_edit(editing, begun.request, text, cx);
            return;
        }
        if from_box {
            self.put_draft(&id, begun.draft_after.unwrap_or_default(), cx);
            self.set_attached(&id, &[], cx);
        }
        let shown = Outgoing::new(&text, &self.conversation, now_ms());
        self.post(&session, begun.request, shown, from_box, cx);
    }

    pub(super) fn finish_send(
        &mut self,
        id: String,
        sent_text: String,
        from_box: bool,
        queues: bool,
        result: Result<Value, SendFailure>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(reply) => {
                let boxed = reply.get("outboxId").and_then(Value::as_str);
                let held = self.tools.resolved(&id);
                let keyed = self.effective_id(&id);
                self.tools.delivered(&held, &sent_text, now_ms(), boxed);
                if reply.get("outboxId").is_none() && queues {
                    match sent_state(&reply) {
                        Sent::Queued(_) => {
                            self.tools.take_outgoing(&held, &sent_text);
                            self.tools
                                .queued
                                .entry(keyed)
                                .or_default()
                                .push(sent_text.clone());
                        }
                        Sent::Starting => {
                            if held == id {
                                self.tools.starting.insert(held.clone(), sent_text.clone());
                            }
                        }
                        Sent::Started => {}
                    }
                }
                let adopted = sent_row(&reply).filter(|row| *row != held);
                let mut moved = None;
                if let (Some(row), true) = (&adopted, is_draft(&held)) {
                    self.follow_draft_row(&held, row, cx);
                } else if let Some(row) = adopted {
                    if let Some(pick) = self.tools.picks.remove(&held) {
                        self.tools.picks.insert(row.clone(), pick);
                    }
                    if let Some(out) = self.tools.outgoing.remove(&held) {
                        self.tools.outgoing.insert(row.clone(), out);
                    }
                    self.tools.gate.rekey(&held, &row);
                    self.mark_used(&row);
                    if self.selected.as_deref() == Some(held.as_str()) {
                        self.selected = Some(row.clone());
                        self.loading = true;
                        self.show_draft(cx);
                    }
                    moved = Some(row);
                }
                self.reload_now(cx);
                let next = moved.unwrap_or_else(|| self.tools.resolved(&id));
                self.send_held(&next, cx);
            }
            Err(failure) => {
                let held = self.tools.resolved(&id);
                self.tools.take_outgoing(&held, &sent_text);
                if from_box {
                    let typed = self.tools.drafts.remove(&held).unwrap_or_default();
                    let back = if typed.is_empty() {
                        sent_text.clone()
                    } else {
                        format!("{sent_text}\n\n{typed}")
                    };
                    self.put_draft(&held, back, cx);
                }
                let asking = is_dialog(&failure.message);
                self.tools.error = Some(failure.message);
                if asking {
                    self.reload_now(cx);
                }
            }
        }
    }

    pub(super) fn stop(&mut self, cx: &mut Context<Self>) {
        if !self.acting(cx).control().enabled {
            return;
        }
        if self.refuse_selected(Action::Stop, cx) {
            return;
        }
        let Some(session) = self.selected_session() else {
            return;
        };
        let id = session.agent.id.clone();
        if self.stopping() || self.tools.gate.flying(&id, &[Job::Stop]) {
            return;
        }
        let request =
            super::tool::adapter(session).stop(&self.pending_action_id(&id).unwrap_or(id.clone()));
        self.tools.stopping = Some((id.clone(), now_ms()));
        self.spawn_send(
            &id,
            Job::Stop,
            request,
            |view, result, _| {
                if let Err(message) = result {
                    view.tools.stopping = None;
                    view.tools.error = Some(message);
                }
            },
            cx,
        );
    }

    pub(super) fn retry_stalled(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.stalled_prompt() else {
            return;
        };
        let Some(id) = self.selected.clone() else {
            return;
        };
        if self
            .tools
            .gate
            .flying(&id, &[Job::Reply, Job::Retry, Job::Stop])
        {
            return;
        }
        self.tools.retrying = Some((id.clone(), now_ms()));
        self.spawn_send(
            &id.clone(),
            Job::Retry,
            Request::interrupt(&id),
            move |view, result, cx| {
                if let Err(message) = result {
                    view.tools.retrying = None;
                    view.tools.error = Some(message);
                    return;
                }
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(RETRY_AFTER_STOP_MS))
                        .await;
                    this.update(cx, |view, cx| {
                        let (row, sent) = (id.clone(), text.clone());
                        view.spawn_send(
                            &row.clone(),
                            Job::Reply,
                            Request::reply(&row, &sent),
                            move |view, result, cx| {
                                view.tools.retrying = None;
                                match result {
                                    Ok(_) => {
                                        view.tools.delivered(&row, &sent, now_ms(), None);
                                        view.conversation_state(cx, |s| s.follow_sent = true);
                                        view.reload_now(cx);
                                        view.send_held(&row, cx);
                                    }
                                    Err(message) => {
                                        if view.tools.drafts.get(&row).is_none_or(String::is_empty)
                                        {
                                            view.put_draft(&row, sent.clone(), cx);
                                        }
                                        view.tools.error = Some(message);
                                    }
                                }
                            },
                            cx,
                        );
                    })
                    .ok();
                })
                .detach();
            },
            cx,
        );
    }

    pub(super) fn set_agy_option(&mut self, option: &str, value: &str, cx: &mut Context<Self>) {
        let Some(id) = self.selected.clone() else {
            return;
        };
        self.tools.picker = None;
        self.spawn_send(
            &id,
            Job::Pick,
            agy_set_option(&id, option, value),
            |view, result, _| {
                if let Err(message) = result {
                    view.tools.error = Some(t::chat::change_failed(&message));
                }
            },
            cx,
        );
    }

    pub(super) fn answer_agy(&mut self, held: &HeldPrompt, option: String, cx: &mut Context<Self>) {
        let prompt_id = held.prompt_id.clone();
        let row = self
            .selected
            .clone()
            .unwrap_or_else(|| held.session_id.clone());
        self.spawn_send(
            &row,
            Job::Other,
            permission_answer(&held.permission, &held.session_id, Some(&option)),
            move |view, result, _| match result {
                Ok(_) => {
                    view.tools.answered.insert(prompt_id);
                }
                Err(message) => view.tools.error = Some(message),
            },
            cx,
        );
    }

    pub(super) fn agy_prompt(&self) -> Option<HeldPrompt> {
        let id = self.selected.as_deref()?;
        let prompts = self.source.view().prompts?;
        held_prompt(&prompts, id, &self.tools.answered)
    }

    pub(super) fn menus(&self, cx: &App) -> Vec<crate::chat::pickers::Menu> {
        match self.selected_session() {
            Some(session) if self.remote_refused(&session.agent.id, Action::Slash) => Vec::new(),
            Some(session) => super::tool::adapter(session).menus(self, session, cx),
            None => Vec::new(),
        }
    }

    pub(super) fn codex_picker(&self) -> CodexPicker {
        let id = self.selected.clone().unwrap_or_default();
        CodexPicker::new(
            self.tools.codex_models.clone().unwrap_or_default(),
            self.tools.picks.get(&id).cloned().unwrap_or_default(),
            &self.conversation.facts,
        )
    }

    pub(super) fn toggle_menu(&mut self, menu: &str, cx: &mut Context<Self>) {
        let open = self.tools.picker.as_ref().is_some_and(|p| p.menu == menu);
        if let Some(tool) = self
            .selected_session()
            .filter(|_| !open)
            .map(super::tool::adapter)
        {
            tool.menu_opening(self, cx);
        }
        self.tools.picker = (!open).then(|| Picker {
            menu: menu.to_owned(),
            more: false,
        });
        cx.notify();
    }

    pub(super) fn pick(&mut self, menu: &str, value: &str, cx: &mut Context<Self>) {
        if let Some(tool) = self.selected_session().map(super::tool::adapter) {
            tool.pick(self, menu, value, cx);
        }
    }

    pub(super) fn claude_catalog(&self) -> &[ModelInfo] {
        self.catalog
            .get(&CatalogTool::Claude)
            .map_or(&[], Vec::as_slice)
    }

    pub(super) fn session_catalog(&self) -> &[ModelInfo] {
        self.selected_session()
            .and_then(|s| self.catalog.get(&s.tool.contract()))
            .map_or(&[], Vec::as_slice)
    }

    pub(super) fn claude_model(&self, cx: &App) -> Option<&str> {
        let hint = self
            .selected
            .as_deref()
            .and_then(|id| self.tools.model_hints.get(id));
        Hint::shown(
            hint,
            self.conversation.facts.model.as_deref(),
            self.parts.conversation.read(cx).s.drawn_ms,
        )
    }

    pub(super) fn claude_effort(&self, cx: &App) -> Option<&str> {
        let hint = self
            .selected
            .as_deref()
            .and_then(|id| self.tools.effort_hints.get(id));
        Hint::shown(
            hint,
            self.conversation.facts.effort.as_deref(),
            self.parts.conversation.read(cx).s.drawn_ms,
        )
    }

    pub(super) fn pick_claude(&mut self, kind: Kind, value: &str, cx: &mut Context<Self>) {
        self.tools.picker = None;
        if !self.composer_control(cx).enabled || self.refuse_selected(Action::Slash, cx) {
            cx.notify();
            return;
        }
        let Some(session) = self.selected_session().filter(|s| s.tool == Tool::Claude) else {
            return;
        };
        let id = session.agent.id.clone();
        if self.tools.gate.flying(&id, &[Job::Reply, Job::Pick]) {
            cx.notify();
            return;
        }
        let (text, hints, fact) = match kind {
            Kind::Model => (
                claude_picker::model_text(value),
                &mut self.tools.model_hints,
                self.conversation.facts.model.as_deref(),
            ),
            Kind::Effort => (
                claude_picker::effort_text(value),
                &mut self.tools.effort_hints,
                self.conversation.facts.effort.as_deref(),
            ),
        };
        hints.insert(id.clone(), Hint::new(value, fact, now_ms()));
        self.spawn_send(
            &id.clone(),
            Job::Pick,
            Request::reply(&id, &text),
            move |view, result, cx| match result {
                Ok(_) => view.reload_now(cx),
                Err(message) => {
                    match kind {
                        Kind::Model => view.tools.model_hints.remove(&id),
                        Kind::Effort => view.tools.effort_hints.remove(&id),
                    };
                    let asking = is_dialog(&message);
                    view.tools.error = Some(message);
                    if asking {
                        view.reload_now(cx);
                    }
                }
            },
            cx,
        );
    }

    pub(super) fn keep_pick(&mut self, picker: &CodexPicker) {
        if let Some(id) = &self.selected {
            if picker.is_default() {
                self.tools.picks.remove(id);
            } else {
                self.tools.picks.insert(id.clone(), picker.pick.clone());
            }
        }
    }

    pub(super) fn sync_tools(&mut self, cx: &mut Context<Self>) {
        let view = self.source.view();
        self.tools.live = view.tools;
        drop_covered(&mut self.tools.outgoing, |row| {
            self.source.outbox_covers(row)
        });
        self.follow_starting_drafts(cx);
        let Some(session) = self.selected_session().cloned() else {
            return;
        };
        self.source
            .settle_outbox_for(&session.agent, &self.conversation);
        self.leave_lost_edit(&session.agent, cx);
        let id = session.agent.id;
        let now = now_ms();
        if let Some(list) = self.tools.outgoing.get_mut(&id) {
            list.retain(|o| o.keep(&self.conversation, now));
        }
        for (row, queued) in self.tools.queued.iter_mut() {
            queued.truncate(self.tools.live.waiting(row));
        }
        if session.tool == Tool::Notchling {
            self.fetch_notchling(&id, session.agent.since_ms, cx);
            return;
        }
        if session.tool != Tool::Antigravity || is_draft(&id) {
            return;
        }
        let changes = self.tools.live.agy_changes.get(&id).copied().unwrap_or(0);
        let acting = self.acting(cx) == Acting::On;
        let asked = u64::try_from(now_ms()).unwrap_or(0);
        if self
            .tools
            .opens
            .should_open(&id, self.tools.live.is_open(&id), acting, changes, asked)
        {
            let opened = id.clone();
            self.spawn_send(
                &id,
                Job::Other,
                agy_open(&id),
                move |view, result, _| {
                    if let Err(message) = result {
                        view.tools.opens.failed(&opened);
                        view.tools.error = Some(message);
                    }
                },
                cx,
            );
        }
        if self.tools.agy_fetched.as_ref() != Some(&(id.clone(), changes)) {
            self.tools.agy_fetched = Some((id.clone(), changes));
            self.fetch_agy(id, cx);
        }
    }

    fn follow_starting_drafts(&mut self, cx: &mut Context<Self>) {
        if self.tools.starting.is_empty() {
            return;
        }
        let drafts: Vec<String> = self.tools.starting.keys().cloned().collect();
        for draft in drafts {
            match self.tools.live.follow(&draft) {
                Follow::Waiting => {}
                Follow::Named(row) => {
                    self.tools.starting.remove(&draft);
                    if let Some(pick) = self.tools.picks.remove(&draft) {
                        self.tools.picks.insert(row.clone(), pick);
                    }
                    self.follow_draft_row(&draft, &row, cx);
                    self.reload_now(cx);
                    let next = self.tools.resolved(&draft);
                    self.send_held(&next, cx);
                }
                Follow::NotStarted(why) => {
                    let Some(sent) = self.tools.starting.remove(&draft) else {
                        continue;
                    };
                    let typed = self.tools.drafts.remove(&draft).unwrap_or_default();
                    let back = if typed.is_empty() {
                        sent
                    } else {
                        format!("{sent}\n\n{typed}")
                    };
                    self.put_draft(&draft, back, cx);
                    self.tools.agy_note.take_if(|(row, _)| *row == draft);
                    if self.selected.as_deref() == Some(draft.as_str()) {
                        self.tools.error = Some(why);
                    }
                }
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
#[path = "send_issue_139_tests.rs"]
mod send_issue_139_tests;

#[cfg(test)]
#[path = "steer_tests.rs"]
mod steer_tests;

#[cfg(test)]
#[path = "new_session_row_tests.rs"]
mod new_session_row_tests;
