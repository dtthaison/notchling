use super::*;
use crate::delegate::options::Tool;
use crate::delegate::test_support::scratch;
use std::time::Duration;

fn options(tool: Tool, prompt: &str) -> Options {
    Options {
        tool,
        prompt: prompt.into(),
        model: Some("gpt-5.5".into()),
        effort: Some("high".into()),
        folder: "/work".into(),
        out: None,
        write: false,
        session: None,
        timeout: Duration::from_secs(30),
        commands: Vec::new(),
        map: false,
    }
}

fn started(tool: Tool, now: f64, pid: u32) -> Delegation {
    Delegation::new(
        "parent-1",
        "/work",
        &options(tool, "Review the diff\nmore"),
        now,
        pid,
    )
}

fn dead(_: u32) -> bool {
    false
}
fn alive(_: u32) -> bool {
    true
}

#[test]
fn the_description_is_the_first_line_cut_to_80_characters() {
    assert_eq!(
        describe("\n\n  Review the diff \nsecond line"),
        "Review the diff"
    );
    assert_eq!(describe("   \n"), "Delegated job");
    let long = "é".repeat(200);
    let d = describe(&long);
    assert_eq!(d.chars().count(), DESCRIPTION_CHARS);
    assert!(d.ends_with('…'));
    assert_eq!(describe(&"a".repeat(80)), "a".repeat(80));
}

#[test]
fn a_new_record_is_pending_until_the_session_is_known() {
    let mut r = started(Tool::Codex, 100.0, 4242);
    assert_eq!(r.file_name(), "codex-pending-4242.json");
    assert_eq!(r.row_id(), None);
    assert_eq!(r.description, "Review the diff");
    r.session = Some("019a-b".into());
    assert_eq!(r.file_name(), "codex-019a-b.json");
    assert_eq!(r.row_id().as_deref(), Some("codex:019a-b"));
    let mut agy = started(Tool::Agy, 100.0, 1);
    agy.session = Some("c0ffee".into());
    assert_eq!(agy.row_id().as_deref(), Some("agy:c0ffee"));
}

#[test]
fn a_jobs_id_survives_its_session_getting_an_id() {
    let mut r = started(Tool::Codex, 100.5, 4242);
    let before = r.id();
    assert_eq!(before, "codex-4242-100500");
    r.session = Some("sess".into());
    assert_eq!(r.id(), before);
}

#[test]
fn a_session_id_that_could_name_a_path_is_not_used() {
    let mut o = options(Tool::Codex, "x");
    o.session = Some("../../etc/passwd".into());
    let r = Delegation::new("p", "/w", &o, 1.0, 7);
    assert_eq!(
        r.session, None,
        "a --session that isn't a plain id isn't recorded"
    );
    let dir = scratch("rec-unsafe");
    let rec = Recorder::start(&dir, r, 1.0);
    rec.session_known("../x", None, None);
    let names: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
    assert_eq!(names.len(), 1);
    assert_eq!(
        names[0].file_name().to_string_lossy(),
        "codex-pending-7.json"
    );
}

#[test]
fn state_follows_the_end_the_process_and_the_age() {
    let r = started(Tool::Codex, 1000.0, 9);
    assert_eq!(r.state(1010.0, &alive), State::Running);
    assert_eq!(
        r.state(1010.0, &dead),
        State::Ended(End::Stopped),
        "no end written and the process gone"
    );
    assert_eq!(
        r.state(1000.0 + STALE_AFTER_SECS + 1.0, &alive),
        State::Ended(End::Stopped),
        "a reused pid doesn't keep it running for ever"
    );
    let mut done = r.clone();
    done.ended = Some(1020.0);
    done.outcome = Some(End::Failed);
    assert_eq!(done.state(1030.0, &alive), State::Ended(End::Failed));
    assert_eq!(done.state(1030.0, &dead), State::Ended(End::Failed));
}

