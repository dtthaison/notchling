use super::*;
use crate::inbox_ops_tests::rig as inbox_rig;
use notchling_engine::sessions::Roots;
use notchling_engine::transcript::tail::{PARSED_BYTES, RAW_BYTES};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::Instant;

const SESSIONS: usize = 10;
const TARGET_BYTES: u64 = 20_000_000;
const GROW_LINES: usize = 50;

fn append_lines(path: &Path, start_seq: usize, count: usize, shell_id: Option<(&str, bool)>) {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    let filler = "x".repeat(6_000);
    let reply_filler = "a".repeat(1_200);
    for i in start_seq..start_seq + count {
        let call_id = format!("toolu_{i}");
        let call = json!({
            "type": "assistant",
            "timestamp": "2026-12-29T07:00:00Z",
            "message": {
                "id": format!("msg_{i}"),
                "model": "claude-sonnet-4-20250514",
                "usage": {
                    "input_tokens": 1200,
                    "output_tokens": 250,
                    "cache_read_input_tokens": 500
                },
                "content": [
                    {"type": "text", "text": format!("Working on step {i}. {reply_filler}")},
                    {
                        "type": "tool_use",
                        "id": call_id,
                        "name": "Bash",
                        "input": {"command": format!("cargo test step_{i}")}
                    }
                ]
            }
        });
        let result_text = if let Some((shell, _)) = shell_id.filter(|_| i == start_seq + 1) {
            format!(
                "Command running in background with ID: {shell}. Output is being written to: tmp/{shell}.output"
            )
        } else {
            format!("ok {i} {filler}")
        };
        let result = json!({
            "type": "user",
            "timestamp": "2026-12-29T07:00:01Z",
            "message": {
                "role": "user",
                "content": [
                    {"type": "tool_result", "tool_use_id": call_id, "content": result_text}
                ]
            }
        });
        writeln!(file, "{call}").unwrap();
        writeln!(file, "{result}").unwrap();
    }
    if let Some((shell, true)) = shell_id {
        let done = json!({
            "type": "user",
            "timestamp": "2026-12-29T07:00:02Z",
            "message": {
                "role": "user",
                "content": format!("<task-notification><task-id>{shell}</task-id><status>completed</status></task-notification>")
            }
        });
        writeln!(file, "{done}").unwrap();
    }
}

fn fill_to(path: &Path, target: u64, shell_prefix: &str) {
    let mut seq = 0usize;
    let mut file_size = 0u64;
    let mut shell_n = 0usize;
    while file_size < target {
        let close = (file_size + 3_000_000 < target) && (seq.is_multiple_of(1000) && seq > 0);
        let shell_id = close.then(|| {
            shell_n += 1;
            format!("{shell_prefix}_{shell_n}")
        });
        append_lines(path, seq, 200, shell_id.as_deref().map(|id| (id, true)));
        seq += 200;
        file_size = fs::metadata(path).unwrap().len();
    }
    let open = format!("{shell_prefix}_open");
    append_lines(path, seq, 2, Some((&open, false)));
}

fn mb(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

#[test]
#[ignore]
fn measure_watch_memory_with_ten_large_sessions() {
    let dir = tempfile::tempdir().unwrap();
    let mut paths = Vec::new();
    for s in 0..SESSIONS {
        let path = dir.path().join(format!("session-{s}.jsonl"));
        fill_to(&path, TARGET_BYTES, &format!("sh{s}"));
        paths.push(path);
    }
    let missing = dir.path().join("missing");
    let ops = Arc::new(ShellsOps::new(Roots::new(&missing, &missing)).with_seams(
        Arc::new(|_| HashMap::new()),
        Arc::new(|_, _| {
            Ok(notchling_engine::transcript::shells_stop::Outcome {
                targets: 0,
                killed: 0,
                survivors: 0,
                left: Vec::new(),
            })
        }),
        Arc::new(|| 1_800_000_000.0),
        None,
    ));
    let inbox = inbox_rig();
    let acting = Arc::new(Acting::in_memory(false));
    let candidates: Candidates = Arc::new(move || {
        paths
            .iter()
            .enumerate()
            .map(|(i, p)| Candidate {
                name: format!("Session {i}"),
                transcript: p.to_string_lossy().into_owned(),
            })
            .collect()
    });
    let watch = ShellsWatch::new(ops, inbox.ops.clone(), acting, candidates.clone());

    notchling_platform::heap::give_back_freed_memory();
    let before = notchling_platform::heap::usage().unwrap_or_default();
    let parsed_before = PARSED_BYTES.load(Ordering::Relaxed);
    let raw_before = RAW_BYTES.load(Ordering::Relaxed);
    println!(
        "before: used={:.2} MB allocated={:.2} MB parsed={:.2} MB raw={:.2} MB",
        mb(before.used),
        mb(before.allocated),
        mb(parsed_before),
        mb(raw_before),
    );

    let list = (candidates)();
    for tick in 1..=4 {
        if tick > 1 {
            for (s, c) in list.iter().enumerate() {
                append_lines(
                    Path::new(&c.transcript),
                    100_000 + tick * 1_000 + s * 100,
                    GROW_LINES,
                    None,
                );
            }
        }
        let start = Instant::now();
        watch.tick();
        let elapsed = start.elapsed();
        notchling_platform::heap::give_back_freed_memory();
        let after = notchling_platform::heap::usage().unwrap_or_default();
        let parsed = PARSED_BYTES.load(Ordering::Relaxed) - parsed_before;
        let raw = RAW_BYTES.load(Ordering::Relaxed) - raw_before;
        println!(
            "tick {tick}: {:.1} ms used={:.2} MB allocated={:.2} MB parsed={:.2} MB raw={:.2} MB",
            elapsed.as_secs_f64() * 1000.0,
            mb(after.used),
            mb(after.allocated),
            mb(parsed),
            mb(raw),
        );
    }

    drop(watch);
    notchling_platform::heap::give_back_freed_memory();
    let end = notchling_platform::heap::usage().unwrap_or_default();
    println!(
        "end: used={:.2} MB allocated={:.2} MB",
        mb(end.used),
        mb(end.allocated),
    );
}

#[test]
fn watcher_does_not_fill_conversation_caches() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("watch-cache.jsonl");
    append_lines(&path, 0, 5, Some(("bg_cache_1", false)));
    let text = path.to_string_lossy().into_owned();
    let missing = dir.path().join("missing");
    let ops = Arc::new(ShellsOps::new(Roots::new(&missing, &missing)));
    let inbox = inbox_rig();
    let acting = Arc::new(Acting::in_memory(false));
    let candidates: Candidates = Arc::new(move || {
        vec![Candidate {
            name: "Session".into(),
            transcript: text.clone(),
        }]
    });
    let watch = ShellsWatch::new(ops, inbox.ops.clone(), acting, candidates);
    let before = conversation::cache_counts();
    let pending = watch.pending();
    let after = conversation::cache_counts();
    assert_eq!(pending.len(), 1);
    assert_eq!(after, before);
}
