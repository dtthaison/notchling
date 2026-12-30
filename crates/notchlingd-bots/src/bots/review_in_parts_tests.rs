use super::*;
use crate::bots_review::{pull_quota_who, HEAD_BACKOFF_BASE_MS, PULL_QUOTA_KIND, QUOTA_KIND};
use notchling_work::bots::review::{report, ReportInput};
use notchling_work::github::DIFF_ROUTE;
use serde_json::{json, Value};

const DAY: i64 = 86_400_000;
const FILES: &str = "repos/octo/hello/pulls/7/files?per_page=100";

pub(super) fn block(path: &str, lines: usize) -> String {
    let mut out = format!(
        "diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -1,0 +1,{lines} @@\n"
    );
    for n in 0..lines {
        out.push_str(&format!("+line {n}\n"));
    }
    out
}

pub(super) fn blocks(count: usize, lines: usize) -> String {
    (0..count)
        .map(|n| block(&format!("src/f{n}.rs"), lines))
        .collect()
}

pub(super) fn on(file: &str, severity: Severity, claim: &str) -> Finding {
    Finding {
        file: file.into(),
        line: 1,
        claim: claim.into(),
        evidence: "+line 0".into(),
        severity,
    }
}

pub(super) fn answer(model: &str, findings: Vec<Finding>) -> Result<Reviewed, ReviewError> {
    let verdict = if findings.is_empty() {
        Verdict::Merge
    } else {
        Verdict::Changes
    };
    Ok(Reviewed {
        findings: Findings { verdict, findings },
        model: model.into(),
    })
}

pub(super) fn clean() -> Result<Reviewed, ReviewError> {
    answer("m1", Vec::new())
}

fn one_of(sha: &'static str) -> String {
    let list = pulls_json(&[spec(7, sha)]);
    list[1..list.len() - 1].to_string()
}

pub(super) fn set_up(diff: &str) -> Rig {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.diff(7, diff);
    rig
}

pub(super) fn saved(rig: &Rig) -> (ReviewRow, Value) {
    let row = rig.store.undigested_reviews("p1").unwrap().pop().unwrap();
    let value = serde_json::from_slice(&rig.outputs.read(&row.output).unwrap()).unwrap();
    (row, value)
}

pub(super) fn nothing_saved(rig: &Rig) -> bool {
    rig.store.undigested_reviews("p1").unwrap().is_empty()
}

pub(super) fn used(rig: &Rig) -> (u32, u32) {
    let now = rig.clock.now_ms();
    let pull = pull_quota_who("p1", "octo/hello", 7);
    (
        rig.store.quota_used("project:p1", QUOTA_KIND, now).unwrap(),
        rig.store.quota_used(&pull, PULL_QUOTA_KIND, now).unwrap(),
    )
}

pub(super) fn note(rig: &Rig, run: &str) -> String {
    rig.store.run_note(run).unwrap().unwrap_or_default()
}

pub(super) fn parts_asked(requests: &[ReviewRequest]) -> Vec<(usize, usize)> {
    requests
        .iter()
        .filter_map(|r| r.part.as_ref().map(|p| (p.number, p.of)))
        .collect()
}

#[test]
fn a_pull_that_fits_one_part_is_asked_and_reported_as_before() {
    let diff = format!("{DIFF}{}", block("Cargo.lock", 5));
    let rig = set_up(&diff);
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[Severity::Low])]));
    rig.tick(&rig.recipe(reviewer.clone()), "r1");
    let requests = reviewer.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].diff, diff);
    assert_eq!(requests[0].part, None);
    let findings = reviewed(&[Severity::Low]).unwrap().findings;
    let input = ReportInput {
        repo: "octo/hello",
        number: 7,
        head_sha: SHA_A,
        model: "m1",
        truncated: false,
    };
    let (row, _) = saved(&rig);
    assert_eq!(
        rig.outputs.read(&row.output).unwrap(),
        report(&input, &findings)
    );
    assert_eq!(used(&rig), (1, 1));
}

