use std::collections::HashMap;

use notchling_engine::contract::Tool as ContractTool;
use notchling_engine::sessions::AgentGroup;

use super::data::{Session, Tool};
use super::markers;

pub const KEY: &str = "chatUsedSessions";
const KEEP_S: f64 = 30.0 * 24.0 * 3600.0;
pub const RECENT_S: f64 = 3600.0;

pub use crate::tools::requests::is_draft;

pub fn shown(session: &Session, used: &HashMap<String, f64>, now_s: f64) -> bool {
    let agent = &session.agent;
    !matches!(session.tool, Tool::Codex | Tool::Antigravity)
        || is_draft(&agent.id)
        || used.contains_key(&agent.id)
        || agent.group != AgentGroup::Completed
        || now_s - agent.since_ms as f64 / 1000.0 < RECENT_S
}

pub fn is_delegated_job(
    id: &str,
    delegated: &std::collections::HashSet<String>,
    used: &HashMap<String, f64>,
) -> bool {
    delegated.contains(id) && !used.contains_key(id)
}

pub fn is_pruned_leftover(
    session: &Session,
    pruned: &std::collections::HashSet<String>,
    used: &HashMap<String, f64>,
) -> bool {
    let agent = &session.agent;
    is_delegated_job(&agent.id, pruned, used)
        && (agent.label == markers::EXITED
            || (prefixed(&bare(&agent.id)) && agent.group == AgentGroup::Completed))
}

fn bare(id: &str) -> String {
    notchling_cluster::Qualified::parse(id).map_or_else(|| id.to_owned(), |q| q.id)
}

fn prefixed(bare: &str) -> bool {
    ContractTool::of_session(bare).is_some_and(|tool| !tool.row_prefix().is_empty())
}

pub fn mark(
    used: &mut HashMap<String, f64>,
    id: &str,
    now_s: f64,
    delegated: impl Fn(&str) -> bool,
) -> bool {
    let bare = bare(id);
    let markable = delegated(id) || (prefixed(&bare) && !is_draft(&bare));
    if !markable {
        return false;
    }
    if used.get(id).is_some_and(|at| now_s - at < 24.0 * 3600.0) {
        return false;
    }
    used.retain(|id, at| now_s - *at < KEEP_S || delegated(id));
    used.insert(id.to_owned(), now_s);
    true
}

