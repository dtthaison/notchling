use super::ITEM_PREFIX;
use crate::acting_ops_tests::FakeRoom;
use crate::checks_asks::ChecksAsks;
use crate::checks_gate::GateLink;
use crate::checks_mistakes_build::{GitWorktrees, WORKTREES};
use crate::checks_ops::ChecksOps;
use crate::cited::Cited;
use crate::consent_ops::ConsentOps;
use crate::consent_testkit::{agent_caller, app_caller, consent};
use crate::git_testkit::{git, git_run};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use notchling_engine::consent::{CHECKS_APPROVE, CHECKS_SETUP};
use notchling_engine::delegate::build_target;
use notchling_engine::inbox::{Item, State};
use notchling_events::MemorySink;
use notchling_local_api::{ops, Caller, ClientKind, Tier};
use notchling_work::checks::ledger::{BuildState, Builder};
use notchling_work::checks::pids::Pids;
use notchling_work::checks::upgrades::{jobs, JobState, Row};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const FILE: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"ok","run":["/bin/echo","hi"]}]}},"env":{"pass":["PATH"]}}"#;

struct Rig {
    consent: Arc<ConsentOps>,
    checks: Arc<ChecksOps>,
    asks: Arc<ChecksAsks>,
    inbox: Arc<InboxOps>,
    main: PathBuf,
    trees: Vec<PathBuf>,
    _tmp: TempDir,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.consent.close();
    }
}

fn seen_by_the_test() -> Vec<u32> {
    let mut own = Pids::default().list();
    own.push(std::process::id());
    own
}

fn rig(tag: &str, committed: Option<&str>) -> Rig {
    let r = rig_without_programs(tag, committed);
    r.checks.link_programs(Pids::of(seen_by_the_test));
    r
}

