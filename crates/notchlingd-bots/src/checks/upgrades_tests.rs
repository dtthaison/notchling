use crate::acting_ops_tests::FakeRoom;
use crate::checks_mistakes_build::AddError;
use crate::checks_ops::ChecksOps;
use crate::checks_upgrades::{card_id, note_landed};
use crate::inbox_ops::InboxOps;
use crate::op_group::OpGroup;
use notchling_engine::inbox::{ActionId, State};
use notchling_local_api::{ops, Caller, ClientKind, OpSpec, Tier};
use notchling_work::checks::files::{DiskFiles, Files};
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
    writes: Mutex<Option<(&'static str, &'static str)>>,
    code: i32,
    commit: bool,
    messy: bool,
    seen: Mutex<Vec<Vec<String>>>,
    gate: Gate,
}

struct Gate {
    open: Mutex<bool>,
    changed: std::sync::Condvar,
}

impl Gate {
    fn new(open: bool) -> Self {
        Gate {
            open: Mutex::new(open),
            changed: std::sync::Condvar::new(),
        }
    }

    fn set(&self, open: bool) {
        *self.open.lock().unwrap() = open;
        self.changed.notify_all();
    }

    fn pass(&self) {
        let (open, _) = self
            .changed
            .wait_timeout_while(
                self.open.lock().unwrap(),
                std::time::Duration::from_secs(20),
                |open| !*open,
            )
            .unwrap();
        assert!(*open, "gate never opened");
    }
}

impl crate::cluster_dispatch_delegate::DelegateRunner for FakeBuilder {
    fn run(&self, args: &[String]) -> (i32, String, String) {
        self.seen.lock().unwrap().push(args.to_vec());
        self.gate.pass();
        let folder = args
            .iter()
            .position(|a| a == "--folder")
            .and_then(|i| args.get(i + 1))
            .map(PathBuf::from)
            .unwrap();
        if let Some((name, text)) = *self.writes.lock().unwrap() {
            std::fs::write(folder.join(name), text).unwrap();
        }
        if self.commit {
            copy_tree(&folder, &snap(&folder, "commit"));
        }
        if self.messy {
            std::fs::write(folder.join("notes.txt"), "x").unwrap();
        }
        (self.code, String::new(), "it broke\n".to_string())
    }
}

#[derive(Default)]
struct CopyTrees {
    added: Mutex<Vec<(String, PathBuf)>>,
    removed: Mutex<Vec<String>>,
    base: Mutex<Option<PathBuf>>,
}

const BASE_SHA: &str = "0123456789abcdef0123456789abcdef01234567";

fn snap(folder: &Path, kind: &str) -> PathBuf {
    let name = folder.file_name().unwrap().to_string_lossy().to_string();
    folder.with_file_name(format!("{name}.{kind}"))
}

fn files_of(root: &Path, at: &Path, out: &mut std::collections::BTreeMap<PathBuf, Vec<u8>>) {
    for entry in std::fs::read_dir(at).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files_of(root, &path, out);
        } else {
            let rel = path.strip_prefix(root).unwrap().to_path_buf();
            out.insert(rel, std::fs::read(&path).unwrap_or_default());
        }
    }
}

