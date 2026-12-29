use crate::acting_ops_tests::FakeRoom;
use crate::control_stops::{with_stopper, StopBy};
use crate::layout::Layout;
use notchling_engine::outbox::Via;
use notchling_local_api::ops;
use serde_json::json;
use std::sync::{Arc, Mutex};

const IDLE_HOSTED: &str = "5a1b0001-0000-4000-8000-000000000001";
const IDLE_HOSTED_TEXT: &str = include_str!(
    "../../../engine/tests/fixtures/conformance/notchling/sessions/2026/12/05/5a1b0001-0000-4000-8000-000000000001.jsonl"
);

fn temp_root(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nl-who-review-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn seed_codex(codex_dir: &std::path::Path, cwd: &std::path::Path, id: &str) {
    let dir = codex_dir.join("sessions/2026/12/29");
    std::fs::create_dir_all(&dir).unwrap();
    let line = json!({
        "timestamp": "2026-12-29T01:00:00.000Z",
        "type": "session_meta",
        "payload": {"id": id, "cwd": cwd}
    });
    std::fs::write(
        dir.join(format!("rollout-2026-12-29T01-00-00-{id}.jsonl")),
        format!("{line}\n"),
    )
    .unwrap();
}

fn seed_agy(agy_dir: &std::path::Path, cwd: &std::path::Path, id: &str) {
    let dir = agy_dir.join("brain").join(id);
    std::fs::create_dir_all(dir.join(".system_generated/logs")).unwrap();
    std::fs::write(dir.join(".system_generated/logs/transcript.jsonl"), "").unwrap();
    let db =
        rusqlite::Connection::open(agy_dir.join(notchling_engine::tools::agy::summaries::DB_NAME))
            .unwrap();
    db.execute_batch(
        "CREATE TABLE conversation_summaries (conversation_id TEXT, title TEXT, preview TEXT, \
         workspace_uris TEXT, status TEXT, last_modified_time TEXT, nesting_depth INTEGER, step_count INTEGER);",
    )
    .unwrap();
    let uris = json!([format!("file://{}", cwd.display())]).to_string();
    db.execute(
        "INSERT INTO conversation_summaries VALUES (?1, 'Edit', '', ?2, 'IDLE', '2026-12-29 01:00:00.000000+00:00', 0, 4)",
        rusqlite::params![id, uris],
    )
    .unwrap();
}

fn seed_notchling(agent_dir: &std::path::Path, id: &str) {
    let dir = agent_dir.join("sessions/2026/12/05");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{id}.jsonl")), IDLE_HOSTED_TEXT).unwrap();
}

#[test]
fn agent_messages_mark_via_per_tool_contract() {
    let root = temp_root("agent-via");
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    let cwd = root.join("work");
    std::fs::create_dir_all(&cwd).unwrap();
    let codex_bare = "00000000-0000-4000-8000-0000000000d1";
    let codex_row = format!("codex:{codex_bare}");
    let agy_bare = "00000000-0000-4000-8000-0000000000d2";
    let agy_row = format!("agy:{agy_bare}");
    let hosted_row = format!("notchling:{IDLE_HOSTED}");
    let claude_id = "6f1c2a9e-3b7d-4e21-9a0c-5d8e7f6a1b99";
    let claude_job = "jobv1234";
    seed_codex(&layout.codex_dir(), &cwd, codex_bare);
    seed_agy(&layout.antigravity_dir(), &cwd, agy_bare);
    seed_notchling(&layout.agent_dir(), IDLE_HOSTED);
    let listed = Arc::new(Mutex::new(json!([{
        "id": claude_id,
        "name": "claude",
        "project": "p",
        "cwd": cwd,
        "group": "working",
        "label": "",
        "detail": null,
        "sinceMs": 0,
        "target": {"job": claude_job},
        "suggestedReply": null,
        "transcriptPath": null,
        "host": "Background",
        "headless": false,
        "configDir": null,
        "command": null,
        "resumeSessionId": null
    }])));
    let room = Arc::new(FakeRoom::default());
    let wired = crate::daemon_wiring::Wired::build(&layout, listed, room, (0, 0));
    wired.acting.acting_switch().set(true);
    let run = super::runner(
        wired.acting.clone(),
        wired.codex.clone(),
        wired.agy.clone(),
        wired.outbox.clone(),
    );
    let table = [
        ("codex", ops::CODEX_SEND, codex_row.as_str(), Via::Agent),
        ("antigravity", ops::AGY_SEND, agy_row.as_str(), Via::Agent),
        (
            "notchling",
            ops::SESSION_SEND,
            hosted_row.as_str(),
            Via::Agent,
        ),
        ("claude", ops::SESSION_SEND, claude_id, Via::Chat),
    ];
    for (tool, op, id, expected) in table {
        let reply = with_stopper(
            StopBy::Agent {
                session: Some("parent".into()),
            },
            || run(op, &json!({"id": id, "text": format!("hi {tool}")})),
        )
        .unwrap_or_else(|e| panic!("{tool}: {}", e.message));
        let outbox_id = reply["outboxId"]
            .as_str()
            .unwrap_or_else(|| panic!("{tool} reply missing outboxId: {reply}"));
        let row = wired
            .outbox
            .store()
            .get(outbox_id)
            .unwrap()
            .unwrap_or_else(|| panic!("{tool} row missing"));
        assert_eq!(row.via, expected, "{tool}");
    }
    wired.close();
    let _ = std::fs::remove_dir_all(&root);
}
