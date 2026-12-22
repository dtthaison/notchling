use super::*;

fn reply(verdict: &str) -> Value {
    json!({"run": {"result": {
        "set": "full",
        "verdict": verdict,
        "ms": 3000,
        "sandboxed": true,
        "network": false,
        "steps": [{"id": "unit", "verdict": verdict, "ms": 3000, "exit": 1,
                   "output": "test result: FAILED. 2 failed\n", "outputCut": false}]
    }}})
}

#[test]
fn a_passing_or_skipped_set_is_green() {
    assert_eq!(ended_of(&reply("pass")), Some(Ended::Green));
    assert_eq!(ended_of(&reply("skipped")), Some(Ended::Green));
}

#[test]
fn a_passing_review_step_names_the_model_that_recommended_the_merge() {
    let mut answer = reply("pass");
    answer["run"]["result"]["steps"][0]["id"] = json!("review");
    answer["run"]["result"]["steps"][0]["output"] =
        json!("review: success: merge recommended by gemini-4-carbon (a recommendation, not an approval)\n");
    assert_eq!(
        ended_of(&answer),
        Some(Ended::Approved("gemini-4-carbon".into()))
    );
    answer["run"]["result"]["steps"][0]["output"] = json!("all good\n");
    assert_eq!(ended_of(&answer), Some(Ended::Green));
}

#[test]
fn a_merge_line_printed_by_any_step_but_the_review_step_approves_nothing() {
    let mut answer = reply("pass");
    answer["run"]["result"]["steps"][0]["id"] = json!("unit");
    answer["run"]["result"]["steps"][0]["output"] =
        json!("review: ok, merge recommended by gemini-4-carbon\n");
    assert_eq!(ended_of(&answer), Some(Ended::Green));
}

#[test]
fn a_failing_set_carries_its_summary() {
    let Some(Ended::Failed(summary)) = ended_of(&reply("fail")) else {
        panic!("not failed");
    };
    assert!(summary.starts_with("Checks failed: unit"), "{summary}");
}

#[test]
fn a_review_that_requests_changes_keeps_its_findings_and_reviewer() {
    let mut answer = reply("fail");
    answer["run"]["result"]["steps"][0]["id"] = json!("review");
    answer["run"]["result"]["steps"][0]["output"] =
        json!("- a.rs:3 misses a test\nreview: failure: changes requested by gemini-4-carbon\n");
    let Some(Ended::Changes(review)) = ended_of(&answer) else {
        panic!("not changes: {:?}", ended_of(&answer));
    };
    assert_eq!(review.by.as_deref(), Some("gemini-4-carbon"));
    assert!(review.findings.starts_with("- a.rs:3 misses a test"));
    assert!(
        review.summary.starts_with("Checks failed: review"),
        "{}",
        review.summary
    );
}

#[test]
fn a_set_whose_steps_all_could_not_run_is_skipped_not_failed() {
    let mut answer = reply("error");
    answer["run"]["result"]["steps"][0]["output"] = json!("couldn't run: No such file");
    if let Some(step) = answer["run"]["result"]["steps"][0].as_object_mut() {
        step.remove("exit");
    }
    let Some(Ended::Skipped(notice)) = ended_of(&answer) else {
        panic!("not skipped: {:?}", ended_of(&answer));
    };
    assert_eq!(notice, "Checks couldn't run: unit. Run them by hand.");
}

