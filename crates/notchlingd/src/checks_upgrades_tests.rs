use crate::acting_ops_tests::FakeRoom;
use crate::checks_ops::ChecksOps;
use crate::checks_upgrades::{card_id, note_landed};
use crate::inbox_ops::InboxOps;
use crate::op_group::OpGroup;
use notchling_engine::inbox::{ActionId, State};
use notchling_local_api::{ops, Caller, ClientKind, OpSpec, Tier};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

const T0: i64 = 1_800_000_000_000;
const HEAD: &str = "89abcdef0123456789abcdef0123456789abcdef";

fn agent() -> Caller {
    Caller {
        tier: Tier::Agent,
        client: ClientKind::Cli,
        peer: None,
        pid: Some(1),
    }
}

fn temp(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("nl-checks-upgrades-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for sub in ["project/src", "project/.git", "data", "inbox"] {
        std::fs::create_dir_all(dir.join(sub)).ok();
    }
    let dir = std::fs::canonicalize(&dir).unwrap_or(dir);
    let project = dir.join("project");
    std::fs::write(
        project.join("Cargo.toml"),
        "[package]\nname = \"a\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::write(project.join("Cargo.lock"), "version = 3\n").unwrap();
    std::fs::write(project.join("src/lib.rs"), "pub fn a() {}\n").unwrap();
    dir
}

struct FakeBuilder {
    writes: Option<(&'static str, &'static str)>,
    code: i32,
    seen: Mutex<Vec<Vec<String>>>,
}

impl crate::cluster_dispatch_delegate::DelegateRunner for FakeBuilder {
    fn run(&self, args: &[String]) -> (i32, String, String) {
        self.seen.lock().unwrap().push(args.to_vec());
        let folder = args
            .iter()
            .position(|a| a == "--folder")
            .and_then(|i| args.get(i + 1))
            .map(PathBuf::from)
            .unwrap();
        if let Some((name, text)) = self.writes {
            std::fs::write(folder.join(name), text).unwrap();
        }
        (self.code, String::new(), "it broke\n".to_string())
    }
}

#[derive(Default)]
struct CopyTrees {
    added: Mutex<Vec<(String, PathBuf)>>,
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let name = entry.file_name();
        if name == ".git" {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            copy_tree(&path, &to.join(&name));
        } else {
            std::fs::copy(&path, to.join(&name)).unwrap();
        }
    }
}

impl crate::checks_mistakes_build::Worktrees for CopyTrees {
    fn add(&self, project: &Path, branch: &str, folder: &Path, _base: &str) -> Result<(), String> {
        copy_tree(project, folder);
        self.added
            .lock()
            .unwrap()
            .push((branch.to_string(), folder.to_path_buf()));
        Ok(())
    }

    fn head(&self, _folder: &Path) -> Option<String> {
        Some(HEAD.to_string())
    }
}

struct Pool;

impl crate::checks_mistakes_build::Picker for Pool {
    fn picks(&self, role: &str) -> Vec<crate::checks_mistakes_build::Pick> {
        assert_eq!(role, "code");
        vec![(
            "codex".to_string(),
            "gpt-6.2-sol".to_string(),
            "high".to_string(),
        )]
    }
}

struct Rig {
    dir: PathBuf,
    checks: Arc<ChecksOps>,
    inbox: Arc<InboxOps>,
    builder: Arc<FakeBuilder>,
    trees: Arc<CopyTrees>,
}

impl Rig {
    fn project(&self) -> String {
        self.dir.join("project").display().to_string()
    }

    fn call(&self, op: &str, args: Value) -> Result<Value, notchling_local_api::ApiError> {
        self.checks.call(&agent(), op, &args)
    }

    fn wait(&self) {
        let launcher = self.checks.mistakes.launcher.as_ref().unwrap();
        assert!(launcher.wait(std::time::Duration::from_secs(20)));
    }

    fn run(&self) -> Value {
        self.call(ops::CHECKS_UPGRADES_LIST, json!({"path": self.project()}))
            .unwrap()["runs"][0]
            .clone()
    }
}

fn rig(name: &str, writes: Option<(&'static str, &'static str)>, code: i32) -> Rig {
    let dir = temp(name);
    let now = Arc::new(AtomicI64::new(T0));
    let n = now.clone();
    let clock: crate::checks_ops::Clock = Arc::new(move || n.load(Ordering::SeqCst));
    let checks = ChecksOps::with_data(clock.clone(), Some(&dir.join("data")), None);
    let inbox = InboxOps::with_clock(dir.join("inbox"), Arc::new(FakeRoom::default()), clock);
    checks.link_inbox(inbox.clone());
    let builder = Arc::new(FakeBuilder {
        writes,
        code,
        seen: Mutex::new(Vec::new()),
    });
    let trees = Arc::new(CopyTrees::default());
    checks.link_builder(builder.clone(), trees.clone(), Arc::new(Pool));
    Rig {
        dir,
        checks,
        inbox,
        builder,
        trees,
    }
}