#[test]
fn five_parts_are_asked_in_turn_and_joined() {
    let rig = set_up(&blocks(5, 700));
    let reviewer = Arc::new(FakeReviewer::new(vec![
        answer("m1", vec![on("src/f0.rs", Severity::Low, "a")]),
        answer(
            "m1",
            vec![
                on("src/f1.rs", Severity::High, "b"),
                on("src/f0.rs", Severity::High, "another part's file"),
            ],
        ),
        clean(),
        answer(
            "m1",
            vec![
                on("src/f3.rs", Severity::Medium, "c"),
                on("src/f3.rs", Severity::Medium, "c"),
            ],
        ),
        clean(),
    ]));
    assert_eq!(
        rig.tick(&rig.recipe(reviewer.clone()), "r1"),
        RecipeOutcome::Issues
    );
    let requests = reviewer.requests();
    assert_eq!(
        parts_asked(&requests),
        vec![(1, 5), (2, 5), (3, 5), (4, 5), (5, 5)]
    );
    assert_eq!(requests[1].diff, block("src/f1.rs", 700));
    assert_eq!(
        requests[1].part.as_ref().unwrap().others,
        vec!["src/f0.rs", "src/f2.rs", "src/f3.rs", "src/f4.rs"]
    );
    let (row, value) = saved(&rig);
    assert_eq!((row.total, row.high, row.medium, row.low), (3, 1, 1, 1));
    assert_eq!(row.verdict, "changes");
    assert!(!row.too_large);
    assert_eq!(row.model.as_deref(), Some("m1"));
    assert_eq!(value["parts"], 5);
    assert_eq!(value["leftOut"], json!([]));
    let claims: Vec<&str> = value["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["claim"].as_str())
        .collect();
    assert_eq!(claims, vec!["b", "c", "a"]);
    assert_eq!(note(&rig, "r1"), "Reviewed #7 in 5 parts.");
    assert_eq!(used(&rig), (5, 5));
}

#[test]
fn a_lock_file_that_made_a_pull_large_is_left_out_and_named() {
    let diff = format!("{}{}", block("src/a.rs", 10), block("Cargo.lock", 900));
    let rig = set_up(&diff);
    let reviewer = Arc::new(FakeReviewer::new(vec![clean()]));
    rig.tick(&rig.recipe(reviewer.clone()), "r1");
    let requests = reviewer.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].part, None);
    assert_eq!(requests[0].diff, block("src/a.rs", 10));
    let (row, value) = saved(&rig);
    assert_eq!(row.verdict, "merge");
    assert_eq!(value["parts"], 1);
    assert_eq!(
        value["leftOut"],
        json!([{"file": "Cargo.lock", "reason": "lock_file"}])
    );
    assert_eq!(
        note(&rig, "r1"),
        "Reviewed #7; 1 file left out (1 lock file)."
    );
}

#[test]
fn what_the_base_branch_lists_as_generated_is_read_last() {
    let diff = [
        block("src/a.rs", 10),
        block("gen/x.rs", 900),
        block("Cargo.lock", 1),
        block("pubspec.lock", 1),
    ]
    .concat();
    let rig = set_up(&diff);
    rig.github.transport().ok(
        "repos/octo/hello/contents/.notchling/delivery.json?ref=main",
        r#"{"version":1,"approvers":["a"],"tiers":{"generated":["gen/**"]}}"#,
        None,
    );
    let reviewer = Arc::new(FakeReviewer::new(vec![clean()]));
    rig.tick(&rig.recipe(reviewer.clone()), "r1");
    let requests = reviewer.requests();
    assert_eq!(parts_asked(&requests), vec![(1, 2), (2, 2)]);
    assert_eq!(requests[0].diff, block("src/a.rs", 10));
    assert_eq!(requests[1].diff, block("gen/x.rs", 900));
    assert_eq!(
        note(&rig, "r1"),
        "Reviewed #7 in 2 parts; 2 files left out (2 lock files)."
    );
}

#[test]
fn a_file_too_long_for_one_part_is_asked_hunk_by_hunk() {
    let head = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n";
    let hunk = |at: usize| {
        let mut out = format!("@@ -{at},0 +{at},500 @@\n");
        for n in 0..500 {
            out.push_str(&format!("+line {n}\n"));
        }
        out
    };
    let diff = format!("{head}{}{}{}", hunk(1), hunk(1000), hunk(2000));
    let rig = set_up(&diff);
    let reviewer = Arc::new(FakeReviewer::new(vec![clean()]));
    rig.tick(&rig.recipe(reviewer.clone()), "r1");
    let requests = reviewer.requests();
    assert_eq!(parts_asked(&requests), vec![(1, 3), (2, 3), (3, 3)]);
    assert_eq!(requests[2].diff, format!("{head}{}", hunk(2000)));
}

