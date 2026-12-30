use super::evidence::{missing, review_gap, Facts, Item, ReviewGap};
use super::sources::{fill, review_of, reviewed, Review};
use crate::bots::review_state::ReviewRow;
use notchling_engine::delegate::deps::{Ended, Reviewed};
use notchling_engine::delegate::options::{Options, Tool};
use notchling_engine::delegate::outcome::{Outcome, ReviewNote};
use notchling_engine::delegate::record::{
    read_all, Delegation, End, GitHead, KeptReview, Recorder,
};
use notchling_engine::delegate::review_loop::{drive, Steps};
use notchling_engine::delegate::test_support::scratch;
use std::path::Path;
use std::time::Duration;

const REVIEWED_AT: i64 = 100_000;

fn bot(head: &str) -> ReviewRow {
    ReviewRow {
        project: "p1".into(),
        repo: "o/n".into(),
        pull: 7,
        head_sha: head.into(),
        run: "run".into(),
        output: "out".into(),
        verdict: "merge".into(),
        total: 0,
        high: 0,
        medium: 0,
        low: 0,
        too_large: false,
        created_ms: REVIEWED_AT,
        model: Some("claude-sonnet-5-6".into()),
    }
}

fn job(
    branch: Option<&str>,
    head: Option<&str>,
    model: Option<&str>,
    ran: (f64, f64),
) -> Delegation {
    let options = Options {
        tool: Tool::Claude,
        prompt: "build it".into(),
        model: model.map(str::to_string),
        effort: None,
        folder: "work".into(),
        out: None,
        write: true,
        session: None,
        timeout: Duration::from_secs(30),
        commands: Vec::new(),
        map: false,
    };
    let mut record = Delegation::new("parent", "work", &options, ran.0, 1);
    record.outcome = Some(End::Ok);
    record.ended = Some(ran.1);
    record.branch = branch.map(str::to_string);
    record.head = head.map(str::to_string);
    record
}

fn by(model: &str) -> Delegation {
    job(Some("agent/x"), None, Some(model), (10.0, 20.0))
}

fn facts(review: &Review) -> Facts {
    let mut facts = Facts::default();
    fill(&mut facts, review);
    facts
}

fn holds(records: &[Delegation], row: Option<&ReviewRow>) -> bool {
    let review = reviewed(records, "agent/x", "aaa", row);
    !missing(&facts(&review)).contains(&Item::OtherReviewer)
}

fn gap(records: &[Delegation], row: Option<&ReviewRow>) -> Option<ReviewGap> {
    review_gap(&facts(&reviewed(records, "agent/x", "aaa", row)))
}

#[test]
fn a_clean_review_of_the_head_counts() {
    let row = bot("aaa");
    let found = reviewed(&[by("opus")], "agent/x", "aaa", Some(&row));
    assert_eq!(found.author_model.as_deref(), Some("opus"));
    assert_eq!(found.reviewer_model.as_deref(), Some("claude-sonnet-5-6"));
    assert!(found.approved && !found.no_record);
    assert!(holds(&[by("opus")], Some(&row)));
}

#[test]
fn a_review_of_an_older_head_does_not_count() {
    assert!(!holds(&[by("opus")], Some(&bot("older"))));
    assert_eq!(
        gap(&[by("opus")], Some(&bot("older"))),
        Some(ReviewGap::NoReview)
    );
    assert!(!holds(&[], Some(&bot("older"))));
}

#[test]
fn a_review_with_a_finding_or_another_verdict_does_not_count() {
    let mut one = bot("aaa");
    one.total = 1;
    one.low = 1;
    assert!(!holds(&[by("opus")], Some(&one)));
    assert_eq!(gap(&[by("opus")], Some(&one)), Some(ReviewGap::Findings));
    assert!(!holds(&[], Some(&one)));
    let mut wrong = bot("aaa");
    wrong.verdict = "not_right".into();
    assert!(!holds(&[by("opus")], Some(&wrong)));
}

#[test]
fn a_change_too_large_to_review_or_a_review_without_a_model_does_not_count() {
    let mut large = bot("aaa");
    large.too_large = true;
    assert!(!holds(&[by("opus")], Some(&large)));
    assert!(!holds(&[], Some(&large)));
    for model in [None, Some(" ".to_string())] {
        let mut unnamed = bot("aaa");
        unnamed.model = model;
        assert!(!holds(&[by("opus")], Some(&unnamed)));
        assert_eq!(
            gap(&[by("opus")], Some(&unnamed)),
            Some(ReviewGap::NoReview)
        );
    }
}

#[test]
fn an_alias_and_its_full_name_are_one_model() {
    let row = bot("aaa");
    for author in ["sonnet", "claude-sonnet-5-6", "claude-sonnet-5-6[1m]"] {
        assert!(!holds(&[by(author)], Some(&row)), "{author}");
        assert_eq!(gap(&[by(author)], Some(&row)), Some(ReviewGap::SameModel));
    }
    assert!(holds(&[by("opus")], Some(&row)));
}

