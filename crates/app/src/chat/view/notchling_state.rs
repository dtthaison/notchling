use std::path::PathBuf;
use std::time::Duration;

use gpui::{div, prelude::*, px, App, Context, Div};
use notchling_engine::delegate::record::pid_alive;
use notchling_engine::tools::notchling_agent::lease;
use notchling_kit::metric::SIDE_PADDING;
use notchling_kit::Appearance;
use notchling_locale as t;

use super::conversation::notice_line;
use super::ChatView;
use crate::acting::Request;
use crate::chat::rows::notice_icon;
use crate::chat::send_gate::Job;
use crate::chat::slash_menu::compacts;
use crate::tools::agent_state::{self, HostState};
use crate::tools::requests::{agent_set_option, agent_state, is_draft, NOTCHLING_PREFIX};
use notchling_engine::contract::Tool as Contract;

const POLL_MS: u64 = 600;

fn is_remote(id: &str) -> bool {
    id.contains('/')
}

impl ChatView {
    pub(super) fn set_notchling_option(
        &mut self,
        option: &str,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.selected.clone() else {
            return;
        };
        self.tools.picker = None;
        if agent_state::is_start_only(option, value) {
            cx.notify();
            return;
        }
        if self.tools.gate.flying(&id, &[Job::Pick]) || self.tools.gate.removing(&id) {
            cx.notify();
            return;
        }
        let asked = id.clone();
        self.spawn_send(
            &id,
            Job::Pick,
            agent_set_option(&id, option, value),
            move |view, result, cx| {
                if let Err(message) = result {
                    view.tools.error = Some(t::chat::change_failed(&message));
                }
                view.refresh_notchling(&asked, cx);
                view.reload_now(cx);
            },
            cx,
        );
    }

    pub(super) fn compact_agent(&mut self, id: &str, text: &str, cx: &mut Context<Self>) -> bool {
        if self
            .tools
            .editing
            .as_ref()
            .is_some_and(|e| e.chat_row == id)
        {
            return false;
        }
        if is_draft(id) {
            self.tools.error = Some(t::chat::slash_compact_nothing().to_owned());
            cx.notify();
            return true;
        }
        let typed = self.tools.draft(id).to_owned();
        let cleared = compacts(Contract::Notchling, &typed).then(|| (typed, self.attached(id)));
        if cleared.is_some() {
            self.put_draft(id, String::new(), cx);
            self.set_attached(id, &[], cx);
        }
        let asked = id.to_owned();
        self.spawn_send(
            id,
            Job::Other,
            Request::command(id, text.trim()),
            move |view, result, cx| {
                if let Err(message) = result {
                    view.put_back_command(&asked, cleared, cx);
                    view.tools.error = Some(message);
                }
                view.refresh_notchling(&asked, cx);
                view.reload_now(cx);
            },
            cx,
        );
        true
    }

    pub(super) fn put_back_command(
        &mut self,
        id: &str,
        cleared: Option<(String, Vec<PathBuf>)>,
        cx: &mut Context<Self>,
    ) {
        let Some((typed, files)) = cleared else {
            return;
        };
        if self.tools.draft(id).is_empty() {
            self.put_draft(id, typed, cx);
        }
        if self.attached(id).is_empty() {
            self.set_attached(id, &files, cx);
        }
    }

    pub(super) fn compact_failed_note(&self) -> Option<String> {
        let preview = self.tools.preview_compact_failed.as_ref();
        let told = || self.tools.live.compact_failed.get(self.selected.as_ref()?);
        let why = preview.or_else(told)?;
        (self.tools.error.as_ref() != Some(why)).then(|| t::chat::compact_failed(why))
    }

    pub(super) fn compact_failed_row(&self, a: Appearance, cx: &App) -> Option<Div> {
        let note = self.compact_failed_note()?;
        let line = notice_line(&note, notice_icon("exclamationmark.triangle"), a, cx);
        Some(div().mx(px(SIDE_PADDING)).pb(px(6.0)).child(line))
    }

    pub(super) fn refresh_notchling(&mut self, id: &str, cx: &mut Context<Self>) {
        self.tools.notchling_track.forget(id);
        let since = self.since_of(id);
        self.fetch_notchling(id, since, cx);
    }

