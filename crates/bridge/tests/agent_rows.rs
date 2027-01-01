use notchling_bridge::foreign::ForeignRow;
use notchling_bridge::live::{ActingOff, LiveBackend, Sources};
use notchling_bridge::model::Session;
use notchling_bridge::BridgeBackend;
use notchling_engine::sessions::testutil::TempDir;
use notchling_engine::transcript::limits::{self, Limits};
use notchling_engine::transcript::tail::PARSED_BYTES;
use serde_json::json;
use std::sync::atomic::Ordering;

const NOW_MS: f64 = 1_796_421_000_000.0;
const ROWS: usize = 30;
const LIMIT: usize = 200_000;

struct Rows(Vec<ForeignRow>);

impl Sources for Rows {
    fn claude_sessions(&self) -> Vec<Session> {
        Vec::new()
    }
    fn foreign_rows(&self) -> Vec<ForeignRow> {
        self.0.clone()
    }
    fn now_ms(&self) -> f64 {
        NOW_MS
    }
}

#[test]
fn a_second_look_at_recent_agent_rows_over_the_limit_reads_nothing_again() {
    limits::set(Limits {
        agent_bytes: LIMIT,
        ..Limits::USUAL
    });
    let dir = TempDir::new("bridge-agent-rows");
    let text = format!("Start of the reply. {}", "word ".repeat(2_000));
    let reply = json!({"v": 1, "t": "assistant", "ts": 1, "id": "a1", "turn": 1,
        "blocks": [{"type": "text", "text": text}]});
    let transcript = format!("{reply}\n");
    assert!(ROWS * text.len() > LIMIT, "the rows weigh over the limit");
    let rows = (0..ROWS)
        .map(|n| {
            let path = dir.write(&format!("agent{n:02}.jsonl"), &transcript);
            ForeignRow {
                id: format!("notchling:{n:08}"),
                name: "Fix the failing test".into(),
                project: "demo".into(),
                cwd: dir.root().to_string_lossy().into_owned(),
                since_ms: NOW_MS - 60_000.0,
                working: false,
                needs_input: false,
                transcript_path: Some(path.to_string_lossy().into_owned()),
                turn_failed: None,
            }
        })
        .collect();
    let backend = LiveBackend::new(Rows(rows), ActingOff);
    let first = backend.sessions();
    assert_eq!(first.len(), ROWS);
    assert!(first.iter().all(|s| s.last_message.is_some()));
    let before = PARSED_BYTES.load(Ordering::Relaxed);
    assert!(before >= (ROWS * transcript.len()) as u64);
    let second = backend.sessions();
    assert_eq!(
        PARSED_BYTES.load(Ordering::Relaxed) - before,
        0,
        "an unchanged row is not read again"
    );
    assert_eq!(second, first);
}