#[test]
fn records_are_written_privately_read_back_and_sorted_oldest_first() {
    let dir = scratch("rec-rw");
    let mut late = started(Tool::Agy, 300.0, 2);
    late.session = Some("s2".into());
    let mut early = started(Tool::Codex, 100.0, 1);
    early.session = Some("s1".into());
    write(&dir, &late).unwrap();
    write(&dir, &early).unwrap();
    std::fs::write(dir.join("junk.json"), "not json").unwrap();
    std::fs::write(dir.join("note.txt"), "{}").unwrap();
    let read = read_all(&dir);
    assert_eq!(read, vec![early.clone(), late.clone()]);
    assert_eq!(hidden_rows(&read), vec!["codex:s1", "agy:s2"]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.join("codex-s1.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "0600");
    }
    assert!(read_all(&dir.join("missing")).is_empty());
}

#[test]
fn a_record_from_a_newer_version_is_left_out() {
    let dir = scratch("rec-version");
    let mut r = started(Tool::Codex, 1.0, 1);
    r.session = Some("s".into());
    r.version = Delegation::VERSION + 1;
    write(&dir, &r).unwrap();
    assert!(read_all(&dir).is_empty());
}

#[test]
fn the_recorder_moves_the_pending_file_to_the_session_and_ends_it() {
    let dir = scratch("rec-flow");
    let rec = Recorder::start(&dir, started(Tool::Codex, 100.0, 55), 100.0);
    assert_eq!(read_all(&dir)[0].file_name(), "codex-pending-55.json");
    rec.session_known("sess-1", Some("gpt-5.5"), None);
    let after_id = read_all(&dir);
    assert_eq!(after_id.len(), 1, "the pending file is gone");
    assert_eq!(after_id[0].session.as_deref(), Some("sess-1"));
    assert_eq!(after_id[0].ended, None);

    let mut outcome = Outcome::new(Tool::Codex);
    outcome.session = Some("sess-1".into());
    outcome.effort = Some("low".into());
    rec.finish(&outcome, false, 130.0);
    let last = &read_all(&dir)[0];
    assert_eq!(last.ended, Some(130.0));
    assert_eq!(last.outcome, Some(End::Ok));
    assert_eq!(last.effort.as_deref(), Some("low"));
    assert_eq!(last.model.as_deref(), Some("gpt-5.5"));
}

#[test]
fn the_outcome_decides_the_end() {
    let mut o = Outcome::new(Tool::Agy);
    assert_eq!(end_of(&o, false), End::Ok);
    o.error = Some("boom".into());
    assert_eq!(end_of(&o, false), End::Failed);
    o.timed_out = true;
    assert_eq!(end_of(&o, false), End::Failed);
    assert_eq!(end_of(&o, true), End::Stopped);
}

#[test]
fn prune_removes_old_finished_records_and_keeps_running_and_recent_ones() {
    let dir = scratch("rec-prune");
    let now = 10.0 * KEEP_SECS;
    let mk = |tool: Tool, id: &str, at: f64, ended: bool| {
        let mut r = started(tool, at, 77);
        r.session = Some(id.into());
        if ended {
            r.ended = Some(at + 1.0);
            r.outcome = Some(End::Ok);
        }
        write(&dir, &r).unwrap();
    };
    mk(Tool::Codex, "old-done", now - KEEP_SECS - 10.0, true);
    mk(Tool::Codex, "recent-done", now - 100.0, true);
    mk(Tool::Agy, "old-dead", now - KEEP_SECS - 10.0, false);
    prune(&dir, now, &dead);
    let left: Vec<String> = read_all(&dir)
        .iter()
        .filter_map(Delegation::row_id)
        .collect();
    assert_eq!(left, vec!["codex:recent-done"]);
}

#[test]
fn a_new_record_keeps_what_a_followup_needs() {
    let mut o = options(Tool::Claude, "Build it");
    o.write = true;
    o.commands = vec!["cargo test".into()];
    o.session = Some("abc-1".into());
    let r = Delegation::new("p", "/w", &o, 1.0, 7);
    assert_eq!(r.folder.as_deref(), Some("/work"));
    assert!(r.write);
    assert_eq!(r.commands, vec!["cargo test"]);
    assert_eq!(r.followup_of.as_deref(), Some("abc-1"));
    assert_eq!(r.followups, 0);
    o.session = Some("../x".into());
    assert_eq!(Delegation::new("p", "/w", &o, 1.0, 7).followup_of, None);
}

#[test]
fn a_record_from_before_followups_still_reads() {
    let old = r#"{"version":1,"parentSession":"p","parentCwd":"/w","tool":"codex","session":"s","model":null,"effort":null,"description":"d","started":1.0,"ended":null,"outcome":null,"pid":3}"#;
    let r: Delegation = serde_json::from_str(old).unwrap();
    assert_eq!(r.folder, None);
    assert!(!r.write);
    assert!(r.commands.is_empty());
    assert_eq!(r.followup_of, None);
    assert_eq!(r.followups, 0);
    let again = serde_json::to_string(&r).unwrap();
    assert!(!again.contains("followups"));
    assert!(!again.contains("commands"));
    assert!(!again.contains("write"));
}

#[test]
fn starting_over_an_existing_record_keeps_one_entry_and_counts_the_followup() {
    let dir = scratch("rec-followup");
    let mut first = started(Tool::Codex, 50.0, 1);
    first.session = Some("s1".into());
    first.description = "The first job".into();
    first.followups = 2;
    write(&dir, &first).unwrap();

    let mut o = options(Tool::Codex, "Fix the test");
    o.session = Some("s1".into());
    let rec = Recorder::start(&dir, Delegation::new("p", "/w", &o, 100.0, 2), 100.0);
    let all = read_all(&dir);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].description, "The first job");
    assert_eq!(all[0].started, 50.0);
    assert_eq!(all[0].followups, 3);
    assert_eq!(all[0].pid, 2);
    drop(rec);

    let fresh = scratch("rec-followup-none");
    let mut o = options(Tool::Codex, "Fix the test");
    o.session = Some("s9".into());
    Recorder::start(&fresh, Delegation::new("p", "/w", &o, 100.0, 2), 100.0);
    let all = read_all(&fresh);
    assert_eq!(all[0].description, "Fix the test");
    assert_eq!(all[0].started, 100.0);
    assert_eq!(all[0].followups, 0);
}

