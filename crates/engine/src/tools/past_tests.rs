use super::*;
use crate::sessions::history::{History, Query, Source};
use crate::sessions::testutil::TempDir;
use crate::tools::codex::list as codex_list;
use crate::tools::notchling_agent::list as notchling_list;
use std::collections::HashSet;

fn past_of(source: Source) -> Item {
    History::new()
        .page(&Query {
            sources: &[source],
            ended: Vec::new(),
            skip: &HashSet::new(),
            since_ms: None,
            keep: &|_, _| true,
            after: None,
            limit: 30,
        })
        .items
        .remove(0)
}

fn as_listed(mut past: Agent, listed: &Agent) -> Agent {
    assert_eq!(past.label, LABEL);
    past.label = listed.label.clone();
    past
}

#[test]
fn a_finished_codex_session_is_the_row_the_list_makes() {
    let dir = TempDir::new("past-codex");
    let path = dir.write(
        "sessions/2026/11/07/rollout-2026-11-07T08-00-00-aaaa-1111.jsonl",
        concat!(
            r#"{"type":"session_meta","payload":{"id":"aaaa-1111","cwd":"/w/app"}}"#,
            "\n",
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Fix it"}]}}"#,
            "\n",
        ),
    );
    let path = std::fs::canonicalize(path).unwrap();
    let listed = codex_list::session(&path).expect("listed");
    let past = agent(past_of(Source::codex(dir.path("sessions"))));
    assert_eq!(as_listed(past, &listed), listed);
}

#[test]
fn a_finished_notchling_session_is_the_row_the_list_makes() {
    let dir = TempDir::new("past-agent");
    let path = dir.write(
        "sessions/2026/11/07/5a1b0001.jsonl",
        concat!(
            r#"{"v":1,"ts":1,"t":"meta","id":"5a1b0001","cwd":"/w/app","model":"m"}"#,
            "\n",
            r#"{"v":1,"ts":2,"t":"user","id":"u1","text":"Hello there"}"#,
            "\n",
        ),
    );
    let path = std::fs::canonicalize(path).unwrap();
    let home = path.ancestors().nth(5).unwrap().to_path_buf();
    let listed = notchling_list::session(&home, &path, i64::MAX / 2, &|_| false).expect("listed");
    let past = agent(past_of(Source::notchling(dir.path("sessions"))));
    assert_eq!(as_listed(past, &listed), listed);
}
