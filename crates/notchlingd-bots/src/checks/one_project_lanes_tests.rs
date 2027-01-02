use super::*;
use crate::checks_upgrades::card_id;
use crate::checks_upgrades::pull::{pull_card, pull_card_id};
use notchling_work::checks::approvals::Approval;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const CARGO: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"test","run":["cargo","test"]}]}},"env":{"pass":["PATH"]}}"#;

fn saying(word: &str) -> String {
    FILE.replace("\"hi\"", &format!("\"{word}\""))
}

fn write_checks(folder: &Path, file: &str) {
    std::fs::create_dir_all(folder.join(".notchling")).unwrap();
    std::fs::write(folder.join(".notchling/checks.json"), file).unwrap();
}

fn committed(folder: &Path) {
    let name = text(folder);
    git(folder, &["commit", "-q", "--allow-empty", "-m", &name]);
}

fn reason(error: &notchling_local_api::ApiError) -> String {
    let data = error.data.as_ref();
    data.and_then(|d| d["reason"].as_str())
        .unwrap_or_default()
        .to_string()
}

fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(Instant::now() < until, "{what}");
        std::thread::park_timeout(Duration::from_millis(10));
    }
}

impl Rig {
    fn state(&self, folder: &Path) -> String {
        let config = self.config(folder);
        config["sets"][0]["state"].as_str().unwrap().to_string()
    }

    fn approve(&self, folder: &Path) {
        let hash = self.config(folder)["sets"][0]["hash"].clone();
        let args = json!({"path": text(folder), "set": "fast", "hash": hash});
        self.checks
            .call(&app_caller(), ops::CHECKS_CONFIG_APPROVE, &args)
            .expect("approve");
    }

    fn upgrades(&self) -> Vec<Value> {
        let listed = self
            .checks
            .call(&agent_caller(), ops::CHECKS_UPGRADES_LIST, &json!({}))
            .expect("list");
        listed["runs"].as_array().unwrap().clone()
    }

    fn open_item(&self, id: &str) -> bool {
        let item = self.inbox.own_item(id);
        item.is_some_and(|item| item.state == State::Open)
    }

    fn offer_pull(&self, project: &Path, at: usize, branch: &str) -> String {
        let card = pull_card(&jobs()[at], &text(project), branch, 1, now());
        self.inbox.raise(card, None);
        pull_card_id(&text(project), &jobs()[at].id)
    }

    fn stop(&self, folder: &Path) -> Value {
        let hook = Caller {
            tier: Tier::Agent,
            client: ClientKind::Hook,
            peer: None,
            pid: Some(4242),
        };
        let event = json!({"hook_event_name": "Stop", "session_id": "s1", "cwd": text(folder)});
        let args = json!({"event": event, "waitMs": 100});
        let reply = self.checks.call(&hook, ops::CHECKS_GATE_REQUEST, &args);
        reply.expect("gate")["gate"].clone()
    }

    fn gate_status(&self, folder: &Path) -> Value {
        let args = json!({"path": text(folder)});
        self.checks
            .call(&agent_caller(), ops::CHECKS_GATE_STATUS, &args)
            .expect("status")
    }

    fn ask_setup(&self, folder: &Path, more: Value) -> notchling_local_api::ApiError {
        let mut args = json!({"path": text(folder), "consent": {"reason": "set up"}});
        args.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        self.asks
            .call(&agent_caller(), ops::CHECKS_SETUP_REQUEST, &args)
            .expect_err("nothing to set up from here")
    }
}

fn now() -> i64 {
    crate::acting_ops::now_ms()
}