#[test]
fn a_resume_under_a_new_session_folds_into_the_first_job() {
    let mut first = started(Tool::Claude, 1.0, 1);
    first.session = Some("a".into());
    first.description = "First".into();
    first.ended = Some(2.0);
    first.outcome = Some(End::Ok);

    let mut resume = started(Tool::Claude, 5.0, 2);
    resume.session = Some("b".into());
    resume.followup_of = Some("a".into());
    resume.description = "Resume".into();
    resume.ended = Some(8.0);
    resume.outcome = Some(End::Failed);
    resume.model = Some("m2".into());
    resume.effort = None;

    let mut other = started(Tool::Codex, 6.0, 3);
    other.session = Some("c".into());
    other.description = "Other".into();

    let mut again = started(Tool::Claude, 9.0, 4);
    again.session = Some("d".into());
    again.followup_of = Some("b".into());
    again.followups = 1;
    again.description = "Again".into();

    let mut stray = started(Tool::Codex, 10.0, 5);
    stray.session = Some("e".into());
    stray.followup_of = Some("never-seen".into());

    let records = [first, resume, other.clone(), again, stray.clone()];
    let folded = fold_followups(&records);
    assert_eq!(folded.len(), 3);
    let root = &folded[0];
    assert_eq!(root.description, "First");
    assert_eq!(root.started, 1.0);
    assert_eq!(root.parent_session, "parent-1");
    assert_eq!(root.session.as_deref(), Some("d"));
    assert_eq!(root.pid, 4);
    assert_eq!(root.model.as_deref(), Some("gpt-5.5"));
    assert_eq!(root.effort.as_deref(), Some("high"));
    assert_eq!(root.followups, 3);
    assert_eq!(*folded[1], other);
    assert_eq!(*folded[2], stray);
    assert!(matches!(folded[1], Cow::Borrowed(_)), "nothing was copied");
}

