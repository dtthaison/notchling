use super::*;
use crate::bots_review::{pull_quota_who, OneReview, PULL_DAILY_CAP, PULL_QUOTA_KIND};
use crate::bots_review_ports::{ReviewError, ReviewRequest};
use notchling_work::bots::review_post::{HeadMemo, Seen, POST_DAILY_CAP};
use notchling_work::github::Error;

const REVIEWS: &str = "/pulls/7/reviews";
const PULL_7: &str = "repos/octo/hello/pulls/7";
const MINUTE: i64 = 60_000;

fn timeline_asks(rig: &Rig) -> usize {
    rig.github
        .transport()
        .requests()
        .iter()
        .filter(|r| r.key().contains("/timeline"))
        .count()
}

struct Crashed;

impl AfterReview for Crashed {
    fn reviewed(&self, _: &Done<'_>) -> PostRecord {
        PostRecord::default()
    }
}

struct Pausing {
    store: Arc<BotStore>,
    inner: FakeReviewer,
}

impl Reviewer for Pausing {
    fn review(
        &self,
        request: &ReviewRequest,
        cancel: &CancelToken,
    ) -> Result<Reviewed, ReviewError> {
        self.store.set_paused(Some("p1"), true).unwrap();
        self.inner.review(request, cancel)
    }
}

#[test]
fn a_bad_gateway_on_the_first_post_is_posted_once_on_a_later_tick() {
    let rig = Rig::new(true);
    rig.serve("octo", &[], &diff("src/a.rs", 3));
    rig.write.fail_next("POST", REVIEWS, 502);
    let reviewer = Arc::new(FakeReviewer::new(vec![Ok(reply("claim"))]));
    let heads = rig.heads(reviewer.clone());
    rig.tick(&heads, "r1");
    let record = rig.record().unwrap();
    assert_eq!(record.state, FAILED);
    assert_eq!(record.tries, 1);
    assert_eq!(record.next_ms, 5_000 + RETRY_FIRST_MS);
    rig.tick(&heads, "r2");
    assert_eq!(rig.posts(), 1);
    rig.clock.advance(5 * MINUTE);
    rig.tick(&heads, "r3");
    rig.clock.advance(60 * MINUTE);
    rig.tick(&heads, "r4");
    assert_eq!(rig.posts(), 2);
    assert_eq!(rig.write.reviews().len(), 1);
    assert!(rig.record().unwrap().posted());
    assert_eq!(reviewer.calls().len(), 1);
}

#[test]
fn a_post_that_keeps_failing_backs_off_and_settles_with_one_notice() {
    let rig = Rig::new(true);
    rig.serve("octo", &[], &diff("src/a.rs", 3));
    for _ in 0..8 {
        rig.write.fail_next("POST", REVIEWS, 502);
    }
    let reviewer = Arc::new(FakeReviewer::new(vec![Ok(reply("claim"))]));
    let heads = rig.heads(reviewer.clone());
    rig.tick(&heads, "r0");
    let mut waits = Vec::new();
    for n in 1..10 {
        let record = rig.record().unwrap();
        if record.settled {
            break;
        }
        waits.push(record.next_ms - rig.clock.now_ms());
        rig.clock.set(record.next_ms);
        rig.tick(&heads, &format!("r{n}"));
    }
    assert_eq!(
        waits,
        vec![5 * MINUTE, 10 * MINUTE, 20 * MINUTE, 40 * MINUTE]
    );
    let record = rig.record().unwrap();
    assert_eq!(record.state, FAILED);
    assert_eq!(record.tries, RETRY_MAX);
    assert_eq!(rig.posts(), RETRY_MAX as usize);
    rig.clock.advance(24 * 60 * MINUTE);
    rig.tick(&heads, "late");
    assert_eq!(rig.posts(), RETRY_MAX as usize);
    let raised = rig.raised.lock().unwrap().clone();
    assert_eq!(raised.len(), 1);
    assert!(raised[0].starts_with(FAILED_PREFIX));
    assert_eq!(reviewer.calls().len(), 1);
}