#[test]
fn main_and_two_worktrees_with_different_checks_are_all_approved_and_all_run() {
    let r = rig("three-files", Some(FILE));
    let places = [r.main.clone(), r.trees[0].clone(), r.trees[1].clone()];
    for (folder, word) in places.iter().zip(["hi", "bye", "hey"]) {
        write_checks(folder, &saying(word));
    }
    for folder in &places {
        r.approve(folder);
    }
    r.checks.sets.sandbox.store(true, Ordering::SeqCst);
    for folder in &places {
        assert_eq!(r.state(folder), "approved", "{folder:?}");
        let run = r.checks.call(
            &app_caller(),
            ops::CHECKS_RUN,
            &json!({"path": text(folder)}),
        );
        let run = run.expect("it runs");
        assert_eq!(run["run"]["hash"], r.config(folder)["sets"][0]["hash"]);
    }
    write_checks(&r.trees[2], &saying("never seen"));
    assert_eq!(r.state(&r.trees[2]), "changed");
    write_checks(&r.main, &saying("never seen"));
    assert_eq!(r.state(&r.main), "changed");
}

#[test]
fn what_was_allowed_for_each_worktree_moves_to_the_project() {
    let r = rig("each-moves", Some(FILE));
    let (one, two) = (r.trees[0].clone(), r.trees[1].clone());
    write_checks(&one, &saying("one"));
    write_checks(&two, &saying("two"));
    r.as_its_own_folder(&one, || r.set_up(&one));
    r.as_its_own_folder(&two, || r.set_up(&two));
    write_checks(&r.trees[2], &saying("three"));
    let three = r.config(&r.trees[2])["sets"][0]["hash"].clone();
    let copied = Approval {
        project: text(&r.trees[2]),
        set: "fast".to_string(),
        hash: three.as_str().unwrap().to_string(),
        by: "mac".to_string(),
        at: "2026-12-10T00:00:00Z".to_string(),
        from: Some(text(&r.main)),
    };
    let approvals = r.checks.sets.approvals_ref().unwrap();
    approvals.put(copied).unwrap();
    r.asks.offer_tick(&[]);
    assert!(r.approved().iter().all(|p| *p == text(&r.main)));
    for tree in &r.trees {
        assert_eq!(r.state(tree), "approved", "{tree:?}");
    }
    assert_eq!(r.state(&r.main), "changed");
}

#[test]
fn a_worktree_in_the_cargo_line_is_queued_and_only_it_says_for_whom() {
    let r = rig("cargo-line", Some(CARGO));
    let tree = r.trees[0].clone();
    r.set_up(&r.main);
    r.checks.sets.sandbox.store(true, Ordering::SeqCst);
    r.checks.link_cargo_limit(Arc::new(|| 1));
    r.checks.link_gate(GateLink {
        acting: Arc::new(|| true),
        peer: Arc::new(|_, _| true),
    });
    let holder = r
        .checks
        .gate
        .lane
        .acquire("other", "other-tree", &|| 1, &|| true)
        .unwrap();
    for _ in 0..3 {
        let gate = r.stop(&tree);
        assert_eq!(gate["why"], "queued", "{gate}");
        assert_eq!(gate["waitingFor"], "other-tree", "{gate}");
    }
    let here = r.gate_status(&tree);
    assert_eq!(here["projects"][0]["waitingFor"], "other-tree", "{here}");
    assert_eq!(here["cards"], json!([]), "{here}");
    for elsewhere in [&r.main, &r.trees[1]] {
        let status = r.gate_status(elsewhere);
        assert!(status["projects"][0]["waitingFor"].is_null(), "{status}");
    }
    std::fs::remove_dir_all(&tree).unwrap();
    wait_for("the run left the line", || {
        let queue = r
            .checks
            .call(&agent_caller(), ops::CHECKS_QUEUE, &json!({}))
            .unwrap();
        queue["waiting"] == json!([])
    });
    drop(holder);
}

