#[path = "../../../transcript/tests/all/memory/fixture.rs"]
mod fixture;
#[path = "../../../transcript/tests/all/memory/heap.rs"]
mod heap;
#[path = "../../../transcript/tests/all/memory/rollouts.rs"]
mod rollouts;

use fixture::{append, write_session, Folder};
use heap::{cost_of, live_mb};
use notchling_engine::catalog::Catalog;
use notchling_engine::cost::cache::Cache;
use notchling_engine::cost::ledger::Ledger;
use notchling_engine::cost::tracker::{CLAUDE_CODE, CODEX};
use notchling_engine::cost::{Root, Tracker};
use notchling_engine::delegate::record::Delegation;
use notchling_engine::delegate::record_cache;
use notchling_engine::search::embed::ModelId;
use notchling_engine::search::index::{ClaudeRoot, IndexRoots, SessionIndex};
use notchling_engine::search::store::{Sets, VectorSet};
use notchling_engine::transcript::message::Message;
use notchling_engine::transcript::queue_state::queue_lists;
use notchling_engine::transcript::{codex, conversation, snapshot};
use rollouts::{add_lines, prose, tool_turn, vectors, write_rollout, AT, FOLDER};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[global_allocator]
static MEMORY: heap::Counting = heap::Counting;

const NOW: f64 = 1_798_266_000.0;
const SESSIONS: usize = 60;
const GROWING: usize = 6;
const RECORDS: usize = 1_500;
const MADE_UP_KEYS: u64 = 1_000_000;
const SAVE_PEAK_MB: f64 = 36.0;
const COUNTED_PEAK_MB: f64 = 23.0;

struct Data {
    root: PathBuf,
    sessions: Vec<String>,
    rollout: String,
    records: PathBuf,
}

fn long_answer(n: usize, bytes: usize) -> Value {
    let block = if n.is_multiple_of(2) {
        json!({"type": "image", "source": {
            "type": "base64", "media_type": "image/png", "data": "A".repeat(bytes),
        }})
    } else {
        json!({"type": "text", "text": prose(n, bytes)})
    };
    json!({
        "type": "user", "uuid": format!("long-{n:08}"), "timestamp": AT, "cwd": FOLDER,
        "message": {"role": "user", "content": [{
            "type": "tool_result", "tool_use_id": format!("toolu_long_{n}"), "content": [block],
        }]},
    })
}

fn session(dir: &Path, n: usize) -> String {
    let (bytes, long) = match n {
        0 => (18_000_000, 16),
        1 => (12_000_000, 10),
        2..GROWING => (8_000_000, 5),
        n if n % 5 == 0 => (4_000_000, 2),
        _ => (1_200_000, 0),
    };
    let path = write_session(dir, &format!("peak-{n:03}"), bytes);
    for k in 0..long {
        add_lines(Path::new(&path), &[long_answer(k, 500_000 + k * 280_000)]);
        for more in 0..20 {
            append(&path, k * 100 + more);
        }
    }
    path
}

fn write_record(dir: &Path, n: usize) {
    let record = json!({
        "version": Delegation::VERSION,
        "parentSession": format!("peak-{:03}", n % SESSIONS), "parentCwd": FOLDER,
        "tool": "codex", "session": format!("019f0000-0000-7000-8000-{n:012}"),
        "model": "gpt-5.5", "effort": "high",
        "description": format!("Review the parser, part {n}"),
        "started": 1_766_000_000.0 + n as f64, "ended": 1_766_000_600.0 + n as f64,
        "outcome": "ok", "pid": 4_000 + n, "folder": FOLDER,
        "commands": (0..12).map(|k| format!("cargo test -p part{k}")).collect::<Vec<_>>(),
        "review": {"findings": prose(n, 4_000), "rounds": 2, "approved": true},
    });
    std::fs::write(dir.join(format!("{n:06}.json")), record.to_string()).expect("a record");
}

