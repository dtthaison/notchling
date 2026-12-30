use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use notchling_engine::accounts::codex::store::lane;
use notchling_engine::delegate::options::{Options, Tool as DelegateTool};
use notchling_engine::delegate::record::{self, Delegation};
use notchling_engine::sessions::{Agent, AgentGroup, AgentTarget};

use super::data::{DataRoot, Session, Tool};
use super::loader::{Loaded, Loader};
use super::log::Change;
use crate::notch::source::{DataRoot as NotchRoot, Source as NotchSource};
use crate::session_source::Others;
use crate::testutil::Scratch;
use crate::tools::live::ToolLive;

const NOW: i64 = 1_794_160_000_000;

fn rollout(s: &Scratch, id: &str) -> PathBuf {
    s.write(
        &format!("codex/sessions/2026/11/12/rollout-2026-11-12T09-00-00-{id}.jsonl"),
        &format!(
            "{{\"timestamp\":\"2026-11-12T10:00:00.000Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{id}\",\"cwd\":\"/w\"}}}}\n"
        ),
    )
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("a folder");
    for entry in std::fs::read_dir(from).expect("a folder").flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type().expect("a type").is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).expect("a copy");
        }
    }
}

fn held(tag: &str) -> (Scratch, Loader) {
    let s = Scratch::new(tag);
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../engine/tests/fixtures/agy-app"),
        s.path(),
    );
    rollout(&s, "listed");
    rollout(&s, "unlisted");
    s.write(
        "notchling/agent/sessions/2026/12/05/dd88bb22.jsonl",
        "{\"t\":\"meta\",\"id\":\"dd88bb22\",\"cwd\":\"/tmp/work\",\"endpoint\":\"proxy\",\"model\":\"m-1\",\"mode\":\"plan\",\"ts\":1}\n{\"t\":\"user\",\"text\":\"hello\"}\n",
    );
    let loader = Loader::new(DataRoot::fixture(s.path()));
    (s, loader)
}

fn given(id: &str, since_ms: i64, path: Option<&Path>) -> Agent {
    Agent {
        id: id.into(),
        name: format!("name {id}"),
        project: "w".into(),
        cwd: "/w".into(),
        group: AgentGroup::Completed,
        label: "Idle".into(),
        detail: None,
        since_ms,
        target: AgentTarget::Resume {
            session_id: id.into(),
            cwd: "/w".into(),
        },
        suggested_reply: None,
        transcript_path: path.map(|p| p.to_string_lossy().into_owned()),
        host: "Codex".into(),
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

fn loaded(loader: &mut Loader) -> Loaded {
    loader.load_from(None, Some(Vec::new()), NOW)
}

fn ids(loaded: &Loaded) -> Vec<&str> {
    loaded
        .sessions
        .iter()
        .map(|s| s.agent.id.as_str())
        .collect()
}

fn found<'a>(loaded: &'a Loaded, id: &str) -> &'a Session {
    loaded
        .sessions
        .iter()
        .find(|s| s.agent.id == id)
        .expect("the row")
}

#[test]
fn chat_shows_the_daemons_rows_in_its_own_order_and_reads_no_other_tool_folder() {
    let (s, mut loader) = held("loader-others");
    let codex = s.path().join("elsewhere/codex.jsonl");
    let own = s.path().join("elsewhere/own.jsonl");
    loader.others = Some(Others::new(
        vec![
            given("codex:daemon", 1_000, Some(&codex)),
            given("agy:daemon", 3_000, None),
            given("notchling:daemon", 2_000, Some(&own)),
        ],
        vec![given("codex:job", 4_000, Some(&codex))],
    ));
    let loaded = loaded(&mut loader);
    assert_eq!(
        ids(&loaded),
        [
            "codex:job",
            "agy:daemon",
            "notchling:daemon",
            "codex:daemon"
        ]
    );
    let row = found(&loaded, "codex:daemon");
    assert_eq!(
        (row.tool, row.transcript.as_ref()),
        (Tool::Codex, Some(&codex))
    );
    let row = found(&loaded, "agy:daemon");
    assert_eq!(
        (row.tool, row.transcript.as_ref()),
        (Tool::Antigravity, None)
    );
    let row = found(&loaded, "notchling:daemon");
    assert_eq!(
        (row.tool, row.transcript.as_ref()),
        (Tool::Notchling, Some(&own))
    );
    assert!(!loader.agy_list().was_listed());
}

#[test]
fn without_the_daemons_list_chat_reads_folders_and_an_empty_list_shows_none() {
    let (_s, mut loader) = held("loader-no-others");
    let shown = loaded(&mut loader);
    for id in ["codex:listed", "codex:unlisted", "notchling:dd88bb22"] {
        found(&shown, id);
    }
    assert!(shown.sessions.iter().any(|s| s.tool == Tool::Antigravity));
    loader.others = Some(Others::default());
    assert!(loaded(&mut loader).sessions.is_empty());
}

