use super::*;
use crate::bots_first_asks::tests as first_asks;
use crate::bots_ports::FakeClock;
use crate::bots_review_ports::FakeDelegate;
use crate::bots_review_real::RealReviewer;
use notchling_engine::delegate::options::Tool;
use notchling_work::bots::proof::{CheckKind, CheckPart, CheckResult};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

const MERGE: &str = r#"{"verdict":"merge","findings":[]}"#;
const CHANGES: &str = r#"{"verdict":"changes","findings":[{"file":"a.rs","line":2,"claim":"c","evidence":"e","severity":"high"},{"file":"a.rs","line":3,"claim":"c","evidence":"e","severity":"low"}]}"#;

fn pick(tool: &str, model: &str) -> Pick {
    (tool.into(), model.into(), "high".into())
}

fn writer(model: &str) -> ModelPick {
    ModelPick {
        tool: "agy".into(),
        model: model.into(),
        effort: "high".into(),
    }
}

struct Rig {
    delegate: Arc<FakeDelegate>,
    store: Arc<BotStore>,
    reviewer: StepReviewer,
    pub dir: PathBuf,
    cancel: CancelToken,
}

impl Rig {
    fn new(delegate: FakeDelegate) -> Rig {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("nl-rev-step-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let delegate = Arc::new(delegate);
        let store = Arc::new(BotStore::in_memory_for_tests());
        let cancel = CancelToken::new();
        let reviewer = StepReviewer::new(
            delegate.clone(),
            store.clone(),
            Arc::new(OutputStore::new(&dir)),
            FakeClock::at(1_000),
            cancel.clone(),
        );
        Rig {
            delegate,
            store,
            reviewer,
            dir,
            cancel,
        }
    }

    fn standard() -> Rig {
        Rig::new(
            FakeDelegate::default()
                .with_picks("review-final", &[pick("claude", "opus-x")])
                .with_picks("review", &[pick("agy", "gemini-r")]),
        )
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn request(head: &str, diff: &str, writer_model: &str) -> StepReviewRequest {
    StepReviewRequest {
        item: crate::bots_build_ports::BuildItem {
            organization: "Personal".into(),
            project: "p1".into(),
            item: "w1".into(),
            run: Some("run1".into()),
        },
        base: "base0".into(),
        head: head.into(),
        diff: diff.into(),
        spec: "Add a flag".into(),
        checks: vec![ProofCheck {
            kind: CheckKind::Full,
            node: "m1".into(),
            result: CheckResult::Pass,
            ms: 5,
            log: "SECRET LOG TEXT".into(),
            again: Vec::new(),
            excused: Vec::new(),
            missing: Vec::new(),
            part: None,
        }],
        writer: writer(writer_model),
    }
}

#[test]
fn review_step_takes_review_final_first() {
    let rig = Rig::standard();
    rig.delegate.reply(Ok(MERGE.into()));
    let done = rig
        .reviewer
        .review(request("h1", "+x\n", "gemini-w"))
        .expect("reviewed");
    assert_eq!(done.pick.tool, "claude");
    assert_eq!(done.pick.model, "opus-x");
    assert_eq!(rig.delegate.asked()[0].0, pick("claude", "opus-x"));
}

#[test]
fn review_step_claims_under_the_role_that_gave_the_pick() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let claims = |new_choice: bool| {
        let make = first_asks::beside(root, Tool::Codex, new_choice);
        first_asks::at(root, 0.0);
        let (call, told) = first_asks::taken_meanwhile();
        let real = RealReviewer::with_deps(first_asks::folders(root), make, root.join("work"));
        (Arc::new(real.with_account(call)), told)
    };
    let (real, told) = claims(true);
    let reviewer = StepReviewer::new(
        real,
        Arc::new(BotStore::in_memory_for_tests()),
        Arc::new(OutputStore::new(root)),
        FakeClock::at(1_000),
        CancelToken::new(),
    );
    let failed = reviewer.review(request("h1", "+x\n", "gemini-w"));
    assert_eq!(failed.expect_err("no login").reason, "limit");
    assert_eq!(told.lock().unwrap()[0]["role"], "review-final");

    let (real, told) = claims(false);
    let own = pick("claude", "opus");
    let failed = real.ask_as("review-final", &own, "review", &CancelToken::new());
    assert!(failed.is_err());
    assert_eq!(told.lock().unwrap()[0]["role"], "review", "as before");
}

#[test]
fn review_step_never_offers_a_tool_that_cannot_review_without_running_commands() {
    let rig =
        Rig::new(FakeDelegate::default().with_picks("review-final", &[pick("codex", "gpt-x")]));
    let failure = rig
        .reviewer
        .review(request("h1", "+x\n", "gemini-w"))
        .unwrap_err();
    assert_eq!(failure.reason, "no_pick");
    assert!(rig.delegate.asked().is_empty());
}

#[test]
fn review_step_never_uses_the_writers_model_and_falls_back_to_the_review_role() {
    let rig = Rig::standard();
    rig.delegate.reply(Ok(MERGE.into()));
    let done = rig
        .reviewer
        .review(request("h1", "+x\n", "OPUS-X"))
        .expect("reviewed");
    assert_eq!(done.pick.model, "gemini-r");
    assert!(rig.delegate.asked().iter().all(|(p, _)| p.1 != "opus-x"));
}

#[test]
fn review_step_with_only_the_writers_model_has_no_pick_and_asks_nothing() {
    let rig = Rig::new(
        FakeDelegate::default()
            .with_picks("review-final", &[pick("agy", "gemini-w")])
            .with_picks("review", &[pick("agy", "gemini-w")]),
    );
    let failure = rig
        .reviewer
        .review(request("h1", "+x\n", "gemini-w"))
        .unwrap_err();
    assert_eq!(failure.reason, "no_pick");
    assert!(rig.delegate.asked().is_empty());
}

#[test]
fn review_step_counts_findings_and_keeps_the_verdict() {
    let rig = Rig::standard();
    rig.delegate.reply(Ok(CHANGES.into()));
    let done = rig
        .reviewer
        .review(request("h1", "+x\n", "gemini-w"))
        .expect("reviewed");
    assert_eq!(done.verdict, ReviewVerdict::Changes);
    assert_eq!(done.findings, FindingCounts { must: 1, should: 1 });
    assert!(done.output.is_some());
    assert_eq!(
        done.notes,
        vec!["a.rs:2 c (e)".to_string(), "a.rs:3 c (e)".to_string()]
    );
    rig.delegate.reply(Ok(MERGE.into()));
    let merged = rig
        .reviewer
        .review(request("h2", "+y\n", "gemini-w"))
        .expect("reviewed");
    assert_eq!(merged.verdict, ReviewVerdict::Merge);
    assert_eq!(merged.findings, FindingCounts { must: 0, should: 0 });
}

#[test]
fn review_step_prompt_holds_the_spec_the_check_names_and_the_diff_but_no_log_text() {
    let rig = Rig::standard();
    rig.delegate.reply(Ok(MERGE.into()));
    rig.reviewer
        .review(request("h1", "+first change\n", "gemini-w"))
        .expect("reviewed");
    let prompt = rig.delegate.asked().remove(0).1;
    assert!(prompt.contains("Add a flag"));
    assert!(prompt.contains("+first change"));
    assert!(prompt.contains("full pass on m1"));
    assert!(prompt.contains("from base0 to h1"));
    assert!(!prompt.contains("SECRET LOG TEXT"));
}

#[test]
fn review_step_re_review_sends_only_the_fix_diff() {
    let rig = Rig::standard();
    rig.delegate.reply(Ok(CHANGES.into()));
    rig.delegate.reply(Ok(MERGE.into()));
    rig.reviewer
        .review(request("h1", "+first change\n", "gemini-w"))
        .expect("first");
    let mut again = request("h2", "+the fix\n", "gemini-w");
    again.base = "h1".into();
    rig.reviewer.review(again).expect("second");
    let asked = rig.delegate.asked();
    assert!(asked[1].1.contains("+the fix"));
    assert!(!asked[1].1.contains("+first change"));
    assert!(asked[1].1.contains("from h1 to h2"));
}

#[test]
fn review_step_a_reply_that_cannot_be_read_is_asked_again_once_then_fails() {
    let rig = Rig::standard();
    rig.delegate.reply(Ok("sounds good".into()));
    rig.delegate.reply(Ok(MERGE.into()));
    assert!(rig
        .reviewer
        .review(request("h1", "+x\n", "gemini-w"))
        .is_ok());
    assert_eq!(rig.delegate.asked().len(), 2);

    let rig = Rig::standard();
    for _ in 0..3 {
        rig.delegate.reply(Ok("sounds good".into()));
    }
    rig.delegate
        .reply(Ok(r#"{"verdict":"not_right","findings":[]}"#.into()));
    let failure = rig
        .reviewer
        .review(request("h1", "+x\n", "gemini-w"))
        .unwrap_err();
    assert_eq!(failure.reason, "unparsable");
    assert_eq!(rig.delegate.asked().len(), 4);
    assert!(!rig.store.has_head_review("p1", "h1").unwrap());
}

#[test]
fn review_step_the_second_tool_has_its_turn_after_replies_nobody_can_read() {
    let rig = Rig::standard();
    rig.delegate.reply(Ok("sounds good".into()));
    rig.delegate.reply(Ok("sounds good".into()));
    rig.delegate.reply(Ok(MERGE.into()));
    let done = rig
        .reviewer
        .review(request("h1", "+x\n", "gemini-w"))
        .expect("reviewed");
    assert_eq!(done.pick.model, "gemini-r");
    assert_eq!(rig.delegate.asked().len(), 3);
}

#[test]
fn review_step_an_unreadable_reply_is_never_left_to_wait_for_a_limit() {
    let limit = ReviewError::Limit { resets_at: 9 };
    let no = || Ok("no".into());
    let cases = [
        vec![no(), no(), Err(limit.clone())],
        vec![no(), Err(limit.clone()), Err(limit)],
    ];
    for replies in cases {
        let rig = Rig::standard();
        for reply in replies {
            rig.delegate.reply(reply);
        }
        let failure = rig
            .reviewer
            .review(request("h1", "+x\n", "gemini-w"))
            .unwrap_err();
        assert_eq!(failure.reason, "unparsable");
        assert_eq!(rig.delegate.asked().len(), 3);
    }
}

#[test]
fn review_step_three_paid_replies_that_read_like_a_limit_end_the_head() {
    let rig = Rig::standard();
    let wall = ReviewError::ReplyLimit { resets_at: 9 };
    for _ in 0..3 {
        rig.delegate.reply(Err(wall.clone()));
    }
    let reason = |head: &str| {
        let asked = rig.reviewer.review(request(head, "+x\n", "gemini-w"));
        asked.unwrap_err().reason
    };
    assert_eq!(reason("h1"), "limit");
    assert_eq!(reason("h1"), "walled");
    assert_eq!(reason("h1"), "walled");
    assert_eq!(rig.delegate.asked().len(), 3);
    let used = rig.store.quota_used("project:p1", QUOTA_KIND, 1_000);
    assert_eq!(used.unwrap(), 3);

    rig.delegate.reply(Err(wall));
    rig.delegate.reply(Ok(MERGE.into()));
    assert!(rig
        .reviewer
        .review(request("h2", "+y\n", "gemini-w"))
        .is_ok());
}

#[test]
fn review_step_a_limit_or_a_stop_or_a_failure_ends_the_step_with_its_reason() {
    let limit = ReviewError::Limit { resets_at: 9 };
    let wall = ReviewError::ReplyLimit { resets_at: 9 };
    let cases = [
        (vec![limit.clone(), limit.clone()], "limit"),
        (vec![wall.clone(), wall], "limit"),
        (vec![ReviewError::Cancelled], "cancelled"),
        (vec![ReviewError::Failed, ReviewError::Failed], "failed"),
        (vec![ReviewError::Failed, limit.clone()], "failed"),
        (vec![limit, ReviewError::Failed], "failed"),
    ];
    for (errors, reason) in cases {
        let rig = Rig::standard();
        let asked = errors.len();
        for error in errors {
            rig.delegate.reply(Err(error));
        }
        let failure = rig
            .reviewer
            .review(request("h1", "+x\n", "gemini-w"))
            .unwrap_err();
        assert_eq!(failure.reason, reason);
        assert_eq!(rig.delegate.asked().len(), asked);
    }
}

#[test]
fn review_step_the_second_tool_reviews_when_the_first_fails() {
    let rig = Rig::standard();
    rig.delegate.reply(Err(ReviewError::Failed));
    rig.delegate.reply(Ok(MERGE.into()));
    let done = rig
        .reviewer
        .review(request("h1", "+x\n", "gemini-w"))
        .expect("reviewed");
    assert_eq!(done.pick.model, "gemini-r");
    assert_eq!(rig.delegate.asked().len(), 2);
}

#[test]
fn review_step_a_failure_before_the_daily_cap_still_counts_as_a_failure() {
    let rig = Rig::standard();
    for _ in 0..REVIEW_DAILY_CAP - 1 {
        rig.store
            .take_quota("project:p1", QUOTA_KIND, REVIEW_DAILY_CAP, 1_000)
            .unwrap();
    }
    rig.delegate.reply(Err(ReviewError::Failed));
    let failure = rig
        .reviewer
        .review(request("h1", "+x\n", "gemini-w"))
        .unwrap_err();
    assert_eq!(failure.reason, "failed");
    assert_eq!(rig.delegate.asked().len(), 1);
}

#[test]
fn review_step_a_wall_in_the_reply_text_is_a_limit_not_a_parse_failure() {
    let rig = Rig::standard();
    let wall = "Individual quota reached. Resets in 134h";
    rig.delegate.reply(Ok(wall.into()));
    rig.delegate.reply(Ok(wall.into()));
    let failure = rig
        .reviewer
        .review(request("h1", "+x\n", "gemini-w"))
        .unwrap_err();
    assert_eq!(failure.reason, "limit");
    assert_eq!(rig.delegate.asked().len(), 2);
}

#[test]
fn review_step_a_stopped_run_asks_nothing() {
    let rig = Rig::standard();
    rig.cancel.cancel();
    let failure = rig
        .reviewer
        .review(request("h1", "+x\n", "gemini-w"))
        .unwrap_err();
    assert_eq!(failure.reason, "cancelled");
    assert!(rig.delegate.asked().is_empty());
}

#[test]
fn review_step_shares_the_daily_cap_with_the_pull_request_reviews() {
    let rig = Rig::standard();
    for _ in 0..REVIEW_DAILY_CAP - 1 {
        assert!(rig
            .store
            .take_quota("project:p1", QUOTA_KIND, REVIEW_DAILY_CAP, 1_000)
            .unwrap());
    }
    rig.delegate.reply(Ok(MERGE.into()));
    assert!(rig
        .reviewer
        .review(request("h1", "+x\n", "gemini-w"))
        .is_ok());
    let failure = rig
        .reviewer
        .review(request("h2", "+y\n", "gemini-w"))
        .unwrap_err();
    assert_eq!(failure.reason, "capped");
    assert_eq!(rig.delegate.asked().len(), 1);
    assert!(rig
        .store
        .take_quota("project:p2", QUOTA_KIND, REVIEW_DAILY_CAP, 1_000)
        .unwrap());
}

#[test]
fn review_step_a_retry_after_a_bad_reply_spends_a_second_review_of_the_day() {
    let rig = Rig::standard();
    for _ in 0..REVIEW_DAILY_CAP - 1 {
        rig.store
            .take_quota("project:p1", QUOTA_KIND, REVIEW_DAILY_CAP, 1_000)
            .unwrap();
    }
    rig.delegate.reply(Ok("no".into()));
    let failure = rig
        .reviewer
        .review(request("h1", "+x\n", "gemini-w"))
        .unwrap_err();
    assert_eq!(failure.reason, "capped");
    assert_eq!(rig.delegate.asked().len(), 1);
}

#[test]
fn review_step_records_the_head_so_the_poller_can_skip_it() {
    let rig = Rig::standard();
    rig.delegate.reply(Ok(CHANGES.into()));
    assert!(!rig.store.has_head_review("p1", "h1").unwrap());
    rig.reviewer
        .review(request("h1", "+x\n", "gemini-w"))
        .expect("reviewed");
    assert!(rig.store.has_head_review("p1", "h1").unwrap());
    assert!(rig.store.undigested_reviews("p1").unwrap().is_empty());
}

#[test]
fn review_step_checks_are_named_by_kind_result_and_node_only() {
    let text = checks_summary(&request("h", "d", "w").checks);
    assert_eq!(text, "full pass on m1");
    let mut checks = request("h", "d", "w").checks;
    checks[0].excused = vec!["net::port".into(), "net::other".into()];
    checks[0].again = vec!["net::slow".into()];
    checks[0].missing = vec!["cargo-deny".into()];
    assert_eq!(
        checks_summary(&checks),
        "full pass on m1; 2 tests also fail without this change, so they did not count: \
         net::port, net::other; 1 test failed, then passed when run again: net::slow; \
         not on that machine, so not run: cargo-deny"
    );
    checks[0].missing = Vec::new();
    checks[0].excused = (0..2_000).map(|n| format!("t{n:04}")).collect();
    checks[0].part = Some(CheckPart {
        crates: vec!["a".into(), "b".into()],
        wide: false,
        all: false,
    });
    let text = checks_summary(&checks);
    assert!(text.contains("The tests of 2 crates ran on m1"), "{text}");
    assert!(text.contains("2,000 tests also fail") && text.contains("t0009, …"));
    assert!(!text.contains("t0010"), "{text}");
}