#[test]
fn without_a_delegate_record_the_bots_review_stands() {
    let row = bot("aaa");
    let found = reviewed(&[], "agent/x", "aaa", Some(&row));
    assert!(found.no_record && found.author_model.is_none());
    assert!(holds(&[], Some(&row)));
    let other = job(Some("agent/y"), Some("bbb"), Some("sonnet"), (10.0, 20.0));
    let mut reading = by("sonnet");
    reading.write = false;
    assert!(holds(&[other, reading], Some(&row)));
}

#[test]
fn a_record_whose_model_is_unknown_keeps_the_review_from_counting() {
    let row = bot("aaa");
    let unknown = job(Some("agent/x"), None, None, (10.0, 20.0));
    assert!(!holds(std::slice::from_ref(&unknown), Some(&row)));
    assert_eq!(gap(&[unknown], Some(&row)), Some(ReviewGap::AuthorUnknown));
    let later = job(Some("agent/x"), None, Some("opus"), (150.0, 160.0));
    assert_eq!(gap(&[later], Some(&row)), Some(ReviewGap::AuthorUnknown));
}

#[test]
fn the_author_is_the_newest_write_job_on_the_branch_before_the_review() {
    let row = bot("aaa");
    let older = job(Some("agent/x"), None, Some("opus"), (10.0, 20.0));
    let newest = job(Some("agent/x"), None, Some("sonnet"), (30.0, 40.0));
    let after = job(Some("agent/x"), None, Some("haiku"), (150.0, 160.0));
    let records = [newest, older, after];
    let found = reviewed(&records, "agent/x", "aaa", Some(&row));
    assert_eq!(found.author_model.as_deref(), Some("sonnet"));
    assert!(!holds(&records, Some(&row)));
}

#[test]
fn the_job_with_this_head_is_the_author_before_a_newer_one_on_the_branch() {
    let row = bot("aaa");
    let with_head = job(Some("agent/x"), Some("aaa"), Some("opus"), (10.0, 20.0));
    let newer = job(Some("agent/x"), None, Some("gemini-4-carbon"), (30.0, 40.0));
    let after = job(Some("agent/x"), Some("aaa"), Some("haiku"), (150.0, 160.0));
    let records = [with_head.clone(), newer, after];
    let found = reviewed(&records, "agent/x", "aaa", Some(&row));
    assert_eq!(found.author_model.as_deref(), Some("opus"));
    let own = job(Some("agent/x"), None, Some("sonnet"), (30.0, 40.0));
    assert_eq!(
        gap(&[with_head, own], Some(&row)),
        Some(ReviewGap::SameModel)
    );
}

#[test]
fn a_delegate_record_that_names_its_reviewer_at_the_head_still_counts() {
    let mut own = job(Some("agent/x"), Some("aaa"), Some("opus"), (10.0, 20.0));
    own.review = Some(KeptReview {
        by: Some("gemini-4-carbon".into()),
        rounds: 1,
        approved: true,
        ..KeptReview::default()
    });
    assert!(holds(std::slice::from_ref(&own), None));
    let mut same = bot("aaa");
    same.model = Some("claude-opus-5-6".into());
    assert!(holds(std::slice::from_ref(&own), Some(&same)));
    let mut found = bot("aaa");
    found.total = 1;
    assert!(!holds(&[own], Some(&found)));
}

#[test]
fn a_mixed_review_that_is_not_an_approval_counts_over_a_delegated_approval() {
    let mut own = job(Some("agent/x"), Some("aaa"), Some("opus"), (10.0, 20.0));
    own.review = Some(KeptReview {
        by: Some("gemini-4-carbon".into()),
        rounds: 1,
        approved: true,
        ..KeptReview::default()
    });
    let records = std::slice::from_ref(&own);
    let mut high = bot("aaa");
    high.model = None;
    high.verdict = "changes".into();
    high.total = 1;
    high.high = 1;
    assert!(!holds(records, Some(&high)), "a finding");
    let found = reviewed(records, "agent/x", "aaa", Some(&high));
    assert!(!found.approved);
    assert_eq!(found.reviewer_model, None);
    for verdict in ["changes", "not_right", "partial"] {
        let mut other = bot("aaa");
        other.model = None;
        other.verdict = verdict.into();
        assert!(!holds(records, Some(&other)), "{verdict}");
        assert!(!holds(&[], Some(&other)), "{verdict}");
    }
    let mut clean = bot("aaa");
    clean.model = None;
    assert!(holds(records, Some(&clean)), "a mixed approval is no word");
    let mut older = high.clone();
    older.head_sha = "older".into();
    assert!(holds(records, Some(&older)), "another head");
}