#[test]
fn a_delegated_job_is_in_the_sidebar_only_once_the_user_used_it() {
    let (s, mut loader) = held("loader-others-jobs");
    for id in ["used", "unused"] {
        let options = Options {
            tool: DelegateTool::Codex,
            prompt: "x".into(),
            model: None,
            effort: None,
            folder: "/w".into(),
            out: None,
            write: false,
            commands: Vec::new(),
            map: false,
            session: None,
            timeout: std::time::Duration::from_secs(1),
        };
        let mut job = Delegation::new("parent", "/w", &options, 1.0, 1);
        job.session = Some(id.into());
        record::write(&s.path().join("notchling").join(record::FOLDER), &job).expect("a record");
    }
    loader.others = Some(Others::new(
        vec![given("codex:mine", 3_000, None)],
        vec![
            given("codex:used", 2_000, None),
            given("codex:unused", 1_000, None),
        ],
    ));
    let loaded = loaded(&mut loader);
    let used = HashMap::from([("codex:used".to_owned(), 1.0)]);
    let sidebar: Vec<&str> = ids(&loaded)
        .into_iter()
        .filter(|id| !super::used::is_delegated_job(id, &loaded.delegated, &used))
        .collect();
    assert_eq!(sidebar, ["codex:mine", "codex:used"]);
}

const LANE: &str = "notchling/daemon/accounts/codex-lanes/acct-b";

fn lane_rollout(s: &Scratch, home: &str) -> PathBuf {
    let first = "{\"timestamp\":\"2026-11-12T10:00:00.000Z\",\"type\":\"session_meta\",\"payload\":{\"id\":\"moving\",\"cwd\":\"w\"}}";
    let asked = "{\"timestamp\":\"2026-11-12T10:00:01.000Z\",\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"first words\"}]}}";
    s.write(
        &format!("{home}/sessions/2026/11/12/rollout-2026-11-12T09-00-00-moving.jsonl"),
        &format!("{first}\n{asked}\n"),
    )
}

#[test]
fn the_messages_stay_while_a_session_moves_home() {
    let s = Scratch::new("others-moving");
    let lane = lane_rollout(&s, LANE);
    let mut loader = Loader::new(DataRoot::fixture(s.path()));
    let id = "codex:moving";
    loader.others = Some(Others {
        rows: Arc::new(vec![given(id, NOW, Some(&lane))]),
        ..Others::default()
    });
    let mut live = ToolLive::default();
    let shown = loader.load_live(Some(id), Some(Vec::new()), &live, NOW);
    assert!(!shown.conversation.items.is_empty());

    std::fs::remove_file(&lane).expect("moved away");
    let between = loader.load_live(Some(id), Some(Vec::new()), &live, NOW);
    assert_eq!(between.conversation.items, shown.conversation.items);

    let home = lane_rollout(&s, "codex");
    live.rows
        .insert(id.into(), Some(given(id, NOW, Some(&home))));
    let there = loader.load_live(Some(id), Some(Vec::new()), &live, NOW);
    let session = there.sessions.iter().find(|s| s.agent.id == id);
    assert_eq!(session.expect("listed").transcript.as_ref(), Some(&home));
    assert_eq!(
        there.conversation.items.len(),
        shown.conversation.items.len()
    );
}

#[test]
fn without_the_daemon_a_session_on_its_own_account_stays_listed_once() {
    let s = Scratch::new("others-lane-alone");
    let root = DataRoot::fixture(s.path());
    let data = root.data_dir.clone();
    lane::set_session_account(&data, "moving", "acct-b").expect("recorded");
    let home = LANE;
    let away = lane_rollout(&s, home);
    s.write(
        &format!("{home}/sessions/2026/11/12/rollout-2026-11-12T09-00-01-job.jsonl"),
        "{\"timestamp\":\"2026-11-12T10:00:00.000Z\",\"type\":\"session_meta\",\"payload\":{\"id\":\"job\",\"cwd\":\"w\"}}\n",
    );
    let mut loader = Loader::new(root);
    let codex = |loaded: Loaded| {
        let rows = loaded.sessions.into_iter();
        let rows = rows.filter(|s| s.tool == Tool::Codex);
        rows.map(|s| (s.agent.id, s.transcript.expect("a file")))
            .collect::<Vec<_>>()
    };
    let id = "codex:moving".to_owned();
    let alone = codex(loader.load_from(None, Some(Vec::new()), NOW));
    assert_eq!(alone, vec![(id.clone(), away)]);

    let shared = lane_rollout(&s, "codex");
    let both = codex(loader.load_from(None, Some(Vec::new()), NOW));
    assert_eq!(both, vec![(id.clone(), shared)]);

    let lane = said_in(&s, home, 0..2);
    let shared = said_in(&s, "codex", 0..1);
    let second_turn = codex(loader.load_from(None, Some(Vec::new()), NOW));
    assert_eq!(second_turn, vec![(id.clone(), lane.clone())]);
    let mut notch = NotchSource::keeping_everything(NotchRoot::fixture(s.path()));
    let rows = notch.load(NOW).agents;
    let mut files = rows.iter().filter(|row| row.id == id);
    let file = files.next().and_then(|row| row.transcript_path.clone());
    assert_eq!(file.map(PathBuf::from), Some(lane.clone()), "the notch");
    assert!(files.next().is_none(), "once in the notch");

    std::fs::remove_file(&lane).expect("home again");
    let after = codex(loader.load_from(None, Some(Vec::new()), NOW));
    assert_eq!(after, vec![(id, shared)]);
}

