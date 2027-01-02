#[path = "../../../transcript/tests/all/memory/fixture.rs"]
mod fixture;
#[path = "../../../transcript/tests/all/memory/heap.rs"]
mod heap;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::Ordering;

use fixture::{write_session, Folder};
use heap::{cost_of, Cost};
use notchling_app::notch::model::{last_paragraph, one_line, NotchModel};
use notchling_app::notch::source::{DataRoot, Source};
use notchling_engine::sessions::{Agent, AgentGroup, AgentTarget};
use notchling_engine::transcript::limits::{self, Limits, Stored};
use notchling_engine::transcript::snapshot;
use notchling_engine::transcript::tail::PARSED_BYTES;
use serde_json::{json, Value};

#[global_allocator]
static MEMORY: heap::Counting = heap::Counting;

const NOW_MS: i64 = 1_798_266_000_000;

const LISTED: usize = 100;

const OLD: usize = 2_500;

const WRITTEN: usize = 10;

const WORKING: usize = 4;

const HELD_MB: f64 = 4.0;

const PEAK_MB: f64 = 16.0;

const SEEN_CHARS: usize = 200;

const ALONE: &str = "NL_COUNT_THE_NOTCH_ALONE";

fn in_a_process_of_its_own(this: &str) -> bool {
    if std::env::var_os(ALONE).is_some() {
        return true;
    }
    let ran = Command::new(std::env::current_exe().expect("this test binary"))
        .args(["--exact", this, "--nocapture"])
        .env(ALONE, "1")
        .output()
        .expect("run it in a process of its own");
    let said = [ran.stdout, ran.stderr].map(|out| String::from_utf8_lossy(&out).into_owned());
    let said = said.join("\n");
    assert!(ran.status.success() && said.contains("1 passed"), "{said}");
    println!("{said}");
    false
}

fn said(kind: &str, n: usize, text: &str) -> Value {
    let content = match kind {
        "assistant" => json!([{"type": "text", "text": text}]),
        _ => json!(text),
    };
    json!({"type": kind, "uuid": format!("{kind}-{n}"), "message": {"role": kind, "content": content}})
}

fn prose(seed: usize, bytes: usize) -> String {
    let words = format!("part{seed} of the ledger reads before it writes. ");
    words.repeat(bytes / words.len() + 1)
}

fn old_session(dir: &Path, n: usize) -> PathBuf {
    let path = dir.join(format!("written-{n}.jsonl"));
    let lines: String = (0..30)
        .flat_map(|turn| {
            [
                said("user", turn, &prose(n + turn, 120)),
                said("assistant", turn, &prose(n * turn + 1, 430)),
            ]
        })
        .map(|line| format!("{line}\n"))
        .collect();
    std::fs::write(&path, lines).expect("write");
    path
}

