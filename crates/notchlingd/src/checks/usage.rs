use super::TAIL_BYTES;
use notchling_engine::checks::saved::Kind;
use notchling_engine::checks::turn_end::{codex_turn_tokens, TurnTool};
use notchling_engine::cost::prices;
use notchling_engine::sessions::Agent;
use notchling_engine::tools::agy::{app_store, elsewhere};
use notchling_engine::tools::agy_sidecar::ids::is_uuid;
use notchling_engine::transcript::util::{date_field, parse_date};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

fn tail(path: &Path) -> Option<(String, bool)> {
    let mut file = std::fs::File::open(path).ok()?;
    let size = file.seek(SeekFrom::End(0)).ok()?;
    file.seek(SeekFrom::Start(size.saturating_sub(TAIL_BYTES)))
        .ok()?;
    let mut tail = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut tail).ok()?;
    if size > TAIL_BYTES {
        let end = tail.iter().position(|b| *b == b'\n')?;
        tail.drain(..=end);
    }
    Some((String::from_utf8(tail).ok()?, size <= TAIL_BYTES))
}

fn claude_tokens(text: &str, complete: bool, kind: Kind, since: f64) -> Option<u64> {
    let mut boundary = complete && kind == Kind::GateFix;
    let mut calls = HashMap::new();
    for raw in text.lines() {
        let line: Value = serde_json::from_str(raw).ok()?;
        if line["isSidechain"] == true {
            continue;
        }
        let message = &line["message"];
        let prompt = &message["content"];
        if kind == Kind::CiFix
            && line["type"] == "user"
            && (prompt.is_string()
                || prompt
                    .as_array()
                    .is_some_and(|items| items.iter().any(|i| i["type"] == "text")))
        {
            boundary = date_field(&line)? >= since;
            calls.clear();
        }
        if line["type"] != "assistant" || message["model"] == "<synthetic>" {
            continue;
        }
        if date_field(&line)? < since {
            if kind == Kind::GateFix {
                boundary = true;
            }
            continue;
        }
        let id = message["id"].as_str()?.to_owned();
        let request = line["requestId"].as_str().unwrap_or_default().to_owned();
        let total = prices::tokens(&message["usage"]).iter().sum::<f64>() as u64;
        calls.insert((id, request), total);
    }
    if !boundary || calls.is_empty() || calls.values().any(|n| *n == 0) {
        return None;
    }
    calls.into_values().try_fold(0u64, u64::checked_add)
}

fn agy_tokens(text: &str, since: f64) -> Option<u64> {
    let mut count = None;
    for raw in text.lines() {
        let step: Value = serde_json::from_str(raw).ok()?;
        match step["type"].as_str() {
            Some("USER_INPUT") => {
                let at = parse_date(step["created_at"].as_str()?)?;
                count = (at >= since).then_some(0u64);
            }
            Some("PLANNER_RESPONSE") if count.is_some() => {
                let input = step["input_tokens"].as_u64()?;
                let read = step["cache_read_tokens"].as_u64().unwrap_or(0);
                let output = step["output_tokens"].as_u64()?;
                count = Some(
                    count?
                        .checked_add(input)?
                        .checked_add(read)?
                        .checked_add(output)?,
                );
            }
            _ => {}
        }
    }
    count.filter(|n| *n > 0)
}

