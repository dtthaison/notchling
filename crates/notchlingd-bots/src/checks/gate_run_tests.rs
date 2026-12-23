use super::*;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Instant;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nl-gate-run-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn every_waiter_on_one_run_gets_its_result() {
    let done: Done = Arc::new((Mutex::new(None), Condvar::new(), AtomicBool::new(false)));
    let waiters: Vec<_> = (0..2)
        .map(|_| {
            let done = done.clone();
            std::thread::spawn(move || {
                let started = Instant::now();
                let got = wait_on(&done, Duration::from_secs(10));
                (got, started.elapsed())
            })
        })
        .collect();
    std::thread::sleep(Duration::from_millis(100));
    {
        let (slot, signal, _) = &*done;
        *lock(slot) = Some(Ok(json!({"run": 1})));
        signal.notify_all();
    }
    for waiter in waiters {
        let (got, took) = waiter.join().unwrap();
        assert_eq!(got, Some(Ok(json!({"run": 1}))));
        assert!(took < Duration::from_secs(5));
    }
}

fn git_in(dir: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", dir.join("no-config"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[test]
fn editing_a_file_in_an_untracked_folder_changes_the_tree() {
    let dir = temp("untracked");
    if !git_in(&dir, &["init", "-q"]) {
        return;
    }
    let folder = dir.join("new");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("a.rs"), "one").unwrap();
    let before = git_tree(&dir).unwrap();
    std::fs::write(folder.join("a.rs"), "one and two").unwrap();
    let after = git_tree(&dir).unwrap();
    assert_ne!(before, after);
    let _ = std::fs::remove_dir_all(&dir);
}

fn warm_run(result: Option<Result<Value, ApiError>>) -> Running {
    Running {
        tree: Some("t1".into()),
        done: Arc::new((Mutex::new(result), Condvar::new(), AtomicBool::new(false))),
        warm: true,
        cancel: Arc::new(AtomicBool::new(false)),
    }
}

fn with_warm(result: Option<Result<Value, ApiError>>) -> Arc<ChecksOps> {
    let checks = ChecksOps::new(Arc::new(|| 0));
    lock(&checks.gate.runs.by_project).insert("project".into(), warm_run(result));
    checks
}

#[test]
fn a_joined_run_survives_a_new_edit_and_delivers_its_failure() {
    let checks = with_warm(None);
    let done = lock(&checks.gate.runs.by_project)["project"].done.clone();
    let joined = checks.gate_run("project", Some("t1".into()), Duration::ZERO, None);
    assert!(matches!(joined, Waited::Running));
    assert!(!checks.cancel_warm("project", Some("t1"), Duration::ZERO));
    let failure = json!({"run": {"result": {"verdict": "fail"}}});
    *lock(&done.0) = Some(Ok(failure.clone()));
    assert!(matches!(
        checks.finished_run("project", Some("t1")),
        Some(Waited::Done(Ok(reply), _)) if reply == failure
    ));
}

#[test]
fn a_newer_tree_cannot_borrow_the_result_claimed_by_an_earlier_stop() {
    let checks = with_warm(None);
    let run = lock(&checks.gate.runs.by_project);
    let done = run["project"].done.clone();
    let cancel = run["project"].cancel.clone();
    drop(run);
    let first = checks.gate_run("project", Some("t1".into()), Duration::ZERO, None);
    assert!(matches!(first, Waited::Running));
    *lock(&done.0) = Some(Ok(json!({"run": 1})));
    let second = checks.gate_run("project", Some("t2".into()), Duration::ZERO, None);
    assert!(matches!(second, Waited::Running));
    assert!(!cancel.load(Ordering::SeqCst));
}

#[test]
fn an_unknown_tree_cannot_reuse_a_finished_warm_run() {
    let checks = with_warm(Some(Ok(json!({"run": 1}))));
    assert!(checks.finished_run("project", None).is_none());
}

