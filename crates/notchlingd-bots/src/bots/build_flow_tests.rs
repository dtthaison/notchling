use super::*;
use crate::bots_bind::Bindings;
use crate::bots_build_notices::FakeBuildNotices;
use crate::bots_build_ports::*;
use crate::bots_build_week::NoUsage;
use crate::bots_commit::RealCommits;
use crate::bots_plan_session::{Opened, PlanError, PlanStart};
use crate::bots_ports::{FakeClock, Reading};
use crate::bots_publish::{Keys, RealPublish};
use crate::bots_recipe::{RecipeOutcome, RunCtx};
use crate::bots_review_ports::FakeDelegate;
use crate::bots_worktrees::BotWorktrees;
use crate::switches::SwitchFlag;
use notchling_work::bots::build_state::{build_run_key, BuildState};
use notchling_work::bots::preflight::text_sha256;
use notchling_work::bots::proof::Repro;
use notchling_work::bots::publish::Failure;
use notchling_work::bots::publish_ledger::Query;
use notchling_work::bots::review_state::ProjectRepo;
use notchling_work::bots::templates;
use notchling_work::bots::{
    Ask, CatchUp, Outcome, Overlap, Run, State, Task, TaskStatus, Trigger, TriggerKind, WorkItem,
};
use notchling_work::github::write::{AppClient, WriteTransport};
use notchling_work::github::write_fake::{FakeWrite, FAKE_JWT};
use notchling_work::github::{FakeGitHub, Repo, STATUS_ROUTE};
use serde_json::json;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use zeroize::Zeroizing;

const ITEM: &str = "w-1";
const BRANCH: &str = "agent/7-fix-the-count";
const SPEC: &str = r#"{"goal":"Fix the count","kind":"bug","where":["crates/engine/"],"adds":[],"size":"S","protected":[]}"#;
const GREEN: &str = include_str!("../../../work/tests/fixtures/github/check_runs_green.json");
const MERGE: &str = r#"{"verdict":"merge","findings":[]}"#;

fn git(cwd: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .arg("-C")
        .arg(cwd)
        .args([
            "-c",
            "user.name=seed",
            "-c",
            "user.email=seed@example.invalid",
        ])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "protocol.file.allow=always",
        ])
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

struct FakeKeys;

impl Keys for FakeKeys {
    fn check_upload(&self, _: &[&[u8]]) -> Result<(), Failure> {
        Ok(())
    }

    fn jwt(&self, _: &str, _: &str, _: &str, _: &str) -> Result<Zeroizing<String>, Failure> {
        Ok(Zeroizing::new(FAKE_JWT.to_string()))
    }
}

struct Usable;

impl LimitsGate for Usable {
    fn reading(&self, _tool: &str) -> Option<Reading> {
        Some(Reading {
            usable: true,
            five_hour: Some(10.0),
            weekly: Some(20.0),
            weekly_resets_at: None,
            five_hour_resets_at: None,
        })
    }
}

type Before = Box<dyn Fn(u32) + Send + Sync>;
type Hook = Box<dyn Fn() + Send + Sync>;

struct Model {
    store: Arc<BotStore>,
    folder: Mutex<Option<std::path::PathBuf>>,
    wrote: Mutex<u32>,
    before: Mutex<Option<Before>>,
    briefs: Mutex<Vec<String>>,
}

impl PlanSession for Model {
    fn open(&self, start: &PlanStart, _cancel: &CancelToken) -> Result<Opened, PlanError> {
        *self.folder.lock().unwrap() = Some(start.folder.clone());
        Ok(Opened {
            job: "job".into(),
            session: "session".into(),
            pid: None,
        })
    }

    fn send(&self, _opened: &Opened, text: &str) -> Result<(), PlanError> {
        self.briefs.lock().unwrap().push(text.to_string());
        let marker = text
            .split("notchling work task add w-1 \"")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .expect("the brief names the marker")
            .to_string();
        let folder = self.folder.lock().unwrap().clone().expect("opened");
        let n = {
            let mut wrote = self.wrote.lock().unwrap();
            *wrote += 1;
            *wrote
        };
        if let Some(before) = &*self.before.lock().unwrap_or_else(|e| e.into_inner()) {
            before(n);
        }
        std::fs::write(
            folder.join("crates/engine/src/count.rs"),
            format!("pub fn count() -> u32 {{\n    {n}\n}}\n"),
        )
        .unwrap();
        std::fs::create_dir_all(folder.join("crates/engine/tests")).unwrap();
        std::fs::write(
            folder.join("crates/engine/tests/count_test.rs"),
            "#[test]\nfn counts_one() {\n    assert_eq!(1, 1);\n}\n",
        )
        .unwrap();
        self.store
            .add_task(&Task {
                item: ITEM.into(),
                id: format!("t{n}"),
                title: format!("{marker} test=cargo:notchling-engine:counts_one"),
                status: TaskStatus::Done,
                order: 1,
            })
            .unwrap();
        Ok(())
    }