#[test]
fn past_eight_parts_the_rest_is_named_and_the_review_is_not_an_approval() {
    let rig = set_up(&blocks(9, 700));
    let reviewer = Arc::new(FakeReviewer::new(vec![clean()]));
    rig.tick(&rig.recipe(reviewer.clone()), "r1");
    assert_eq!(reviewer.calls().len(), 8);
    let (row, value) = saved(&rig);
    assert_eq!(row.verdict, "partial");
    assert!(!row.too_large);
    assert_eq!(value["verdict"], "merge");
    assert_eq!(
        value["leftOut"],
        json!([{"file": "src/f8.rs", "reason": "no_room"}])
    );
    assert_eq!(
        note(&rig, "r1"),
        "Reviewed #7 in 8 parts; 1 file left out (1 past the part limit)."
    );
    assert_eq!(used(&rig), (8, 8));
}

#[test]
fn a_pull_already_past_its_own_daily_count_starts_no_more_that_day() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.list(&[spec(7, SHA_B)], Some("W/\"e2\""));
    rig.diff(7, &blocks(8, 700));
    let reviewer = Arc::new(FakeReviewer::new(vec![clean()]));
    let recipe = rig.recipe(reviewer.clone());
    rig.tick(&recipe, "r1");
    rig.tick(&recipe, "r2");
    assert_eq!(reviewer.calls().len(), 8);
    assert_eq!(used(&rig), (8, 8));
}

#[test]
fn models_that_differ_between_parts_are_both_named_and_neither_stands_for_the_review() {
    let rig = set_up(&blocks(2, 700));
    let reviewer = Arc::new(FakeReviewer::new(vec![
        answer("m1", Vec::new()),
        answer("m2", Vec::new()),
    ]));
    rig.tick(&rig.recipe(reviewer.clone()), "r1");
    let (row, value) = saved(&rig);
    assert_eq!(value["model"], "m1, m2");
    assert_eq!(row.model, None);
}

#[test]
fn a_head_that_moves_between_parts_saves_nothing() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    let route = format!("{PULLS}/7");
    let transport = rig.github.transport();
    transport.ok(&format!("{route}{DIFF_ROUTE}"), &blocks(3, 700), None);
    transport.ok(&route, &one_of(SHA_A), None);
    transport.ok(&route, &one_of(SHA_B), None);
    let reviewer = Arc::new(FakeReviewer::new(vec![clean()]));
    assert_eq!(
        rig.tick(&rig.recipe(reviewer.clone()), "r1"),
        RecipeOutcome::Pass
    );
    assert_eq!(reviewer.calls().len(), 1);
    assert!(nothing_saved(&rig));
    assert_eq!(used(&rig), (1, 1));
}

#[test]
fn a_limit_in_part_three_keeps_two_parts_and_saves_nothing_until_all_are_read() {
    let rig = set_up(&blocks(5, 700));
    let reviewer = Arc::new(FakeReviewer::new(vec![
        answer("m1", vec![on("src/f0.rs", Severity::Low, "a")]),
        clean(),
        Err(ReviewError::Limit { resets_at: 5_000 }),
        clean(),
    ]));
    let recipe = rig.recipe(reviewer.clone());
    assert_eq!(
        rig.tick(&recipe, "r1"),
        RecipeOutcome::LimitHit { resets_at: 5_000 }
    );
    assert!(nothing_saved(&rig));
    assert_eq!(used(&rig), (3, 3));
    assert_eq!(rig.tick(&recipe, "r2"), RecipeOutcome::Issues);
    assert_eq!(
        parts_asked(&reviewer.requests())[3..],
        [(3, 5), (4, 5), (5, 5)]
    );
    let (row, value) = saved(&rig);
    assert_eq!(row.total, 1);
    assert_eq!(value["parts"], 5);
    assert_eq!(used(&rig), (6, 6));
}

#[test]
fn a_part_that_fails_is_retried_with_the_back_off() {
    let rig = set_up(&blocks(3, 700));
    let reviewer = Arc::new(FakeReviewer::new(vec![
        clean(),
        Err(ReviewError::Failed),
        clean(),
    ]));
    let recipe = rig.recipe(reviewer.clone());
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Failed);
    assert!(nothing_saved(&rig));
    assert_eq!(rig.tick(&recipe, "r2"), RecipeOutcome::Pass);
    assert_eq!(reviewer.calls().len(), 2);
    rig.clock.set(1_000 + HEAD_BACKOFF_BASE_MS);
    assert_eq!(rig.tick(&recipe, "r3"), RecipeOutcome::Pass);
    assert_eq!(reviewer.calls().len(), 4);
    assert_eq!(saved(&rig).0.verdict, "merge");
}

struct StopsAfterOne {
    inner: FakeReviewer,
}

impl Reviewer for StopsAfterOne {
    fn review(
        &self,
        request: &ReviewRequest,
        cancel: &CancelToken,
    ) -> Result<Reviewed, ReviewError> {
        cancel.cancel();
        self.inner.review(request, cancel)
    }
}

