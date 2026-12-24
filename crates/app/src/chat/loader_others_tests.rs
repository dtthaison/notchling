use std::collections::HashMap;
use std::path::{Path, PathBuf};

use notchling_engine::delegate::options::{Options, Tool as DelegateTool};
use notchling_engine::delegate::record::{self, Delegation};
use notchling_engine::sessions::{Agent, AgentGroup, AgentTarget};

use super::data::{DataRoot, Session, Tool};
use super::loader::{Loaded, Loader};
use crate::session_source::Others;
use crate::testutil::Scratch;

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