#[test]
fn the_same_upgrade_done_in_two_worktrees_is_kept_once_and_names_the_other_branch() {
    let r = rig("done-twice", Some(FILE));
    let (first, second) = (r.checkout("first"), r.checkout("second"));
    committed(&first);
    committed(&second);
    r.record(&r.trees[0], 0, JobState::Filled, &first);
    r.record(&r.trees[1], 0, JobState::Filled, &second);
    let cards = [
        r.offer_pull(&r.trees[0], 0, "first"),
        r.offer_pull(&r.trees[1], 0, "second"),
    ];
    r.asks.offer_tick(&[]);
    assert_eq!(r.recorded(), [(jobs()[0].id.clone(), text(&r.main))]);
    assert!(cards.iter().all(|card| !r.open_item(card)));
    let shown = &r.upgrades()[0];
    assert_eq!(shown["builder"]["branch"], "first", "{shown}");
    let note = shown["error"].as_str().unwrap_or_default();
    assert!(note.contains(&format!("second in {}", text(&second))));
    for (folder, branch) in [(&first, "first"), (&second, "second")] {
        assert!(folder.is_dir() && r.has_branch(branch), "{branch}");
    }
}

#[test]
fn a_finished_upgrade_takes_the_place_of_one_that_was_asked_or_failed() {
    let r = rig("takes-place", Some(FILE));
    let (done, other, tried) = (r.checkout("done"), r.checkout("other"), r.checkout("tried"));
    for folder in [&done, &other, &tried] {
        committed(folder);
    }
    let none = r.main.parent().unwrap().join("none");
    r.record(&r.main, 0, JobState::Asked, &none);
    r.record(&r.main, 1, JobState::Failed, &tried);
    r.record(&r.trees[0], 0, JobState::Filled, &done);
    r.record(&r.trees[0], 1, JobState::Filled, &other);
    let asked = card_id(&text(&r.main), &jobs()[0].id);
    let card = crate::checks_upgrades::card_item(&jobs()[0], &text(&r.main), now());
    r.inbox.raise(card, None);
    assert!(r.open_item(&asked));
    r.asks.offer_tick(&[]);
    assert!(!r.open_item(&asked));
    let shown = r.upgrades();
    let of = |at: usize| shown.iter().find(|u| u["job"] == jobs()[at].id.as_str());
    assert_eq!(shown.len(), 2, "{shown:?}");
    assert_eq!(of(0).unwrap()["builder"]["branch"], "done");
    assert!(of(0).unwrap()["error"].is_null(), "{shown:?}");
    assert_eq!(of(1).unwrap()["builder"]["branch"], "other");
    let note = of(1).unwrap()["error"].as_str().unwrap_or_default();
    assert!(note.contains("tried"), "{note}");
    assert!(shown.iter().all(|u| u["project"] == text(&r.main).as_str()));
    assert!(tried.is_dir() && r.has_branch("tried"));
}

#[test]
fn a_finished_upgrade_keeps_its_card_while_the_project_still_builds_the_same() {
    let r = rig("still-builds", Some(FILE));
    let (done, runs) = (r.checkout("done"), r.checkout("runs"));
    committed(&done);
    r.record(&r.main, 0, JobState::Running, &runs);
    r.record(&r.trees[0], 0, JobState::Filled, &done);
    let card = r.offer_pull(&r.trees[0], 0, "done");
    r.asks.offer_tick(&[]);
    assert!(r.open_item(&card));
    assert_eq!(r.recorded().len(), 2);
    r.record(&r.main, 0, JobState::Unfilled, &runs);
    r.asks.offer_tick(&[]);
    assert!(!r.open_item(&card));
    assert_eq!(r.recorded(), [(jobs()[0].id.clone(), text(&r.main))]);
    assert_eq!(r.upgrades()[0]["builder"]["branch"], "done");
}

#[test]
fn a_finished_upgrade_waits_while_a_pull_request_or_the_same_job_starts() {
    let r = rig("under-way", Some(FILE));
    let done = r.checkout("done");
    committed(&done);
    r.record(&r.trees[0], 0, JobState::Filled, &done);
    let card = r.offer_pull(&r.trees[0], 0, "done");
    let starts = card_id(&text(&r.main), &jobs()[0].id);
    for held in [text(&r.trees[0]), text(&r.main), starts] {
        r.checks.opening().push(held.clone());
        r.asks.offer_tick(&[]);
        assert!(r.open_item(&card), "{held}");
        assert_eq!(r.recorded()[0].1, text(&r.trees[0]), "{held}");
        r.checks.opening().clear();
    }
    r.asks.offer_tick(&[]);
    assert!(!r.open_item(&card));
    assert_eq!(r.recorded(), [(jobs()[0].id.clone(), text(&r.main))]);
}

