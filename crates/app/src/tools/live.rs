use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use notchling_engine::sessions::{Agent, AgentGroup};
use notchling_engine::tools::codex::copies::named_now;
use notchling_local_api::{topics, Event};
use serde_json::Value;

use super::requests::{RowTool, AGY_PREFIX};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionAccount {
    pub id: String,
    pub label: String,
}

pub fn parse_session_account(row: &Value) -> Option<SessionAccount> {
    let account = row.get("account")?;
    let id = text(account, "id").filter(|id| !id.is_empty())?;
    let label = text(account, "label")
        .filter(|label| !label.is_empty())
        .unwrap_or(id);
    Some(SessionAccount {
        id: id.to_owned(),
        label: label.to_owned(),
    })
}

pub fn parse_account_revision(row: &Value) -> u64 {
    row.get("accountRevision")
        .and_then(Value::as_u64)
        .unwrap_or(0)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolLive {
    pub rows: BTreeMap<String, Option<Agent>>,
    pub accounts: BTreeMap<String, Option<SessionAccount>>,
    pub account_revisions: BTreeMap<String, u64>,
    pub codex_running: BTreeSet<String>,
    pub codex_ended: BTreeSet<String>,
    pub codex_waiting: BTreeMap<String, usize>,
    pub agy_open: BTreeSet<String>,
    pub agy_working: BTreeSet<String>,
    pub agy_changes: BTreeMap<String, u64>,
    pub row_changes: BTreeMap<String, u64>,
    pub turns_ended: BTreeMap<String, u64>,
    pub errors: BTreeMap<String, String>,
    pub turned_over: BTreeSet<String>,
    pub compact_failed: BTreeMap<String, String>,
    pub named: BTreeMap<String, String>,
    pub unstarted: BTreeMap<String, String>,
    pub deleted: BTreeSet<String>,
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Follow {
    Waiting,
    Named(String),
    NotStarted(String),
}

fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

pub fn mark_working(agent: &mut Agent) {
    agent.group = AgentGroup::Working;
    agent.label = "Working".to_owned();
}

impl ToolLive {
    pub fn apply(&mut self, event: &Event) -> bool {
        let data = &event.data;
        match event.event.as_str() {
            topics::CODEX_TURN => {
                if let Some(draft) = text(data, "start").or(text(data, "draft")) {
                    match (text(data, "state"), text(data, "id")) {
                        (Some("named"), Some(id)) => {
                            self.named.insert(draft.to_owned(), id.to_owned());
                        }
                        (Some("not_started"), _) => {
                            let why = text(data, "error").filter(|e| !e.is_empty());
                            self.unstarted.insert(
                                draft.to_owned(),
                                why.unwrap_or("Codex didn't start the session.").to_owned(),
                            );
                        }
                        _ => {}
                    }
                }
                let Some(id) = text(data, "id") else {
                    self.generation = self.generation.wrapping_add(1);
                    return true;
                };
                match text(data, "state") {
                    Some("started") => {
                        self.codex_running.insert(id.to_owned());
                        self.codex_ended.remove(id);
                        self.turn_began(id);
                        if let Some(waiting) = self.codex_waiting.get_mut(id) {
                            *waiting = waiting.saturating_sub(1);
                            if *waiting == 0 {
                                self.codex_waiting.remove(id);
                            }
                        }
                    }
                    Some("queued") => {
                        let n = data.get("waiting").and_then(Value::as_u64).unwrap_or(1);
                        self.codex_waiting.insert(id.to_owned(), n.max(1) as usize);
                    }
                    Some("ended") | Some("failed") => {
                        self.codex_running.remove(id);
                        self.codex_ended.insert(id.to_owned());
                        self.turn_ended(id);
                        if let Some(error) = text(data, "error") {
                            self.errors.insert(id.to_owned(), error.to_owned());
                        }
                    }
                    _ => {}
                }
            }
            topics::SESSION_CHANGED => {
                let Some(id) = text(data, "id") else {
                    self.generation = self.generation.wrapping_add(1);
                    return true;
                };
                match data.get("row") {
                    Some(Value::Null) | None => {
                        if data.get("deleted").and_then(Value::as_bool) == Some(true) {
                            self.accounts.remove(id);
                            self.deleted.insert(id.to_owned());
                            self.rows.insert(id.to_owned(), None);
                        } else if !self.codex_running.contains(id) {
                            self.accounts.remove(id);
                            self.rows.remove(id);
                        }
                    }
                    Some(row) => {
                        if let Ok(agent) = serde_json::from_value::<Agent>(row.clone()) {
                            self.rows.insert(id.to_owned(), Some(agent));
                            let account = parse_session_account(row);
                            self.set_account(id, account, parse_account_revision(row));
                        }
                    }
                }
                if matches!(text(data, "change"), Some("turn_ended" | "compacted")) {
                    self.turn_ended(id);
                }
                if id.starts_with(AGY_PREFIX) {
                    self.agy_changed(id, text(data, "change"), text(data, "error"));
                }
                self.compaction_told(id, data);
                if text(data, "change").is_some_and(|change| change != "chunk") {
                    *self.row_changes.entry(id.to_owned()).or_default() += 1;
                }
            }
            _ => return false,
        }
        self.generation = self.generation.wrapping_add(1);
        true
    }

    fn turn_ended(&mut self, id: &str) {
        *self.turns_ended.entry(id.to_owned()).or_default() += 1;
    }

    fn compaction_told(&mut self, id: &str, data: &Value) {
        match text(data, "change") {
            Some("working") => {
                self.compact_failed.remove(id);
            }
            Some("compacted") => {
                let why = text(data, "error").or_else(|| text(data, "reason"));
                match why.filter(|_| text(data, "stop") != Some("cancelled")) {
                    Some(why) => self.compact_failed.insert(id.to_owned(), why.to_owned()),
                    None => self.compact_failed.remove(id),
                };
            }
            _ => {}
        }
    }

    fn agy_changed(&mut self, id: &str, change: Option<&str>, error: Option<&str>) {
        match change {
            Some("closed") | Some("released") => {
                self.agy_open.remove(id);
                self.agy_working.remove(id);
            }
            Some("turn_started") => {
                self.agy_open.insert(id.to_owned());
                self.agy_working.insert(id.to_owned());
                self.turn_began(id);
            }
            Some("elsewhere") => {}
            Some("turn_ended") => {
                self.agy_open.insert(id.to_owned());
                self.agy_working.remove(id);
                if let Some(error) = error {
                    self.errors.insert(id.to_owned(), error.to_owned());
                }
            }
            Some(_) => {
                self.agy_open.insert(id.to_owned());
            }
            None => {}
        }
        *self.agy_changes.entry(id.to_owned()).or_default() += 1;
    }

    fn turn_began(&mut self, id: &str) {
        self.errors.remove(id);
        self.turned_over.insert(id.to_owned());
    }

    pub fn went_on(&mut self, id: &str) {
        self.errors.remove(id);
        self.turned_over.remove(id);
    }

    pub fn turn_failure<'a>(
        &'a self,
        id: &str,
        listed: &'a BTreeMap<String, String>,
    ) -> Option<&'a str> {
        let told = self.errors.get(id);
        let kept = || listed.get(id).filter(|_| !self.turned_over.contains(id));
        told.or_else(kept).map(String::as_str)
    }

    pub fn listed_again(&mut self, id: &str) {
        if self.deleted.remove(id) {
            self.rows.remove(id);
        }
    }

    pub fn began(&mut self, id: &str) -> bool {
        RowTool::of(id) == Some(RowTool::Codex)
            && !self.codex_ended.contains(id)
            && self.codex_running.insert(id.to_owned())
    }

    pub fn starts_over(&mut self, draft: &str) {
        self.named.remove(draft);
        self.unstarted.remove(draft);
    }

    pub fn follow(&self, start: &str) -> Follow {
        if let Some(row) = self.named.get(start) {
            Follow::Named(row.clone())
        } else if let Some(why) = self.unstarted.get(start) {
            Follow::NotStarted(why.clone())
        } else {
            Follow::Waiting
        }
    }

    pub fn is_working(&self, id: &str) -> bool {
        self.codex_running.contains(id) || self.agy_working.contains(id)
    }

    pub fn has_ended(&self, id: &str) -> bool {
        self.codex_ended.contains(id)
    }

    pub fn is_open(&self, id: &str) -> bool {
        self.agy_open.contains(id)
    }

    pub fn waiting(&self, id: &str) -> usize {
        self.codex_waiting.get(id).copied().unwrap_or(0)
    }

    pub fn set_account(
        &mut self,
        id: &str,
        account: Option<SessionAccount>,
        revision: u64,
    ) -> bool {
        let newest = self.raise_account_revision(id, revision);
        if newest {
            self.accounts.insert(id.to_owned(), account);
        }
        newest
    }

    pub fn account_revision(&self, id: &str) -> u64 {
        self.account_revisions.get(id).copied().unwrap_or(0)
    }

    pub fn raise_account_revision(&mut self, id: &str, revision: u64) -> bool {
        let newest = revision >= self.account_revision(id);
        if newest {
            self.account_revisions.insert(id.to_owned(), revision);
        }
        newest
    }

    pub fn transcript_now(
        &self,
        id: &str,
        listed: Option<PathBuf>,
        shared_sessions: &Path,
    ) -> Option<PathBuf> {
        let told = self.rows.get(id).and_then(Option::as_ref);
        let told = told.and_then(|agent| agent.transcript_path.as_ref());
        match (listed, told.map(Path::new)) {
            (Some(listed), Some(told)) => {
                let turn_here = self.is_working(id);
                Some(named_now(shared_sessions, &listed, told, turn_here))
            }
            (listed, _) => listed,
        }
    }

    pub fn overlay(&self, rows: &mut Vec<Agent>) {
        rows.retain(|a| {
            RowTool::of(&a.id).is_none_or(|tool| tool == RowTool::Claude)
                || !matches!(self.rows.get(&a.id), Some(None))
        });
        for agent in rows.iter_mut() {
            if RowTool::of(&agent.id) == Some(RowTool::Agy) {
                if let Some(Some(live)) = self.rows.get(&agent.id) {
                    let transcript = agent.transcript_path.take();
                    let since = agent.since_ms;
                    *agent = live.clone();
                    agent.transcript_path = transcript;
                    agent.since_ms = since;
                }
            }
            if self.is_working(&agent.id) {
                mark_working(agent);
            }
        }
        for (id, live) in &self.rows {
            if let Some(live) = live {
                if RowTool::of(id).is_some_and(|tool| tool != RowTool::Claude)
                    && !rows.iter().any(|a| &a.id == id)
                {
                    let mut agent = live.clone();
                    if self.is_working(id) {
                        mark_working(&mut agent);
                    }
                    rows.push(agent);
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "live_account_tests.rs"]
mod account_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use notchling_engine::sessions::AgentTarget;
    use serde_json::json;

    fn event(name: &str, data: Value) -> Event {
        Event {
            event: name.to_owned(),
            data,
        }
    }

    fn agent(id: &str, group: AgentGroup, label: &str) -> Agent {
        Agent {
            id: id.to_owned(),
            name: id.to_owned(),
            project: "p".into(),
            cwd: "/w/p".into(),
            group,
            label: label.to_owned(),
            detail: None,
            since_ms: 1_000,
            target: AgentTarget::Resume {
                session_id: "s".into(),
                cwd: "/w/p".into(),
            },
            suggested_reply: None,
            transcript_path: Some("/w/p/rollout.jsonl".into()),
            host: "Codex".into(),
            headless: false,
            config_dir: None,
            command: None,
            resume_session_id: None,
            at_prompt: false,
            node: None,
            worktree_path: None,
            blocker: None,
        }
    }

    #[test]
    fn codex_turns_run_queue_and_end() {
        let mut live = ToolLive::default();
        assert!(live.apply(&event(
            "codex.turn",
            json!({"id": "codex:s1", "session": "s1", "state": "started"})
        )));
        assert!(live.is_working("codex:s1"));
        live.apply(&event(
            "codex.turn",
            json!({"id": "codex:s1", "state": "queued", "waiting": 2}),
        ));
        assert_eq!(live.waiting("codex:s1"), 2);
        live.apply(&event(
            "codex.turn",
            json!({"id": "codex:s1", "state": "failed", "error": "exit 1"}),
        ));
        assert!(!live.is_working("codex:s1"));
        assert_eq!(live.errors["codex:s1"], "exit 1");
        live.apply(&event(
            "codex.turn",
            json!({"id": "codex:s1", "state": "started"}),
        ));
        assert_eq!(live.waiting("codex:s1"), 1);
        assert!(live.errors.is_empty());
        live.apply(&event(
            "codex.turn",
            json!({"id": "codex:s1", "state": "started"}),
        ));
        assert_eq!(live.waiting("codex:s1"), 0);
        let before = live.clone();
        live.apply(&event(
            "codex.turn",
            json!({"id": null, "state": "failed", "error": "no codex"}),
        ));
        assert_eq!(live.generation, before.generation + 1);
        assert_eq!(live.errors, before.errors);
        assert!(!live.apply(&event("sessions.changed", json!([]))));
    }

    #[test]
    fn a_draft_is_followed_to_the_session_the_daemon_names_late() {
        let mut live = ToolLive::default();
        live.apply(&event(
            "codex.turn",
            json!({"id": "codex:s9", "session": "s9", "state": "named", "draft": "codex-new:u1"}),
        ));
        assert_eq!(live.named["codex-new:u1"], "codex:s9");
        assert!(
            !live.is_working("codex:s9"),
            "naming is not the turn starting; the started event is"
        );
        live.apply(&event(
            "codex.turn",
            json!({"id": null, "state": "not_started", "draft": "codex-new:u2", "error": "no codex"}),
        ));
        assert_eq!(live.unstarted["codex-new:u2"], "no codex");
        assert_eq!(live.named.len(), 1);
        live.apply(&event(
            "codex.turn",
            json!({"id": null, "state": "not_started", "draft": "codex-new:u3"}),
        ));
        assert!(!live.unstarted["codex-new:u3"].is_empty());
        assert_eq!(
            live.follow("codex-new:u1"),
            Follow::Named("codex:s9".into())
        );
        assert_eq!(
            live.follow("codex-new:u2"),
            Follow::NotStarted("no codex".into())
        );
        assert_eq!(live.follow("codex-new:other"), Follow::Waiting);
    }

    #[test]
    fn a_notchling_agent_row_the_daemon_says_is_gone_is_not_kept_as_a_claude_row() {
        let mut live = ToolLive::default();
        live.rows.insert("notchling:n1".into(), None);
        live.rows
            .insert("00000000000000a1/notchling:n2".into(), None);
        let mut rows = vec![
            agent("notchling:n1", AgentGroup::Working, "Working"),
            agent(
                "00000000000000a1/notchling:n2",
                AgentGroup::Working,
                "Working",
            ),
            agent("aa11bb22", AgentGroup::Working, "Working"),
        ];
        live.overlay(&mut rows);
        let ids: Vec<&str> = rows.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["aa11bb22"]);
    }

    #[test]
    fn a_reply_that_comes_after_the_end_of_its_turn_starts_nothing() {
        let mut live = ToolLive::default();
        assert!(live.began("codex:s1"));
        assert!(live.is_working("codex:s1"));
        for state in ["started", "ended"] {
            live.apply(&event(
                "codex.turn",
                json!({"id": "codex:s2", "state": state}),
            ));
        }
        assert!(!live.began("codex:s2"));
        assert!(!live.is_working("codex:s2"));
    }

    #[test]
    fn a_change_without_a_row_hides_no_listed_row_of_any_tool() {
        for id in ["codex:s1", "agy:a1", "notchling:n1"] {
            let mut live = ToolLive::default();
            let change = json!({"id": id, "session": "s", "row": null});
            live.apply(&event("session.changed", change));
            let mut rows = vec![agent(id, AgentGroup::Completed, "Idle")];
            live.overlay(&mut rows);
            assert_eq!(rows.len(), 1, "{id}: its file is not written yet");
            let known = serde_json::to_value(&rows[0]).unwrap();
            live.apply(&event("session.changed", json!({"id": id, "row": known})));
            live.apply(&event("session.changed", json!({"id": id, "row": null})));
            let mut none = Vec::new();
            live.overlay(&mut none);
            assert!(none.is_empty(), "{id}: the list decides again");
            live.apply(&event(
                "session.changed",
                json!({"id": id, "row": null, "deleted": true}),
            ));
            live.overlay(&mut rows);
            assert!(rows.is_empty(), "{id}: it was deleted");
        }
    }

    #[test]
    fn a_notchling_agent_change_without_a_row_does_not_hide_its_listed_row() {
        let mut live = ToolLive::default();
        for change in ["started", "working", "turn_ended"] {
            assert!(live.apply(&event(
                "session.changed",
                json!({"id": "notchling:n1", "session": "n1", "row": null, "change": change}),
            )));
        }
        let mut rows = vec![agent("notchling:n1", AgentGroup::Completed, "Idle")];
        live.overlay(&mut rows);
        assert_eq!(rows.len(), 1);
        live.apply(&event(
            "session.changed",
            json!({"id": "notchling:n1", "row": null, "deleted": true}),
        ));
        live.overlay(&mut rows);
        assert!(rows.is_empty());
    }

    #[test]
    fn antigravity_changes_say_what_the_daemon_holds() {
        let mut live = ToolLive::default();
        let row = serde_json::to_value(agent("agy:a1", AgentGroup::Working, "Working")).unwrap();
        live.apply(&event(
            "session.changed",
            json!({"id": "agy:a1", "session": "a1", "row": row, "change": "turn_started"}),
        ));
        assert!(live.is_open("agy:a1") && live.is_working("agy:a1"));
        assert_eq!(live.agy_changes["agy:a1"], 1);
        live.apply(&event(
            "session.changed",
            json!({"id": "agy:a1", "row": null, "change": "turn_ended", "error": "died"}),
        ));
        assert!(live.is_open("agy:a1") && !live.is_working("agy:a1"));
        assert_eq!(live.errors["agy:a1"], "died");
        live.apply(&event(
            "session.changed",
            json!({"id": "agy:a1", "row": null, "change": "closed"}),
        ));
        assert!(!live.is_open("agy:a1"));
        assert_eq!(live.agy_changes["agy:a1"], 3);
    }

    #[test]
    fn a_session_another_agy_holds_is_read_again_but_never_counted_open() {
        let mut live = ToolLive::default();
        live.apply(&event(
            "session.changed",
            json!({"id": "agy:a1", "row": null, "change": "elsewhere"}),
        ));
        assert!(
            !live.is_open("agy:a1"),
            "or Chat would never ask to open it"
        );
        assert_eq!(live.agy_changes["agy:a1"], 1, "but it reads the log again");
        live.apply(&event(
            "session.changed",
            json!({"id": "agy:a1", "row": null, "change": "loaded"}),
        ));
        live.apply(&event(
            "session.changed",
            json!({"id": "agy:a1", "row": null, "change": "released"}),
        ));
        assert!(
            !live.is_open("agy:a1"),
            "released: opened again, it loads all of it"
        );
    }

    #[test]
    fn the_overlay_replaces_removes_adds_and_marks_working() {
        let mut live = ToolLive::default();
        let fresh = Agent {
            name: "Edit hello".into(),
            transcript_path: None,
            ..agent("agy:a1", AgentGroup::Working, "Working")
        };
        live.apply(&event(
            "session.changed",
            json!({"id": "agy:a1", "row": serde_json::to_value(&fresh).unwrap(), "change": "loaded"}),
        ));
        live.apply(&event(
            "session.changed",
            json!({"id": "agy:new", "row": serde_json::to_value(agent("agy:new", AgentGroup::Completed, "Antigravity")).unwrap(), "change": "loaded"}),
        ));
        live.apply(&event(
            "session.changed",
            json!({"id": "codex:gone", "row": null, "deleted": true}),
        ));
        live.apply(&event(
            "codex.turn",
            json!({"id": "codex:s1", "state": "started"}),
        ));
        let mut rows = vec![
            agent("aa11bb22", AgentGroup::Completed, "Done"),
            agent("agy:a1", AgentGroup::Completed, "Antigravity"),
            agent("codex:gone", AgentGroup::Completed, "Idle"),
            agent("codex:s1", AgentGroup::Completed, "Idle"),
        ];
        live.overlay(&mut rows);
        let ids: Vec<&str> = rows.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["aa11bb22", "agy:a1", "codex:s1", "agy:new"]);
        assert_eq!(rows[1].name, "Edit hello");
        assert_eq!(rows[1].group, AgentGroup::Working);
        assert_eq!(
            rows[1].transcript_path.as_deref(),
            Some("/w/p/rollout.jsonl"),
            "the listed row's file stays"
        );
        assert_eq!(
            (rows[2].group, rows[2].label.as_str()),
            (AgentGroup::Working, "Working")
        );
        assert_eq!(rows[3].group, AgentGroup::Completed);
    }

    #[test]
    fn a_live_antigravity_row_keeps_when_it_was_last_used() {
        let mut live = ToolLive::default();
        let stamped = Agent {
            since_ms: 9_000_000,
            ..agent("agy:a1", AgentGroup::Completed, "Antigravity")
        };
        live.apply(&event(
            "session.changed",
            json!({"id": "agy:a1", "row": serde_json::to_value(&stamped).unwrap(), "change": "loaded"}),
        ));
        let mut rows = vec![agent("agy:a1", AgentGroup::Completed, "Antigravity")];
        live.overlay(&mut rows);
        assert_eq!(rows[0].since_ms, 1_000, "the file's time");
    }
}
