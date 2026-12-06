use crate::agent_cards::{row_id, AskDesk, AskView};
use crate::agent_runner::AgentHosts;
use crate::ask_ops::{AskOps, Taken};
use notchling_engine::ask::{
    check_new, AskState, Asker, By, Found, Mode, New, Row, MAX_CHOICES, MAX_CHOICE_CHARS,
    MAX_QUESTION_CHARS, MIN_CHOICES,
};
use notchling_events::kinds::choices::AskThen;
use std::path::Path;
use std::sync::{Arc, Weak};

pub(crate) const KEY: &str = "notchling-ask:";

fn key_of(rpc: &str) -> String {
    format!("{KEY}{rpc}")
}

fn choices_of(options: &[String]) -> Option<Vec<String>> {
    let fits = (MIN_CHOICES..=MAX_CHOICES).contains(&options.len())
        && options
            .iter()
            .all(|o| !o.trim().is_empty() && o.chars().count() <= MAX_CHOICE_CHARS);
    fits.then(|| options.to_vec())
}

impl AskOps {
    pub fn attach_agents(&self, hosts: &Arc<AgentHosts>) {
        let _ = self.agents.set(Arc::downgrade(hosts));
    }

    fn agent_row(&self, session: &str, rpc: &str) -> Option<Row> {
        self.store
            .by_key(&key_of(rpc), std::process::id())
            .ok()
            .flatten()
            .filter(|row| row.session == row_id(session))
    }

    pub(crate) fn hand_to_agent(&self, row: &Row) {
        let (Some(rpc), Some(session)) = (
            row.key.strip_prefix(KEY),
            row.session
                .strip_prefix(notchling_engine::tools::notchling_agent::list::ROW_PREFIX),
        ) else {
            return;
        };
        let Some(hosts) = self.agents.get().and_then(Weak::upgrade) else {
            return;
        };
        let answered = row.state == AskState::Answered;
        let answer = row.answer.as_deref().filter(|_| answered);
        let sent = hosts.runner.answer_ask(session, rpc, answer);
        if answered {
            let (to, then) = match sent {
                Ok(()) => (AskState::Delivered, AskThen::Delivered),
                Err(_) => (AskState::Gone, AskThen::Gone),
            };
            self.end_row(&row.id, &[AskState::Answered], to, then, self.now());
        }
    }
}

impl AskDesk for AskOps {
    fn raise(&self, session: &str, rpc: &str, question: &str, options: &[String], folder: &str) {
        let pid = std::process::id();
        let key = key_of(rpc);
        if matches!(self.store.by_key(&key, pid), Ok(Some(_))) {
            return;
        }
        let question: String = question.chars().take(MAX_QUESTION_CHARS).collect();
        let mut choices = choices_of(options);
        if check_new(&question, choices.as_deref(), false).is_err() {
            choices = None;
            if check_new(&question, None, false).is_err() {
                return;
            }
        }
        let id = row_id(session);
        let new = New {
            key,
            session: id.clone(),
            session_id: Some(id),
            pid,
            pid_start: self.procs.start_time(pid),
            branch: Path::new(folder)
                .is_dir()
                .then(|| notchling_engine::ask::branch(Path::new(folder)))
                .flatten(),
            folder: Some(folder.to_string()).filter(|f| !f.is_empty()),
            question,
            choices,
            main_may_answer: false,
            mode: Mode::Background,
            deadline_ms: None,
        };
        let now = self.now();
        let Ok(row) = self.store.insert(&new, now) else {
            return;
        };
        let found = Found {
            asker: Asker::Main,
            agent_id: None,
            label: None,
            agent_type: None,
            model: None,
            tool_use_id: None,
        };
        let _ = self.store.set_found(&row.id, &found, now);
        let row = self.store.get(&row.id).ok().flatten().unwrap_or(row);
        self.publish_changed(&row);
        self.emit_then(&row, AskThen::Asked);
        self.settled(&row.id);
    }

    fn withdraw(&self, session: &str, rpc: &str) {
        if let Some(row) = self.agent_row(session, rpc) {
            self.end_row(
                &row.id,
                &[AskState::Open],
                AskState::Gone,
                AskThen::Gone,
                self.now(),
            );
        }
    }

    fn open_ask(&self, session: &str) -> Option<AskView> {
        self.store
            .list(Some(session))
            .ok()?
            .into_iter()
            .find(|row| row.state == AskState::Open && row.key.starts_with(KEY))
            .map(|row| AskView {
                id: row.id,
                question: row.question,
                options: row.choices.unwrap_or_default(),
            })
    }

    fn answer_row(&self, id: &str, text: Option<&str>, choice: Option<u8>) -> Result<bool, String> {
        match self.answer(id, text, choice, By::Mac) {
            Ok(Taken::Won) => Ok(true),
            Ok(Taken::Lost { .. }) => Ok(false),
            Err(e) => Err(e.message),
        }
    }
}

#[cfg(test)]
#[path = "ask_agent_tests.rs"]
mod tests;