#[test]
fn a_followup_takes_the_latest_status_and_model() {
    let mut first = started(Tool::Claude, 1.0, 1);
    first.session = Some("a".into());
    first.ended = Some(2.0);
    first.outcome = Some(End::Ok);
    let mut resume = started(Tool::Claude, 5.0, 2);
    resume.session = Some("b".into());
    resume.followup_of = Some("a".into());
    resume.model = Some("m2".into());
    let records = [first, resume];
    let folded = fold_followups(&records);
    assert_eq!(folded.len(), 1);
    assert_eq!(folded[0].model.as_deref(), Some("m2"));
    assert_eq!(folded[0].ended, None);
    assert_eq!(folded[0].outcome, None);
    assert_eq!(folded[0].followups, 1);
}

#[test]
fn a_followup_brings_its_checks_review_and_quiet_time_into_the_fold() {
    let mut first = started(Tool::Codex, 1.0, 1);
    first.session = Some("a".into());
    first.needs_checks = true;
    first.quiet_secs = Some(1260);
    first.review = Some(KeptReview {
        by: Some("gpt-6.3-astra".into()),
        findings: "- a.rs:3 misses a test".into(),
        rounds: 1,
        exhausted: false,
        ..KeptReview::default()
    });
    let mut follow = started(Tool::Codex, 5.0, 2);
    follow.session = Some("a".into());
    follow.followup_of = Some("a".into());
    let records = [first, follow.clone()];
    let folded = fold_followups(&records);
    assert!(!folded[0].needs_checks);
    assert_eq!(folded[0].review, None);
    assert_eq!(folded[0].quiet_secs, None);
    let mut first = folded[0].clone().into_owned();
    first.followups = 0;
    follow.needs_checks = true;
    follow.quiet_secs = Some(300);
    follow.review = Some(KeptReview {
        by: None,
        findings: "- b.rs:9".into(),
        rounds: 2,
        exhausted: true,
        ..KeptReview::default()
    });
    let records = [first, follow.clone()];
    let folded = fold_followups(&records);
    assert!(folded[0].needs_checks);
    assert_eq!(folded[0].quiet_secs, Some(300));
    assert_eq!(folded[0].review, follow.review);
}

#[test]
fn a_running_followup_to_an_old_job_is_not_stale_and_is_not_pruned() {
    let dir = scratch("rec-followup-old");
    let mut first = started(Tool::Codex, 1_000.0, 1);
    first.session = Some("s1".into());
    first.ended = Some(1_060.0);
    first.outcome = Some(End::Ok);
    write(&dir, &first).unwrap();

    let now = 1_000.0 + 13.99 * 86_400.0;
    let mut o = options(Tool::Codex, "Again");
    o.session = Some("s1".into());
    Recorder::start(&dir, Delegation::new("p", "/w", &o, now, 42), now);
    let all = read_all(&dir);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].started, 1_000.0);
    assert_eq!(all[0].state(now + 0.02 * 86_400.0, &alive), State::Running);
    prune(&dir, now + 0.02 * 86_400.0, &alive);
    assert_eq!(read_all(&dir).len(), 1);
}

#[test]
fn a_followup_keeps_when_the_run_before_it_was_on_which_plan() {
    let dir = scratch("rec-plans");
    let seen = |session: f64| {
        Some(PlanUse {
            account: "acct-1".into(),
            session: Some(session),
            ..PlanUse::default()
        })
    };
    let mut first = started(Tool::Codex, 1_000.0, 1);
    first.session = Some("s1".into());
    first.ended = Some(1_060.0);
    first.outcome = Some(End::Ok);
    (first.use_at_start, first.use_at_end) = (seen(10.0), seen(14.0));
    write(&dir, &first).unwrap();
    for now in [2_000.0, 3_000.0] {
        let mut o = options(Tool::Codex, "Again");
        o.session = Some("s1".into());
        Recorder::start(&dir, Delegation::new("p", "/w", &o, now, 42), now);
    }
    let last = read_all(&dir).remove(0);
    assert_eq!((last.use_at_start, last.use_at_end), (None, None));
    let kept = PlanTime {
        account: "acct-1".into(),
        began: 1_000.0,
        ended: 1_060.0,
        start: seen(10.0),
        end: seen(14.0),
    };
    assert_eq!(
        last.earlier_plans,
        [kept],
        "the second run named no account"
    );
}

