use super::{open_shells_of, read_shared, OpenShellsReader};
use crate::transcript::model::BackgroundShell;
use crate::transcript::tail::PARSED_BYTES;
use serde_json::json;
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime};

const SESSIONS: usize = 10;
const TARGET_BYTES: u64 = 20_000_000;
const GROW_LINES: usize = 50;

fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("nl-os-bench-{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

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
fn measure_old_vs_new_in_turn() {
    let dir = scratch("old-vs-new");
    let template = dir.join("template.jsonl");
    fill_to(&template, TARGET_BYTES, "tpl");

    let make_set = |tag: &str| -> Vec<String> {
        (0..SESSIONS)
            .map(|s| {
                let path = dir.join(format!("{tag}-{s}.jsonl"));
                fs::copy(&template, &path).unwrap();
                path.to_string_lossy().into_owned()
            })
            .collect()
    };

    let run_old = |label: &str, paths: &[String]| {
        let mut known: HashMap<String, (u64, SystemTime, Vec<BackgroundShell>)> = HashMap::new();
        println!("== {label} (old: read_shared) grow_lines={GROW_LINES} ==");
        for tick in 1..=4 {
            if tick > 1 {
                for (s, p) in paths.iter().enumerate() {
                    append_lines(
                        Path::new(p),
                        200_000 + tick * 1_000 + s * 100,
                        GROW_LINES,
                        None,
                    );
                }
            }
            let parsed_before = PARSED_BYTES.load(Ordering::Relaxed);
            let start = Instant::now();
            let mut open_total = 0usize;
            for p in paths {
                let meta = fs::metadata(p).unwrap();
                let stamp = (meta.len(), meta.modified().unwrap());
                let shells = if let Some((sz, m, cached)) = known.get(p) {
                    if (*sz, *m) == stamp {
                        cached.clone()
                    } else {
                        let read = read_shared(p);
                        let s = open_shells_of(&read);
                        known.insert(p.clone(), (stamp.0, stamp.1, s.clone()));
                        s
                    }
                } else {
                    let read = read_shared(p);
                    let s = open_shells_of(&read);
                    known.insert(p.clone(), (stamp.0, stamp.1, s.clone()));
                    s
                };
                open_total += shells.len();
            }
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            let parsed = PARSED_BYTES.load(Ordering::Relaxed) - parsed_before;
            notchling_platform::heap::give_back_freed_memory();
            let heap = notchling_platform::heap::usage().unwrap_or_default();
            println!(
                "  tick {tick}: {ms:6.2} ms  parsed={:.2} MB  open={open_total}  used={:.2} MB  alloc={:.2} MB",
                mb(parsed),
                mb(heap.used),
                mb(heap.allocated),
            );
        }
    };

    let run_new = |label: &str, paths: &[String]| {
        let reader = OpenShellsReader::new();
        println!("== {label} (new: OpenShellsReader) grow_lines={GROW_LINES} ==");
        for tick in 1..=4 {
            if tick > 1 {
                for (s, p) in paths.iter().enumerate() {
                    append_lines(
                        Path::new(p),
                        300_000 + tick * 1_000 + s * 100,
                        GROW_LINES,
                        None,
                    );
                }
            }
            let read_before = reader.read_bytes();
            let parsed_before = reader.parsed_bytes();
            let start = Instant::now();
            let mut open_total = 0usize;
            for p in paths {
                open_total += reader.read(p).unwrap().len();
            }
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            let read = reader.read_bytes() - read_before;
            let parsed = reader.parsed_bytes() - parsed_before;
            notchling_platform::heap::give_back_freed_memory();
            let heap = notchling_platform::heap::usage().unwrap_or_default();
            println!(
                "  tick {tick}: {ms:6.2} ms  read={:.2} MB  parsed={:.2} MB  open={open_total}  used={:.2} MB  alloc={:.2} MB",
                mb(read),
                mb(parsed),
                mb(heap.used),
                mb(heap.allocated),
            );
        }
    };

    for (round, order) in [(1, ["old", "new"]), (2, ["new", "old"])] {
        for which in order {
            let paths = make_set(&format!("r{round}-{which}"));
            let label = format!("round {round}");
            match which {
                "old" => run_old(&label, &paths),
                _ => run_new(&label, &paths),
            }
        }
    }
    let _ = fs::remove_dir_all(&dir);
}