pub fn forget(used: &mut HashMap<String, f64>, ids: &[String]) -> bool {
    let before = used.len();
    used.retain(|id, _| !ids.contains(id));
    used.len() != before
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::sidebar::tests::session;

    fn none(_: &str) -> bool {
        false
    }

    fn row(id: &str, tool: Tool) -> Session {
        session(id, AgentGroup::Completed, None, tool)
    }

    fn shown_now(session: &Session, used: &HashMap<String, f64>) -> bool {
        shown(
            session,
            used,
            session.agent.since_ms as f64 / 1000.0 + 2.0 * RECENT_S,
        )
    }

    #[test]
    fn a_remote_codex_row_the_user_opened_stays_after_an_hour() {
        let remote = "00000000000000a1/codex:s1";
        let mut used = HashMap::new();
        assert!(mark(&mut used, remote, 5_000.0, none));
        assert!(!mark(&mut used, remote, 5_001.0, none), "once a day");
        assert!(!mark(&mut used, "00000000000000a1/aa11bb22", 5_000.0, none));
        assert!(!mark(&mut used, "00000000000000a1/shell:j1", 5_000.0, none));
        let row = row(remote, Tool::Codex);
        assert!(shown_now(&row, &used));
        assert!(!shown_now(&row, &HashMap::new()));
    }

    #[test]
    fn a_hand_off_shows_while_it_works_and_an_hour_after() {
        let used = HashMap::new();
        let now = 10_000_000.0;
        let mut working = row("codex:d", Tool::Codex);
        working.agent.group = AgentGroup::Working;
        assert!(shown(&working, &used, now), "working now, made elsewhere");
        let mut asks = row("agy:d", Tool::Antigravity);
        asks.agent.group = AgentGroup::NeedsInput;
        assert!(shown(&asks, &used, now), "waiting on an answer");
        let mut done = row("codex:e", Tool::Codex);
        done.agent.since_ms = ((now - RECENT_S + 60.0) * 1000.0) as i64;
        assert!(shown(&done, &used, now), "ended within the hour");
        done.agent.since_ms = ((now - RECENT_S - 60.0) * 1000.0) as i64;
        assert!(
            !shown(&done, &used, now),
            "ended over an hour ago, never used here"
        );
    }

    #[test]
    fn only_rows_used_here_show_and_claude_code_always_does() {
        let mut used = HashMap::new();
        assert!(shown_now(&row("abc", Tool::Claude), &used));
        assert!(!shown_now(&row("codex:a", Tool::Codex), &used));
        assert!(!shown_now(&row("agy:b", Tool::Antigravity), &used));
        assert!(
            shown_now(&row("codex-new:1", Tool::Codex), &used),
            "a draft"
        );
        assert!(mark(&mut used, "codex:a", 100.0, none));
        assert!(shown_now(&row("codex:a", Tool::Codex), &used));
        assert!(!mark(&mut used, "codex:a", 200.0, none), "already today");
        assert!(!mark(&mut used, "abc", 200.0, none));
        assert!(!mark(&mut used, "agy-new:1", 200.0, none));
    }

    #[test]
    fn an_agent_run_and_a_delegated_claude_run_are_marked_too() {
        let mut used = HashMap::new();
        let delegated = |id: &str| id == "abc";
        assert!(mark(&mut used, "notchling:a", 100.0, delegated));
        assert!(mark(&mut used, "abc", 100.0, delegated));
        assert!(!mark(&mut used, "def", 100.0, delegated));
        assert!(!mark(&mut used, "notchling-new:1", 100.0, delegated));
        assert!(!mark(&mut used, "claude-new:1", 100.0, delegated));
    }

    #[test]
    fn a_delegated_runs_use_outlasts_the_thirty_days() {
        let mut used =
            HashMap::from([("codex:job".to_owned(), 0.0), ("codex:old".to_owned(), 0.0)]);
        let delegated = |id: &str| id == "codex:job";
        assert!(mark(&mut used, "codex:b", KEEP_S + 1.0, delegated));
        assert!(used.contains_key("codex:job"));
        assert!(!used.contains_key("codex:old"));
    }

    #[test]
    fn a_delegated_job_is_left_out_until_it_is_used_here() {
        let delegated = std::collections::HashSet::from(["codex:job".to_owned()]);
        let mut used = HashMap::new();
        assert!(is_delegated_job("codex:job", &delegated, &used));
        assert!(!is_delegated_job("codex:other", &delegated, &used));
        assert!(!is_delegated_job("abc", &delegated, &used));
        assert!(mark(&mut used, "codex:job", 100.0, none));
        assert!(!is_delegated_job("codex:job", &delegated, &used));
    }

    #[test]
    fn a_pruned_row_is_left_over_only_when_finished_and_never_used() {
        let ids = ["abc", "codex:a", "00000000000000a1/notchling:b"];
        let pruned: std::collections::HashSet<String> = ids.map(str::to_owned).into();
        let none = HashMap::new();
        let leftover = |s: &Session| is_pruned_leftover(s, &pruned, &none);
        assert!(!leftover(&row("abc", Tool::Claude)), "a resumed live run");
        let mut exited = row("abc", Tool::Claude);
        exited.agent.label = markers::EXITED.into();
        assert!(leftover(&exited));
        assert!(leftover(&row("codex:a", Tool::Codex)));
        assert!(leftover(&row(ids[2], Tool::Notchling)));
        assert!(!leftover(&row("codex:other", Tool::Codex)), "not pruned");
        let mut working = row("codex:a", Tool::Codex);
        working.agent.group = AgentGroup::Working;
        assert!(!leftover(&working));
        let used = HashMap::from([("codex:a".to_owned(), 0.0)]);
        let opened = row("codex:a", Tool::Codex);
        assert!(!is_pruned_leftover(&opened, &pruned, &used));
    }

    #[test]
    fn old_uses_are_forgotten_and_closing_forgets() {
        let mut used = HashMap::from([("agy:old".to_owned(), 0.0)]);
        assert!(mark(&mut used, "agy:b", KEEP_S + 1.0, none));
        assert!(!used.contains_key("agy:old"));
        assert!(forget(&mut used, &["agy:b".to_owned()]));
        assert!(used.is_empty());
        assert!(!forget(&mut used, &["agy:b".to_owned()]));
    }
}
