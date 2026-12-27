use std::path::Path;

use gpui::{ClipboardItem, Context};
use notchling_engine::contract::SessionAction;
use notchling_engine::sessions::{AgentGroup, AgentTarget};
use notchling_locale as t;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSString, NSURL};

use super::tool::{self, SessionState};
use super::ChatView;
use crate::acting::{Control, Request};
use crate::chat::data::{Session, Tool};
use crate::chat::remote;
use crate::chat::remote_control::Action;
use crate::chat::send_gate::Job;
use crate::chat::sidebar::copyable_id;
use crate::chat::worktrees::session_folder;

pub(super) fn actions() -> impl Iterator<Item = SessionAction> {
    SessionAction::ALL
        .into_iter()
        .filter(|action| *action != SessionAction::Interrupt)
}

#[derive(Clone, Copy)]
pub(super) struct MenuAction {
    pub action: SessionAction,
    pub id: &'static str,
    pub label: &'static str,
}

impl MenuAction {
    pub fn new(action: SessionAction, state: &SessionState<'_>) -> Self {
        use SessionAction::*;
        let (id, label) = match action {
            CopyId => ("row-copy-id", t::chat::copy_session_id()),
            Close => ("row-close", t::chat::close_session()),
            CloseAll => (
                "row-close-all",
                tool::adapter(state.session).close_all_label(),
            ),
            Reload => ("row-reload", t::chat::reload_item()),
            Chrome => ("row-chrome", t::chat::chrome_use()),
            Stop => ("row-stop-session", t::chat::stop_session()),
            Interrupt => ("row-interrupt", t::chat::interrupt_turn()),
            Resume => ("row-resume", t::chat::resume()),
            Remove => ("row-remove", t::chat::remove_session()),
            OpenFolder => ("row-open-folder", t::chat::open_session_folder()),
            Reveal => ("row-reveal", t::chat::reveal_session_folder()),
            Rename => ("row-rename", t::chat::rename_session()),
            Fork => ("row-fork", t::chat::fork_session()),
            Continue => ("row-continue", t::chat::continue_menu()),
            McpAdd => ("row-mcp-add", t::chat::mcp_add_menu()),
        };
        Self { action, id, label }
    }

    pub fn checked(self, view: &ChatView, row: &str) -> Option<bool> {
        (self.action == SessionAction::Chrome)
            .then(|| view.chrome_menu_item(row))
            .flatten()
    }