#[test]
fn a_post_held_by_the_daily_cap_goes_out_after_the_cap_resets() {
    let rig = Rig::new(true);
    rig.serve("octo", &[], &diff("src/a.rs", 3));
    for _ in 0..POST_DAILY_CAP {
        assert!(rig
            .store
            .take_quota("review-post:p1", "reviews", POST_DAILY_CAP, 5_000)
            .unwrap());
    }
    let reviewer = Arc::new(FakeReviewer::new(vec![Ok(reply("claim"))]));
    let heads = rig.heads(reviewer.clone());
    rig.tick(&heads, "r1");
    let record = rig.record().unwrap();
    assert_eq!(record.state, HELD);
    assert_eq!(record.reason.as_deref(), Some("review_cap"));
    assert_eq!(record.tries, 0);
    rig.clock.advance(60 * MINUTE);
    rig.tick(&heads, "r2");
    assert_eq!(rig.posts(), 0);
    rig.clock.set(record.next_ms);
    rig.tick(&heads, "r3");
    assert_eq!(rig.posts(), 1);
    assert!(rig.record().unwrap().posted());
    assert_eq!(reviewer.calls().len(), 1);
}

#[test]
fn a_crash_between_saving_and_posting_is_posted_on_the_next_tick() {
    let rig = Rig::new(true);
    rig.serve("octo", &[], &diff("src/a.rs", 3));
    let first = Arc::new(FakeReviewer::new(vec![Ok(reply("claim"))]));
    let crashed = rig.bare(first.clone());
    crashed.bind_after(Arc::new(Crashed));
    rig.tick(&crashed, "r1");
    assert_eq!(rig.record().unwrap().state, PENDING);
    assert_eq!(rig.posts(), 0);
    let second = Arc::new(FakeReviewer::new(Vec::new()));
    let restarted = rig.heads(second.clone());
    rig.tick(&restarted, "r2");
    assert_eq!(rig.posts(), 1);
    assert!(rig.record().unwrap().posted());
    let body = rig.write.reviews()[0]["body"].as_str().unwrap().to_string();
    assert!(body.contains("gemini"), "{body}");
    assert_eq!(first.calls().len(), 1);
    assert!(second.calls().is_empty());
}

#[test]
fn a_manual_run_on_a_head_whose_post_failed_posts_it_without_a_model_call() {
    let rig = Rig::new(true);
    let route = format!("{PULLS}/7");
    let t = rig.github.transport();
    t.ok(PULLS, &pulls_json(7, "octo", &[]), None);
    let text = diff("src/a.rs", 3);
    for body in [
        &one_pull_json(),
        &text,
        &one_pull_json(),
        &one_pull_json(),
        &text,
    ] {
        t.ok(&route, body, None);
    }
    t.ok(
        "repos/octo/hello/contents/AGENTS.md?ref=main",
        "rules",
        None,
    );
    rig.write.fail_next("POST", REVIEWS, 502);
    let reviewer = Arc::new(FakeReviewer::new(vec![Ok(reply("claim"))]));
    let heads = rig.heads(reviewer.clone());
    let ctx = rig.ctx("one");
    let cancel = CancelToken::new();
    assert_eq!(heads.review_one(&ctx, &cancel, 7), OneReview::Reviewed);
    assert_eq!(rig.record().unwrap().state, FAILED);
    assert_eq!(heads.review_one(&ctx, &cancel, 7), OneReview::Reviewed);
    assert!(rig.record().unwrap().posted());
    assert_eq!(rig.write.reviews().len(), 1);
    assert_eq!(reviewer.calls().len(), 1);
}

#[test]
fn a_pause_during_the_model_call_holds_the_post_until_resumed() {
    let rig = Rig::new(true);
    rig.serve("octo", &[], &diff("src/a.rs", 3));
    rig.store
        .upsert_instance(&rig.ctx("setup").instance)
        .unwrap();
    let pausing = Arc::new(Pausing {
        store: rig.store.clone(),
        inner: FakeReviewer::new(vec![Ok(reply("claim"))]),
    });
    let heads = rig.bare(pausing.clone());
    heads.bind_after(rig.poster());
    rig.tick(&heads, "r1");
    let record = rig.record().unwrap();
    assert_eq!(record.state, HELD);
    assert_eq!(record.reason.as_deref(), Some("paused"));
    assert_eq!(rig.posts(), 0);
    rig.store.set_paused(Some("p1"), false).unwrap();
    rig.clock.advance(5 * MINUTE);
    rig.tick(&heads, "r2");
    assert_eq!(rig.posts(), 1);
    assert_eq!(pausing.inner.calls().len(), 1);
}