#[test]
fn a_cancel_is_seen_before_the_next_part() {
    let rig = set_up(&blocks(3, 700));
    let reviewer = Arc::new(StopsAfterOne {
        inner: FakeReviewer::new(vec![clean()]),
    });
    assert_eq!(
        rig.tick(&rig.recipe(reviewer.clone()), "r1"),
        RecipeOutcome::Failed
    );
    assert_eq!(reviewer.inner.calls().len(), 1);
    assert!(nothing_saved(&rig));
    assert_eq!(used(&rig), (1, 1));
}

#[test]
fn parts_that_would_pass_the_projects_daily_limit_are_not_started() {
    let rig = set_up(&blocks(5, 700));
    for _ in 0..REVIEW_DAILY_CAP - 3 {
        assert!(rig
            .store
            .take_quota("project:p1", QUOTA_KIND, REVIEW_DAILY_CAP, 1_000)
            .unwrap());
    }
    let reviewer = Arc::new(FakeReviewer::new(vec![clean()]));
    let recipe = rig.recipe(reviewer.clone());
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Pass);
    assert!(reviewer.calls().is_empty());
    assert!(nothing_saved(&rig));
    assert_eq!(used(&rig), (REVIEW_DAILY_CAP - 3, 0));
    assert_eq!(
        note(&rig, "r1"),
        "#7 needs 5 model reviews, more than are left today."
    );
    rig.clock.set(1_000 + DAY);
    rig.tick(&recipe, "r2");
    assert_eq!(reviewer.calls().len(), 5);
}

#[test]
fn a_smaller_pull_still_gets_the_reviews_a_large_one_cannot_use() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A), spec(8, SHA_B)], Some("W/\"e1\""));
    rig.diff(7, &blocks(5, 700));
    rig.diff(8, DIFF);
    for _ in 0..REVIEW_DAILY_CAP - 1 {
        assert!(rig
            .store
            .take_quota("project:p1", QUOTA_KIND, REVIEW_DAILY_CAP, 1_000)
            .unwrap());
    }
    let reviewer = Arc::new(FakeReviewer::new(vec![clean()]));
    rig.tick(&rig.recipe(reviewer.clone()), "r1");
    assert_eq!(reviewer.calls(), vec![(8, SHA_B.to_string())]);
}

#[test]
fn a_cut_diff_reviews_the_whole_files_and_names_the_rest() {
    let mut long = String::from(
        "diff --git a/src/b.rs b/src/b.rs\n--- a/src/b.rs\n+++ b/src/b.rs\n@@ -1,0 +1,600 @@\n",
    );
    let line = format!("+{}\n", "x".repeat(6_000));
    long.push_str(&line.repeat(600));
    let rig = set_up(&format!(
        "{}{long}{}",
        block("src/a.rs", 10),
        block("src/c.rs", 10)
    ));
    let named: Vec<Value> = ["src/a.rs", "src/b.rs", "src/c.rs"]
        .iter()
        .map(|f| json!({"filename": f, "status": "modified"}))
        .collect();
    rig.github
        .transport()
        .ok(FILES, &Value::Array(named).to_string(), None);
    let reviewer = Arc::new(FakeReviewer::new(vec![clean()]));
    rig.tick(&rig.recipe(reviewer.clone()), "r1");
    let requests = reviewer.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].diff, block("src/a.rs", 10));
    let (row, value) = saved(&rig);
    assert_eq!(row.verdict, "partial");
    assert_eq!(value["truncated"], true);
    assert_eq!(
        value["leftOut"],
        json!([
            {"file": "src/b.rs", "reason": "cut"},
            {"file": "src/c.rs", "reason": "cut"}
        ])
    );
}

#[test]
fn a_pull_with_nothing_to_review_is_still_too_large_and_names_why() {
    let rig = set_up(&block("Cargo.lock", 900));
    let reviewer = Arc::new(FakeReviewer::new(vec![clean()]));
    rig.tick(&rig.recipe(reviewer.clone()), "r1");
    assert!(reviewer.calls().is_empty());
    let (row, value) = saved(&rig);
    assert_eq!(row.verdict, "too_large");
    assert!(row.too_large);
    assert_eq!(value["tooLarge"], true);
    assert_eq!(value["leftOut"][0]["file"], "Cargo.lock");
    assert_eq!(
        note(&rig, "r1"),
        "#7 is too large to review (900 changed lines, the limit is 800)."
    );
    assert_eq!(used(&rig), (0, 0));
}
