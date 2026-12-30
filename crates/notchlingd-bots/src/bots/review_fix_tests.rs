use super::in_parts::{
    answer, block, blocks, clean, note, nothing_saved, on, parts_asked, saved, set_up, used,
};
use super::*;
use crate::bots_review::{pull_quota_who, PULL_QUOTA_KIND, QUOTA_KIND};
use notchling_work::github::MAX_DIFF;

const DAY: i64 = 86_400_000;
const RULES: &str = "repos/octo/hello/contents/AGENTS.md?ref=main";
const TOO_LARGE: &str = "#7 is too large to review: one change holds more than 2000 changed lines or 200000 bytes, the most one review reads.";

fn unreadable() -> Result<Reviewed, ReviewError> {
    Err(ReviewError::Unparsable)
}

fn head(path: &str) -> String {
    format!("diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n")
}

fn wide(path: &str, bytes: usize) -> String {
    head(path) + &format!("@@ -1,0 +1,1 @@\n+{}\n", "x".repeat(bytes))
}

fn headers_alike(path: &str, hunks: usize, lines: usize) -> String {
    let mut out = head(path);
    for at in 0..hunks {
        out.push_str(&format!("@@ -{at},0 +{at},{lines} @@\n"));
        out.push_str(&"+++i;\n".repeat(lines));
    }
    out
}

#[test]
fn one_huge_line_is_too_large_and_costs_no_model_call() {
    let rig = set_up(&wide("web/min.js", 2_900_000));
    let reviewer = Arc::new(FakeReviewer::new(vec![clean()]));
    rig.tick(&rig.recipe(reviewer.clone()), "r1");
    assert!(reviewer.calls().is_empty());
    assert_eq!(saved(&rig).0.verdict, "too_large");
    assert_eq!(note(&rig, "r1"), TOO_LARGE);
    assert_eq!(used(&rig), (0, 0));
}

#[test]
fn a_diff_over_the_byte_limit_goes_in_parts() {
    let diff = [
        wide("a/1.rs", 90_000),
        wide("a/2.rs", 90_000),
        wide("a/3.rs", 90_000),
    ]
    .concat();
    let rig = set_up(&diff);
    let reviewer = Arc::new(FakeReviewer::new(vec![clean()]));
    rig.tick(&rig.recipe(reviewer.clone()), "r1");
    let requests = reviewer.requests();
    assert_eq!(parts_asked(&requests), vec![(1, 2), (2, 2)]);
    assert!(requests.iter().all(|r| r.diff.len() <= MAX_DIFF));
}

#[test]
fn added_lines_that_look_like_headers_send_a_long_diff_in_parts() {
    let rig = set_up(&headers_alike("src/a.c", 3, 700));
    let reviewer = Arc::new(FakeReviewer::new(vec![clean()]));
    rig.tick(&rig.recipe(reviewer.clone()), "r1");
    assert_eq!(
        parts_asked(&reviewer.requests()),
        vec![(1, 3), (2, 3), (3, 3)]
    );
}

#[test]
fn a_short_diff_with_such_lines_is_still_one_prompt_over_the_whole_diff() {
    let diff = headers_alike("src/a.c", 2, 400);
    let rig = set_up(&diff);
    let reviewer = Arc::new(FakeReviewer::new(vec![clean()]));
    rig.tick(&rig.recipe(reviewer.clone()), "r1");
    let requests = reviewer.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].part, None);
    assert_eq!(requests[0].diff, diff);
}

struct Picked {
    inner: FakeReviewer,
    model: Mutex<&'static str>,
}

impl Reviewer for Picked {
    fn review(
        &self,
        request: &ReviewRequest,
        cancel: &CancelToken,
    ) -> Result<Reviewed, ReviewError> {
        self.inner.review(request, cancel)
    }

    fn pick(&self) -> Option<(String, String)> {
        Some(("tool".into(), self.model.lock().unwrap().to_string()))
    }
}