    fn since_of(&self, id: &str) -> i64 {
        self.sessions
            .iter()
            .find(|s| s.agent.id == id)
            .map_or(0, |s| s.agent.since_ms)
    }

    pub(super) fn notchling_activated(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.selected.clone() else {
            return;
        };
        if crate::chat::notchling_list::is_row(&id) {
            self.refresh_notchling(&id, cx);
        }
    }

    pub(super) fn stop_host_session(&mut self, id: &str, cx: &mut Context<Self>) {
        self.row_menu = None;
        if self.tools.gate.flying(id, &[Job::Stop]) || !self.acting(cx).control().enabled {
            cx.notify();
            return;
        }
        let id = id.to_owned();
        self.spawn_send(
            &id.clone(),
            Job::Stop,
            Request::stop(&id),
            move |view, result, cx| {
                match result {
                    Ok(_) => view.tools.notchling_track.closing(&id),
                    Err(message) => view.tools.error = Some(message),
                }
                view.tools.notchling_track.rows_open.remove(&id);
                view.refresh_notchling(&id, cx);
            },
            cx,
        );
    }

    fn agent_home(&self) -> std::path::PathBuf {
        crate::chat::notchling_list::home(&self.root.data_dir, self.root.fixture.is_some())
    }

    pub(super) fn fetch_notchling(&mut self, id: &str, changed: i64, cx: &mut Context<Self>) {
        let bare = id.strip_prefix(NOTCHLING_PREFIX).unwrap_or(id);
        let held = !is_remote(id) && lease::held_by_lock(&self.agent_home(), bare, &pid_alive);
        let changes = self.tools.live.row_changes.get(id);
        self.tools
            .notchling_track
            .heard(id, changes.copied().unwrap_or(0));
        let key = (changed, held, self.source.connection());
        let Some(seq) = self.tools.notchling_track.start(id, key) else {
            return;
        };
        let actions = self.acts(cx).actions;
        let asked = id.to_owned();
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn({
                    let asked = asked.clone();
                    async move {
                        if is_remote(&asked) {
                            return None;
                        }
                        actions.read(&agent_state(&asked)).ok()
                    }
                })
                .await;
            let state = agent_state::resolve(read.as_ref(), held);
            let again = this
                .update(cx, |view, cx| {
                    let track = &mut view.tools.notchling_track;
                    if !track.current(&asked, seq) {
                        return false;
                    }
                    let again = track.wants_another(&asked, &state);
                    let selected = view.selected.as_deref() == Some(asked.as_str());
                    if state.unavailable && !selected {
                        track.rows_open.remove(&asked);
                    } else {
                        track.rows_open.insert(asked.clone(), state.open);
                    }
                    if selected {
                        view.tools.notchling = Some((asked.clone(), state));
                    }
                    cx.notify();
                    again
                })
                .unwrap_or(false);
            if again {
                cx.background_executor()
                    .timer(Duration::from_millis(POLL_MS))
                    .await;
                this.update(cx, |view, cx| {
                    if view.tools.notchling_track.current(&asked, seq) {
                        view.tools.notchling_track.again(&asked);
                        view.fetch_notchling(&asked, changed, cx);
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    pub(super) fn peek_notchling_row(&mut self, id: &str, cx: &mut Context<Self>) {
        if is_remote(id) {
            return;
        }
        self.refresh_notchling(id, cx);
    }

    pub(super) fn notchling_row_open(&self, id: &str) -> bool {
        if self.selected.as_deref() == Some(id) {
            return self.notchling_host().is_some_and(|host| host.open);
        }
        self.tools.notchling_track.rows_open.get(id) == Some(&true)
    }

    pub(super) fn selected_compacting(&self) -> bool {
        self.notchling_host().is_some_and(|host| host.compacting)
    }

    pub(super) fn selected_stoppable(&self) -> bool {
        self.selected_working() || self.selected_compacting()
    }

    pub(super) fn notchling_host(&self) -> Option<&HostState> {
        let id = self.selected.as_deref()?;
        self.tools
            .notchling
            .as_ref()
            .filter(|(row, _)| row == id)
            .map(|(_, state)| state)
    }
}