    fn availability(self, state: &SessionState<'_>) -> Result<(), &'static str> {
        use SessionAction::*;
        let session = state.session;
        let adapter = tool::adapter(session);
        adapter.session_support(self.action)?;
        let id = &session.agent.id;
        match self.action {
            CopyId if copyable_id(id).is_none() => return Err(t::chat::session_not_started()),
            Stop | Interrupt | Resume | Remove | Rename | Fork | Continue
                if crate::chat::used::is_draft(id) =>
            {
                return Err(t::chat::session_action_not_started())
            }
            OpenFolder | Reveal if !Path::new(session_folder(&session.agent)).is_absolute() => {
                return Err(t::chat::session_folder_missing())
            }
            _ => {}
        }
        adapter.session_availability(self.action, state)
    }
}

fn disabled(reason: &'static str) -> Control {
    Control {
        enabled: false,
        tooltip: Some(reason),
    }
}

impl ChatView {
    pub(super) fn session_action_state<'a>(&self, session: &'a Session) -> SessionState<'a> {
        let agent = &session.agent;
        let selected = self.selected.as_deref() == Some(agent.id.as_str());
        let host = self.notchling_host().filter(|_| selected);
        let agy = self.tools.agy.as_ref().filter(|_| selected);
        let open = match session.tool {
            Tool::Claude => {
                matches!(agent.target, AgentTarget::Job(_))
                    && agent.label != crate::chat::markers::EXITED
            }
            Tool::Antigravity => self.tools.live.is_open(&agent.id),
            Tool::Notchling => self.notchling_row_open(&agent.id),
            Tool::Codex => false,
        };
        SessionState {
            session,
            open,
            working: agent.group == AgentGroup::Working || self.tools.live.is_working(&agent.id),
            elsewhere: self.turn_elsewhere(&agent.id)
                || match session.tool {
                    Tool::Antigravity => agy.is_some_and(|state| state.elsewhere.is_some()),
                    Tool::Notchling => host.is_some_and(|state| state.unavailable),
                    _ => false,
                },
            desktop: session.tool == Tool::Antigravity && selected && self.tools.agy_app,
            job_over: self.tools.job_marks.over.contains(&agent.id),
            job_unsure: self.tools.job_marks.unsure.contains(&agent.id),
            job_continued: self.tools.job_marks.continued.contains(&agent.id),
        }
    }

    pub(super) fn session_action_control(
        &self,
        item: MenuAction,
        state: &SessionState<'_>,
        acting: Control,
    ) -> Control {
        use SessionAction::*;
        let session = state.session;
        let id = &session.agent.id;
        let remote_action = match item.action {
            CopyId | Close | CloseAll => None,
            OpenFolder | Reveal => Some(Action::Files),
            Stop if session.tool != Tool::Notchling => Some(Action::Stop),
            Remove => Some(Action::Remove),
            _ => Some(Action::Terminal),
        };
        if remote::is_remote(&session.agent) {
            if let Some(action) = remote_action {
                if let Some(control) = self.remote_control(id, action) {
                    return control;
                }
            }
        }
        if let Err(reason) = item.availability(state) {
            return disabled(reason);
        }
        let needs_acting = match item.action {
            CopyId | Close | CloseAll | OpenFolder | Reveal => false,
            Reload => self.reload_mode(id) != Some(crate::chat::session_reload::Mode::Terminal),
            _ => true,
        };
        if needs_acting {
            if !acting.enabled {
                return acting;
            }
            let busy = match item.action {
                Stop | Interrupt => self.tools.gate.flying(id, &[Job::Stop]),
                _ => self.tools.gate.busy(id),
            };
            if busy {
                return disabled(t::chat::session_action_busy());
            }
        }
        Control {
            enabled: true,
            tooltip: None,
        }
    }

    pub(super) fn session_action_allowed(
        &mut self,
        id: &str,
        action: SessionAction,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(session) = self.sessions.iter().find(|s| s.agent.id == id) else {
            return false;
        };
        let state = self.session_action_state(session);
        let item = MenuAction::new(action, &state);
        let control = self.session_action_control(item, &state, self.acting_control(cx));
        if !control.enabled {
            self.tools.error = control.tooltip.map(str::to_owned);
        }
        control.enabled
    }

    pub(super) fn run_session_action(
        &mut self,
        id: &str,
        action: SessionAction,
        cx: &mut Context<Self>,
    ) {
        use SessionAction::*;
        if !self.session_action_allowed(id, action, cx) {
            self.row_menu = None;
            cx.notify();
            return;
        }
        if action == Remove {
            if let Some(menu) = self.row_menu.as_mut() {
                menu.confirm_remove = true;
            }
            cx.notify();
            return;
        }
        let Some(session) = self.sessions.iter().find(|s| s.agent.id == id).cloned() else {
            return;
        };
        self.row_menu = None;
        match action {
            CopyId => {
                if let Some(id) = copyable_id(id) {
                    cx.write_to_clipboard(ClipboardItem::new_string(id.to_owned()));
                }
            }
            Close => self.close_rows(vec![id.to_owned()], cx),
            CloseAll => self.close_rows(
                crate::chat::closed::ids_of(&self.sessions, session.tool),
                cx,
            ),
            Reload => self.reload_open(id, cx),
            Chrome => self.chrome_toggle(id, cx),
            Stop => tool::adapter(&session).stop_session(self, id, cx),
            Resume => self.resume_row(id.to_owned(), cx),
            OpenFolder | Reveal => {
                let folder = session_folder(&session.agent);
                let path = Path::new(folder);
                if !path.is_dir() {
                    self.tools.error = Some(t::chat::session_folder_missing().to_owned());
                } else if action == OpenFolder {
                    let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(folder), true);
                    NSWorkspace::sharedWorkspace().openURL(&url);
                } else {
                    cx.reveal_path(path);
                }
            }
            Rename => tool::adapter(&session).rename_session(self, &session, cx),
            Fork => tool::adapter(&session).fork_session(self, &session, cx),
            Continue => self.continue_open(id, cx),
            McpAdd => self.mcp_add_open(Some(id), cx),
            Interrupt | Remove => {}
        }
        cx.notify();
    }

    pub(super) fn stop_session(&mut self, id: &str, cx: &mut Context<Self>) {
        self.spawn_send(
            id,
            Job::Stop,
            Request::stop(id),
            |view, result, cx| match result {
                Ok(_) => view.reload_now(cx),
                Err(message) => view.tools.error = Some(message),
            },
            cx,
        );
    }
}

#[cfg(test)]
#[path = "session_actions_tests.rs"]
mod tests;