pub fn tokens(
    agents: &[Agent],
    agy: &Path,
    session: &str,
    kind: Kind,
    since_ms: i64,
) -> Option<u64> {
    let since = since_ms as f64 / 1000.0;
    let mut local = agents.iter().filter(|a| a.node.is_none());
    match TurnTool::of(session) {
        Some(TurnTool::Codex) => {
            let agent = local.find(|a| a.id == session)?;
            let (text, complete) = tail(Path::new(agent.transcript_path.as_deref()?))?;
            let start = text.lines().rev().find_map(|raw| {
                let line: Value = serde_json::from_str(raw).ok()?;
                (line["payload"]["type"] == "task_started").then_some(line)
            })?;
            if date_field(&start)? < since {
                return None;
            }
            codex_turn_tokens(&text, complete)
        }
        Some(TurnTool::Antigravity) => {
            let id = session.split_once(':')?.1;
            if !is_uuid(id) || !local.any(|a| a.id == session) {
                return None;
            }
            let app = app_store::root_beside(agy);
            let root = if app_store::exists(&app, id) {
                &app
            } else {
                agy
            };
            let (text, _) = tail(&elsewhere::log_path(root, id))?;
            agy_tokens(&text, since)
        }
        None => {
            let agent = local.find(|a| a.session_id().as_deref() == Some(session))?;
            let (text, complete) = tail(Path::new(agent.transcript_path.as_deref()?))?;
            claude_tokens(&text, complete, kind, since)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEFORE: &str = r#"{"type":"assistant","timestamp":"1970-01-01T00:00:01Z","message":{"id":"old","usage":{"input_tokens":200}}}"#;
    const PROMPT: &str =
        r#"{"type":"user","timestamp":"1970-01-01T00:00:02Z","message":{"content":"fix"}}"#;
    const AFTER: &str = r#"{"type":"assistant","timestamp":"1970-01-01T00:00:03Z","message":{"id":"new","usage":{"input_tokens":5,"output_tokens":3,"cache_read_input_tokens":7,"cache_creation_input_tokens":4}}}"#;
    const TOOL: &str = r#"{"type":"user","message":{"content":[{"type":"tool_result"}]}}"#;

    #[test]
    fn claude_counts_only_post_block_usage_and_deduplicates_streamed_messages() {
        let text = [BEFORE, AFTER, AFTER, TOOL].join("\n");
        assert_eq!(claude_tokens(&text, false, Kind::GateFix, 1.5), Some(19));
        assert_eq!(claude_tokens(AFTER, false, Kind::GateFix, 1.5), None);
        assert_eq!(claude_tokens(AFTER, true, Kind::GateFix, 1.5), Some(19));
        assert_eq!(claude_tokens(&text, true, Kind::GateFix, 4.0), None);
    }

    #[test]
    fn a_ci_turn_must_start_after_the_failure_and_have_a_prompt_in_the_tail() {
        let text = [BEFORE, PROMPT, AFTER, TOOL].join("\n");
        assert_eq!(claude_tokens(&text, false, Kind::CiFix, 1.5), Some(19));
        assert_eq!(claude_tokens(&text, true, Kind::CiFix, 2.5), None);
        assert_eq!(claude_tokens(AFTER, false, Kind::CiFix, 1.5), None);
    }

    #[test]
    fn antigravity_counts_only_the_last_turn_with_usage() {
        let start = r#"{"type":"USER_INPUT","created_at":"1970-01-01T00:00:02Z"}"#;
        let step = r#"{"type":"PLANNER_RESPONSE","input_tokens":10,"output_tokens":2,"cache_read_tokens":1}"#;
        let text = [start, step, start, step, step].join("\n");
        assert_eq!(agy_tokens(&text, 1.5), Some(26));
        assert_eq!(agy_tokens(&text, 2.5), None);
        assert_eq!(agy_tokens(step, 1.5), None);
        assert_eq!(agy_tokens(start, 1.5), None);
    }
    #[test]
    fn local_rows_supply_usage_after_the_event_without_trusting_a_hook_path() {
        let dir = std::env::temp_dir().join(format!("nl-checks-usage-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let rollout = dir.join("rollout-c1.jsonl");
        let text = [
            r#"{"timestamp":"1970-01-01T00:00:00Z","type":"session_meta","payload":{"id":"c1","cwd":"/work/app"}}"#,
            r#"{"timestamp":"1970-01-01T00:00:01Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":100}}}}"#,
            r#"{"timestamp":"1970-01-01T00:00:02Z","type":"event_msg","payload":{"type":"task_started"}}"#,
            r#"{"timestamp":"1970-01-01T00:00:03Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":132}}}}"#,
        ].join("\n");
        std::fs::write(&rollout, text).unwrap();
        let mut rows = [notchling_engine::tools::codex::list::session(&rollout).unwrap()];
        assert_eq!(
            tokens(&rows, &dir, "codex:c1", Kind::CiFix, 1_500),
            Some(32)
        );
        assert_eq!(tokens(&rows, &dir, "codex:c1", Kind::CiFix, 2_500), None);
        let path = dir.join("s1.jsonl");
        std::fs::write(&path, [BEFORE, AFTER].join("\n")).unwrap();
        rows[0].id = "job:42".into();
        rows[0].target = notchling_engine::sessions::AgentTarget::Job("42".into());
        rows[0].transcript_path = Some(path.display().to_string());
        assert_eq!(tokens(&rows, &dir, "s1", Kind::GateFix, 1_500), Some(19));
        assert_eq!(tokens(&rows, &dir, "s2", Kind::GateFix, 1_500), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