#[test]
fn a_pull_request_reviewed_six_times_today_gets_no_seventh() {
    let rig = Rig::new(true);
    rig.serve("octo", &[], &diff("src/a.rs", 3));
    let who = pull_quota_who("p1", "octo/hello", 7);
    for _ in 0..PULL_DAILY_CAP {
        assert!(rig
            .store
            .take_quota(&who, PULL_QUOTA_KIND, PULL_DAILY_CAP, 5_000)
            .unwrap());
    }
    let reviewer = Arc::new(FakeReviewer::new(vec![Ok(reply("claim"))]));
    let heads = rig.heads(reviewer.clone());
    rig.tick(&heads, "r1");
    assert!(reviewer.calls().is_empty());
    assert_eq!(
        rig.store
            .quota_used("project:p1", "review.model", 5_000)
            .unwrap(),
        0
    );
    let fresh = Rig::new(true);
    fresh.serve("octo", &[], &diff("src/a.rs", 3));
    let reviewer = Arc::new(FakeReviewer::new(vec![Ok(reply("claim"))]));
    fresh.tick(&fresh.heads(reviewer.clone()), "r1");
    assert_eq!(reviewer.calls().len(), 1);
    assert_eq!(
        fresh
            .store
            .quota_used(&who, PULL_QUOTA_KIND, 5_000)
            .unwrap(),
        1
    );
}

#[test]
fn a_stranger_label_is_checked_once_per_head_until_the_pull_changes() {
    let rig = Rig::new(true);
    rig.serve("stranger", &["notchling:review"], &diff("src/a.rs", 3));
    rig.labeled_by("stranger");
    let reviewer = Arc::new(FakeReviewer::new(vec![Ok(reply("claim"))]));
    let heads = rig.heads(reviewer.clone());
    rig.tick(&heads, "r1");
    rig.tick(&heads, "r2");
    assert_eq!(timeline_asks(&rig), 1);
    let edited = pulls_json(7, "stranger", &["notchling:review"])
        .replace("2026-11-28T10:00:00Z", "2026-11-28T11:00:00Z");
    rig.github.transport().ok(PULLS, &edited, None);
    rig.tick(&heads, "r3");
    rig.tick(&heads, "r4");
    assert_eq!(timeline_asks(&rig), 2);
    assert!(reviewer.calls().is_empty());
}

fn stale_memo(rig: &Rig) {
    rig.store
        .put_review_memo(
            "p1",
            "octo/hello",
            7,
            &HeadMemo {
                sha: "2222222222222222222222222222222222222222".into(),
                findings: vec![Seen {
                    file: "src/a.rs".into(),
                    line: 3,
                    hash: "gone".into(),
                    claim: "Old claim".into(),
                    spot: vec!["not-in-the-diff".into()],
                }],
                files: Default::default(),
            },
        )
        .unwrap();
}

#[test]
fn fixed_is_kept_only_for_a_review_that_was_posted() {
    let off = Rig::new(false);
    off.serve("octo", &[], &diff("src/a.rs", 3));
    stale_memo(&off);
    off.tick(
        &off.heads(Arc::new(FakeReviewer::new(vec![Ok(reply("claim"))]))),
        "r1",
    );
    let record = off.record().unwrap();
    assert_eq!(record.state, OFF);
    assert_eq!((record.fixed, record.fixed_since), (0, None));
    let on = Rig::new(true);
    on.serve("octo", &[], &diff("src/a.rs", 3));
    stale_memo(&on);
    on.tick(
        &on.heads(Arc::new(FakeReviewer::new(vec![Ok(reply("claim"))]))),
        "r1",
    );
    let record = on.record().unwrap();
    assert!(record.posted());
    assert_eq!(record.fixed, 1);
    assert_eq!(
        on.store
            .review_memo("p1", "octo/hello", 7)
            .unwrap()
            .unwrap()
            .sha,
        SHA_A
    );
}

#[test]
fn a_rules_file_github_cannot_read_is_said_apart_from_a_missing_one() {
    for (fail, said) in [
        (true, "Could not read `AGENTS.md`"),
        (false, "No `AGENTS.md` on the base branch"),
    ] {
        let rig = Rig::new(true);
        let t = rig.github.transport();
        t.ok(PULLS, &pulls_json(7, "octo", &[]), None);
        t.ok(&format!("{PULLS}/7"), &diff("src/a.rs", 3), None);
        let rules = "repos/octo/hello/contents/AGENTS.md?ref=main";
        if fail {
            t.fail(rules, notchling_work::github::Error::Timeout);
        } else {
            t.status(rules, 404, &[]);
        }
        let heads = rig.heads(Arc::new(FakeReviewer::new(vec![Ok(reply("claim"))])));
        rig.tick(&heads, "r1");
        let body = rig.write.reviews()[0]["body"].as_str().unwrap().to_string();
        assert!(body.contains(said), "{body}");
    }
}