#[test]
fn a_followup_of_a_crashed_job_does_not_stretch_the_run_before_it() {
    let ended = |tag: &str, pid: u32| {
        let dir = scratch(tag);
        let mut first = started(Tool::Codex, 1_000.0, pid);
        first.session = Some("s1".into());
        first.account = Some("acct-1".into());
        write(&dir, &first).unwrap();
        let mut o = options(Tool::Codex, "Again");
        o.session = Some("s1".into());
        Recorder::start(&dir, Delegation::new("p", "/w", &o, 9_000.0, 42), 9_000.0);
        read_all(&dir).remove(0).earlier_plans.remove(0).ended
    };
    assert_eq!(ended("rec-crashed", 0), 1_000.0);
    assert_eq!(ended("rec-running", std::process::id()), 9_000.0);
}

#[test]
fn a_pending_record_of_a_reused_pid_is_not_taken_for_a_followup() {
    let dir = scratch("rec-pending-reuse");
    let mut old = started(Tool::Codex, 100.0, 500);
    old.description = "Old crashed job".into();
    write(&dir, &old).unwrap();
    let o = options(Tool::Codex, "New job");
    Recorder::start(&dir, Delegation::new("p", "/w", &o, 200.0, 500), 200.0);
    let all = read_all(&dir);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].description, "New job");
    assert_eq!(all[0].started, 200.0);
    assert_eq!(all[0].followups, 0);
}

#[test]
fn a_resume_brings_its_own_account_and_folder_into_the_fold() {
    let mut first = started(Tool::Claude, 1.0, 1);
    first.session = Some("a".into());
    first.account = Some("a@b.c".into());
    first.parent_cwd = "/repo-a".into();
    let mut resume = started(Tool::Claude, 5.0, 2);
    resume.session = Some("b".into());
    resume.followup_of = Some("a".into());
    resume.account = Some("other@b.c".into());
    resume.parent_cwd = "/repo-b".into();
    let records = [first, resume];
    let folded = fold_followups(&records);
    assert_eq!(folded[0].account.as_deref(), Some("other@b.c"));
    assert_eq!(folded[0].parent_cwd, "/repo-b");
    assert_eq!(folded[0].began(), 5.0);
}

#[cfg(unix)]
#[test]
fn pid_alive_knows_this_process_and_not_a_dead_one() {
    assert!(pid_alive(std::process::id()));
    let mut child = std::process::Command::new("/bin/sh")
        .args(["-c", "exit 0"])
        .spawn()
        .unwrap();
    let pid = child.id();
    child.wait().unwrap();
    assert!(!pid_alive(pid));
    assert!(!pid_alive(0));
}

#[test]
fn the_reason_is_stored_and_a_followup_keeps_the_newest() {
    let dir = scratch("record-reason");
    let mut first = started(Tool::Agy, 10.0, 1);
    first.reason = Some("a: 5h 0%".into());
    first.session = Some("s1".into());
    write(&dir, &first).unwrap();
    let back = read_all(&dir);
    assert_eq!(back[0].reason.as_deref(), Some("a: 5h 0%"));
    let mut follow = started(Tool::Agy, 20.0, 2);
    follow.followup_of = Some("s1".into());
    follow.session = Some("s2".into());
    follow.reason = Some("b: 5h 1%".into());
    let records = [first, follow];
    let folded = fold_followups(&records);
    assert_eq!(folded[0].reason.as_deref(), Some("b: 5h 1%"));
}

#[test]
fn the_machine_is_optional_and_left_out_of_a_local_record() {
    let mut record = started(Tool::Agy, 100.0, 5);
    let plain = serde_json::to_string(&record).unwrap();
    assert!(!plain.contains("machine"), "{plain}");
    let back: Delegation = serde_json::from_str(&plain).unwrap();
    assert_eq!(back.machine, None);
    record.machine = Some("m1".into());
    let text = serde_json::to_string(&record).unwrap();
    let back: Delegation = serde_json::from_str(&text).unwrap();
    assert_eq!(back.machine.as_deref(), Some("m1"));
}