#[test]
fn a_kept_part_is_asked_again_when_what_it_was_asked_with_changed() {
    let listed = pulls_json(&[spec(7, SHA_A)]);
    for change in ["nothing", "rules", "title", "body", "model"] {
        let rig = Rig::new();
        rig.list(&[spec(7, SHA_A)], None);
        rig.diff(7, &blocks(3, 700));
        rig.github.transport().ok(RULES, "old rules", None);
        match change {
            "rules" => {
                rig.github.transport().ok(RULES, "new rules", None);
            }
            "title" => {
                let new = listed.replace("\"T7\"", "\"New\"");
                rig.github.transport().ok(PULLS, &new, None);
            }
            "body" => {
                let new = listed.replace("\"body\":\"B\"", "\"body\":\"New\"");
                rig.github.transport().ok(PULLS, &new, None);
            }
            _ => {}
        }
        let reviewer = Arc::new(Picked {
            inner: FakeReviewer::new(vec![
                clean(),
                Err(ReviewError::Limit { resets_at: 5_000 }),
                clean(),
            ]),
            model: Mutex::new("m1"),
        });
        let recipe = rig.recipe(reviewer.clone());
        rig.tick(&recipe, "r1");
        assert!(nothing_saved(&rig), "{change}");
        if change == "model" {
            *reviewer.model.lock().unwrap() = "m2";
        }
        rig.tick(&recipe, "r2");
        let again = parts_asked(&reviewer.inner.requests()).split_off(2);
        let expected: &[(usize, usize)] = if change == "nothing" {
            &[(2, 3), (3, 3)]
        } else {
            &[(1, 3), (2, 3), (3, 3)]
        };
        assert_eq!(again, expected, "{change}");
    }
}

#[test]
fn past_sixteen_heads_the_oldest_one_not_in_progress_is_dropped() {
    let rig = Rig::new();
    let recipe = rig.recipe(Arc::new(FakeReviewer::new(Vec::new())));
    let key = |n: u64| {
        (
            "p1".to_string(),
            "octo/hello".to_string(),
            n,
            SHA_A.to_string(),
        )
    };
    let done = clean().unwrap();
    let held = recipe.hold_for_tests(key(0));
    assert!(held.is_some());
    for n in 0..17 {
        recipe.keep_part(&key(n), "mark", &done);
    }
    let kept: Vec<u64> = (0..17)
        .filter(|n| recipe.kept_part(&key(*n), "mark").is_some())
        .collect();
    let expected: Vec<u64> = std::iter::once(0).chain(2..17).collect();
    assert_eq!(kept, expected);
}

#[test]
fn a_part_with_an_unreadable_reply_is_asked_once_more() {
    let rig = set_up(&blocks(2, 700));
    let reviewer = Arc::new(FakeReviewer::new(vec![
        unreadable(),
        answer("m1", vec![on("src/f0.rs", Severity::Low, "a")]),
        unreadable(),
        clean(),
    ]));
    rig.tick(&rig.recipe(reviewer.clone()), "r1");
    assert_eq!(
        parts_asked(&reviewer.requests()),
        vec![(1, 2), (1, 2), (2, 2), (2, 2)]
    );
    let (row, _) = saved(&rig);
    assert_eq!((row.verdict.as_str(), row.total), ("changes", 1));
    assert_eq!(used(&rig), (4, 4));
}

#[test]
fn a_part_unreadable_twice_does_not_give_up_the_head() {
    let rig = set_up(&blocks(3, 700));
    let reviewer = Arc::new(FakeReviewer::new(vec![
        clean(),
        unreadable(),
        unreadable(),
        clean(),
    ]));
    rig.tick(&rig.recipe(reviewer.clone()), "r1");
    assert_eq!(reviewer.calls().len(), 4);
    assert_eq!(saved(&rig).0.verdict, "partial");
    assert_eq!(used(&rig), (4, 4));
}

#[test]
fn a_second_try_the_day_has_no_room_for_waits_for_tomorrow() {
    let rig = set_up(&blocks(2, 700));
    for _ in 0..REVIEW_DAILY_CAP - 2 {
        assert!(rig
            .store
            .take_quota("project:p1", QUOTA_KIND, REVIEW_DAILY_CAP, 1_000)
            .unwrap());
    }
    let reviewer = Arc::new(FakeReviewer::new(vec![unreadable(), clean()]));
    let recipe = rig.recipe(reviewer.clone());
    rig.tick(&recipe, "r1");
    assert_eq!(reviewer.calls().len(), 1);
    assert!(nothing_saved(&rig));
    assert_eq!(used(&rig), (REVIEW_DAILY_CAP - 1, 1));
    assert_eq!(note(&rig, "r1"), "Today's reviews are used up.");
    rig.clock.set(1_000 + DAY);
    rig.tick(&recipe, "r2");
    assert_eq!(reviewer.calls().len(), 3);
    assert_eq!(saved(&rig).0.verdict, "merge");
}

struct CancelsAndGarbles {
    inner: FakeReviewer,
}