fn row(id: &str, path: &Path, group: AgentGroup) -> Agent {
    Agent {
        id: id.into(),
        name: String::new(),
        project: "bench".into(),
        cwd: "work/bench".into(),
        group,
        label: "Idle".into(),
        detail: None,
        since_ms: NOW_MS - 60_000,
        target: AgentTarget::Resume {
            session_id: id.into(),
            cwd: "work/bench".into(),
        },
        suggested_reply: None,
        transcript_path: Some(path.to_string_lossy().into_owned()),
        host: "Background".into(),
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

struct Data {
    folder: Folder,
    listed: Vec<Agent>,
    old: Vec<Agent>,
}

fn data(name: &str, old: usize) -> Data {
    let folder = Folder::new(name);
    let project = folder.0.join("claude/projects/-work-bench");
    std::fs::create_dir_all(&project).expect("the project's folder");
    let long: Vec<PathBuf> = [1, 2, 3, 6, 20]
        .map(|mb| {
            let path = write_session(&folder.0, &format!("long-{mb}"), mb * 1_000_000);
            PathBuf::from(path)
        })
        .to_vec();
    let short: Vec<PathBuf> = (0..WRITTEN).map(|n| old_session(&folder.0, n)).collect();
    let linked = |id: &str, of: &Path| {
        let path = project.join(format!("{id}.jsonl"));
        std::fs::hard_link(of, &path).expect("a second name for the file");
        path
    };
    let listed = (0..LISTED)
        .map(|n| {
            let id = format!("listed-{n:03}");
            let path = linked(&id, &long[n % long.len()]);
            let group = match n {
                0..WORKING => AgentGroup::Working,
                WORKING => AgentGroup::NeedsInput,
                _ => AgentGroup::Completed,
            };
            row(&id, &path, group)
        })
        .collect();
    let old = (0..old)
        .map(|n| {
            let id = format!("old-{n:04}");
            row(
                &id,
                &linked(&id, &short[n % short.len()]),
                AgentGroup::Completed,
            )
        })
        .collect();
    Data {
        folder,
        listed,
        old,
    }
}

fn poll(source: &mut Source, model: &mut NotchModel, agents: &[Agent]) -> bool {
    let loaded = source.load_from(Some(agents.to_vec()), Some(Vec::new()), NOW_MS);
    let before = model.drawn();
    model.now_ms = NOW_MS;
    model.update(loaded.agents, loaded.snapshots, loaded.requests);
    model.drawn() != before
}

fn rows_held() -> Stored {
    limits::held()
        .into_iter()
        .find(|stored| stored.name == "sessionRows")
        .expect("the rows' store")
}

fn told(pass: &str, cost: Cost) {
    println!(
        "notch: {pass:<36} peak {:>6.1} MB, kept {:>6.1} MB, {:?}",
        cost.peak_mb,
        cost.kept_mb,
        rows_held()
    );
}

#[test]
fn a_hundred_rows_hold_under_4_mb() {
    if !in_a_process_of_its_own("notch_rows::a_hundred_rows_hold_under_4_mb") {
        return;
    }
    limits::set(Limits::APP);
    let data = data("notch-held", 0);
    let mut source = Source::new(DataRoot::fixture(&data.folder.0));
    let mut model = NotchModel::default();
    let (changed, cost) = cost_of(|| poll(&mut source, &mut model, &data.listed));
    told("100 rows, the first poll", cost);
    assert!(changed);
    assert_eq!(model.agents.len(), LISTED);
    assert!(
        cost.kept_mb < HELD_MB,
        "100 rows hold {:.1} MB, the limit is {HELD_MB} MB",
        cost.kept_mb
    );
}

#[test]
fn the_first_polls_over_every_old_row_take_little_at_once() {
    if !in_a_process_of_its_own(
        "notch_rows::the_first_polls_over_every_old_row_take_little_at_once",
    ) {
        return;
    }
    limits::set(Limits::APP);
    let data = data("notch-peak", OLD);
    let all = [data.listed.clone(), data.old.clone()].concat();
    let mut source = Source::new(DataRoot::fixture(&data.folder.0));
    let mut model = NotchModel::default();
    let (_, first) = cost_of(|| poll(&mut source, &mut model, &all));
    told("2,600 rows, the first poll", first);
    let parsed = PARSED_BYTES.load(Ordering::Relaxed);
    let (changed, second) = cost_of(|| poll(&mut source, &mut model, &all));
    told("2,600 rows, nothing new", second);
    assert!(!changed, "the same rows draw nothing new");
    let again = PARSED_BYTES.load(Ordering::Relaxed) - parsed;
    assert_eq!(again, 0, "every row is held, so nothing is read twice");
    assert_eq!(model.agents.len(), LISTED + OLD);
    for cost in [first, second] {
        assert!(
            cost.peak_mb < PEAK_MB,
            "a poll took {:.1} MB for a moment, the limit is {PEAK_MB} MB",
            cost.peak_mb
        );
    }
}

fn seen(text: &str) -> String {
    one_line(text).chars().take(SEEN_CHARS).collect()
}

#[test]
fn every_row_says_what_its_whole_conversation_says() {
    let _serial = crate::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let data = data("notch-words", WRITTEN);
    let all = [data.listed.clone(), data.old.clone()].concat();
    let mut source = Source::new(DataRoot::fixture(&data.folder.0));
    let mut model = NotchModel::default();
    poll(&mut source, &mut model, &all);
    let mut whole = NotchModel::default();
    poll(&mut source, &mut whole, &all);
    for agent in &all {
        let path = agent.transcript_path.as_deref().expect("a transcript");
        let read = snapshot::read(path);
        assert!(read.lines.len() > 20 && read.last_reply().is_some());
        whole.snapshots.insert(agent.id.clone(), read.into());
    }
    for agent in &all {
        let words = |model: &NotchModel| {
            let snapshot = model.snapshot(&agent.id).expect("a snapshot");
            (
                snapshot.last_reply().map(seen),
                snapshot.last_prompt.as_deref().map(seen),
                seen(&model.status_line(agent)),
                model.peek_text(agent).map(|text| last_paragraph(&text)),
                model.question(&agent.id),
                model.row_height(agent),
            )
        };
        assert_eq!(words(&model), words(&whole), "{}", agent.id);
    }
}
