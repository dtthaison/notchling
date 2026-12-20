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
use notchling_engine::bots::build_state::{build_run_key, BuildState};
use notchling_engine::bots::proof::Repro;
use notchling_engine::bots::publish::Failure;
use notchling_engine::bots::publish_ledger::Query;
use notchling_engine::bots::review_state::ProjectRepo;
use notchling_engine::bots::templates;
use notchling_engine::bots::{
    Ask, CatchUp, Overlap, Run, State, Task, TaskStatus, Trigger, TriggerKind, WorkItem,
};
use notchling_engine::github::write::{AppClient, WriteTransport};
use notchling_engine::github::write_fake::{FakeWrite, FAKE_JWT};
use notchling_engine::github::{FakeGitHub, Repo};
use serde_json::json;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use zeroize::Zeroizing;

const ITEM: &str = "w-1";
const BRANCH: &str = "agent/7-fix-the-count";
const SPEC: &str = r#"{"goal":"Fix the count","kind":"bug","where":["crates/engine/"],"adds":[],"size":"S","protected":[]}"#;
const GREEN: &str = include_str!("../../../engine/tests/fixtures/github/check_runs_green.json");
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

struct Model {
    store: Arc<BotStore>,
    folder: Mutex<Option<std::path::PathBuf>>,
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
        let marker = text
            .split("notchling work task add w-1 \"")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .expect("the brief names the marker")
            .to_string();
        let folder = self.folder.lock().unwrap().clone().expect("opened");
        std::fs::write(
            folder.join("crates/engine/src/count.rs"),
            "pub fn count() -> u32 {\n    1\n}\n",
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
                id: "t1".into(),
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
}

fn step(name: &str, result: CheckResult) -> CheckStep {
    CheckStep {
        name: name.into(),
        result,
        ms: 1_000,
        log: format!("{name}.log"),
    }
}

impl Checks for Machine {
    fn check(&self, request: CheckRequest) -> Result<ChecksResult, BuildFailure> {
        let repro = request.manifest.kinds.contains(&CheckKind::ReproMain);
        let sha = request.manifest.sha.clone();
        self.seen.lock().unwrap().push(request);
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
    machine: Arc<Machine>,
    delegate: Arc<FakeDelegate>,
    recipes: Recipes,
    clock: Arc<FakeClock>,
    runs: Mutex<i64>,
    base: String,
}

fn serve_github(gh: &FakeGitHub) {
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
    t.ok("repos/owner/repo/commits/", GREEN, None);
}

fn build() -> Flow {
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
    serve_github(&github);
    let write = Arc::new(FakeWrite::new("owner/repo"));
    write.add_issue(7, "text", "reporter");
    let transport: Arc<dyn WriteTransport> = write.clone();
    let publish = RealPublish::new(
        store.clone(),
        AppClient::new(transport),
        Arc::new(FakeKeys),
        [
            SwitchFlag::in_memory("bots", "Bots are off.", true),
            SwitchFlag::in_memory("vault", "The vault is off.", true),
        ],
        root.join("publish"),
        Arc::new(|| 1_800_000_000_000),
    )
    .with_remote(format!("file://{}", remote.display()));
    std::fs::create_dir_all(root.join("publish")).unwrap();

    let machine = Arc::new(Machine::default());
    let delegate = Arc::new(FakeDelegate::default().with_picks(
        "review-final",
        &[("codex".into(), "gpt-x".into(), "high".into())],
    ));
    delegate.reply(Ok(MERGE.into()));
    let clock = FakeClock::at(1_000_000);
    let parts = parts(BuildEdges {
        store: store.clone(),
        outputs: Arc::new(OutputStore::new(&data)),
        github,
        publish: Arc::new(publish),
        checks: machine.clone(),
        commits: Arc::new(RealCommits {
            trees: trees.clone(),
            store: store.clone(),
        }),
        trees,
        session: Arc::new(Model {
            store: store.clone(),
            folder: Mutex::new(None),
        }),
        fences: Arc::new(FenceDir::new(&data)),
        delegate: delegate.clone(),
        limits: Arc::new(Usable),
        usage: Arc::new(NoUsage),
        notices: FakeBuildNotices::new(),
        clock: clock.clone(),
        hook_command: "hook".to_string(),
        clones: data.join("bots/clones"),
        timing: BuildTiming {
            ci_poll: std::time::Duration::from_millis(1),
            ci_limit: std::time::Duration::from_secs(5),
        },
    });
    Flow {
        dir,
        store,
        write,
        machine,
        delegate,
        recipes: with_builders(Recipes::new(), &parts),
        clock,
        runs: Mutex::new(0),
        base,
    }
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
        let ctx = RunCtx {
            run,
            trigger,
            instance,
            store: self.store.clone(),
            clock: self.clock.clone(),
            held: Arc::new(Mutex::new(vec![ITEM.to_string()])),
            bound: Bindings::default(),
        };
        self.recipes
            .get("build_bug")
            .expect("registered")
            .run(ctx, CancelToken::new())
    }

    fn remote_branch(&self) -> Option<String> {
        let remote = self.dir.path().join("remote.git");
        let out = Command::new("git")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .arg("--git-dir")
            .arg(remote)
            .args([
                "rev-parse",
                "--verify",
                "-q",
                &format!("refs/heads/{BRANCH}"),
            ])
            .output()
            .unwrap();
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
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