fn rig_without_programs(tag: &str, committed: Option<&str>) -> Rig {
    let tmp = TempDir::new(&format!("checks-one-project-{tag}"));
    let main = tmp.path("app");
    std::fs::create_dir_all(&main).unwrap();
    git(&main, &["init", "-q", "-b", "main"]);
    tmp.write("app/go.mod", "module example.com/m\n\ngo 1.22\n");
    if let Some(file) = committed {
        std::fs::create_dir_all(main.join(".notchling")).unwrap();
        std::fs::write(main.join(".notchling/checks.json"), file).unwrap();
    }
    git(&main, &["add", "."]);
    git(&main, &["commit", "-q", "-m", "first"]);
    let trees = ["one", "two", "three"]
        .iter()
        .map(|name| {
            let at = tmp.path(&format!("lane-{name}"));
            git(
                &main,
                &["worktree", "add", "-q", "-b", name, at.to_str().unwrap()],
            );
            std::fs::canonicalize(at).unwrap()
        })
        .collect();
    let main = std::fs::canonicalize(&main).unwrap();
    let data = tmp.path("data");
    std::fs::create_dir_all(&data).unwrap();
    let room = Arc::new(FakeRoom::default());
    let inbox = InboxOps::new(tmp.path("inbox"), room.clone());
    let consent = consent(room, inbox.clone(), Arc::new(MemorySink::new()));
    let checks = ChecksOps::with_data(Arc::new(crate::acting_ops::now_ms), Some(&data), None);
    checks.link_inbox(inbox.clone());
    checks.offers.set_temp_roots(Vec::new());
    let asks = ChecksAsks::new(consent.clone(), checks.clone());
    Rig {
        consent,
        checks,
        asks,
        inbox,
        main,
        trees,
        _tmp: tmp,
    }
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

impl Rig {
    fn open_offers(&self) -> Vec<Item> {
        self.inbox
            .items()
            .into_iter()
            .filter(|i| i.id.starts_with(ITEM_PREFIX) && i.state == State::Open)
            .collect()
    }

    fn open_cards(&self) -> Vec<String> {
        self.consent
            .store()
            .open_rows()
            .unwrap_or_default()
            .into_iter()
            .filter(|r| r.kind == CHECKS_APPROVE || r.kind == CHECKS_SETUP)
            .filter(|r| r.state.open())
            .map(|r| r.change["project"].as_str().unwrap_or_default().to_string())
            .collect()
    }

    fn approved(&self) -> Vec<String> {
        let approvals = self.checks.sets.approvals_ref().expect("approvals");
        approvals.all().into_iter().map(|a| a.project).collect()
    }

    fn gated(&self) -> Vec<String> {
        let gate = self.checks.gate.settings.as_ref().expect("gate");
        gate.all()
            .into_iter()
            .filter(|(_, g)| g.on)
            .map(|(p, _)| p)
            .collect()
    }

    fn config(&self, folder: &Path) -> Value {
        self.checks
            .call(
                &app_caller(),
                ops::CHECKS_CONFIG_GET,
                &json!({"path": text(folder)}),
            )
            .expect("config")
    }

    fn set_up(&self, folder: &Path) {
        let path = text(folder);
        let hash = self.config(folder)["sets"][0]["hash"].clone();
        self.checks
            .call(
                &app_caller(),
                ops::CHECKS_CONFIG_APPROVE,
                &json!({"path": path, "set": "fast", "hash": hash}),
            )
            .expect("approve");
        self.checks
            .call(
                &app_caller(),
                ops::CHECKS_GATE_SET,
                &json!({"path": path, "on": true}),
            )
            .expect("gate on");
    }

    fn answer(&self) -> Value {
        let row = self
            .consent
            .store()
            .open_rows()
            .unwrap_or_default()
            .remove(0);
        let mut args = row.change["apply"]["args"].clone();
        args["consentId"] = json!(row.id);
        let checks = self.checks.clone();
        Cited::apply(
            &*self.asks,
            &app_caller(),
            ops::CHECKS_CONFIG_APPROVE,
            &args,
            &move |given| checks.call(&app_caller(), ops::CHECKS_CONFIG_APPROVE, given),
        )
        .expect("applied")
    }

    fn checkout(&self, branch: &str) -> PathBuf {
        let data = self.checks.upgrades.data_dir.as_ref().expect("data");
        let folder = data.join(WORKTREES).join(branch);
        std::fs::create_dir_all(folder.parent().unwrap()).unwrap();
        git(
            &self.main,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                branch,
                folder.to_str().unwrap(),
            ],
        );
        let launcher = self.checks.mistakes.launcher.as_ref().expect("launcher");
        let _ = launcher.worktrees.set(Arc::new(GitWorktrees));
        folder
    }

    fn record(&self, project: &Path, at: usize, state: JobState, folder: &Path) -> Row {
        let job = &jobs()[at];
        let branch = folder.file_name().unwrap().to_str().unwrap().to_string();
        let store = self.checks.upgrades.jobs.as_ref().expect("jobs");
        store
            .put(&text(project), job, |row| {
                row.state = state;
                row.builder = Some(Builder {
                    tool: "tool".to_string(),
                    branch,
                    folder: text(folder),
                    started_ms: 1,
                    state: BuildState::Failed,
                    model: None,
                    code: Some(0),
                    error: None,
                    head: None,
                    pull: None,
                });
                Ok(())
            })
            .expect("record")
    }

    fn recorded(&self) -> Vec<(String, String)> {
        let store = self.checks.upgrades.jobs.as_ref().expect("jobs");
        let mut rows: Vec<(String, String)> = store
            .rows(None)
            .into_iter()
            .map(|r| (r.job, r.project))
            .collect();
        rows.sort();
        rows
    }

    fn has_branch(&self, branch: &str) -> bool {
        let full = format!("refs/heads/{branch}");
        git_run(&self.main, &["show-ref", "--verify", "--quiet", &full])
            .status
            .success()
    }

    fn as_its_own_folder(&self, tree: &Path, act: impl FnOnce()) {
        let (link, aside) = (tree.join(".git"), tree.join("git-link"));
        std::fs::rename(&link, &aside).unwrap();
        act();
        std::fs::rename(&aside, &link).unwrap();
    }
}

#[test]
fn a_project_with_three_worktrees_is_offered_once() {
    for (tag, committed) in [("draft", None), ("committed", Some(FILE))] {
        let r = rig(tag, committed);
        let mut folders = r.trees.clone();
        folders.push(r.main.clone());
        assert_eq!(r.asks.offer_tick(&folders).len(), 1, "{tag}");
        assert!(r.asks.offer_tick(&folders).is_empty(), "{tag}");
        let offers = r.open_offers();
        assert_eq!(offers.len(), 1, "{tag}");
        assert!(offers[0].title.contains("app"), "{}", offers[0].title);
        assert!(
            offers[0].detail.contains(&text(&r.main)),
            "{}",
            offers[0].detail
        );
        let book = r.checks.offers.book();
        assert_eq!(book.offered.keys().collect::<Vec<_>>(), [&text(&r.main)]);
    }
}

#[test]
fn an_open_offer_and_card_of_a_worktree_are_withdrawn() {
    let r = rig("withdrawn", Some(FILE));
    let tree = r.trees[0].clone();
    r.as_its_own_folder(&tree, || {
        assert_eq!(r.asks.offer_tick(std::slice::from_ref(&tree)).len(), 1);
        r.asks.offer_set_up(&tree).expect("setup card");
    });
    let stale = r.open_offers()[0].id.clone();
    assert_eq!(r.open_cards(), [text(&tree)]);
    r.asks.offer_tick(&[]);
    assert!(r.open_offers().iter().all(|i| i.id != stale));
    assert!(r.open_cards().is_empty(), "{:?}", r.open_cards());
    let book = r.checks.offers.book();
    assert!(!book.offered.contains_key(&text(&tree)), "{book:?}");
}