fn failed_first_post(rig: &Rig) -> ReviewHeads {
    rig.serve("octo", &[], &diff("src/a.rs", 3));
    rig.write.fail_next("POST", REVIEWS, 502);
    let heads = rig.heads(Arc::new(FakeReviewer::new(vec![Ok(reply("claim"))])));
    rig.tick(&heads, "r1");
    let record = rig.record().unwrap();
    assert_eq!(record.state, FAILED);
    assert!(!record.settled);
    heads
}

fn later_heads(rig: &Rig, github: &Arc<FakeGitHub>) -> ReviewHeads {
    let seen: Arc<dyn GitHub> = github.clone();
    let heads = ReviewHeads::new(
        seen,
        Arc::new(FakeReviewer::new(Vec::new())),
        Arc::new(OutputStore::new(&rig.dir)),
    );
    heads.bind_after(rig.poster());
    heads
}

#[test]
fn a_due_post_whose_pull_is_beyond_the_first_page_is_still_posted() {
    let rig = Rig::new(true);
    failed_first_post(&rig);
    let github = Arc::new(FakeGitHub::fake());
    let t = github.transport();
    t.ok(PULLS, "[]", None);
    t.ok(PULL_7, &one_pull_json(), None);
    t.ok(&format!("{PULL_7}{DIFF_ROUTE}"), &diff("src/a.rs", 3), None);
    t.ok(
        "repos/octo/hello/contents/AGENTS.md?ref=main",
        "rules",
        None,
    );
    let heads = later_heads(&rig, &github);
    rig.clock.set(rig.record().unwrap().next_ms);
    rig.tick(&heads, "r2");
    let record = rig.record().unwrap();
    assert!(record.posted(), "{record:?}");
    assert_eq!(rig.write.reviews().len(), 1);
}

#[test]
fn a_due_post_whose_pull_cannot_be_read_ends_failed_after_the_retry_limit() {
    let rig = Rig::new(true);
    failed_first_post(&rig);
    let github = Arc::new(FakeGitHub::fake());
    let t = github.transport();
    t.fail(PULLS, Error::Unavailable("down"));
    t.fail(PULL_7, Error::Unavailable("down"));
    let heads = later_heads(&rig, &github);
    let mut waits = Vec::new();
    for n in 0..10 {
        let record = rig.record().unwrap();
        if record.settled {
            break;
        }
        waits.push(record.next_ms - rig.clock.now_ms());
        rig.clock.set(record.next_ms);
        rig.tick(&heads, &format!("r{n}"));
    }
    let record = rig.record().unwrap();
    assert!(record.settled, "{record:?}");
    assert_eq!(record.state, FAILED);
    assert_eq!(record.reason.as_deref(), Some("pull_unreadable"));
    assert_eq!(record.tries, RETRY_MAX);
    assert_eq!(
        waits,
        vec![5 * MINUTE, 10 * MINUTE, 20 * MINUTE, 40 * MINUTE]
    );
    let asked = |g: &Arc<FakeGitHub>| {
        g.transport()
            .requests()
            .iter()
            .filter(|r| r.key().ends_with("/pulls/7"))
            .count()
    };
    let before = asked(&github);
    rig.clock.advance(24 * 60 * MINUTE);
    rig.tick(&heads, "late");
    assert_eq!(asked(&github), before);
    let raised = rig.raised.lock().unwrap().clone();
    assert_eq!(raised.len(), 1);
    assert!(raised[0].starts_with(FAILED_PREFIX));
}

fn pull_json_with(field: &str, value: &str) -> String {
    let mut pull: serde_json::Value = serde_json::from_str(&one_pull_json()).unwrap();
    match field {
        "state" => pull["state"] = json!(value),
        _ => pull["head"]["sha"] = json!(value),
    }
    pull.to_string()
}

fn settle(rig: &Rig, heads: &ReviewHeads) {
    for n in 0..10 {
        let record = rig.record().unwrap();
        if record.settled {
            break;
        }
        rig.clock.set(record.next_ms);
        rig.tick(heads, &format!("r{n}"));
    }
}