impl Reviewer for CancelsAndGarbles {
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
fn a_cancel_is_seen_before_the_second_try() {
    let rig = set_up(&blocks(2, 700));
    let reviewer = Arc::new(CancelsAndGarbles {
        inner: FakeReviewer::new(vec![unreadable(), clean()]),
    });
    rig.tick(&rig.recipe(reviewer.clone()), "r1");
    assert_eq!(reviewer.inner.calls().len(), 1);
    assert!(nothing_saved(&rig));
    assert_eq!(used(&rig), (1, 1));
}

fn spent(rig: &Rig, calls: u32) {
    let who = pull_quota_who("p1", "octo/hello", 7);
    for _ in 0..calls {
        assert!(rig
            .store
            .take_quota(&who, PULL_QUOTA_KIND, u32::MAX, 1_000)
            .unwrap());
    }
}

#[test]
fn a_review_that_would_pass_the_pulls_own_limit_waits_for_tomorrow() {
    for (before, parts) in [(5, 8), (3, 8), (5, 2), (3, 4)] {
        let rig = set_up(&blocks(parts, 700));
        spent(&rig, before);
        let reviewer = Arc::new(FakeReviewer::new(vec![clean()]));
        let recipe = rig.recipe(reviewer.clone());
        assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Pass);
        assert!(reviewer.calls().is_empty(), "{before}+{parts}");
        assert!(nothing_saved(&rig));
        assert_eq!(used(&rig), (0, before));
        assert_eq!(
            note(&rig, "r1"),
            format!("#7 needs {parts} model reviews, more than are left today.")
        );
        rig.clock.set(1_000 + DAY);
        rig.tick(&recipe, "r2");
        assert_eq!(reviewer.calls().len(), parts, "{before}+{parts}");
    }
}

#[test]
fn a_review_that_fits_the_pulls_own_limit_starts() {
    for (before, parts) in [(0, 8), (1, 8), (2, 8), (4, 2), (5, 1)] {
        let diff = if parts == 1 {
            block("src/a.rs", 10) + &block("Cargo.lock", 900)
        } else {
            blocks(parts, 700)
        };
        let rig = set_up(&diff);
        spent(&rig, before);
        let reviewer = Arc::new(FakeReviewer::new(vec![clean()]));
        rig.tick(&rig.recipe(reviewer.clone()), "r1");
        assert_eq!(reviewer.calls().len(), parts, "{before}+{parts}");
    }
}

#[test]
fn a_cut_diff_keeps_why_a_whole_file_was_skipped() {
    let long =
        head("src/b.rs") + "@@ -1,0 +1,600 @@\n" + &format!("+{}\n", "x".repeat(6_000)).repeat(600);
    let rig = set_up(&(block("Cargo.lock", 10) + &block("src/a.rs", 10) + &long));
    let named: Vec<serde_json::Value> = ["Cargo.lock", "src/a.rs", "src/b.rs"]
        .iter()
        .map(|file| serde_json::json!({"filename": file, "status": "modified"}))
        .collect();
    rig.github.transport().ok(
        "repos/octo/hello/pulls/7/files?per_page=100",
        &serde_json::Value::Array(named).to_string(),
        None,
    );
    let reviewer = Arc::new(FakeReviewer::new(vec![clean()]));
    rig.tick(&rig.recipe(reviewer), "r1");
    let (_, value) = saved(&rig);
    let expected = r#"[
        {"file": "Cargo.lock", "reason": "lock_file"},
        {"file": "src/b.rs", "reason": "cut"}
    ]"#;
    let expected: serde_json::Value = serde_json::from_str(expected).unwrap();
    assert_eq!(value["leftOut"], expected);
}

#[test]
fn a_generated_file_with_no_room_is_named_as_listed_and_makes_the_review_partial() {
    let rig = set_up(&(block("gen/x.rs", 700) + &blocks(8, 700)));
    rig.github.transport().ok(
        "repos/octo/hello/contents/.notchling/delivery.json?ref=main",
        r#"{"version":1,"approvers":["a"],"tiers":{"generated":["gen/**"]}}"#,
        None,
    );
    let reviewer = Arc::new(FakeReviewer::new(vec![clean()]));
    rig.tick(&rig.recipe(reviewer.clone()), "r1");
    assert_eq!(reviewer.calls().len(), 8);
    let (row, value) = saved(&rig);
    assert_eq!(row.verdict, "partial");
    assert_eq!(value["unread"], true);
    assert_eq!(
        note(&rig, "r1"),
        "Reviewed #7 in 8 parts; 1 file left out (1 listed as generated)."
    );
}
