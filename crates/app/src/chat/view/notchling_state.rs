use gpui::Context;
use notchling_engine::delegate::record::pid_alive;
use notchling_engine::tools::notchling_agent::lease;
use notchling_locale as t;

use super::ChatView;
use crate::acting::Request;
use crate::tools::agent_state::{self, HostState};
use crate::tools::requests::{agent_set_option, agent_state, NOTCHLING_PREFIX};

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
        if agent_state::asks_full_again(
            option,
            value,
            self.tools.full_asked.as_deref() == Some(&id),
        ) {
            self.tools.full_asked = Some(id);
            cx.notify();
            return;
        }
        self.tools.full_asked = None;
        self.tools.picker = None;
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
        self.tools.notchling_seen = None;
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
                if let Err(message) = result {
                    view.tools.error = Some(message);
                }
                view.refresh_notchling(&id, cx);
            },
            cx,
        );
    }

    pub(super) fn fetch_notchling(&mut self, id: &str, changed: i64, cx: &mut Context<Self>) {
        if self.tools.notchling_seen == Some((id.to_owned(), changed)) {
            return;
        }
        self.tools.notchling_seen = Some((id.to_owned(), changed));
        let actions = self.acts(cx).actions;
        let home =
            crate::chat::notchling_list::home(&self.root.data_dir, self.root.fixture.is_some());
        let asked = id.to_owned();
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn({
                    let asked = asked.clone();
                    async move {
                        let state = actions.read(&agent_state(&asked)).ok()?;
                        let bare = asked.strip_prefix(NOTCHLING_PREFIX).unwrap_or(&asked);
                        let held = lease::held_by_lock(&home, bare, &pid_alive);
                        Some(agent_state::parse(&state, held))
                    }
                })
                .await;
            this.update(cx, |view, cx| {
                if let Some(state) = found {
                    if view.selected.as_deref() == Some(asked.as_str()) {
                        view.tools.notchling = Some((asked, state));
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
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