fn gave_up_once(rig: &Rig, reason: &str) {
    let record = rig.record().unwrap();
    assert!(record.settled, "{record:?}");
    assert_eq!(record.state, FAILED);
    assert_eq!(record.reason.as_deref(), Some(reason));
    assert_eq!(record.tries, RETRY_MAX);
    let raised = rig.raised.lock().unwrap().clone();
    assert_eq!(raised.len(), 1);
    assert!(raised[0].starts_with(FAILED_PREFIX));
    assert_eq!(rig.write.reviews().len(), 0);
}

fn ready_pull(github: &Arc<FakeGitHub>, pull: &str) {
    let t = github.transport();
    t.ok(PULLS, "[]", None);
    t.ok(PULL_7, pull, None);
    t.ok(&format!("{PULL_7}{DIFF_ROUTE}"), &diff("src/a.rs", 3), None);
    t.ok(
        "repos/octo/hello/contents/AGENTS.md?ref=main",
        "rules",
        None,
    );
}

#[test]
fn a_due_post_whose_saved_review_is_gone_ends_failed_after_the_retry_limit() {
    let rig = Rig::new(true);
    failed_first_post(&rig);
    std::fs::remove_dir_all(&rig.dir).unwrap();
    std::fs::create_dir_all(&rig.dir).unwrap();
    let github = Arc::new(FakeGitHub::fake());
    ready_pull(&github, &one_pull_json());
    let heads = later_heads(&rig, &github);
    settle(&rig, &heads);
    gave_up_once(&rig, "repost_failed");
}

#[test]
fn a_due_post_whose_diff_cannot_be_read_ends_failed_after_the_retry_limit() {
    let rig = Rig::new(true);
    failed_first_post(&rig);
    let github = Arc::new(FakeGitHub::fake());
    let t = github.transport();
    t.ok(PULLS, "[]", None);
    t.ok(PULL_7, &one_pull_json(), None);
    t.fail(&format!("{PULL_7}{DIFF_ROUTE}"), Error::Unavailable("down"));
    let heads = later_heads(&rig, &github);
    settle(&rig, &heads);
    gave_up_once(&rig, "repost_failed");
}

#[test]
fn a_due_post_whose_pull_answers_not_found_is_counted_and_ends_with_a_notice() {
    let rig = Rig::new(true);
    failed_first_post(&rig);
    let github = Arc::new(FakeGitHub::fake());
    let t = github.transport();
    t.ok(PULLS, "[]", None);
    t.fail(PULL_7, Error::NotFound);
    let heads = later_heads(&rig, &github);
    rig.clock.set(rig.record().unwrap().next_ms);
    rig.tick(&heads, "r2");
    let record = rig.record().unwrap();
    assert!(!record.settled, "{record:?}");
    assert_eq!(record.tries, 2);
    settle(&rig, &heads);
    gave_up_once(&rig, "pull_not_found");
}

#[test]
fn a_closed_pull_is_not_posted_to_and_its_post_is_settled() {
    let rig = Rig::new(true);
    failed_first_post(&rig);
    let github = Arc::new(FakeGitHub::fake());
    ready_pull(&github, &pull_json_with("state", "closed"));
    let heads = later_heads(&rig, &github);
    rig.clock.set(rig.record().unwrap().next_ms);
    rig.tick(&heads, "r2");
    let record = rig.record().unwrap();
    assert!(record.settled, "{record:?}");
    assert_eq!(record.reason.as_deref(), Some("closed"));
    assert_eq!(rig.write.reviews().len(), 0);
}

#[test]
fn a_due_post_whose_head_moved_is_settled_without_a_post() {
    let rig = Rig::new(true);
    failed_first_post(&rig);
    let github = Arc::new(FakeGitHub::fake());
    ready_pull(
        &github,
        &pull_json_with("head", "2222222222222222222222222222222222222222"),
    );
    let heads = later_heads(&rig, &github);
    rig.clock.set(rig.record().unwrap().next_ms);
    rig.tick(&heads, "r2");
    let record = rig.record().unwrap();
    assert!(record.settled, "{record:?}");
    assert_eq!(record.reason.as_deref(), Some("moved"));
    assert_eq!(rig.write.reviews().len(), 0);
}