#[test]
fn without_a_review_the_author_is_still_named() {
    let found = reviewed(&[by("opus")], "agent/x", "aaa", None);
    assert_eq!(found.author_model.as_deref(), Some("opus"));
    assert_eq!(found.reviewer_model, None);
    assert_eq!(gap(&[by("opus")], None), Some(ReviewGap::NoReview));
}

fn reviewer(model: &str) -> ReviewRow {
    let mut row = bot("aaa");
    row.model = Some(model.into());
    row
}

#[test]
fn the_model_a_review_escalated_to_is_a_writer_too() {
    let mut record = job(Some("agent/x"), Some("aaa"), Some("sonnet"), (10.0, 20.0));
    record.review = Some(KeptReview {
        by: Some("claude-opus-5-6".into()),
        rounds: 1,
        escalated_to: Some("claude-opus-5-6".into()),
        approved: true,
        ..KeptReview::default()
    });
    let records = std::slice::from_ref(&record);
    assert_eq!(gap(records, None), Some(ReviewGap::SameModel));
    assert_eq!(
        gap(records, Some(&reviewer("opus"))),
        Some(ReviewGap::SameModel)
    );
}

fn asked(model: &str, session: Option<&str>, folder: &Path, write: bool, at: f64) -> Delegation {
    let options = Options {
        tool: Tool::Claude,
        prompt: "build it".into(),
        model: Some(model.into()),
        effort: None,
        folder: folder.to_string_lossy().into_owned(),
        out: None,
        write,
        session: session.map(str::to_string),
        timeout: Duration::from_secs(30),
        commands: Vec::new(),
        map: false,
    };
    Delegation::new("parent", "work", &options, at, std::process::id())
}

fn ended(recorder: &Recorder, model: &str, stopped: bool, at: f64) {
    let mut outcome = Outcome::new(Tool::Claude);
    outcome.model = Some(model.into());
    recorder.finish(&outcome, stopped, at);
}

fn head_of(branch: &str, head: &str) -> GitHead {
    GitHead {
        branch: Some(branch.into()),
        head: Some(head.into()),
    }
}

#[test]
fn a_follow_up_keeps_every_earlier_model_branch_and_head() {
    let dir = scratch("writers-follow");
    let folder = dir.join("no-folder");
    let first = Recorder::start(&dir, asked("sonnet", Some("s1"), &folder, true, 10.0), 10.0);
    first.stamp(head_of("agent/x", "old"));
    ended(&first, "sonnet", false, 20.0);
    let next = Recorder::start(&dir, asked("haiku", Some("s1"), &folder, true, 30.0), 30.0);
    next.stamp(head_of("agent/y", "new"));
    ended(&next, "haiku", false, 40.0);
    let records = read_all(&dir);
    assert_eq!(records.len(), 1);
    for (branch, head) in [("agent/x", "aaa"), ("other", "old"), ("agent/y", "new")] {
        for model in ["sonnet", "haiku"] {
            let mut row = reviewer(model);
            row.head_sha = head.into();
            let found = reviewed(&records, branch, head, Some(&row));
            assert_eq!(
                review_gap(&facts(&found)),
                Some(ReviewGap::SameModel),
                "{branch} {head} {model}"
            );
        }
    }
}

#[test]
fn a_read_only_follow_up_does_not_erase_the_writer() {
    let dir = scratch("writers-read");
    let folder = dir.join("no-folder");
    let first = Recorder::start(&dir, asked("sonnet", Some("s1"), &folder, true, 10.0), 10.0);
    first.stamp(head_of("agent/x", "aaa"));
    ended(&first, "sonnet", false, 20.0);
    let next = Recorder::start(&dir, asked("haiku", Some("s1"), &folder, false, 30.0), 30.0);
    ended(&next, "haiku", false, 40.0);
    assert_eq!(
        gap(&read_all(&dir), Some(&reviewer("sonnet"))),
        Some(ReviewGap::SameModel)
    );
}

#[test]
fn a_model_the_job_changed_from_is_still_a_writer() {
    let dir = scratch("writers-swap");
    let folder = dir.join("no-folder");
    let run = Recorder::start(&dir, asked("sonnet", None, &folder, true, 10.0), 10.0);
    run.session_known("s1", Some("opus"), None);
    run.stamp(head_of("agent/x", "aaa"));
    ended(&run, "sonnet", false, 20.0);
    assert_eq!(
        gap(&read_all(&dir), Some(&reviewer("opus"))),
        Some(ReviewGap::SameModel)
    );
}

