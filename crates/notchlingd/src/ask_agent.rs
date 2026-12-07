use crate::agent_cards::{row_id, AskDesk, AskView};
use crate::agent_runner::AgentHosts;
use crate::ask_ops::{AskOps, Taken};
use notchling_engine::ask::{
    check_new, AskState, Asker, By, Found, Mode, New, Row, MAX_CHOICES, MAX_CHOICE_CHARS,
    MAX_QUESTION_CHARS, MIN_CHOICES,
};
use notchling_events::kinds::choices::AskThen;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Weak};

pub(crate) const KEY: &str = "notchling-ask:";

struct AskKeys(AtomicU64);

impl AskKeys {
    fn starting(seq: u64) -> AskKeys {
        AskKeys(AtomicU64::new(seq))
    }

    fn next(&self, rpc: &str) -> String {
        format!("{KEY}{}:{rpc}", self.0.fetch_add(1, Ordering::Relaxed))
    }
}

fn boot_seq() -> u64 {
    notchling_engine::vault::random_id("")
        .and_then(|hex| u64::from_str_radix(hex.get(..15)?, 16).ok())
        .unwrap_or_else(|| crate::acting_ops::now_ms().max(0) as u64)
}

static KEYS: LazyLock<AskKeys> = LazyLock::new(|| AskKeys::starting(boot_seq()));

fn key_of(rpc: &str) -> String {
    KEYS.next(rpc)
}

fn rpc_of(key: &str) -> Option<&str> {
    let (seq, rpc) = key.strip_prefix(KEY)?.split_once(':')?;
    (!seq.is_empty() && seq.bytes().all(|b| b.is_ascii_digit())).then_some(rpc)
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

    fn agent_row(&self, session: &str, rpc: &str, states: &[AskState]) -> Option<Row> {
        self.store
            .list(Some(&row_id(session)))
            .ok()?
            .into_iter()
            .find(|row| states.contains(&row.state) && rpc_of(&row.key) == Some(rpc))
    }

    pub(crate) fn hand_to_agent(&self, row: &Row) {
        let (Some(rpc), Some(session)) = (
            rpc_of(&row.key),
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
        if self
            .agent_row(session, rpc, &[AskState::Open, AskState::Answered])
            .is_some()
        {
            return;
        }
        let key = key_of(rpc);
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
        if let Some(row) = self.agent_row(session, rpc, &[AskState::Open]) {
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