    fn alive(&self, _opened: &Opened) -> bool {
        true
    }

    fn stop(&self, _opened: &Opened) {}
}

#[derive(Default)]
struct Machine {
    seen: Mutex<Vec<CheckRequest>>,
    ends: Mutex<Option<usize>>,
}

fn step(name: &str, result: CheckResult) -> CheckStep {
    CheckStep {
        name: name.into(),
        result,
        ms: 1_000,
        log: format!("{name}.log"),
        again: Vec::new(),
        excused: Vec::new(),
        missing: Vec::new(),
        part: None,
    }
}

impl Checks for Machine {
    fn check(&self, request: CheckRequest) -> Result<ChecksResult, BuildFailure> {
        let repro = request.manifest.kinds.contains(&CheckKind::ReproMain);
        let sha = request.manifest.sha.clone();
        let n = {
            let mut seen = self.seen.lock().unwrap();
            seen.push(request);
            seen.len()
        };
        let ends = *self.ends.lock().unwrap();
        assert_ne!(ends, Some(n), "the daemon ended while the checks ran");
        let (steps, repro) = if repro {
            (
                vec![
                    step("repro_main", CheckResult::Fail),
                    step("repro_branch", CheckResult::Pass),
                ],
                Some(Repro {
                    main: CheckResult::Fail,
                    branch: CheckResult::Pass,
                }),
            )
        } else {
            (
                vec![
                    step("fmt", CheckResult::Pass),
                    step("clippy", CheckResult::Pass),
                ],
                None,
            )
        };
        Ok(ChecksResult::Completed {
            node: "m1".into(),
            result: ResultV1 {
                job: "j".into(),
                sha,
                steps,
                repro,
            },
            outputs: vec![],
        })
    }
}

struct Flow {
    dir: tempfile::TempDir,
    store: Arc<BotStore>,
    write: Arc<FakeWrite>,
    wire: Arc<Wire>,
    github: Arc<FakeGitHub>,
    machine: Arc<Machine>,
    delegate: Arc<FakeDelegate>,
    model: Arc<Model>,
    notices: Arc<FakeBuildNotices>,
    vault: Arc<SwitchFlag>,
    recipes: Mutex<Recipes>,
    clock: Arc<FakeClock>,
    runs: Mutex<i64>,
    base: String,
}