#[test]
fn an_upgrade_that_failed_with_work_moves_and_still_names_it() {
    let r = rig("failed-with-work", Some(FILE));
    let (alone, beside, kept) = (
        r.checkout("alone"),
        r.checkout("beside"),
        r.checkout("kept"),
    );
    std::fs::write(alone.join("new.txt"), "x").unwrap();
    committed(&beside);
    committed(&kept);
    r.record(&r.trees[0], 0, JobState::Failed, &alone);
    r.record(&r.trees[0], 1, JobState::Unfilled, &beside);
    r.record(&r.main, 1, JobState::Filled, &kept);
    r.asks.offer_tick(&[]);
    let shown = r.upgrades();
    assert_eq!(shown.len(), 2, "{shown:?}");
    assert!(shown.iter().all(|u| u["project"] == text(&r.main).as_str()));
    let all = Value::from(shown).to_string();
    for folder in [&alone, &beside, &kept] {
        assert!(folder.is_dir() && all.contains(&text(folder)), "{folder:?}");
    }
}

#[test]
fn setup_from_a_worktree_whose_branch_alone_has_the_file_writes_nothing() {
    let r = rig("branch-alone", None);
    let tree = r.trees[0].clone();
    write_checks(&tree, FILE);
    for more in [json!({}), json!({"file": FILE}), json!({"parts": []})] {
        let refused = r.ask_setup(&tree, more);
        assert_eq!(reason(&refused), "worktree_own_file", "{refused:?}");
        let words = &refused.message;
        assert!(words.contains("notchling checks request-approval"));
        for left in ["each other set", "notchling checks gate on"] {
            assert!(words.contains(left), "{words}");
        }
    }
    let refused = r
        .asks
        .call(
            &app_caller(),
            ops::CHECKS_SETUP_REQUEST,
            &json!({"path": text(&tree), "ask": true}),
        )
        .expect_err("nothing to set up from here");
    assert_eq!(reason(&refused), "worktree_own_file", "{refused:?}");
    assert!(!r.main.join(".notchling").exists());
    assert!(r.open_cards().is_empty(), "{:?}", r.open_cards());
    r.asks
        .call(
            &agent_caller(),
            ops::CHECKS_APPROVAL_REQUEST,
            &json!({"path": text(&tree), "set": "fast"}),
        )
        .expect("the way it names works");
    assert_eq!(r.open_cards(), [text(&r.main)]);
    r.answer();
    assert_eq!(r.state(&tree), "approved");
}

#[test]
fn an_empty_checkout_with_a_program_or_a_session_in_it_stays() {
    let r = rig("in-use", Some(FILE));
    let (program, session) = (r.checkout("program"), r.checkout("session"));
    r.record(&r.trees[0], 0, JobState::Unfilled, &program);
    r.record(&r.trees[0], 1, JobState::Unfilled, &session);
    let mut open = std::process::Command::new("cat")
        .current_dir(&program)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    r.asks.offer_tick(&[session.join("src"), session.clone()]);
    assert!(program.is_dir() && session.is_dir());
    let shown = Value::from(r.upgrades()).to_string();
    assert!(shown.contains(&text(&program)) && shown.contains(&text(&session)));
    let store = r.checks.upgrades.jobs.as_ref().unwrap();
    let row = store.get(&text(&r.main), &jobs()[0].id).expect("moved");
    r.checks
        .drop_leftover(&row, std::slice::from_ref(&row), &[]);
    assert!(program.is_dir());
    drop(open.stdin.take());
    open.wait().unwrap();
    r.checks
        .drop_leftover(&row, std::slice::from_ref(&row), &[]);
    assert!(!program.exists() && !r.has_branch("program"));
}