#[test]
fn a_stamp_keeps_the_branch_and_head_of_the_written_work() {
    let dir = scratch("rec-stamp");
    let rec = Recorder::start(&dir, started(Tool::Codex, 100.0, 56), 100.0);
    assert_eq!(read_all(&dir)[0].branch, None);
    rec.stamp(GitHead {
        branch: Some("agent/x".into()),
        head: Some("abc123".into()),
    });
    let kept = &read_all(&dir)[0];
    assert_eq!(kept.branch.as_deref(), Some("agent/x"));
    assert_eq!(kept.head.as_deref(), Some("abc123"));
    rec.stamp(GitHead {
        branch: Some("agent/x".into()),
        head: None,
    });
    let kept = &read_all(&dir)[0];
    assert_eq!(kept.branch.as_deref(), Some("agent/x"));
    assert_eq!(kept.head, None);
}

fn git(folder: &std::path::Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(folder)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .expect("git");
    assert!(status.success(), "git {args:?}");
}

#[test]
fn git_head_reads_the_branch_and_commit_of_a_folder() {
    let dir = scratch("rec-git-head");
    git(&dir, &["init", "-q", "-b", "agent/y"]);
    git(&dir, &["commit", "-q", "--allow-empty", "-m", "one"]);
    let found = git_head(&dir.to_string_lossy());
    assert_eq!(found.branch.as_deref(), Some("agent/y"));
    let head = found.head.expect("head");
    assert_eq!(head.len(), 40);
    git(&dir, &["commit", "-q", "--allow-empty", "-m", "two"]);
    let later = git_head(&dir.to_string_lossy()).head.expect("later");
    assert_ne!(head, later);
}

#[test]
fn a_folder_with_uncommitted_changes_keeps_its_branch_and_no_head() {
    let dir = scratch("rec-git-dirty");
    git(&dir, &["init", "-q", "-b", "agent/y"]);
    git(&dir, &["commit", "-q", "--allow-empty", "-m", "one"]);
    std::fs::write(dir.join("left.txt"), "x").expect("write");
    let found = git_head(&dir.to_string_lossy());
    assert_eq!(found.branch.as_deref(), Some("agent/y"));
    assert_eq!(found.head, None);
}

#[test]
fn a_detached_folder_has_a_head_and_no_branch() {
    let dir = scratch("rec-git-detached");
    git(&dir, &["init", "-q", "-b", "agent/y"]);
    git(&dir, &["commit", "-q", "--allow-empty", "-m", "one"]);
    git(&dir, &["checkout", "-q", "--detach"]);
    let found = git_head(&dir.to_string_lossy());
    assert_eq!(found.branch, None);
    assert!(found.head.is_some());
}

#[test]
fn git_head_of_a_folder_that_is_not_a_repository_is_empty() {
    let dir = scratch("rec-no-git");
    assert_eq!(git_head(&dir.to_string_lossy()), Default::default());
    assert_eq!(git_head("/nonexistent/nl-folder"), Default::default());
}

#[test]
fn a_record_stored_before_earlier_writers_were_kept_still_reads() {
    let mut record = started(Tool::Agy, 100.0, 5);
    let plain = serde_json::to_string(&record).unwrap();
    assert!(!plain.contains("earlier"), "{plain}");
    let back: Delegation = serde_json::from_str(&plain).unwrap();
    assert_eq!(back.earlier, Earlier::default());
    record.earlier.wrote = true;
    record.earlier.models.push("opus".into());
    let text = serde_json::to_string(&record).unwrap();
    let back: Delegation = serde_json::from_str(&text).unwrap();
    assert_eq!(back.earlier, record.earlier);
}

fn writing(tool: Tool, model: Option<&str>, session: Option<&str>, at: f64) -> Delegation {
    let mut asked = options(tool, "build");
    asked.write = true;
    asked.model = model.map(str::to_string);
    asked.session = session.map(str::to_string);
    Delegation::new("parent-1", "/work", &asked, at, 61)
}