#[test]
fn a_failed_warm_start_is_discarded_even_when_warming_is_off() {
    let checks = with_warm(Some(Err(ApiError::bad_request("not_approved"))));
    assert!(checks.finished_run("project", Some("t1")).is_none());
}

fn warm_gate(name: &str) -> (Arc<ChecksOps>, String, notchling_local_api::Caller) {
    use crate::checks_gate::GateLink;
    use notchling_local_api::{Caller, ClientKind, Tier};

    let dir = temp(name);
    std::fs::create_dir_all(dir.join(".notchling")).unwrap();
    std::fs::write(dir.join(".notchling/checks.json"), "{}").unwrap();
    let dir = dir.canonicalize().unwrap();
    let project = dir.display().to_string();
    let checks = ChecksOps::with_data(Arc::new(|| 7), Some(&dir.join("data")), None);
    checks.link_gate(GateLink {
        acting: Arc::new(|| true),
        peer: Arc::new(|_, session| session == "s1"),
    });
    checks
        .gate_set(&json!({"path":project,"on":true,"warmStart":true}))
        .unwrap();
    let caller = Caller {
        tier: Tier::Agent,
        client: ClientKind::Hook,
        peer: None,
        pid: Some(42),
    };
    (checks, project, caller)
}

#[test]
fn a_claude_stop_joins_a_warm_run_and_the_next_stop_gets_its_result() {
    let (checks, project, caller) = warm_gate("joined");
    checks.link_tree(Arc::new(|_| Some(TreeState::fake("t1"))));
    let stop = || {
        checks
            .gate_request(
                &caller,
                &json!({"waitMs":0,"event":{
                    "hook_event_name":"Stop","session_id":"s1","cwd":project
                }}),
            )
            .unwrap()
    };
    let run = warm_run(None);
    let done = run.done.clone();
    lock(&checks.gate.runs.by_project).insert(project.clone(), run);
    assert_eq!(stop()["gate"]["why"], "timeout");
    assert!(!checks.cancel_warm(&project, Some("t1"), Duration::ZERO));
    *lock(&done.0) = Some(Ok(json!({"run":{"result":{
        "set":"fast","verdict":"fail","ms":1,"sandboxed":true,"network":false,"steps":[]
    }}})));
    assert_eq!(stop()["gate"]["verdict"], "block");
    let status = checks.gate_status(&json!({"path":project})).unwrap();
    assert_eq!(status["projects"][0]["warm"]["joined"], 1);
    assert_eq!(status["last"][1]["verdict"], "block");
}

#[test]
fn only_a_green_claude_retry_after_our_block_records_a_gate_fix() {
    let (checks, project, caller) = warm_gate("claude-fix");
    checks.link_tree(Arc::new(|_| Some(TreeState::fake("t1"))));
    checks.link_turn_tokens(Arc::new(|session, kind, since| {
        (session == "s1" && kind == notchling_work::checks::saved::Kind::GateFix && since == 7)
            .then_some(777)
    }));
    let stop = |active: bool, verdict: &str| {
        let reply = json!({"run":{"result":{
            "set":"fast","verdict":verdict,"ms":1,"sandboxed":true,"network":false,"steps":[]
        }}});
        let run = warm_run(Some(Ok(reply)));
        lock(&checks.gate.runs.by_project).insert(project.clone(), run);
        checks.gate_request(&caller, &json!({"waitMs":0,"event":{
            "hook_event_name":"Stop","session_id":"s1","cwd":project,"stop_hook_active":active
        }})).unwrap()["gate"]["verdict"].clone()
    };
    assert_eq!(stop(true, "pass"), "pass");
    assert_eq!(stop(false, "fail"), "block");
    assert_eq!(stop(true, "pass"), "pass");
    assert_eq!(stop(true, "pass"), "pass");
    let history = checks.gate.saved.as_ref().unwrap().history(&project);
    assert_eq!(history.gate_fixes.len(), 1);
    assert_eq!(history.gate_fixes[0].tokens, 777);
}

