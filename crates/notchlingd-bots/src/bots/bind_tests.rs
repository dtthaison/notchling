use super::*;
use crate::vault_caller::Processes;
use notchling_events::kinds::choices::AgentTool;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const NOW: i64 = 1_000_000;
const TTL: i64 = 600_000;

#[derive(Default)]
struct Tree {
    parents: HashMap<u32, u32>,
    started: HashMap<u32, u64>,
}

impl Processes for Tree {
    fn parent(&self, pid: u32) -> Option<u32> {
        self.parents.get(&pid).copied()
    }
    fn name(&self, _pid: u32) -> Option<String> {
        None
    }
    fn cwd(&self, _pid: u32) -> Option<PathBuf> {
        None
    }
    fn resolve(&self, path: &Path) -> Option<PathBuf> {
        Some(path.to_path_buf())
    }
    fn start_time(&self, pid: u32) -> Option<u64> {
        self.started.get(&pid).copied()
    }
}

fn identity(tool: AgentTool, session: Option<&str>, verified: bool) -> AgentIdentity {
    AgentIdentity {
        tool,
        session: session.map(str::to_string),
        verified,
        root: None,
        folder: None,
        organization: None,
        cmd_hash: None,
        out_hash: None,
    }
}

fn binding(session: &str, pid: Option<u32>) -> Binding {
    Binding {
        session: session.to_string(),
        tool: "claude".to_string(),
        pid,
        started: None,
    }
}

struct Rig {
    store: BotStore,
    live: FakeLive,
    tree: Tree,
}

fn rig() -> Rig {
    let store = BotStore::in_memory_for_tests();
    store.acquire("w1", "run-1", NOW, TTL).expect("lease");
    let live = FakeLive::default();
    live.bind("run-1", binding("own", Some(500)));
    let mut tree = Tree::default();
    tree.parents.insert(501, 500);
    tree.parents.insert(502, 501);
    tree.parents.insert(900, 1);
    Rig { store, live, tree }
}

impl Rig {
    fn check(&self, who: &AgentIdentity, pid: Option<u32>, item: &str, now: i64) -> Option<String> {
        run_holding(&self.live, &self.tree, &self.store, who, pid, item, now)
    }
}

fn claude(session: &str) -> AgentIdentity {
    identity(AgentTool::Claude, Some(session), true)
}

#[test]
fn the_runs_own_session_passes() {
    let r = rig();
    assert_eq!(
        r.check(&claude("own"), Some(900), "w1", NOW + 1),
        Some("run-1".to_string())
    );
}

#[test]
fn a_sibling_session_of_the_same_tool_is_refused() {
    let r = rig();
    assert_eq!(r.check(&claude("sibling"), Some(900), "w1", NOW + 1), None);
    assert_eq!(r.check(&claude("sibling"), None, "w1", NOW + 1), None);
}

#[test]
fn the_same_session_id_of_another_tool_is_refused() {
    let r = rig();
    let codex = identity(AgentTool::Codex, Some("own"), true);
    assert_eq!(r.check(&codex, Some(900), "w1", NOW + 1), None);
}

#[test]
fn an_unverified_session_id_is_refused() {
    let r = rig();
    let claimed = identity(AgentTool::Claude, Some("own"), false);
    assert_eq!(r.check(&claimed, Some(900), "w1", NOW + 1), None);
    assert_eq!(r.check(&AgentIdentity::shell(), None, "w1", NOW + 1), None);
}

#[test]
fn a_child_process_of_the_runs_root_passes() {
    let r = rig();
    let shell = AgentIdentity::shell();
    assert_eq!(
        r.check(&shell, Some(502), "w1", NOW + 1),
        Some("run-1".to_string())
    );
    assert_eq!(
        r.check(&shell, Some(500), "w1", NOW + 1),
        Some("run-1".to_string())
    );
    assert_eq!(r.check(&shell, Some(900), "w1", NOW + 1), None);
    assert_eq!(r.check(&shell, Some(499), "w1", NOW + 1), None);
}