struct Watching {
    store: PathBuf,
    build: PathBuf,
    seen: std::sync::Mutex<Vec<(bool, bool)>>,
}

impl crate::checks_mistakes_build::Worktrees for Watching {
    fn add(
        &self,
        _: &Path,
        _: &str,
        _: &Path,
        _: &str,
    ) -> Result<(), crate::checks_mistakes_build::AddError> {
        Ok(())
    }

    fn head(&self, _: &Path) -> Option<String> {
        None
    }

    fn holds_work(&self, _: &Path, _: &str, _: &Path) -> bool {
        false
    }

    fn remove(&self, _: &Path, branch: &str, folder: &Path) -> Result<(), String> {
        let recorded = std::fs::read_to_string(&self.store).unwrap_or_default();
        let seen = (recorded.contains(branch), self.build.exists());
        self.seen.lock().unwrap().push(seen);
        std::fs::remove_dir_all(folder).map_err(|e| e.to_string())
    }
}

#[test]
fn a_leftover_goes_before_its_record_so_a_stop_in_between_leaves_nothing() {
    let r = rig("record-last", None);
    let data = r.checks.upgrades.data_dir.clone().unwrap();
    let folder = data.join(WORKTREES).join("leftover");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("Cargo.toml"), "[workspace]\n").unwrap();
    let shared = r.main.parent().unwrap().join("shared-build");
    std::fs::create_dir_all(&shared).unwrap();
    r.checks.upgrades.build_root.set(shared.clone()).unwrap();
    let build = build_target::dir_in(&shared, &folder).expect("cargo");
    std::fs::create_dir_all(&build).unwrap();
    let trees = Arc::new(Watching {
        store: data.join(notchling_work::checks::upgrades::FILE),
        build: build.clone(),
        seen: std::sync::Mutex::default(),
    });
    let launcher = r.checks.mistakes.launcher.as_ref().unwrap();
    assert!(launcher.worktrees.set(trees.clone()).is_ok());
    r.record(&r.trees[0], 0, JobState::Unfilled, &folder);
    r.asks.offer_tick(&[]);
    assert_eq!(trees.seen.lock().unwrap().as_slice(), [(true, false)]);
    assert!(!folder.exists() && !build.exists());
    assert!(r.recorded().is_empty(), "{:?}", r.recorded());
}

#[test]
fn a_path_that_only_starts_in_notchlings_folder_is_never_removed() {
    let r = rig("dots", None);
    r.checkout("warm-up");
    let data = r.checks.upgrades.data_dir.clone().unwrap();
    let outside = data.join(WORKTREES).join("../../../lane-one");
    assert!(outside.is_dir());
    let mut row = r.record(&r.main, 0, JobState::Unfilled, &outside);
    row.builder.as_mut().unwrap().branch = "one".to_string();
    r.checks
        .drop_leftover(&row, std::slice::from_ref(&row), &[]);
    assert!(r.trees[0].is_dir() && r.has_branch("one"));
}

#[test]
fn a_package_only_a_worktree_has_shares_nothing_with_the_project() {
    let r = rig("new-package", Some(FILE));
    let package = r.trees[0].join("added");
    write_checks(&package, &saying("added"));
    r.set_up(&package);
    assert_eq!(r.approved(), [text(&package)]);
    assert_eq!(r.gated(), [text(&package)]);
    assert_eq!(r.state(&r.main), "not_approved");
    std::fs::create_dir_all(r.main.join("added")).unwrap();
    r.asks.offer_tick(&[]);
    assert_eq!(r.approved(), [text(&r.main.join("added"))]);
    assert_eq!(r.gated(), [text(&r.main.join("added"))]);
    assert_eq!(r.state(&package), "approved");
}

#[path = "one_project_last_tests.rs"]
mod one_project_last_tests;