fn fill(root: &Path) -> Data {
    let project = root.join("claude/projects/-Users-me-work-bench");
    let day = root.join("codex/sessions/2026/12/20");
    let records = root.join("delegations");
    for dir in [&project, &day, &records] {
        std::fs::create_dir_all(dir).expect("a folder");
    }
    for n in 0..RECORDS {
        write_record(&records, n);
    }
    let name = "rollout-2026-12-20T12-00-00-019f0000-0000-7000-8000-000000000001.jsonl";
    Data {
        root: root.to_path_buf(),
        sessions: (0..SESSIONS).map(|n| session(&project, n)).collect(),
        rollout: write_rollout(&day.join(name), 60_000_000),
        records,
    }
}

fn measured<T>(pass: &str, period: &str, run: impl FnOnce() -> T) -> T {
    let (value, cost) = cost_of(run);
    println!(
        "peaks: {pass:<34} peak {:>6.1} MB, kept {:>6.1} MB, {period}",
        cost.peak_mb, cost.kept_mb
    );
    value
}

fn grow(data: &Data, n: usize) {
    for path in data.sessions.iter().take(GROWING) {
        append(path, n);
    }
    add_lines(Path::new(&data.rollout), &tool_turn(1_000_000 + n, 3_000));
}

fn roots(root: &Path) -> Vec<Root> {
    let of = |dir: &str, channel| Root {
        dir: root.join(dir),
        channel,
    };
    vec![
        of("claude/projects", CLAUDE_CODE),
        of("codex/sessions", CODEX),
    ]
}

fn conversations(data: &Data) {
    let working = &data.sessions[..GROWING];
    measured("shells watch: first look at 60", "at the start", || {
        for path in &data.sessions {
            drop(conversation::read_shared(path));
        }
    });
    grow(data, 1);
    measured("shells watch: 6 grew", "every 60 s", || {
        for path in working {
            drop(conversation::read_shared(path));
        }
    });
    measured("one conversation copied", "on a phone's read", || {
        drop(conversation::read(&working[0]));
    });
    measured("60 snapshots", "on a list with details", || {
        for path in &data.sessions {
            drop(snapshot::read(path));
        }
    });
    measured("codex conversation: first read", "on a first read", || {
        drop(codex::read_shared(&data.rollout));
    });
    grow(data, 2);
    measured("codex conversation: grew", "on each read", || {
        drop(codex::read_shared(&data.rollout));
    });
    measured("codex list: title and turn", "every 5 s", || {
        (codex::meta(&data.rollout), codex::turn_open(&data.rollout))
    });
    let message = Message::parse("Is it done yet?", |_| false);
    measured("outbox watch: queue of 6", "while a message waits", || {
        for path in working {
            queue_lists(path, &message, None);
        }
    });
}