fn repository(tag: &str, branch: &str) -> std::path::PathBuf {
    let dir = scratch(tag);
    for args in [
        vec!["init", "-q", "-b", branch],
        vec!["commit", "-q", "--allow-empty", "-m", "one"],
    ] {
        let done = std::process::Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(["-c", "commit.gpgsign=false"])
            .args(&args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .status()
            .expect("git");
        assert!(done.success(), "git {args:?}");
    }
    dir
}

#[test]
fn a_job_that_still_runs_is_a_writer_not_fully_known() {
    let folder = repository("writers-running-repo", "agent/x");
    let dir = scratch("writers-running");
    let _run = Recorder::start(&dir, asked("opus", None, &folder, true, 10.0), 10.0);
    assert_eq!(
        gap(&read_all(&dir), Some(&reviewer("claude-sonnet-5-6"))),
        Some(ReviewGap::AuthorUnknown)
    );
}

#[test]
fn a_job_that_was_killed_is_a_writer_not_fully_known() {
    let killed: [fn(&mut Delegation); 3] = [
        |r| {
            r.ended = None;
            r.outcome = None;
        },
        |r| r.outcome = Some(End::Stopped),
        |r| {
            r.outcome = Some(End::Failed);
            r.timed_out = true;
        },
    ];
    for (n, kill) in killed.into_iter().enumerate() {
        let mut record = by("opus");
        kill(&mut record);
        let records = std::slice::from_ref(&record);
        assert_eq!(
            gap(records, Some(&reviewer("claude-sonnet-5-6"))),
            Some(ReviewGap::AuthorUnknown),
            "{n}"
        );
        assert_eq!(
            gap(records, Some(&reviewer("opus"))),
            Some(ReviewGap::SameModel),
            "{n}"
        );
    }
}

#[test]
fn a_follow_up_of_a_killed_job_stays_not_fully_known() {
    let dir = scratch("writers-killed-follow");
    let folder = dir.join("no-folder");
    let first = Recorder::start(&dir, asked("opus", Some("s1"), &folder, true, 10.0), 10.0);
    first.stamp(head_of("agent/x", "old"));
    ended(&first, "opus", true, 20.0);
    let next = Recorder::start(&dir, asked("haiku", Some("s1"), &folder, true, 30.0), 30.0);
    next.stamp(head_of("agent/x", "aaa"));
    ended(&next, "haiku", false, 40.0);
    assert_eq!(
        gap(&read_all(&dir), Some(&reviewer("claude-sonnet-5-6"))),
        Some(ReviewGap::AuthorUnknown)
    );
}

fn asked_for_changes() -> Option<Ended> {
    Some(Ended::Changes(Reviewed {
        by: Some("gemini-4-carbon".into()),
        findings: "- a.rs:3 misses a test".into(),
        summary: "changes requested by gemini-4-carbon".into(),
    }))
}

fn looped(next: Option<Ended>, fix_is_killed: bool) -> ReviewNote {
    let mut gates = vec![asked_for_changes(), next].into_iter();
    let mut state = || None;
    let mut gate = |_: &_| gates.next().unwrap_or(None);
    let mut fix = |_: String| {
        let mut outcome = Outcome::new(Tool::Claude);
        outcome.timed_out = fix_is_killed;
        outcome.error = fix_is_killed.then(String::new);
        outcome
    };
    let mut escalate = |_: String| None;
    drive(
        3,
        Some("opus"),
        Steps {
            state: &mut state,
            gate: &mut gate,
            fix: &mut fix,
            escalate: &mut escalate,
        },
    )
    .note
    .expect("a note")
}

fn approved_after(note: &ReviewNote) -> bool {
    let mut record = job(Some("agent/x"), Some("aaa"), Some("opus"), (10.0, 20.0));
    record.review = Some(KeptReview::of(note));
    review_of(&[record], "agent/x", "aaa").approved
}

#[test]
fn a_request_for_changes_is_never_an_approval_whatever_becomes_of_the_next_round() {
    let skipped = Some(Ended::Skipped("by the author".into()));
    for (name, next, killed) in [
        ("skipped", skipped, false),
        ("stalled", None, false),
        ("checks only", Some(Ended::Green), false),
        ("killed", None, true),
    ] {
        assert!(!approved_after(&looped(next, killed)), "{name}");
    }
    let approved = Some(Ended::Approved("gemini-4-carbon".into()));
    assert!(approved_after(&looped(approved, false)));
}

#[test]
fn a_record_that_does_not_say_approved_is_not_an_approval() {
    let mut record = job(Some("agent/x"), Some("aaa"), Some("opus"), (10.0, 20.0));
    record.review = Some(
        serde_json::from_str::<KeptReview>(r#"{"by":"gemini-4-carbon","findings":"","rounds":1}"#)
            .expect("an old record reads"),
    );
    let found = review_of(&[record], "agent/x", "aaa");
    assert_eq!(found.reviewer_model.as_deref(), Some("gemini-4-carbon"));
    assert!(!found.approved);
}