#[test]
fn a_write_job_that_ends_without_a_known_model_has_an_unknown_writer() {
    let dir = scratch("rec-unnamed-end");
    let rec = Recorder::start(&dir, writing(Tool::Codex, None, None, 100.0), 100.0);
    rec.session_known("s1", Some("gemini-4-carbon"), None);
    rec.finish(&Outcome::new(Tool::Codex), false, 130.0);
    assert!(read_all(&dir)[0].writer_unknown());

    let dir = scratch("rec-named-end");
    let rec = Recorder::start(&dir, writing(Tool::Codex, None, None, 100.0), 100.0);
    let mut outcome = Outcome::new(Tool::Codex);
    outcome.model = Some("gpt-6-astra".into());
    rec.finish(&outcome, false, 130.0);
    assert!(!read_all(&dir)[0].writer_unknown());

    let dir = scratch("rec-unnamed-read");
    let rec = Recorder::start(&dir, started(Tool::Codex, 100.0, 62), 100.0);
    rec.finish(&Outcome::new(Tool::Codex), false, 130.0);
    assert!(!read_all(&dir)[0].writer_unknown());
}

#[test]
fn a_followup_over_an_unreadable_record_has_an_unknown_writer() {
    let dir = scratch("rec-unreadable-followup");
    std::fs::write(dir.join("codex-s1.json"), "{ cut").unwrap();
    let rec = Recorder::start(
        &dir,
        writing(Tool::Codex, Some("gpt-6-astra"), Some("s1"), 100.0),
        100.0,
    );
    let mut outcome = Outcome::new(Tool::Codex);
    outcome.model = Some("gpt-6-astra".into());
    rec.finish(&outcome, false, 130.0);
    let kept = &read_all(&dir)[0];
    assert!(kept.wrote() && kept.writer_unknown(), "{kept:?}");
}

#[test]
fn a_read_only_followup_over_an_unreadable_record_stays_on_the_folders_branch() {
    let folder = scratch("rec-unreadable-read-folder");
    git(&folder, &["init", "-q", "-b", "agent/y"]);
    let dir = scratch("rec-unreadable-read");
    std::fs::write(dir.join("codex-s1.json"), "{ cut").unwrap();
    let mut asked = options(Tool::Codex, "review");
    asked.session = Some("s1".into());
    asked.folder = folder.to_string_lossy().into_owned();
    let record = Delegation::new("parent-1", "/work", &asked, 100.0, 61);
    let rec = Recorder::start(&dir, record, 100.0);
    rec.finish(&Outcome::new(Tool::Codex), false, 130.0);
    let kept = &read_all(&dir)[0];
    assert!(kept.wrote() && kept.writer_unknown(), "{kept:?}");
    assert!(kept.on_branch("agent/y"), "{kept:?}");
}

#[test]
fn prune_removes_old_unreadable_records_and_no_other_file() {
    let dir = scratch("rec-prune-unreadable");
    let now = 10.0 * KEEP_SECS;
    let left = |name: &str, age: f64| {
        let path = dir.join(name);
        std::fs::write(&path, "{ cut").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + Duration::from_secs_f64(now - age))
            .unwrap();
    };
    left("old.json", KEEP_SECS + 10.0);
    left("young.json", KEEP_SECS - 10.0);
    left("old.tmp", KEEP_SECS + 10.0);
    prune(&dir, now, &dead);
    assert!(!dir.join("old.json").exists());
    assert!(dir.join("young.json").exists());
    assert!(dir.join("old.tmp").exists());
}

#[test]
fn an_unreadable_folder_or_file_is_told_apart_from_a_missing_one() {
    let dir = scratch("rec-unread");
    assert_eq!(read_checked(&dir.join("none")), Records::default());
    write(&dir, &started(Tool::Codex, 1.0, 1)).unwrap();
    assert!(!read_checked(&dir).unread);
    std::fs::write(dir.join("half.tmp"), "{ cut").unwrap();
    assert!(!read_checked(&dir).unread);
    std::fs::write(dir.join("bad.json"), "{ cut").unwrap();
    let found = read_checked(&dir);
    assert!(found.unread);
    assert_eq!(found.list.len(), 1);
    std::fs::write(dir.join("file"), "x").unwrap();
    assert!(read_checked(&dir.join("file")).unread);
}