fn made_up_keys() -> Cache {
    let mut cache = Cache::empty();
    let keys = (1..=MADE_UP_KEYS).map(|n| n.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    cache.seen.insert("2026-12-20".to_owned(), keys.collect());
    cache
}

fn made_up_count(data: &Path) {
    made_up_keys().save(data).expect("a saved count");
}

#[test]
fn rebuilding_the_counted_keys_takes_their_room_once() {
    let _serial = crate::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let cache = made_up_keys();
    let (seen, cost) = cost_of(|| cache.seen_set());
    assert_eq!(seen.len() as u64, MADE_UP_KEYS);
    assert!(
        cost.peak_mb < COUNTED_PEAK_MB,
        "rebuilding the counted keys peaked at {:.1} MB",
        cost.peak_mb
    );
}

fn saved_under_its_limit(tracker: &mut Tracker) {
    let (_, cost) = cost_of(|| tracker.save_now(NOW));
    println!(
        "peaks: {:<34} peak {:>6.1} MB, kept {:>6.1} MB, every 300 s",
        "usage count: saved", cost.peak_mb, cost.kept_mb
    );
    assert!(
        cost.peak_mb < SAVE_PEAK_MB,
        "saving the usage count peaked at {:.1} MB",
        cost.peak_mb
    );
}

#[test]
fn saving_the_usage_count_stays_under_its_limit() {
    let _serial = crate::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let folder = Folder::new("peaks-save");
    let project = folder.0.join("claude/projects/-Users-me-work-bench");
    std::fs::create_dir_all(&project).expect("a folder");
    let transcript = project.join("save.jsonl");
    let line = |id: &str| {
        json!({
            "type": "assistant", "timestamp": AT, "requestId": id,
            "message": {"id": id, "model": "claude-sonnet-5-6", "usage": {"output_tokens": 1}},
        })
        .to_string()
            + "\n"
    };
    std::fs::write(&transcript, line("one")).expect("a transcript");
    let data = folder.0.join("data");
    made_up_count(&data);
    let catalog = Arc::new(Catalog::built_in());
    let saved = data.clone();
    let mut tracker = Tracker::new(roots(&folder.0), Some(data), None, catalog.clone());
    tracker.refresh(NOW);
    std::fs::write(&transcript, line("one") + &line("two")).expect("a longer transcript");
    tracker.refresh(NOW);

    saved_under_its_limit(&mut tracker);

    let kept = Cache::load(&saved, &catalog);
    let keys: usize = kept.seen.values().map(Vec::len).sum();
    assert_eq!(
        keys as u64,
        MADE_UP_KEYS + 2,
        "the save was the measured one"
    );
}

fn usage(data: &Data) {
    let catalog = Arc::new(Catalog::built_in());
    let kept = data.root.join("data");
    made_up_count(&kept);
    let mut tracker = Tracker::new(roots(&data.root), Some(kept), None, catalog.clone());
    measured("usage count: first", "at the start", || {
        tracker.refresh(NOW)
    });
    grow(data, 3);
    measured("usage count: 7 grew", "every 20 s", || tracker.refresh(NOW));
    saved_under_its_limit(&mut tracker);
    let db = data.root.join("usage.db");
    let mut ledger = Ledger::open(&db, roots(&data.root), catalog).expect("a ledger");
    measured("usage ledger: first", "at the start", || {
        ledger.refresh(NOW, None)
    });
    grow(data, 4);
    measured("usage ledger: 7 grew", "every 300 s", || {
        ledger.refresh(NOW, None)
    });
}

fn search(data: &Data) {
    let index = SessionIndex::with_range(Some(data.root.join("search.db")), None);
    let roots = IndexRoots {
        claude: vec![ClaudeRoot {
            projects: data.root.join("claude/projects"),
            config_dir: None,
        }],
        codex_sessions: Some(data.root.join("codex/sessions")),
        notchling_sessions: None,
        titled: Vec::new(),
    };
    measured("search feed: first", "at the start", || {
        index.refresh(&roots, NOW)
    });
    grow(data, 5);
    measured("search feed: 7 grew", "every 60 s", || {
        index.refresh(&roots, NOW)
    });
    let model = ModelId("made-up".into());
    let store = vectors(&data.root.join("vectors.db"), &model, 1_000, 40);
    let sets = Sets::default();
    measured("vectors: first load of 40,000", "at the start", || {
        sets.swap(&model, VectorSet::load(&store, &model));
    });
    measured("vectors: load again", "every 60 s while one grows", || {
        sets.swap(&model, VectorSet::load(&store, &model));
    });
}

#[test]
#[ignore = "writes about 300 MB to the temp folder and prints a table; run it by hand in release"]
fn what_each_pass_peaks_at() {
    let folder = Folder::new("peaks");
    let data = fill(&folder.0);
    let began = live_mb();
    conversations(&data);
    usage(&data);
    search(&data);
    measured("1,500 delegations: first", "at the start", || {
        record_cache::read_shared(&data.records).len()
    });
    write_record(&data.records, RECORDS + 1);
    measured("1,500 delegations: one more", "on each change", || {
        record_cache::read_shared(&data.records).len()
    });
    println!("peaks: still held at the end {:.1} MB", live_mb() - began);
}