#[test]
fn only_a_completed_feedback_turn_records_a_fix_for_each_watched_tool() {
    use notchling_work::checks::turn_end::{Ended, TurnTool};
    let (checks, project, _) = warm_gate("watched-fix");
    checks.link_tree(Arc::new(|_| Some(TreeState::fake("t1"))));
    checks.link_idle(Arc::new(|_| true));
    checks.link_feed(Arc::new(|_, _| Ok(())));
    checks.link_turn_tokens(Arc::new(|row, _, _| match row {
        "codex:c1" => Some(101),
        "agy:a1" => Some(202),
        _ => None,
    }));
    checks
        .gate_set(&json!({
            "path":project, "feedback":{"codex":true,"antigravity":true}
        }))
        .unwrap();
    let turn = |row: &str, verdict: &str, aborted| {
        let reply = json!({"run":{"result":{
            "set":"fast","verdict":verdict,"ms":1,"sandboxed":true,"network":false,"steps":[]
        }}});
        let run = warm_run(Some(Ok(reply)));
        lock(&checks.gate.runs.by_project).insert(project.clone(), run);
        let ended = Ended {
            row: row.into(),
            tool: TurnTool::of(row).unwrap(),
            cwd: project.clone(),
            aborted,
        };
        checks.turn_ended(&ended, Duration::ZERO).unwrap()["gate"]["verdict"].clone()
    };
    for row in ["codex:c1", "agy:a1"] {
        assert_eq!(turn(row, "fail", false), "block");
        assert_eq!(turn(row, "pass", true), "pass");
        assert_eq!(turn(row, "fail", false), "block");
        assert_eq!(turn(row, "pass", false), "pass");
        assert_eq!(turn(row, "pass", false), "pass");
    }
    let history = checks.gate.saved.as_ref().unwrap().history(&project);
    let tokens: Vec<_> = history.gate_fixes.iter().map(|s| s.tokens).collect();
    assert_eq!(tokens, [101, 202]);
}

#[test]
fn a_green_fix_on_a_red_delivery_head_counts_once() {
    use notchling_work::delivery::train::history;
    let (checks, project, caller) = warm_gate("ci-fix");
    let root = Path::new(&project);
    assert!(git_in(root, &["init", "-q"]));
    assert!(git_in(
        root,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/octo/demo.git"
        ]
    ));
    assert!(git_in(
        root,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "--allow-empty",
            "-qm",
            "base"
        ]
    ));
    let head = git_lines(root, &["rev-parse", "HEAD"]).unwrap().remove(0);
    let data = root.join("data");
    history::ejected(&data, "octo/demo", 0, 9, &head, "failed unit twice").unwrap();
    checks.link_tree(Arc::new(git_tree));
    checks.link_turn_tokens(Arc::new(|_, _, _| Some(456)));
    for i in 0..2 {
        std::fs::write(root.join("fix.rs"), i.to_string()).unwrap();
        let reply = json!({"run":{"result":{
            "set":"fast","verdict":"pass","ms":1,"sandboxed":true,"network":false,"steps":[]
        }}});
        let mut run = warm_run(Some(Ok(reply)));
        run.tree = git_tree(root).map(|t| t.key);
        lock(&checks.gate.runs.by_project).insert(project.clone(), run);
        let result = checks
            .gate_request(
                &caller,
                &json!({"waitMs":0,"event":{
                    "hook_event_name":"Stop","session_id":"s1","cwd":project
                }}),
            )
            .unwrap();
        assert_eq!(result["gate"]["why"], "green");
    }
    let history = checks.gate.saved.as_ref().unwrap().history(&project);
    assert_eq!(history.ci_fixes.len(), 1);
    assert_eq!(history.ci_fixes[0].tokens, 456);
    assert!(history.gate_fixes.is_empty());
}