fn serve_github(gh: &FakeGitHub, checks: &[&str]) {
    let t = gh.transport();
    let issue = json!({"number": 7, "state": "open", "updated_at": "2026-11-08T12:00:00Z",
        "labels": [{"name": "notchling:queued"}, {"name": "bug"}],
        "title": "Fix the count", "body": "text", "user": {"login": "reporter"}});
    t.ok("repos/owner/repo/issues/7", &issue.to_string(), None);
    let queued = json!([{"event": "labeled", "created_at": "2026-11-08T10:00:00Z",
        "label": {"name": "notchling:queued", "color": "ededed"},
        "actor": {"login": "owner", "type": "User"}}]);
    t.ok(
        "repos/owner/repo/issues/7/timeline?per_page=100&page=1",
        &queued.to_string(),
        None,
    );
    t.ok(
        "repos/owner/repo/issues/7/timeline?per_page=100&page=2",
        "[]",
        None,
    );
    let edits = json!({"data": {"repository": {"issue": {"lastEditedAt": null,
        "userContentEdits": {"nodes": [], "pageInfo": {"hasNextPage": false}}}}}});
    t.ok("graphql", &edits.to_string(), None);
    for body in checks {
        t.ok("repos/owner/repo/commits/", body, None);
    }
    t.ok(STATUS_ROUTE, r#"{"statuses":[]}"#, None);
}

fn build() -> Flow {
    build_with(&[GREEN])
}

fn build_with(checks: &[&str]) -> Flow {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();

    let seed = root.join("seed");
    std::fs::create_dir_all(seed.join("crates/engine/src")).unwrap();
    std::fs::create_dir_all(seed.join("tools/guard")).unwrap();
    std::fs::write(
        seed.join("tools/guard/zones.json"),
        r#"{"auto":["crates/**"],"new_files_only":[]}"#,
    )
    .unwrap();
    std::fs::write(
        seed.join("crates/engine/src/count.rs"),
        "pub fn count() -> u32 {\n    0\n}\n",
    )
    .unwrap();
    git(&root, &["init", "-q", "-b", "main", "seed"]);
    git(&seed, &["add", "-A"]);
    git(&seed, &["commit", "-q", "-m", "base"]);
    let base = git(&seed, &["rev-parse", "HEAD"]);
    let remote = root.join("remote.git");
    git(&root, &["init", "-q", "--bare", "remote.git"]);
    git(&seed, &["push", "-q", remote.to_str().unwrap(), "main"]);

    let store = Arc::new(BotStore::in_memory_for_tests());
    store
        .set_project_repo(&ProjectRepo {
            project: "proj".into(),
            repo: "owner/repo".into(),
            root: seed.to_string_lossy().into_owned(),
            trusted: vec![],
        })
        .unwrap();
    let mut item = WorkItem::new(ITEM, "proj", "bug", "Fix the count", 1);
    item.state = State::Building;
    item.organization = "org".into();
    item.issue = Some(7);
    item.pinned_sha = Some(text_sha256("Fix the count", "text"));
    item.spec = Some(SPEC.into());
    store.insert_item(&item).unwrap();

    let trees = Arc::new(BotWorktrees::new(&data));
    let repo = Repo::parse("owner/repo").unwrap();
    assert!(trees.existing("org", &repo, ITEM, &base).is_err());
    let clone = data.join("bots/clones/org/owner-repo.git");
    git(
        &root,
        &[
            "clone",
            "-q",
            "--bare",
            remote.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    let tree = data.join("bots/worktrees").join(ITEM);
    git(
        &clone,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            tree.to_str().unwrap(),
            &base,
        ],
    );
    store
        .save_build_state(
            ITEM,
            &BuildState {
                worktree: Some(tree.to_string_lossy().into_owned()),
                base_sha: Some(base.clone()),
                head_sha: Some(base.clone()),
                ..BuildState::default()
            },
        )
        .unwrap();

    let github = Arc::new(FakeGitHub::fake());
    serve_github(&github, checks);
    let write = Arc::new(FakeWrite::new("owner/repo"));
    write.add_issue(7, "text", "reporter");
    std::fs::create_dir_all(root.join("publish")).unwrap();
    let delegate = Arc::new(FakeDelegate::default().with_picks(
        "review-final",
        &[("claude".into(), "opus-x".into(), "high".into())],
    ));
    delegate.reply(Ok(MERGE.into()));
    let flow = Flow {
        dir,
        wire: Arc::new(Wire {
            write: write.clone(),
            remote,
            sent: Mutex::new(Vec::new()),
            ends: Mutex::new(None),
            pushed: Mutex::new(None),
        }),
        write,
        github,
        machine: Arc::new(Machine::default()),
        delegate,
        model: Arc::new(Model {
            store: store.clone(),
            folder: Mutex::new(None),
            wrote: Mutex::new(0),
            before: Mutex::new(None),
            briefs: Mutex::default(),
        }),
        store,
        notices: FakeBuildNotices::new(),
        vault: SwitchFlag::in_memory("vault", "The vault is off.", true),
        recipes: Mutex::new(Recipes::new()),
        clock: FakeClock::at(1_000_000),
        runs: Mutex::new(0),
        base,
    };
    flow.boot();
    flow
}

impl Flow {
    fn run(&self) -> RecipeOutcome {
        let n = {
            let mut runs = self.runs.lock().unwrap();
            *runs += 1;
            *runs
        };
        let (instance, _) = templates::find("maintainer")
            .unwrap()
            .instances("proj", "org", &["builder".to_string()])
            .remove(0);
        let trigger = Trigger {
            id: "proj:builder:build_bug:building".into(),
            bot: "builder".into(),
            project: "proj".into(),
            kind: TriggerKind::Event {
                name: "item.state:building".into(),
            },
            recipe: "build_bug".into(),
            active_hours: None,
            overlap: Overlap::Skip,
            catch_up: CatchUp::Merge,
            budget_share: 50,
            on: true,
            since: 0,
        };
        let run = Run {
            id: format!("run-{n}"),
            item: Some(ITEM.into()),
            trigger: None,
            machine: "local".into(),
            tool: "claude".into(),
            model: "sonnet".into(),
            idem_key: build_run_key(ITEM, n),
            started: self.clock.now_ms(),
            ended: None,
            outcome: None,
        };
        self.store.start_run(&run).unwrap();
        if self
            .store
            .list_instances(Some("proj"), None)
            .unwrap()
            .is_empty()
        {
            self.store.upsert_instance(&instance).unwrap();
        }
        let ctx = RunCtx {
            run,
            trigger,
            instance,
            store: self.store.clone(),
            clock: self.clock.clone(),
            held: Arc::new(Mutex::new(vec![ITEM.to_string()])),
            bound: Bindings::default(),
        };
        let recipe = self.recipes.lock().unwrap().get("build_bug");
        let outcome = recipe.expect("registered").run(ctx, CancelToken::new());
        let ended = match outcome {
            RecipeOutcome::Pass => Outcome::Pass,
            RecipeOutcome::Failed => Outcome::Failed,
            _ => Outcome::Blocked,
        };
        self.store
            .end_run(&format!("run-{n}"), self.clock.now_ms(), ended)
            .unwrap();
        outcome
    }

    fn remote_branch(&self) -> Option<String> {
        branch_at(&self.wire.remote)
    }
}

#[test]
fn a_bug_item_goes_from_the_model_to_a_ready_draft_through_the_real_ports() {
    let f = build();
    assert_eq!(f.remote_branch(), None);
    assert_eq!(f.run(), RecipeOutcome::Pass);

    let item = f.store.get_item(ITEM).unwrap().unwrap();
    assert_eq!(item.state, State::WaitingForYou(Ask::Merge));
    assert_eq!(item.detail.as_deref(), Some("ready"));

    let build = f.store.build_state(ITEM).unwrap();
    let head = build.head_sha.clone().unwrap();
    assert_ne!(head, f.base);
    assert_eq!(build.branch.as_deref(), Some(BRANCH));
    assert_eq!(build.writer_runs, 1);
    assert!(build.pr.is_some());

    let checked: Vec<String> = f
        .machine
        .seen
        .lock()
        .unwrap()
        .iter()
        .map(|r| r.manifest.sha.clone())
        .collect();
    assert_eq!(checked.len(), 2);
    assert!(checked.iter().all(|sha| *sha == head));
    assert_eq!(f.remote_branch().as_deref(), Some(head.as_str()));

    let acts = f.write.acts();
    let pulls = f.write.pulls();
    assert_eq!(pulls.len(), 1, "{acts:?}");
    assert_eq!(pulls[0]["head"]["ref"], BRANCH, "{:?}", pulls[0]);
    assert_eq!(pulls[0]["draft"], false, "{:?}", pulls[0]);
    assert!(f
        .write
        .labels(build.pr.unwrap() as u64)
        .contains(&"notchling:ready".to_string()));
    assert_eq!(f.delegate.asked().len(), 1);
    let comments = f.write.comments();
    assert_eq!(comments.len(), 1);
    let text = comments[0]["body"].as_str().unwrap();
    assert_eq!(
        text.matches("<!-- notchling:status item=w-1 -->").count(),
        1
    );
    let ledger: Vec<String> = f
        .store
        .publishes(Query {
            organization: None,
            item: Some(ITEM),
            project: None,
            limit: 50,
            before: None,
        })
        .unwrap()
        .into_iter()
        .map(|r| format!("{}:{}", r.action, r.state))
        .collect();
    assert_eq!(
        ledger,
        [
            "push:done",
            "draft_pr:done",
            "ready:done",
            "label:done",
            "comment:done"
        ]
    );

    let after_acts = f.write.acts().len();
    let after_calls = f.write.calls().len();
    assert_eq!(f.run(), RecipeOutcome::Pass);
    assert_eq!(f.write.acts().len(), after_acts);
    assert_eq!(f.write.calls().len(), after_calls);
    assert_eq!(f.write.pulls().len(), 1);
    assert_eq!(f.machine.seen.lock().unwrap().len(), 2);
    assert_eq!(f.delegate.asked().len(), 1);
    assert_eq!(f.remote_branch().as_deref(), Some(head.as_str()));
}

#[path = "build_flow_rig_tests.rs"]
mod rig;
use rig::{branch_at, Ends, Wire};

#[path = "build_path_tests.rs"]
mod path;

#[path = "docs_path_tests.rs"]
mod docs_path;

#[path = "build_restart_tests.rs"]
mod restart;

#[path = "build_merged_tests.rs"]
mod merged;