#[test]
fn a_post_another_run_is_sending_is_not_counted_as_a_miss() {
    let rig = Rig::new(true);
    failed_first_post(&rig);
    let github = Arc::new(FakeGitHub::fake());
    ready_pull(&github, &one_pull_json());
    let heads = later_heads(&rig, &github);
    let before = rig.record().unwrap();
    let held = heads.hold_for_tests(("p1".into(), "octo/hello".into(), 7, SHA_A.into()));
    assert!(held.is_some());
    rig.clock.set(before.next_ms);
    rig.tick(&heads, "r2");
    let after = rig.record().unwrap();
    assert_eq!(after.tries, before.tries);
    assert_eq!(after.next_ms, before.next_ms);
    assert!(!after.settled);
    assert_eq!(rig.write.reviews().len(), 0);
}

#[test]
fn a_one_pull_run_on_a_closed_pull_settles_its_post_without_writing() {
    let rig = Rig::new(true);
    failed_first_post(&rig);
    let github = Arc::new(FakeGitHub::fake());
    ready_pull(&github, &pull_json_with("state", "closed"));
    let one = crate::bots_review::poll::OneHead::new(Arc::new(later_heads(&rig, &github)), 7);
    let out = one.run(rig.ctx("one"), CancelToken::new());
    assert_eq!(out, RecipeOutcome::Blocked);
    let record = rig.record().unwrap();
    assert!(record.settled, "{record:?}");
    assert_eq!(record.reason.as_deref(), Some("closed"));
    assert_eq!(rig.posts(), 1);
    assert_eq!(rig.write.reviews().len(), 0);
}

#[test]
fn a_one_pull_run_on_a_closed_pull_starts_no_review() {
    let rig = Rig::new(true);
    let github = Arc::new(FakeGitHub::fake());
    ready_pull(&github, &pull_json_with("state", "closed"));
    let reviewer = Arc::new(FakeReviewer::new(vec![Ok(reply("claim"))]));
    let heads: Arc<dyn GitHub> = github.clone();
    let heads = ReviewHeads::new(
        heads,
        reviewer.clone(),
        Arc::new(OutputStore::new(&rig.dir)),
    );
    heads.bind_after(rig.poster());
    let one = crate::bots_review::poll::OneHead::new(Arc::new(heads), 7);
    let out = one.run(rig.ctx("one"), CancelToken::new());
    assert_eq!(out, RecipeOutcome::Blocked);
    assert!(reviewer.calls().is_empty());
    assert_eq!(rig.posts(), 0);
}

#[test]
fn a_failed_repost_keeps_a_plain_reason() {
    let rig = Rig::new(true);
    failed_first_post(&rig);
    let github = Arc::new(FakeGitHub::fake());
    ready_pull(&github, &one_pull_json());
    let reviewer = Arc::new(FakeReviewer::new(vec![]));
    let heads: Arc<dyn GitHub> = github.clone();
    let heads = ReviewHeads::new(heads, reviewer, Arc::new(OutputStore::new(&rig.dir)));
    let ctx = rig.ctx("repost-fail");
    rig.store.start_run(&ctx.run).unwrap();
    let out = heads.review_one(&ctx, &CancelToken::new(), 7);
    assert_eq!(out, OneReview::Skipped);
    let note = rig
        .store
        .run_note("repost-fail")
        .unwrap()
        .expect("repost failure note");
    assert!(!note.is_empty());
}

#[test]
fn a_review_in_part_is_posted_as_one_on_the_first_try_and_on_a_retry() {
    for fails_once in [false, true] {
        let rig = Rig::new(true);
        let text: String = (0..9).map(|n| diff(&format!("src/f{n}.rs"), 700)).collect();
        rig.serve("octo", &[], &text);
        if fails_once {
            rig.write.fail_next("POST", REVIEWS, 502);
        }
        let reviewer = Arc::new(FakeReviewer::new(vec![Ok(Reviewed {
            findings: Findings {
                verdict: Verdict::Merge,
                findings: Vec::new(),
            },
            model: "gemini".into(),
        })]));
        let heads = rig.heads(reviewer);
        rig.tick(&heads, "r1");
        if fails_once {
            rig.clock.advance(5 * MINUTE);
            rig.tick(&heads, "r2");
        }
        assert!(rig.record().unwrap().posted(), "{fails_once}");
        let posted = rig.write.reviews();
        let body = posted[posted.len() - 1]["body"].as_str().unwrap();
        assert!(
            body.starts_with("Reviewed in part: no problems in what was read.\n"),
            "{fails_once}: {body}"
        );
    }
}
