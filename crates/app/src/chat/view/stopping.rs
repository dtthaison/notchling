use gpui::Context;
use notchling_locale as t;

use super::ChatView;
use crate::chat::remote_control::Action;
use crate::chat::send_gate::Job;
use crate::phone::bridge::now_ms;
use crate::tools::live::ToolLive;
use crate::tools::requests::is_draft;

impl ChatView {
    pub(super) fn stopping(&self) -> bool {
        let Some((row, at)) = &self.tools.stopping else {
            return false;
        };
        self.selected.as_deref() == Some(row.as_str())
            && crate::chat::activity::is_stopping(Some(*at), self.selected_stoppable(), now_ms())
    }

    pub(super) fn forget_ended_stop(&mut self, live: &ToolLive) {
        let Some((id, _)) = &self.tools.stopping else {
            return;
        };
        let row = self.tools.resolved(id);
        if live.turns_ended.get(&row) != self.tools.live.turns_ended.get(&row) {
            self.tools.stopping = None;
        }
    }

    pub(super) fn stop(&mut self, cx: &mut Context<Self>) {
        if !self.acting(cx).control().enabled {
            return;
        }
        if self.refuse_selected(Action::Stop, cx) {
            return;
        }
        let Some(id) = self.selected_session().map(|s| s.agent.id.clone()) else {
            return;
        };
        if self.tools.gate.removing(&id) {
            return;
        }
        self.tools.gate.unmark(&id);
        if self.stopping() || self.tools.gate.flying(&id, &[Job::Stop]) {
            cx.notify();
            return;
        }
        let known = self.pending_action_id(&id);
        if known.is_none() && is_draft(&id) {
            self.tools.stopping = Some((id.clone(), now_ms()));
            self.tools.stop_named.insert(id);
            cx.notify();
            return;
        }
        self.ask_to_stop(id.clone(), &known.unwrap_or(id), cx);
    }

    pub(super) fn stop_now_named(&mut self, draft: &str, row: &str, cx: &mut Context<Self>) {
        if self.tools.stop_named.remove(draft) {
            self.ask_to_stop(draft.to_owned(), row, cx);
        }
    }

    fn ask_to_stop(&mut self, id: String, row: &str, cx: &mut Context<Self>) {
        let Some(session) = self.sessions.iter().find(|s| s.agent.id == id) else {
            return;
        };
        let request = super::tool::adapter(session).stop(row);
        self.take_live();
        self.tools.stopping = Some((id.clone(), now_ms()));
        let row = row.to_owned();
        self.spawn_send(
            &id.clone(),
            Job::Stop,
            request,
            move |view, result, _| {
                let elsewhere = || t::chat::codex_open_elsewhere().to_owned();
                let missed = match result {
                    Ok(answer) if answer["stopped"] == false => {
                        view.runs_elsewhere(&id, &row).then(elsewhere)
                    }
                    Ok(_) => None,
                    Err(message) => Some(message),
                };
                if let Some(message) = missed {
                    let held = view.tools.resolved(&id);
                    view.tools.stopping.take_if(|(row, _)| *row == held);
                    view.tools.error = Some(message);
                }
            },
            cx,
        );
    }

    fn runs_elsewhere(&self, id: &str, row: &str) -> bool {
        let live = self.source.view().tools;
        let held = self.tools.resolved(id);
        !live.is_working(row)
            && !live.has_ended(row)
            && self
                .sessions
                .iter()
                .any(|s| s.agent.id == held && super::tool::adapter(s).working(s))
    }
}