fn said_in(s: &Scratch, home: &str, words: std::ops::Range<usize>) -> PathBuf {
    let file = lane_rollout(s, home);
    let mut all = std::fs::read_to_string(&file).expect("a rollout");
    for n in words {
        let text = format!("{n} {}", "long words ".repeat(400));
        let line = serde_json::json!({
            "timestamp": "2026-11-12T10:00:02.000Z",
            "type": "response_item",
            "payload": {
                "type": "message",
                "role": "assistant",
                "content": [{"type": "output_text", "text": text}],
            },
        });
        all.push_str(&format!("{line}\n"));
    }
    std::fs::write(&file, all).expect("written");
    file
}

fn follow_a_second_turn(tag: &str, told_live: bool) {
    let s = Scratch::new(tag);
    let id = "codex:moving";
    let home = said_in(&s, "codex", 0..1_200);
    let mut loader = Loader::new(DataRoot::fixture(s.path()));
    let mut live = ToolLive::default();
    let listed = |file: &Path| {
        Some(Others {
            rows: Arc::new(vec![given(id, NOW, Some(file))]),
            ..Others::default()
        })
    };
    let file_of = |loaded: &Loaded| found(loaded, id).transcript.clone();
    loader.others = listed(&home);
    let before = loader.load_live(Some(id), Some(Vec::new()), &live, NOW);
    let shown = before.conversation.items.len();
    assert!(shown > 1);

    let lane = said_in(&s, LANE, 0..1_220);
    if told_live {
        live.rows
            .insert(id.into(), Some(given(id, NOW, Some(&lane))));
    } else {
        loader.others = listed(&lane);
    }
    let during = loader.load_live(Some(id), Some(Vec::new()), &live, NOW);
    assert_eq!(file_of(&during).as_ref(), Some(&lane));
    assert_eq!(during.conversation.items.len(), shown + 20);
    assert!(during.conversation.items[..shown] == before.conversation.items[..]);
    let change = during.change.map(|(_, change)| change);
    assert!(matches!(change, Some(Change::Items { .. })), "place kept");

    std::fs::rename(&lane, &home).expect("brought home");
    let after = loader.load_live(Some(id), Some(Vec::new()), &live, NOW);
    assert_eq!(file_of(&after).as_ref(), Some(&home));
    assert!(after.conversation.items == during.conversation.items);
    let change = after.change.map(|(_, change)| change);
    assert!(!matches!(change, Some(Change::Reset)), "place kept at home");
}

#[test]
fn a_second_turn_told_by_an_event_is_shown_while_it_runs_and_once_at_home() {
    follow_a_second_turn("others-second-live", true);
}

#[test]
fn a_second_turn_told_by_the_list_is_shown_while_it_runs_and_once_at_home() {
    follow_a_second_turn("others-second-list", false);
}

#[test]
fn copies_that_went_apart_are_shown_where_the_daemon_says_the_turn_runs() {
    let s = Scratch::new("others-apart");
    let id = "codex:moving";
    let home = said_in(&s, "codex", 0..3);
    let lane = said_in(&s, LANE, 5..10);
    for (listed, told, told_says) in [(&home, &lane, 5), (&lane, &home, 3)] {
        let mut live = ToolLive::default();
        live.rows
            .insert(id.into(), Some(given(id, NOW, Some(told))));
        let others = || {
            Some(Others {
                rows: Arc::new(vec![given(id, NOW, Some(listed))]),
                ..Others::default()
            })
        };
        let mut loader = Loader::new(DataRoot::fixture(s.path()));
        let mut notch = NotchSource::keeping_everything(NotchRoot::fixture(s.path()));
        loader.others = others();
        notch.others = others();
        for (running, file, said) in [
            (true, told, told_says),
            (false, &home, 3),
            (true, told, told_says),
        ] {
            live.codex_running.clear();
            if running {
                live.codex_running.insert(id.into());
            }
            let shown = loader.load_live(Some(id), Some(Vec::new()), &live, NOW);
            assert_eq!(found(&shown, id).transcript.as_ref(), Some(file));
            assert_eq!(shown.conversation.items.len(), said + 1, "its messages");
            let rows = notch.load_live(Some(Vec::new()), None, &live, NOW).agents;
            let row = rows.iter().find(|row| row.id == id).expect("in the notch");
            let file = file.to_string_lossy();
            assert_eq!(row.transcript_path.as_deref(), Some(&*file), "the notch");
        }
    }
}