#[test]
fn ops_have_their_tiers() {
    let r = rig("tiers", None, 0);
    assert_eq!(
        r.checks.spec(ops::CHECKS_UPGRADES_LIST),
        Some(OpSpec::AGENT_READ)
    );
    assert_eq!(
        r.checks.spec(ops::CHECKS_UPGRADES_START),
        Some(OpSpec::AGENT_ACTS)
    );
    assert_eq!(
        r.checks.spec(ops::CHECKS_UPGRADES_ANSWER),
        Some(OpSpec::APP)
    );
}

#[test]
fn the_list_offers_jobs_for_the_projects_gaps() {
    let r = rig("list", None, 0);
    let out = r
        .call(ops::CHECKS_UPGRADES_LIST, json!({"path": r.project()}))
        .unwrap();
    let ids: Vec<&str> = out["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|j| j["id"].as_str())
        .collect();
    assert!(ids.contains(&"rust.cargo-deny"), "{ids:?}");
    assert!(!ids.iter().any(|id| id.starts_with("py.")), "{ids:?}");
    assert!(r
        .call(
            ops::CHECKS_UPGRADES_START,
            json!({"path": r.project(), "job": "py.ruff"})
        )
        .is_err());
}

#[test]
fn an_agent_start_raises_a_card_and_start_on_it_runs_the_builder_until_the_item_flips() {
    let r = rig("flip", Some(("deny.toml", "[bans]\n")), 0);
    let out = r
        .call(
            ops::CHECKS_UPGRADES_START,
            json!({"path": r.project(), "job": "rust.cargo-deny"}),
        )
        .unwrap();
    let id = card_id(&r.project(), "rust.cargo-deny");
    assert_eq!(out["card"], id);
    assert_eq!(out["upgrade"]["state"], "asked");
    assert!(r.builder.seen.lock().unwrap().is_empty());
    assert!(r
        .inbox
        .items()
        .iter()
        .any(|i| i.id == id && i.state == State::Open));
    r.inbox.decide(&id, ActionId::Choice1, "mac").unwrap();
    r.wait();
    let added = r.trees.added.lock().unwrap().clone();
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].0, "agent/checks-rust-cargo-deny");
    let seen = r.builder.seen.lock().unwrap().clone();
    assert_eq!(&seen[0][..3], &["codex", "--model", "gpt-6.2-sol"]);
    assert!(seen[0].contains(&"--write".to_string()));
    let run = r.run();
    assert_eq!(run["state"], "filled");
    assert_eq!(run["after"], "present");
    assert_eq!(run["builder"]["head"], HEAD);
    note_landed(
        &r.dir.join("data"),
        &r.project(),
        &[(42, HEAD[..9].to_string())],
        T0,
    );
    let run = r.run();
    assert_eq!(run["state"], "landed");
    assert_eq!(run["builder"]["pull"], 42);
}

#[test]
fn a_builder_that_leaves_the_item_missing_is_not_done() {
    let r = rig("unfilled", Some(("README.md", "hi\n")), 0);
    let out = r
        .checks
        .call(
            &agent(),
            ops::CHECKS_UPGRADES_ANSWER,
            &json!({"path": r.project(), "job": "rust.cargo-deny", "answer": "start"}),
        )
        .unwrap();
    assert_eq!(out["upgrade"]["state"], "running");
    r.wait();
    let run = r.run();
    assert_eq!(run["state"], "unfilled");
    assert_eq!(run["after"], "missing");
    note_landed(
        &r.dir.join("data"),
        &r.project(),
        &[(42, HEAD.to_string())],
        T0,
    );
    assert_eq!(r.run()["state"], "unfilled");
}

#[test]
fn a_builder_that_fails_is_failed_even_when_the_file_landed() {
    let r = rig("failed", Some(("deny.toml", "[bans]\n")), 1);
    r.call(
        ops::CHECKS_UPGRADES_ANSWER,
        json!({"path": r.project(), "job": "rust.cargo-deny", "answer": "start"}),
    )
    .unwrap();
    r.wait();
    let run = r.run();
    assert_eq!(run["state"], "failed");
    assert_eq!(run["builder"]["error"], "it broke");
}

#[test]
fn not_now_declines_and_withdraws_the_card() {
    let r = rig("decline", None, 0);
    r.call(
        ops::CHECKS_UPGRADES_START,
        json!({"path": r.project(), "job": "rust.cargo-deny"}),
    )
    .unwrap();
    let out = r
        .call(
            ops::CHECKS_UPGRADES_ANSWER,
            json!({"path": r.project(), "job": "rust.cargo-deny", "answer": "not_now"}),
        )
        .unwrap();
    assert_eq!(out["upgrade"]["state"], "declined");
    let id = card_id(&r.project(), "rust.cargo-deny");
    assert!(!r
        .inbox
        .items()
        .iter()
        .any(|i| i.id == id && i.state == State::Open));
    assert!(r.builder.seen.lock().unwrap().is_empty());
}