#[test]
fn what_was_allowed_for_a_worktree_moves_to_a_project_with_nothing() {
    let r = rig("folded", Some(FILE));
    let tree = r.trees[0].clone();
    r.as_its_own_folder(&tree, || r.set_up(&tree));
    assert_eq!(r.gated(), [text(&tree)]);
    r.asks.offer_tick(&[]);
    assert_eq!(r.approved(), [text(&r.main)]);
    assert_eq!(r.gated(), [text(&r.main)]);
    assert!(r.asks.offer_tick(&r.trees).is_empty());
}

#[test]
fn what_a_project_decided_itself_wins_over_its_worktree() {
    let r = rig("project-wins", Some(FILE));
    let tree = r.trees[0].clone();
    r.set_up(&r.main);
    r.checks
        .call(
            &app_caller(),
            ops::CHECKS_GATE_SET,
            &json!({"path": text(&r.main), "on": false}),
        )
        .expect("off");
    r.as_its_own_folder(&tree, || r.set_up(&tree));
    r.asks.offer_tick(&[]);
    assert_eq!(r.approved(), [text(&r.main)]);
    assert!(r.gated().is_empty(), "{:?}", r.gated());
}

#[test]
fn a_change_made_from_a_worktree_lands_on_the_project() {
    let r = rig("lands", Some(FILE));
    let tree = r.trees[0].clone();
    r.set_up(&tree);
    assert_eq!(r.approved(), [text(&r.main)]);
    assert_eq!(r.gated(), [text(&r.main)]);
    let config = r.config(&r.trees[1]);
    assert_eq!(config["project"], json!(text(&r.main)));
    assert_eq!(config["sets"][0]["state"], "approved", "{config}");
    r.checks
        .call(
            &agent_caller(),
            ops::CHECKS_SCAN,
            &json!({"path": text(&r.trees[2])}),
        )
        .expect("scan");
    let listed = r
        .checks
        .call(&agent_caller(), ops::CHECKS_SCORECARD, &json!({}))
        .expect("cards");
    let projects: Vec<&str> = listed["scorecards"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["project"].as_str())
        .collect();
    assert_eq!(projects, [text(&r.main)]);
    let status = r
        .checks
        .call(
            &agent_caller(),
            ops::CHECKS_GATE_STATUS,
            &json!({"path": text(&tree)}),
        )
        .expect("status");
    assert_eq!(status["projects"][0]["project"], json!(text(&r.main)));
    assert_eq!(status["projects"][0]["on"], true, "{status}");
}

#[test]
fn an_approval_asked_from_a_worktree_is_for_the_project_and_what_the_worktree_has() {
    let r = rig("asked", Some(FILE));
    let tree = r.trees[0].clone();
    let changed = FILE.replace("\"hi\"", "\"bye\"");
    std::fs::write(tree.join(".notchling/checks.json"), changed).unwrap();
    let asked = r
        .asks
        .call(
            &agent_caller(),
            ops::CHECKS_APPROVAL_REQUEST,
            &json!({"path": text(&tree), "set": "fast"}),
        )
        .expect("asked");
    assert_eq!(r.open_cards(), [text(&r.main)], "{asked}");
    r.answer();
    assert_eq!(r.approved(), [text(&r.main)]);
    assert_eq!(r.config(&tree)["sets"][0]["state"], "approved");
    assert_eq!(r.config(&r.main)["sets"][0]["state"], "changed");
    r.set_up(&r.main);
    assert_eq!(r.config(&r.main)["sets"][0]["state"], "approved");
    assert_eq!(r.config(&tree)["sets"][0]["state"], "approved");
}

#[test]
fn records_of_a_worktree_keep_what_ended_with_a_result_or_holds_work() {
    let r = rig("records", Some(FILE));
    let (kept, gone) = (r.trees[0].clone(), r.trees[1].clone());
    let done = r.checkout("done");
    git(&done, &["commit", "-q", "--allow-empty", "-m", "work"]);
    let empty = r.checkout("empty");
    let changed = r.checkout("changed");
    std::fs::write(changed.join("new.txt"), "x").unwrap();
    let after = r.checkout("after");
    r.record(&kept, 0, JobState::Filled, &done);
    r.record(&kept, 1, JobState::Unfilled, &empty);
    r.record(&kept, 2, JobState::Failed, &changed);
    r.record(&gone, 3, JobState::Landed, &after);
    std::fs::remove_dir_all(&gone).unwrap();
    r.asks.offer_tick(&[]);
    let mut expected = vec![
        (jobs()[0].id.clone(), text(&r.main)),
        (jobs()[2].id.clone(), text(&r.main)),
        (jobs()[3].id.clone(), text(&r.main)),
    ];
    expected.sort();
    assert_eq!(r.recorded(), expected);
    assert!(done.is_dir() && changed.is_dir() && after.is_dir());
    assert!(!empty.exists());
    assert!(!r.has_branch("empty"));
    assert!(r.has_branch("done") && r.has_branch("changed"));
}