fn same_tree(a: &Path, b: &Path) -> bool {
    let (mut x, mut y) = (Default::default(), Default::default());
    files_of(a, a, &mut x);
    files_of(b, b, &mut y);
    x == y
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
    fn add(
        &self,
        project: &Path,
        branch: &str,
        folder: &Path,
        _base: &str,
    ) -> Result<(), AddError> {
        if folder.exists() {
            return Err(format!("{} already exists", folder.display()).into());
        }
        let from = self
            .base
            .lock()
            .unwrap()
            .clone()
            .unwrap_or(project.to_path_buf());
        copy_tree(&from, folder);
        copy_tree(&from, &snap(folder, "base"));
        self.added
            .lock()
            .unwrap()
            .push((branch.to_string(), folder.to_path_buf()));
        Ok(())
    }

    fn head(&self, folder: &Path) -> Option<String> {
        match snap(folder, "commit").is_dir() {
            true => Some(HEAD.to_string()),
            false => Some(BASE_SHA.to_string()),
        }
    }

    fn clean(&self, folder: &Path) -> bool {
        let commit = snap(folder, "commit");
        match commit.is_dir() {
            true => same_tree(folder, &commit),
            false => same_tree(folder, &snap(folder, "base")),
        }
    }

    fn holds_work(&self, _project: &Path, _branch: &str, folder: &Path) -> bool {
        snap(folder, "commit").is_dir() || !self.clean(folder)
    }

    fn tree(&self, repo: &Path, rev: &str) -> Option<Box<dyn Files>> {
        let root = match rev {
            crate::checks_mistakes_build::BASE => self
                .base
                .lock()
                .unwrap()
                .clone()
                .unwrap_or(repo.to_path_buf()),
            HEAD => snap(repo, "commit"),
            _ => snap(repo, "base"),
        };
        Some(Box::new(DiskFiles::new(&root)))
    }

    fn remove(&self, _project: &Path, branch: &str, folder: &Path) -> Result<(), String> {
        self.removed.lock().unwrap().push(branch.to_string());
        for gone in [
            folder.to_path_buf(),
            snap(folder, "base"),
            snap(folder, "commit"),
        ] {
            let _ = std::fs::remove_dir_all(gone);
        }
        Ok(())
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

    fn first_ask(&self, _role: &str) -> Vec<String> {
        ["--waiting-since", "1800000000"].map(String::from).to_vec()
    }
}

struct Rig {
    pub dir: PathBuf,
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

fn rig(name: &str, writes: Option<(&'static str, &'static str)>, code: i32, commit: bool) -> Rig {
    rig_with(name, writes, code, commit, false)
}

fn rig_with(
    name: &str,
    writes: Option<(&'static str, &'static str)>,
    code: i32,
    commit: bool,
    messy: bool,
) -> Rig {
    let dir = temp(name);
    let now = Arc::new(AtomicI64::new(T0));
    let n = now.clone();
    let clock: crate::checks_ops::Clock = Arc::new(move || n.load(Ordering::SeqCst));
    let checks = ChecksOps::with_data(clock.clone(), Some(&dir.join("data")), None);
    let inbox = InboxOps::with_clock(dir.join("inbox"), Arc::new(FakeRoom::default()), clock);
    checks.link_inbox(inbox.clone());
    let builder = Arc::new(FakeBuilder {
        writes: Mutex::new(writes),
        code,
        commit,
        messy,
        seen: Mutex::new(Vec::new()),
        gate: Gate::new(true),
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
    let r = rig("tiers", None, 0, false);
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
    let r = rig("list", None, 0, false);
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
    let r = rig("flip", Some(("deny.toml", "[bans]\n")), 0, true);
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
    assert!(
        seen[0].ends_with(&crate::checks_mistakes_build::Picker::first_ask(
            &Pool, "code"
        ))
    );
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
    let r = rig("unfilled", Some(("README.md", "hi\n")), 0, true);
    r.builder.gate.set(false);
    let out = r
        .checks
        .call(
            &agent(),
            ops::CHECKS_UPGRADES_ANSWER,
            &json!({"path": r.project(), "job": "rust.cargo-deny", "answer": "start"}),
        )
        .unwrap();
    assert_eq!(out["upgrade"]["state"], "running");
    r.builder.gate.set(true);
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
    let r = rig("failed", Some(("deny.toml", "[bans]\n")), 1, true);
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
    let r = rig("decline", None, 0, false);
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

fn start(r: &Rig) -> Result<Value, notchling_local_api::ApiError> {
    r.call(
        ops::CHECKS_UPGRADES_ANSWER,
        json!({"path": r.project(), "job": "rust.cargo-deny", "answer": "start"}),
    )
}

#[test]
fn a_builder_that_leaves_its_change_uncommitted_is_not_done() {
    let r = rig("uncommitted", Some(("deny.toml", "[bans]\n")), 0, false);
    start(&r).unwrap();
    r.wait();
    let run = r.run();
    assert_eq!(run["state"], "unfilled");
    assert_eq!(run["after"], Value::Null);
    assert_eq!(run["builder"]["head"], BASE_SHA);
    assert_eq!(
        run["builder"]["error"],
        notchling_locale::settings::checks_upgrades_no_commit()
    );
}

#[test]
fn a_commit_with_changes_left_over_is_not_done() {
    let r = rig_with("dirty", Some(("deny.toml", "[bans]\n")), 0, true, true);
    start(&r).unwrap();
    r.wait();
    let run = r.run();
    assert_eq!(run["state"], "unfilled");
    assert_eq!(
        run["builder"]["error"],
        notchling_locale::settings::checks_upgrades_dirty()
    );
}

#[test]
fn fit_and_before_come_from_the_base_branch_not_the_checkout() {
    let r = rig("base", Some(("deny.toml", "[bans]\n")), 0, true);
    let base = r.dir.join("base");
    copy_tree(&r.dir.join("project"), &base);
    std::fs::write(base.join("deny.toml"), "[bans]\n").unwrap();
    *r.trees.base.lock().unwrap() = Some(base.clone());
    let ids = |r: &Rig| -> Vec<String> {
        r.call(ops::CHECKS_UPGRADES_LIST, json!({"path": r.project()}))
            .unwrap()["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|j| j["id"].as_str().map(str::to_owned))
            .collect()
    };
    assert!(!ids(&r).contains(&"rust.cargo-deny".to_string()));
    assert!(r
        .call(
            ops::CHECKS_UPGRADES_START,
            json!({"path": r.project(), "job": "rust.cargo-deny"})
        )
        .is_err());
    assert!(start(&r).is_err());
    assert!(r.builder.seen.lock().unwrap().is_empty());
    std::fs::remove_file(base.join("deny.toml")).unwrap();
    std::fs::write(r.dir.join("project/deny.toml"), "[bans]\n").unwrap();
    assert!(ids(&r).contains(&"rust.cargo-deny".to_string()));
    start(&r).unwrap();
    r.wait();
    let run = r.run();
    assert_eq!(run["before"], "missing");
    assert_eq!(run["state"], "filled");
}

#[test]
fn two_projects_on_one_job_get_their_own_folders() {
    let r = rig("two", Some(("deny.toml", "[bans]\n")), 0, true);
    let other = r.dir.join("other");
    copy_tree(&r.dir.join("project"), &other);
    std::fs::create_dir_all(other.join(".git")).unwrap();
    start(&r).unwrap();
    r.call(
        ops::CHECKS_UPGRADES_ANSWER,
        json!({"path": other.display().to_string(), "job": "rust.cargo-deny", "answer": "start"}),
    )
    .unwrap();
    r.wait();
    let added = r.trees.added.lock().unwrap().clone();
    assert_eq!(added.len(), 2);
    assert_ne!(added[0].1, added[1].1);
    let runs = r.call(ops::CHECKS_UPGRADES_LIST, json!({})).unwrap()["runs"].clone();
    assert!(runs
        .as_array()
        .unwrap()
        .iter()
        .all(|run| run["state"] == "filled"));
}

#[test]
fn a_retry_keeps_the_last_commits_and_a_filled_job_is_not_started_or_put_off() {
    let r = rig("retry", Some(("README.md", "hi\n")), 0, true);
    start(&r).unwrap();
    r.wait();
    assert_eq!(r.run()["state"], "unfilled");
    let first = r.run()["builder"]["branch"].as_str().unwrap().to_string();
    *r.builder.writes.lock().unwrap() = Some(("deny.toml", "[bans]\n"));
    start(&r).unwrap();
    r.wait();
    let run = r.run();
    assert_eq!(run["state"], "filled");
    assert_ne!(run["builder"]["branch"], first.as_str());
    assert!(r.trees.removed.lock().unwrap().is_empty());
    assert!(start(&r).is_err());
    assert!(r
        .call(
            ops::CHECKS_UPGRADES_ANSWER,
            json!({"path": r.project(), "job": "rust.cargo-deny", "answer": "not_now"}),
        )
        .is_err());
    assert_eq!(r.run()["state"], "filled");
}

#[test]
fn a_card_start_that_fails_says_why_on_the_row() {
    let r = rig("card-fail", Some(("deny.toml", "[bans]\n")), 0, true);
    r.call(
        ops::CHECKS_UPGRADES_START,
        json!({"path": r.project(), "job": "rust.cargo-deny"}),
    )
    .unwrap();
    std::fs::remove_dir_all(r.dir.join("project/.git")).unwrap();
    let id = card_id(&r.project(), "rust.cargo-deny");
    let _ = r.inbox.decide(&id, ActionId::Choice1, "mac");
    let run = r.run();
    assert_eq!(run["state"], "failed");
    assert!(run["error"].as_str().is_some_and(|e| !e.is_empty()));
    let card = r.inbox.items().into_iter().find(|i| i.id == id).unwrap();
    assert_eq!(
        card.note,
        Some(notchling_locale::inbox::refused_no_clone("project"))
    );
}

#[test]
fn not_now_on_an_unfilled_job_keeps_the_commits_it_made() {
    let r = rig("decline-tree", Some(("README.md", "hi\n")), 0, true);
    start(&r).unwrap();
    r.wait();
    let run = r.run();
    assert_eq!(run["state"], "unfilled");
    let folder = PathBuf::from(run["builder"]["folder"].as_str().unwrap());
    assert!(folder.is_dir());
    r.call(
        ops::CHECKS_UPGRADES_ANSWER,
        json!({"path": r.project(), "job": "rust.cargo-deny", "answer": "not_now"}),
    )
    .unwrap();
    assert_eq!(r.run()["state"], "declined");
    assert!(r.trees.removed.lock().unwrap().is_empty());
    assert!(folder.is_dir());
}

#[test]
fn a_start_the_store_refuses_after_the_worktree_exists_removes_it() {
    let r = rig("store-refuses", Some(("deny.toml", "[bans]\n")), 0, true);
    let file = r.dir.join("data/checks/upgrades.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "not json").unwrap();
    assert!(start(&r).is_err());
    let added = r.trees.added.lock().unwrap().clone();
    assert_eq!(added.len(), 1);
    assert_eq!(
        r.trees.removed.lock().unwrap().clone(),
        vec![added[0].0.clone()]
    );
    assert!(!added[0].1.exists());
    assert!(r.builder.seen.lock().unwrap().is_empty());
}

#[derive(Default)]
struct FakePulls {
    fail: bool,
    config: Option<&'static str>,
    bodies: Mutex<Vec<String>>,
    opened: Mutex<Vec<(String, String, String, usize)>>,
}

impl crate::checks_upgrades::pull::Pulls for FakePulls {
    fn configuration(
        &self,
        _: &Path,
        rev: &str,
    ) -> Result<notchling_work::checks::config::Loaded, String> {
        let bytes = self
            .config
            .filter(|_| rev == HEAD)
            .map(|s| s.as_bytes().to_vec());
        Ok(notchling_work::checks::config::load_from(bytes, &|_| {
            notchling_work::checks::files::Probe::Missing
        }))
    }

    fn changes(
        &self,
        _clone: &Path,
        head: &str,
    ) -> Result<(String, Vec<notchling_work::delivery::pull_tree::TreeFile>), String> {
        assert_eq!(head, HEAD);
        if let Some(text) = self.config {
            return Ok((
                BASE_SHA.into(),
                vec![notchling_work::delivery::pull_tree::TreeFile {
                    path: ".notchling/checks.json".into(),
                    mode: "100644".into(),
                    bytes: Some(text.as_bytes().to_vec()),
                }],
            ));
        }
        Ok((
            BASE_SHA.to_string(),
            vec![notchling_work::delivery::pull_tree::TreeFile {
                path: "deny.toml".into(),
                mode: "100644".into(),
                bytes: Some(b"[bans]\n".to_vec()),
            }],
        ))
    }

    fn open(
        &self,
        repo: &notchling_work::github::Repo,
        pull: &notchling_work::delivery::pull_tree::TreePull,
    ) -> Result<notchling_work::delivery::pull::Opened, notchling_work::delivery::pull::Failure>
    {
        if self.fail {
            return Err(notchling_work::delivery::pull::Failure::Github("vault_off"));
        }
        self.bodies.lock().unwrap().push(pull.body.into());
        self.opened.lock().unwrap().push((
            repo.full(),
            pull.branch.to_string(),
            pull.parent.to_string(),
            pull.files.len(),
        ));
        Ok(notchling_work::delivery::pull::Opened {
            number: 77,
            url: "https://github.com/o/r/pull/77".into(),
            branch: pull.branch.to_string(),
            base: "main".into(),
            adopt: false,
        })
    }
}

fn filled(name: &str) -> Rig {
    let r = rig(name, Some(("deny.toml", "[bans]\n")), 0, true);
    std::fs::write(
        r.dir.join("project/.git/config"),
        "[remote \"origin\"]\n\turl = https://github.com/o/r.git\n",
    )
    .unwrap();
    start(&r).unwrap();
    r.wait();
    assert_eq!(r.run()["state"], "filled");
    r
}

fn pull_args(r: &Rig) -> Value {
    json!({"path": r.project(), "job": "rust.cargo-deny"})
}

#[test]
fn an_agent_asks_for_the_pull_on_a_card_and_open_on_it_opens_it_once() {
    use crate::checks_upgrades::pull::pull_card_id;
    let r = filled("pull");
    assert_eq!(
        r.checks.spec(ops::CHECKS_UPGRADES_PULL),
        Some(OpSpec::AGENT_ACTS)
    );
    assert!(r.call(ops::CHECKS_UPGRADES_PULL, pull_args(&r)).is_err());
    let pulls = Arc::new(FakePulls::default());
    r.checks.link_pulls(pulls.clone());
    let out = r.call(ops::CHECKS_UPGRADES_PULL, pull_args(&r)).unwrap();
    let id = pull_card_id(&r.project(), "rust.cargo-deny");
    assert_eq!(out["card"], id);
    assert_eq!(out["files"], 1);
    assert!(pulls.opened.lock().unwrap().is_empty());
    r.inbox.decide(&id, ActionId::Choice1, "mac").unwrap();
    assert_eq!(
        pulls.opened.lock().unwrap().clone(),
        vec![(
            "o/r".to_string(),
            "agent/checks-rust-cargo-deny".to_string(),
            BASE_SHA.to_string(),
            1
        )]
    );
    let run = r.run();
    assert_eq!(run["state"], "filled");
    assert_eq!(run["builder"]["pull"], 77);
    assert_eq!(run["pullUrl"], "https://github.com/o/r/pull/77");
    assert!(r.call(ops::CHECKS_UPGRADES_PULL, pull_args(&r)).is_err());
    let mut again = pull_args(&r);
    again["answer"] = json!("open");
    assert!(r.call(ops::CHECKS_UPGRADES_ANSWER, again).is_err());
    assert_eq!(pulls.opened.lock().unwrap().len(), 1);
    note_landed(
        &r.dir.join("data"),
        &r.project(),
        &[(77, "fedcba9876543210".to_string())],
        T0,
    );
    assert_eq!(r.run()["state"], "landed");
}

#[test]
fn the_users_open_answer_opens_the_pull_without_a_card() {
    let r = filled("pull-open");
    let pulls = Arc::new(FakePulls::default());
    r.checks.link_pulls(pulls.clone());
    let mut args = pull_args(&r);
    args["answer"] = json!("open");
    let out = r.call(ops::CHECKS_UPGRADES_ANSWER, args).unwrap();
    assert_eq!(out["upgrade"]["builder"]["pull"], 77);
    assert_eq!(pulls.opened.lock().unwrap().len(), 1);
}

#[test]
fn a_job_that_did_not_fill_its_item_cannot_become_a_pull() {
    let r = rig("pull-unfilled", Some(("deny.toml", "[bans]\n")), 0, false);
    let pulls = Arc::new(FakePulls::default());
    r.checks.link_pulls(pulls.clone());
    assert!(r.call(ops::CHECKS_UPGRADES_PULL, pull_args(&r)).is_err());
    start(&r).unwrap();
    r.wait();
    assert_eq!(r.run()["state"], "unfilled");
    let error = r
        .call(ops::CHECKS_UPGRADES_PULL, pull_args(&r))
        .unwrap_err();
    assert_eq!(
        error.message,
        notchling_locale::settings::checks_upgrades_not_filled()
    );
    assert!(pulls.opened.lock().unwrap().is_empty());
}

fn open(r: &Rig) -> Value {
    let mut args = pull_args(r);
    args["answer"] = json!("open");
    r.call(ops::CHECKS_UPGRADES_ANSWER, args).unwrap()
}

#[test]
fn a_filled_item_without_a_full_set_does_not_claim_a_green_run() {
    let r = filled("no-green");
    let pulls = Arc::new(FakePulls::default());
    r.checks.link_pulls(pulls.clone());
    open(&r);
    assert!(!pulls.bodies.lock().unwrap()[0].contains("stayed green"));
}

const CHECKS: &str =
    r#"{"version":1,"sets":{"full":{"steps":[{"id":"verify","run":["cargo","test"]}]}}}"#;

#[test]
fn a_new_set_is_named_in_the_pull_and_requires_approval_of_the_exact_bytes() {
    let r = filled("new-set");
    let consent = crate::consent_testkit::consent_at(
        Arc::new(FakeRoom::default()),
        r.inbox.clone(),
        Arc::new(notchling_events::MemorySink::new()),
        r.checks.clock.clone(),
    );
    let asks = crate::checks_asks::ChecksAsks::new(consent.clone(), r.checks.clone());
    let pulls = Arc::new(FakePulls {
        config: Some(CHECKS),
        ..Default::default()
    });
    r.checks.link_pulls(pulls.clone());
    open(&r);
    let body = pulls.bodies.lock().unwrap()[0].clone();
    assert!(body.contains("full") && body.contains("approval"), "{body}");
    let rows = consent.store().open_rows().unwrap();
    assert_eq!(rows.len(), 1);
    let card = &rows[0];
    assert_eq!(card.kind, notchling_engine::consent::CHECKS_APPROVE);
    assert!(card.facts.to_string().contains("cargo test"));
    assert!(asks.still_fits(card).is_err());
    let path = r.dir.join("project/.notchling");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join("checks.json"), CHECKS.replace("test", "check")).unwrap();
    assert!(asks.still_fits(card).is_err());
    std::fs::write(path.join("checks.json"), CHECKS).unwrap();
    assert!(asks.still_fits(card).is_ok());
    assert!(r
        .checks
        .sets
        .approvals_ref()
        .unwrap()
        .get(&r.project(), "full", "")
        .is_none());
    consent
        .store()
        .finish(
            &card.id,
            notchling_engine::consent::State::Withdrawn,
            None,
            T0,
        )
        .unwrap()
        .unwrap();
    let landed = note_landed(&r.dir.join("data"), "o/r", &[(77, "other".into())], T0);
    assert_eq!(landed.len(), 1);
    r.checks.upgrade_landed(&landed[0]);
    let fresh = consent.store().open_rows().unwrap();
    assert_eq!(fresh.len(), 1);
    assert_ne!(fresh[0].id, card.id);
    assert_eq!(fresh[0].change["hash"], card.change["hash"]);
    consent.close();
}

#[test]
fn an_open_refusal_explains_why_and_not_now_keeps_the_run_ready() {
    let r = filled("explain");
    let pulls = Arc::new(FakePulls {
        fail: true,
        ..Default::default()
    });
    r.checks.link_pulls(pulls);
    let out = r.call(ops::CHECKS_UPGRADES_PULL, pull_args(&r)).unwrap();
    let id = out["card"].as_str().unwrap();
    assert!(
        !r.inbox
            .decide(id, ActionId::Choice1, "mac")
            .unwrap()
            .answered
    );
    let item = r.inbox.items().into_iter().find(|i| i.id == id).unwrap();
    assert_eq!(item.state, State::Open);
    assert!(item.note.as_deref().is_some_and(|s| s.contains("Vault")));
    assert!(
        r.inbox
            .decide(id, ActionId::Choice2, "mac")
            .unwrap()
            .answered
    );
    assert_eq!(r.run()["state"], "filled");
    assert!(r.call(ops::CHECKS_UPGRADES_PULL, pull_args(&r)).is_ok());
}

#[test]
fn no_github_remote_means_no_pull_card() {
    let r = filled("no-origin");
    std::fs::write(r.dir.join("project/.git/config"), "").unwrap();
    r.checks.link_pulls(Arc::new(FakePulls::default()));
    assert_eq!(
        r.call(ops::CHECKS_UPGRADES_PULL, pull_args(&r))
            .unwrap_err()
            .message,
        notchling_locale::settings::checks_upgrades_no_remote()
    );
    assert!(!r.inbox.items().iter().any(|i| i.state == State::Open));
}

#[test]
fn landing_by_hand_withdraws_the_open_pull_card() {
    let r = filled("land-with-card");
    r.checks.link_pulls(Arc::new(FakePulls::default()));
    let out = r.call(ops::CHECKS_UPGRADES_PULL, pull_args(&r)).unwrap();
    let rows = note_landed(&r.dir.join("data"), "o/r", &[(81, HEAD.into())], T0);
    assert_eq!(rows.len(), 1);
    r.checks.upgrade_landed(&rows[0]);
    assert!(r
        .inbox
        .items()
        .iter()
        .any(|i| out["card"] == i.id && i.state == State::Withdrawn));
}

#[test]
fn putting_off_a_linked_pull_allows_a_new_builder_on_a_fresh_branch() {
    let r = filled("redo-pull");
    r.checks.link_pulls(Arc::new(FakePulls::default()));
    let branch = open(&r)["upgrade"]["builder"]["branch"].clone();
    let mut args = pull_args(&r);
    args["answer"] = json!("not_now");
    r.call(ops::CHECKS_UPGRADES_ANSWER, args).unwrap();
    start(&r).unwrap();
    r.wait();
    let run = r.run();
    assert_ne!(run["builder"]["branch"], branch);
    assert_eq!(run["state"], "filled");
    assert!(run["builder"]["pull"].is_null() && run["pullUrl"].is_null());
}

const TWO: &str = r#"{"version":1,"sets":{"fast":{"steps":[{"id":"lint","run":["cargo","clippy"]}]},"full":{"steps":[{"id":"verify","run":["cargo","test"]}]}}}"#;

#[test]
fn every_changed_set_reaches_the_user_at_open_and_at_landing() {
    let r = filled("two-sets");
    let consent = crate::consent_testkit::consent_as(
        Arc::new(FakeRoom::default()),
        r.inbox.clone(),
        Arc::new(notchling_events::MemorySink::new()),
        r.checks.clock.clone(),
        notchling_local_api::AgentIdentity::shell(),
    );
    let _asks = crate::checks_asks::ChecksAsks::new(consent.clone(), r.checks.clone());
    r.checks.link_pulls(Arc::new(FakePulls {
        config: Some(TWO),
        ..Default::default()
    }));
    let sets = || {
        let mut names: Vec<String> = consent
            .store()
            .open_rows()
            .unwrap()
            .iter()
            .map(|c| c.change["set"].as_str().unwrap().to_string())
            .collect();
        names.sort();
        names
    };
    open(&r);
    assert_eq!(sets(), ["fast", "full"]);
    let landed = note_landed(&r.dir.join("data"), "o/r", &[(77, "other".into())], T0);
    r.checks.upgrade_landed(&landed[0]);
    assert_eq!(sets(), ["fast", "full"]);
    assert!(!r.inbox.items().iter().any(|i| i.id.contains(":review:")));
    consent.close();
}

#[path = "upgrades_card_tests.rs"]
mod cards;
