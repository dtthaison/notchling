use std::time::Duration;

use gpui::Context;
use notchling_engine::delegate::record::pid_alive;
use notchling_engine::tools::notchling_agent::lease;
use notchling_locale as t;

use super::ChatView;
use crate::acting::Request;
use crate::tools::agent_state::{self, HostState};
use crate::tools::requests::{agent_set_option, agent_state, NOTCHLING_PREFIX};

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
        if self.tools.sending {
            cx.notify();
            return;
        }
        let asked = id.clone();
        self.spawn_send(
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

    pub(super) fn refresh_notchling(&mut self, id: &str, cx: &mut Context<Self>) {
        let closing = self.tools.notchling_track.closing;
        self.tools.notchling_track.forget();
        self.tools.notchling_track.closing = closing;
        let since = self.selected_session().map_or(0, |s| s.agent.since_ms);
        self.fetch_notchling(id, since, cx);
    }

    pub(super) fn stop_host_session(&mut self, id: &str, cx: &mut Context<Self>) {
        self.row_menu = None;
        if self.tools.sending || !self.acting(cx).control().enabled {
            cx.notify();
            return;
        }
        let id = id.to_owned();
        self.spawn_send(
            Request::stop(&id),
            move |view, result, cx| {
                match result {
                    Ok(_) => view.tools.notchling_track.closing = true,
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
        let Some(seq) = self
            .tools
            .notchling_track
            .start((id.to_owned(), changed, held))
        else {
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
                    if !view.tools.notchling_track.current(seq)
                        || view.selected.as_deref() != Some(asked.as_str())
                    {
                        return false;
                    }
                    let again = view.tools.notchling_track.wants_another(&state);
                    view.tools
                        .notchling_track
                        .rows_open
                        .insert(asked.clone(), state.open);
                    view.tools.notchling = Some((asked.clone(), state));
                    cx.notify();
                    again
                })
                .unwrap_or(false);
            if again {
                cx.background_executor()
                    .timer(Duration::from_millis(POLL_MS))
                    .await;
                this.update(cx, |view, cx| {
                    if view.tools.notchling_track.current(seq) {
                        view.tools.notchling_track.seen = None;
                        view.fetch_notchling_again(&asked, cx);
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    fn fetch_notchling_again(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.selected.as_deref() != Some(id) {
            return;
        }
        let since = self.selected_session().map_or(0, |s| s.agent.since_ms);
        self.fetch_notchling(id, since, cx);
    }

    pub(super) fn peek_notchling_row(&mut self, id: &str, cx: &mut Context<Self>) {
        if is_remote(id) {
            return;
        }
        if self.selected.as_deref() == Some(id) {
            self.refresh_notchling(id, cx);
            return;
        }
        let actions = self.acts(cx).actions;
        let asked = id.to_owned();
        cx.spawn(async move |this, cx| {
            let open = cx
                .background_executor()
                .spawn({
                    let asked = asked.clone();
                    async move {
                        actions
                            .read(&agent_state(&asked))
                            .ok()
                            .map(|state| agent_state::parse(&state, false).open)
                    }
                })
                .await;
            this.update(cx, |view, cx| {
                match open {
                    Some(open) => view.tools.notchling_track.rows_open.insert(asked, open),
                    None => view.tools.notchling_track.rows_open.remove(&asked),
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn notchling_row_open(&self, id: &str) -> bool {
        if self.selected.as_deref() == Some(id) {
            return self.notchling_host().is_some_and(|host| host.open);
        }
        self.tools.notchling_track.rows_open.get(id) == Some(&true)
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