#[test]
fn a_delegated_agent_or_codex_run_has_a_row_to_hide() {
    let mut agent = started(Tool::Claude, 100.0, 1);
    agent.tool = "agent".into();
    agent.session = Some("5a1b-0001".into());
    let mut codex = started(Tool::Codex, 100.0, 2);
    codex.session = Some("019a-b".into());
    assert_eq!(
        hidden_rows(&[agent, codex]),
        vec!["notchling:5a1b-0001", "codex:019a-b"]
    );
}

fn ended_at(dir: &Path, id: &str, at: f64) {
    let mut record = started(Tool::Codex, at, 1);
    record.session = Some(id.into());
    record.ended = Some(at + 1.0);
    write(dir, &record).unwrap();
}

#[test]
fn a_pruned_jobs_row_is_remembered() {
    let dir = scratch("rec-dropped");
    let now = 10.0 * KEEP_SECS;
    ended_at(&dir, "first", now - KEEP_SECS - 20.0);
    prune(&dir, now, &dead);
    ended_at(&dir, "second", now - KEEP_SECS - 10.0);
    prune(&dir, now, &dead);
    assert!(read_all(&dir).is_empty());
    assert_eq!(dropped_rows(&dir), vec!["codex:first", "codex:second"]);
    assert!(
        !read_checked(&dir).unread,
        "the list isn't taken for a record"
    );
}

#[test]
fn only_the_newest_pruned_rows_are_kept() {
    let dir = scratch("rec-dropped-many");
    let now = 10.0 * KEEP_SECS;
    let many: Vec<String> = (0..DROPPED_MAX).map(|n| format!("codex:c{n}")).collect();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(DROPPED_FILE), many.join("\n")).unwrap();
    ended_at(&dir, "newest", now - KEEP_SECS - 10.0);
    prune(&dir, now, &dead);
    let kept = dropped_rows(&dir);
    assert_eq!(kept.len(), DROPPED_MAX);
    assert_eq!(kept.first().map(String::as_str), Some("codex:c1"));
    assert_eq!(kept.last().map(String::as_str), Some("codex:newest"));
}

#[test]
fn a_bad_byte_does_not_lose_the_other_pruned_rows() {
    let dir = scratch("rec-dropped-bad-byte");
    let now = 10.0 * KEEP_SECS;
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(DROPPED_FILE), b"codex:old\n\xff\n").unwrap();
    ended_at(&dir, "newest", now - KEEP_SECS - 10.0);
    prune(&dir, now, &dead);
    assert_eq!(dropped_rows(&dir), vec!["codex:old", "codex:newest"]);
    assert!(read_all(&dir).is_empty());
}

#[cfg(unix)]
#[test]
fn a_list_of_pruned_rows_that_cannot_be_read_is_not_overwritten() {
    use std::os::unix::fs::PermissionsExt;

    let dir = scratch("rec-dropped-locked");
    let now = 10.0 * KEEP_SECS;
    let list = dir.join(DROPPED_FILE);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(&list, "codex:old").unwrap();
    ended_at(&dir, "newest", now - KEEP_SECS - 10.0);
    std::fs::set_permissions(&list, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&list).is_ok() {
        return;
    }
    prune(&dir, now, &dead);
    std::fs::set_permissions(&list, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(dropped_rows(&dir), vec!["codex:old"]);
    assert_eq!(read_all(&dir).len(), 1, "kept for the next prune");
}

#[test]
fn a_missing_or_broken_list_of_pruned_rows_means_none() {
    let dir = scratch("rec-dropped-broken");
    std::fs::create_dir_all(&dir).unwrap();
    assert!(dropped_rows(&dir).is_empty());
    std::fs::write(dir.join(DROPPED_FILE), "{ cut\n[1, 2]\n").unwrap();
    assert!(dropped_rows(&dir).is_empty());
    std::fs::write(dir.join(DROPPED_FILE), [0xff, 0xfe, 0x00]).unwrap();
    assert!(dropped_rows(&dir).is_empty());
}