#[test]
fn an_upgrade_that_ended_empty_takes_its_checkout_and_build_folder_along() {
    let r = rig("leftover", None);
    std::fs::write(r.main.join("Cargo.toml"), "[workspace]\n").unwrap();
    git(&r.main, &["add", "."]);
    git(&r.main, &["commit", "-q", "-m", "cargo"]);
    let shared = r.main.parent().unwrap().join("shared-build");
    std::fs::create_dir_all(&shared).unwrap();
    r.checks.upgrades.build_root.set(shared.clone()).unwrap();
    let built = |folder: &Path| {
        let dir = build_target::dir_in(&shared, folder).expect("cargo");
        std::fs::create_dir_all(&dir).unwrap();
        dir
    };
    for (at, state, commit, stays) in [
        (0, JobState::Unfilled, false, false),
        (1, JobState::Failed, false, false),
        (2, JobState::Unfilled, true, true),
        (3, JobState::Filled, false, true),
    ] {
        let folder = r.checkout(&format!("job-{at}"));
        if commit {
            git(&folder, &["commit", "-q", "--allow-empty", "-m", "work"]);
        }
        let dir = built(&folder);
        let row = r.record(&r.main, at, state, &folder);
        r.checks
            .drop_leftover(&row, std::slice::from_ref(&row), &[]);
        assert_eq!(folder.is_dir(), stays, "{at}");
        assert_eq!(dir.is_dir(), stays, "{at}");
    }
}

#[test]
fn a_folder_outside_notchlings_own_is_never_removed() {
    let r = rig("not-ours", None);
    r.checkout("warm-up");
    let tree = r.trees[0].clone();
    let row = r.record(&r.main, 0, JobState::Unfilled, &tree);
    r.checks
        .drop_leftover(&row, std::slice::from_ref(&row), &[]);
    assert!(tree.is_dir());
}

#[test]
fn the_gate_in_a_worktree_uses_the_projects_settings_and_runs_there() {
    let file = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"here","run":["/bin/ls","only-here"]}]}},"env":{"pass":["PATH"]}}"#;
    let r = rig("gate", Some(file));
    let tree = r.trees[0].clone();
    std::fs::write(tree.join("only-here"), "x").unwrap();
    r.set_up(&r.main);
    r.checks.link_gate(GateLink {
        acting: Arc::new(|| true),
        peer: Arc::new(|_, _| true),
    });
    let seen = Arc::new(std::sync::Mutex::new(Vec::<PathBuf>::new()));
    let log = seen.clone();
    r.checks.link_tree(Arc::new(move |root: &Path| {
        log.lock().unwrap().push(root.to_path_buf());
        None
    }));
    let hook = Caller {
        tier: Tier::Agent,
        client: ClientKind::Hook,
        peer: None,
        pid: Some(4242),
    };
    let event = json!({"hook_event_name": "Stop", "session_id": "s1", "cwd": text(&tree)});
    let reply = r
        .checks
        .call(
            &hook,
            ops::CHECKS_GATE_REQUEST,
            &json!({"event": event, "waitMs": 30_000}),
        )
        .expect("gate");
    assert_eq!(seen.lock().unwrap().as_slice(), std::slice::from_ref(&tree));
    assert_eq!(reply["gate"]["verdict"], "pass", "{reply}");
    assert!(reply["gate"]["why"].as_str() != Some("off"), "{reply}");
}

#[test]
fn a_worktree_with_other_checks_runs_nothing_until_they_are_approved() {
    let r = rig("other-checks", Some(FILE));
    let tree = r.trees[0].clone();
    r.set_up(&r.main);
    let other = FILE.replace("hi", "bye");
    std::fs::write(tree.join(".notchling/checks.json"), other).unwrap();
    let run = r.checks.call(
        &app_caller(),
        ops::CHECKS_RUN,
        &json!({"path": text(&tree)}),
    );
    let refused = run.expect_err("not approved");
    let reason = refused.data.map(|d| d["reason"].clone());
    assert_eq!(reason, Some(json!("hash_changed")));
    assert!(
        refused
            .message
            .contains("checks request-approval --set fast"),
        "{}",
        refused.message
    );
    r.checks
        .call(
            &app_caller(),
            ops::CHECKS_GATE_SET,
            &json!({"path": text(&tree), "on": false}),
        )
        .expect("gate off");
    assert!(r.gated().is_empty(), "{:?}", r.gated());
}

#[path = "one_project_lanes_tests.rs"]
mod one_project_lanes_tests;