#[test]
fn a_root_whose_pid_was_reused_is_refused() {
    let mut r = rig();
    r.live.end("run-1");
    r.live.bind(
        "run-1",
        Binding {
            started: Some(77),
            ..binding("own", Some(500))
        },
    );
    r.tree.started.insert(500, 77);
    let shell = AgentIdentity::shell();
    assert!(r.check(&shell, Some(502), "w1", NOW + 1).is_some());
    r.tree.started.insert(500, 78);
    assert_eq!(r.check(&shell, Some(502), "w1", NOW + 1), None);
}

#[test]
fn everyone_is_refused_once_the_run_ended() {
    let r = rig();
    r.live.end("run-1");
    assert_eq!(r.check(&claude("own"), Some(900), "w1", NOW + 1), None);
    assert_eq!(
        r.check(&AgentIdentity::shell(), Some(502), "w1", NOW + 1),
        None
    );
}

#[test]
fn everyone_is_refused_once_the_lease_expired() {
    let r = rig();
    assert!(r.check(&claude("own"), None, "w1", NOW + TTL - 1).is_some());
    assert_eq!(r.check(&claude("own"), None, "w1", NOW + TTL), None);
    assert_eq!(
        r.check(&AgentIdentity::shell(), Some(502), "w1", NOW + TTL),
        None
    );
}

#[test]
fn everyone_is_refused_for_an_item_the_run_does_not_hold() {
    let r = rig();
    r.store.acquire("w2", "run-2", NOW, TTL).expect("other");
    assert_eq!(r.check(&claude("own"), Some(502), "w2", NOW + 1), None);
    assert_eq!(r.check(&claude("own"), Some(502), "w3", NOW + 1), None);
    r.live.bind("run-2", binding("second", Some(800)));
    assert_eq!(r.check(&claude("own"), Some(502), "w2", NOW + 1), None);
    assert!(r.check(&claude("second"), None, "w2", NOW + 1).is_some());
}

#[test]
fn rows_with_no_live_run_never_pass() {
    let store = BotStore::in_memory_for_tests();
    store.acquire("w1", "run-1", NOW, TTL).expect("lease");
    store
        .record_run_session(&RunSession {
            run: "run-1".to_string(),
            session: "own".to_string(),
            tool: "claude".to_string(),
            pid: Some(500),
            bound: NOW,
        })
        .expect("row");
    let live = FakeLive::default();
    let mut tree = Tree::default();
    tree.parents.insert(502, 500);
    assert_eq!(
        run_holding(
            &live,
            &tree,
            &store,
            &claude("own"),
            Some(502),
            "w1",
            NOW + 1
        ),
        None
    );
}

#[test]
fn binding_is_written_to_the_run_and_to_the_table_and_capped() {
    let store = BotStore::in_memory_for_tests();
    let bound: Bindings = Arc::default();
    for n in 0..BINDINGS_PER_RUN {
        assert!(note_binding(
            &bound,
            &store,
            "run-1",
            binding(&format!("s{n}"), None),
            NOW
        ));
    }
    assert!(!note_binding(
        &bound,
        &store,
        "run-1",
        binding("extra", None),
        NOW
    ));
    assert!(note_binding(
        &bound,
        &store,
        "run-1",
        binding("s0", Some(5)),
        NOW + 1
    ));
    assert_eq!(bound.lock().expect("bound").len(), BINDINGS_PER_RUN);
    let rows = store.run_sessions("run-1").expect("rows");
    assert_eq!(rows.len(), BINDINGS_PER_RUN);
    assert!(rows.iter().any(|r| r.session == "s0" && r.pid == Some(5)));
}

#[test]
fn a_cycle_in_the_process_table_ends_the_walk() {
    let r = Rig {
        tree: Tree {
            parents: HashMap::from([(10, 11), (11, 10)]),
            ..Tree::default()
        },
        ..rig()
    };
    assert_eq!(
        r.check(&AgentIdentity::shell(), Some(10), "w1", NOW + 1),
        None
    );
}
