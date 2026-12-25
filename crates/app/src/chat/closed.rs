use std::collections::HashMap;

use notchling_engine::sessions::AgentTarget;
use serde_json::{Map, Value};

use super::data::{Session, Tool};

pub const KEY: &str = "chatClosedSessions";
const KEEP_S: f64 = 30.0 * 24.0 * 3600.0;

fn here(session: &Session) -> bool {
    session.tool == Tool::Claude && session.agent.node.is_none()
}

pub fn claude_job_key(session: &Session) -> Option<&str> {
    match &session.agent.target {
        AgentTarget::Job(job) if here(session) => Some(job),
        _ => None,
    }
}

pub fn continued_as<'a>(session: &Session, rows: &'a [Session]) -> Option<&'a Session> {
    if !here(session) {
        return None;
    }
    let others = || rows.iter().filter(|row| row.agent.id != session.agent.id);
    if let Some(job) = claude_job_key(session) {
        return others().find(|row| claude_job_key(row) == Some(job));
    }
    others().find(|row| {
        here(row) && row.agent.resume_session_id.as_deref() == Some(session.agent.id.as_str())
    })
}

pub fn is_closed(session: &Session, closed: &HashMap<String, f64>) -> bool {
    claude_job_key(session).is_some_and(|job| closed.contains_key(job))
        || closed
            .get(&session.agent.id)
            .is_some_and(|at| session.agent.since_ms as f64 / 1000.0 <= *at)
}

pub fn close(closed: &mut HashMap<String, f64>, ids: &[String], now_s: f64) {
    closed.retain(|_, at| now_s - *at < KEEP_S);
    for id in ids {
        closed.insert(id.clone(), now_s);
    }
}

pub fn ids_of(sessions: &[Session], tool: Tool) -> Vec<String> {
    sessions
        .iter()
        .filter(|s| s.tool == tool)
        .map(|s| s.agent.id.clone())
        .collect()
}

pub fn from_value(value: Option<&Value>) -> HashMap<String, f64> {
    value
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(k, v)| v.as_f64().map(|at| (k.clone(), at)))
                .collect()
        })
        .unwrap_or_default()
}

pub fn to_value(closed: &HashMap<String, f64>) -> Value {
    let mut map = Map::new();
    for (id, at) in closed {
        map.insert(id.clone(), Value::from(*at));
    }
    Value::Object(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::sidebar::tests::session;
    use notchling_engine::sessions::{AgentGroup, NodeRef};

    fn row(id: &str, tool: Tool, since_ms: i64) -> Session {
        let mut s = session(id, AgentGroup::Completed, None, tool);
        s.agent.since_ms = since_ms;
        s
    }

    #[test]
    fn a_closed_row_stays_hidden_until_it_is_used_again() {
        let mut closed = HashMap::new();
        close(&mut closed, &["codex:a".into()], 100.0);
        assert!(is_closed(&row("codex:a", Tool::Codex, 90_000), &closed));
        assert!(
            !is_closed(&row("codex:a", Tool::Codex, 101_000), &closed),
            "used after"
        );
        assert!(!is_closed(&row("codex:b", Tool::Codex, 90_000), &closed));
    }

    #[test]
    fn claude_code_rows_can_be_closed_by_job_before_the_transcript_is_named() {
        let mut closed = HashMap::new();
        close(&mut closed, &["abc".into()], 100.0);
        let mut named = row("uuid", Tool::Claude, 1);
        named.agent.target = AgentTarget::Job("abc".into());
        assert!(is_closed(&named, &closed));
        named.agent.since_ms = 101_000;
        assert!(is_closed(&named, &closed));
    }

    #[test]
    fn claude_and_notchling_rows_can_be_closed() {
        let mut closed = HashMap::new();
        close(&mut closed, &["abc".into(), "notchling:xyz".into()], 100.0);
        assert!(is_closed(&row("abc", Tool::Claude, 1), &closed));
        assert!(is_closed(
            &row("notchling:xyz", Tool::Notchling, 1),
            &closed
        ));
    }

    #[test]
    fn an_exited_run_continues_in_the_job_that_resumed_it_on_this_machine() {
        let mut exited = row("uuid", Tool::Claude, 1);
        exited.agent.target = AgentTarget::Resume {
            session_id: "uuid".into(),
            cwd: "/w/app".into(),
        };
        let far = NodeRef {
            id: "n1".into(),
            name: "worker".into(),
            online: true,
        };
        let resumed = |id: &str, node: Option<&NodeRef>| {
            let mut s = row(id, Tool::Claude, 2);
            s.agent.target = AgentTarget::Job("abc".into());
            s.agent.resume_session_id = Some("uuid".into());
            s.agent.node = node.cloned();
            s
        };
        let found =
            |open: &Session, rows: &[Session]| continued_as(open, rows).map(|s| s.agent.id.clone());
        let rows = [resumed("far", Some(&far)), resumed("near", None)];
        assert_eq!(found(&exited, &rows).as_deref(), Some("near"));
        assert_eq!(found(&exited, &rows[..1]), None);
        let mut away = exited.clone();
        away.agent.node = Some(far.clone());
        assert_eq!(found(&away, &rows), None);
    }

    #[test]
    fn an_open_job_follows_its_own_new_id_and_never_a_job_that_resumed_it() {
        let mut open = row("uuid", Tool::Claude, 1);
        open.agent.target = AgentTarget::Job("abc".into());
        let mut fork = row("fork", Tool::Claude, 2);
        fork.agent.target = AgentTarget::Job("def".into());
        fork.agent.resume_session_id = Some("uuid".into());
        let mut next = row("next", Tool::Claude, 3);
        next.agent.target = AgentTarget::Job("abc".into());
        let rows = [fork, next];
        assert_eq!(
            continued_as(&open, &rows).map(|s| s.agent.id.as_str()),
            Some("next")
        );
        assert!(continued_as(&open, &rows[..1]).is_none());
    }

    #[test]
    fn close_all_takes_one_tool_and_old_closes_are_forgotten() {
        let rows = vec![
            row("codex:a", Tool::Codex, 1),
            row("agy:b", Tool::Antigravity, 1),
            row("codex:c", Tool::Codex, 1),
            row("x", Tool::Claude, 1),
        ];
        assert_eq!(ids_of(&rows, Tool::Codex), ["codex:a", "codex:c"]);
        assert_eq!(ids_of(&rows, Tool::Claude), ["x"]);
        let mut closed = HashMap::from([("agy:old".to_owned(), 0.0)]);
        close(&mut closed, &ids_of(&rows, Tool::Antigravity), KEEP_S + 1.0);
        assert!(!closed.contains_key("agy:old"));
        assert!(closed.contains_key("agy:b"));
    }

    #[test]
    fn the_setting_reads_back_what_was_written() {
        let closed = HashMap::from([("codex:a".to_owned(), 12.5)]);
        assert_eq!(from_value(Some(&to_value(&closed))), closed);
        assert!(from_value(Some(&Value::from("junk"))).is_empty());
        assert!(from_value(None).is_empty());
    }
}