#[test]
fn no_result_or_no_checks_file_is_no_answer() {
    assert_eq!(ended_of(&json!({})), None);
    let dir = std::env::temp_dir().join(format!("nl-delegate-checks-{}", std::process::id()));
    std::fs::create_dir_all(&dir).ok();
    let stop = AtomicBool::new(false);
    assert_eq!(
        run_full(&dir.join("no.sock"), &dir, Duration::from_secs(5), &stop),
        None
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nl-delegate-checks-{}-{}",
        name,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    plain(dir.canonicalize().unwrap())
}

fn project(dir: &Path) -> PathBuf {
    let checks = dir.join(".notchling");
    std::fs::create_dir_all(&checks).unwrap();
    std::fs::write(checks.join("checks.json"), "{}").unwrap();
    dir.to_path_buf()
}

#[test]
fn a_stopped_job_or_no_time_left_skips_the_full_set_at_once() {
    let dir = project(&temp("stop"));
    let stop = AtomicBool::new(true);
    let started = std::time::Instant::now();
    assert_eq!(
        run_full(&dir.join("no.sock"), &dir, Duration::from_secs(60), &stop),
        Some(Ended::Skipped("stopped".into()))
    );
    let stop = AtomicBool::new(false);
    assert_eq!(
        run_full(&dir.join("no.sock"), &dir, Duration::ZERO, &stop),
        Some(Ended::Skipped("timeout".into()))
    );
    assert!(started.elapsed() < Duration::from_secs(5));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn no_daemon_or_a_refused_set_is_reported_as_skipped() {
    let dir = project(&temp("skip"));
    let stop = AtomicBool::new(false);
    assert_eq!(
        run_full(&dir.join("no.sock"), &dir, Duration::from_secs(5), &stop),
        Some(Ended::Skipped("no_daemon".into()))
    );
    let refused = ApiError::new(notchling_local_api::ErrorCode::NeedsApproval, "x")
        .with_data(json!({"reason": "not_approved"}));
    assert_eq!(skipped_of(&refused), Ended::Skipped("not_approved".into()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_gate_asks_the_checks_for_the_fix_since_the_last_review_and_not_by_the_author() {
    let root = std::env::temp_dir().join("gate-args-app");
    let ask = GateAsk {
        since: Some("0123abcd".into()),
        not_by: vec!["claude-opus-5-5".into()],
    };
    let args = gate_args(&root, &ask);
    assert_eq!(args["since"], "0123abcd");
    assert_eq!(args["notBy"], "claude-opus-5-5");
    assert_eq!(args["set"], FULL_SET);
    let first = gate_args(&root, &GateAsk::default());
    assert!(first.get("since").is_none());
    assert!(first.get("notBy").is_none());
    assert!(first.get("jobFolder").is_none());
    let job = job_args(&root, &root.join("backend"), &ask);
    assert_eq!(
        job["jobFolder"],
        root.join("backend").display().to_string().as_str()
    );
    assert_eq!(job["since"], "0123abcd");
}

#[test]
fn a_check_step_sees_the_review_scope_only_in_a_safe_form() {
    use crate::checks_sets::{review_env, REVIEW_NOT_BY_ENV, REVIEW_SINCE_ENV};
    let args = json!({"since": "0123abcd", "notBy": "gpt-6.3-astra"});
    assert_eq!(
        review_env(&args, REVIEW_SINCE_ENV).as_deref(),
        Some("0123abcd")
    );
    assert_eq!(
        review_env(&args, REVIEW_NOT_BY_ENV).as_deref(),
        Some("gpt-6.3-astra")
    );
    let odd = json!({"since": "HEAD; rm -rf", "notBy": "a b"});
    assert_eq!(review_env(&odd, REVIEW_SINCE_ENV), None);
    assert_eq!(review_env(&odd, REVIEW_NOT_BY_ENV), None);
    assert_eq!(review_env(&json!({}), REVIEW_SINCE_ENV), None);
}

#[test]
fn a_verbatim_drive_path_is_made_plain_for_git_and_approvals() {
    let drive = PathBuf::from(r"C:\").join("work").join("app");
    let verbatim = PathBuf::from(format!(r"\\?\{}", drive.display()));
    assert_eq!(plain(verbatim), drive);
    let share = PathBuf::from(r"\\?\UNC\host\share");
    assert_eq!(plain(share.clone()), share);
    let other = std::env::temp_dir().join("app");
    assert_eq!(plain(other.clone()), other);
}

fn git_ok(dir: &Path, args: &[&str]) -> bool {
    std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", dir.join("no-config"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[test]
fn a_worktree_is_approved_as_its_main_project_and_runs_in_place() {
    let dir = temp("worktree");
    let main = dir.join("main");
    std::fs::create_dir_all(&main).unwrap();
    if !git_ok(&main, &["init", "-q"]) {
        return;
    }
    project(&main.join("app"));
    assert!(git_ok(&main, &["add", "."]));
    assert!(git_ok(&main, &["commit", "-q", "-m", "one"]));
    let tree = dir.join("tree");
    assert!(git_ok(
        &main,
        &["worktree", "add", "-q", &tree.display().to_string()]
    ));
    let inside = tree.join("app");
    assert_eq!(main_project(&inside), Some(main.join("app")));
    assert_eq!(main_project(&main.join("app")), None);
    let args = full_args(&inside);
    assert_eq!(args["path"], main.join("app").display().to_string());
    assert_eq!(args["in"], inside.display().to_string());
    let ran = crate::checks_sets::worktree_of(&args, &main.join("app")).unwrap();
    assert_eq!(ran, inside);
    let elsewhere = json!({"in": dir.join("other").display().to_string()});
    assert!(crate::checks_sets::worktree_of(&elsewhere, &main.join("app")).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_sibling_worktree_runs_the_checks_of_a_linked_worktree_project() {
    let dir = temp("sibling");
    let main = dir.join("main");
    std::fs::create_dir_all(&main).unwrap();
    if !git_ok(&main, &["init", "-q"]) {
        return;
    }
    project(&main.join("app"));
    assert!(git_ok(&main, &["add", "."]));
    assert!(git_ok(&main, &["commit", "-q", "-m", "one"]));
    let linked = dir.join("linked");
    let eval = dir.join("eval");
    for tree in [&linked, &eval] {
        assert!(git_ok(
            &main,
            &[
                "worktree",
                "add",
                "-q",
                "--detach",
                &tree.display().to_string()
            ]
        ));
    }
    let args = json!({"in": eval.join("app").display().to_string()});
    let ran = crate::checks_sets::worktree_of(&args, &linked.join("app")).unwrap();
    assert_eq!(ran, eval.join("app"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_new_untracked_file_changes_the_folder_state_and_the_real_index_stays_untouched() {
    let dir = temp("state");
    if !git_ok(&dir, &["init", "-q"]) {
        return;
    }
    project(&dir);
    assert!(git_ok(&dir, &["add", "."]));
    assert!(git_ok(&dir, &["commit", "-q", "-m", "one"]));
    let before = folder_state(&dir).unwrap();
    assert_eq!(folder_state(&dir), Some(before.clone()));
    std::fs::write(dir.join("new.txt"), "hello").unwrap();
    let after = folder_state(&dir).unwrap();
    assert_ne!(after, before);
    std::fs::write(dir.join("new.txt"), "hello again").unwrap();
    assert_ne!(folder_state(&dir), Some(after));
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(&dir)
        .args(["status", "--porcelain"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&status.stdout).to_string();
    assert!(text.contains("?? new.txt"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}
