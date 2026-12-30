use super::in_parts::{
    answer, block, blocks, clean, note, nothing_saved, on, parts_asked, saved, set_up, used,
};
use super::*;
use crate::bots_review::{pull_quota_who, PULL_QUOTA_KIND};
use serde_json::json;

const HEADS: [&str; 5] = [
    "7777777777777777777777777777777777777777",
    "8888888888888888888888888888888888888888",
    "9999999999999999999999999999999999999999",
    "1010101010101010101010101010101010101010",
    "1111111111111111111111111111111111111111",
];
const UNREAD_NOTE: &str = "1 file left out (1 where the reply could not be read).";

fn unreadable() -> Result<Reviewed, ReviewError> {
    Err(ReviewError::Unparsable)
}

fn limit() -> Result<Reviewed, ReviewError> {
    Err(ReviewError::Limit { resets_at: 5_000 })
}

fn scripted(script: Vec<Result<Reviewed, ReviewError>>) -> Arc<FakeReviewer> {
    Arc::new(FakeReviewer::new(script))
}

fn five_pulls(diff: impl Fn(u64) -> String) -> Rig {
    let rig = Rig::new();
    let specs: Vec<_> = (7..12u64)
        .zip(HEADS)
        .map(|(number, head)| spec(number, head))
        .collect();
    rig.list(&specs, Some("W/\"e1\""));
    for number in 7..12 {
        rig.diff(number, &diff(number));
    }
    rig
}

#[test]
fn a_part_unreadable_twice_is_named_unread_and_the_rest_is_saved() {
    let rig = set_up(&blocks(3, 700));
    let reviewer = scripted(vec![clean(), unreadable(), unreadable(), clean()]);
    rig.tick(&rig.recipe(reviewer.clone()), "r1");
    assert_eq!(
        parts_asked(&reviewer.requests()),
        vec![(1, 3), (2, 3), (2, 3), (3, 3)]
    );
    let (row, value) = saved(&rig);
    assert_eq!(row.verdict, "partial");
    assert!(!row.too_large);
    assert_eq!(value["parts"], 3);
    assert_eq!(value["unread"], true);
    assert_eq!(
        value["leftOut"],
        json!([{"file": "src/f1.rs", "reason": "no_answer"}])
    );
    assert_eq!(
        note(&rig, "r1"),
        format!("Reviewed #7 in 3 parts; {UNREAD_NOTE}")
    );
    assert_eq!(used(&rig), (4, 4));
}

#[test]
fn the_findings_of_the_other_parts_are_saved_with_the_unread_one() {
    let rig = set_up(&blocks(3, 700));
    let reviewer = scripted(vec![
        answer("m1", vec![on("src/f0.rs", Severity::Low, "a")]),
        answer("m1", vec![on("src/f1.rs", Severity::High, "b")]),
        unreadable(),
    ]);
    rig.tick(&rig.recipe(reviewer), "r1");
    let (row, value) = saved(&rig);
    assert_eq!((row.verdict.as_str(), row.total), ("changes", 2));
    assert_eq!(value["leftOut"][0]["file"], "src/f2.rs");
}

#[test]
fn when_every_part_is_unreadable_the_head_is_given_up() {
    for (parts, asks) in [(1, 2), (3, 5), (8, 10)] {
        let diff = if parts == 1 {
            block("src/a.rs", 10) + &block("Cargo.lock", 900)
        } else {
            blocks(parts, 700)
        };
        let rig = set_up(&diff);
        let reviewer = scripted(vec![unreadable()]);
        rig.tick(&rig.recipe(reviewer.clone()), "r1");
        assert_eq!(reviewer.calls().len(), asks, "{parts}");
        assert_eq!(saved(&rig).0.verdict, "failed");
        assert_eq!(note(&rig, "r1"), "The model reply could not be read.");
        assert_eq!(used(&rig), (asks as u32, asks as u32));
    }
}

#[test]
fn an_unreadable_part_is_not_asked_again_after_a_usage_limit() {
    let rig = set_up(&blocks(3, 700));
    let reviewer = scripted(vec![unreadable(), unreadable(), clean(), limit(), clean()]);
    let recipe = rig.recipe(reviewer.clone());
    rig.tick(&recipe, "r1");
    assert!(nothing_saved(&rig));
    rig.tick(&recipe, "r2");
    assert_eq!(
        parts_asked(&reviewer.requests()),
        vec![(1, 3), (1, 3), (2, 3), (3, 3), (3, 3)]
    );
    let (row, value) = saved(&rig);
    assert_eq!(row.verdict, "partial");
    assert_eq!(value["leftOut"][0]["file"], "src/f0.rs");
}

#[test]
fn one_pull_gets_two_second_tries_in_a_run_and_no_more() {
    let rig = set_up(&blocks(8, 700));
    let reviewer = scripted(vec![
        unreadable(),
        clean(),
        unreadable(),
        clean(),
        unreadable(),
        clean(),
    ]);
    rig.tick(&rig.recipe(reviewer.clone()), "r1");
    let asked: Vec<usize> = parts_asked(&reviewer.requests())
        .iter()
        .map(|(part, _)| *part)
        .collect();
    assert_eq!(asked, vec![1, 1, 2, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(used(&rig), (10, 10));
    let (row, value) = saved(&rig);
    assert_eq!(row.verdict, "partial");
    assert_eq!(
        value["leftOut"],
        json!([{"file": "src/f2.rs", "reason": "no_answer"}])
    );
}

#[test]
fn a_second_try_counts_against_the_pulls_limit() {
    let rig = set_up(&blocks(2, 700));
    let who = pull_quota_who("p1", "octo/hello", 7);
    for _ in 0..4 {
        assert!(rig
            .store
            .take_quota(&who, PULL_QUOTA_KIND, u32::MAX, 1_000)
            .unwrap());
    }
    let reviewer = scripted(vec![unreadable(), clean()]);
    rig.tick(&rig.recipe(reviewer.clone()), "r1");
    assert_eq!(reviewer.calls().len(), 1);
    assert!(nothing_saved(&rig));
    assert_eq!(used(&rig), (1, 5));
}

#[test]
fn a_usage_limit_late_in_a_large_pull_does_not_cost_a_day() {
    for parts in [6, 7, 8] {
        let rig = set_up(&blocks(parts, 700));
        let script = (1..parts)
            .map(|_| clean())
            .chain([limit(), clean()])
            .collect();
        let reviewer = scripted(script);
        let recipe = rig.recipe(reviewer.clone());
        rig.tick(&recipe, "r1");
        assert!(nothing_saved(&rig));
        rig.tick(&recipe, "r2");
        assert_eq!(reviewer.calls().len(), parts + 1, "{parts}");
        assert_eq!(saved(&rig).0.verdict, "merge");
        assert_eq!(used(&rig), (parts as u32 + 1, parts as u32 + 1));
    }
}

#[test]
fn a_head_is_never_asked_past_its_limit_in_a_day_restart_or_not() {
    let rig = set_up(&blocks(8, 700));
    let script = (0..40)
        .map(|n| if n % 2 == 0 { clean() } else { limit() })
        .collect();
    let reviewer = scripted(script);
    let recipe = rig.recipe(reviewer.clone());
    for run in 0..12 {
        rig.tick(&recipe, &format!("r{run}"));
    }
    let asked = reviewer.calls().len();
    assert!(asked > 2 && asked <= 10, "{asked}");
    assert!(used(&rig).1 <= 10);
    for run in 0..3 {
        let restarted = rig.recipe(reviewer.clone());
        rig.tick(&restarted, &format!("restart{run}"));
    }
    assert_eq!(reviewer.calls().len(), asked);
    assert!(nothing_saved(&rig));
}

#[test]
fn a_restart_gives_a_large_pull_no_extra_asks() {
    let rig = set_up(&blocks(8, 700));
    let script = (1..8).map(|_| clean()).chain([limit(), clean()]).collect();
    let reviewer = scripted(script);
    rig.tick(&rig.recipe(reviewer.clone()), "r1");
    rig.tick(&rig.recipe(reviewer.clone()), "r2");
    assert_eq!(reviewer.calls().len(), 8);
    assert!(nothing_saved(&rig));
    assert_eq!(used(&rig), (8, 8));
}

#[test]
fn a_later_pull_adds_its_reason_and_replaces_none() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A), spec(8, SHA_B)], Some("W/\"e1\""));
    rig.diff(7, &blocks(9, 700));
    rig.diff(8, DIFF);
    let script = (0..8)
        .map(|_| clean())
        .chain([Err(ReviewError::NoPick)])
        .collect();
    rig.tick(&rig.recipe(scripted(script)), "r1");
    assert_eq!(
        note(&rig, "r1"),
        "Reviewed #7 in 8 parts; 1 file left out (1 past the part limit). #8: No model is available to review with."
    );
}

#[test]
fn a_long_run_note_drops_the_file_lists_and_keeps_every_pull() {
    let rig = five_pulls(|_| {
        let moved = "diff --git a/src/old.rs b/src/new.rs\nsimilarity index 100%\nrename from src/old.rs\nrename to src/new.rs\n";
        let art = "diff --git a/a.png b/a.png\nBinary files a/a.png and b/a.png differ\n";
        let locked = block("Cargo.lock", 1) + &block("yarn.lock", 1);
        blocks(2, 700) + &locked + art + moved
    });
    rig.tick(&rig.recipe(scripted(vec![clean()])), "r1");
    let kept = note(&rig, "r1");
    let expected: Vec<String> = (7..12)
        .map(|pull| format!("Reviewed #{pull} in 2 parts; 4 files left out."))
        .collect();
    assert_eq!(kept, expected.join(" "));
}

#[test]
fn a_run_of_pulls_too_large_to_review_names_every_one() {
    let rig = five_pulls(|_| block("src/a.rs", 2500));
    rig.tick(&rig.recipe(scripted(vec![clean()])), "r1");
    let expected: Vec<String> = (7..12)
        .map(|pull| format!("#{pull} is too large to review."))
        .collect();
    assert_eq!(note(&rig, "r1"), expected.join(" "));
}

struct StopsOnce {
    inner: FakeReviewer,
    after: usize,
}

impl Reviewer for StopsOnce {
    fn review(
        &self,
        request: &ReviewRequest,
        cancel: &CancelToken,
    ) -> Result<Reviewed, ReviewError> {
        if self.inner.calls().len() + 1 == self.after {
            cancel.cancel();
        }
        self.inner.review(request, cancel)
    }
}

#[test]
fn a_cancel_between_parts_keeps_the_earlier_pulls_reason() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A), spec(8, SHA_B)], Some("W/\"e1\""));
    rig.diff(7, &blocks(2, 700));
    rig.diff(8, &blocks(2, 700));
    let reviewer = Arc::new(StopsOnce {
        inner: FakeReviewer::new(vec![clean()]),
        after: 3,
    });
    rig.tick(&rig.recipe(reviewer), "r1");
    assert_eq!(note(&rig, "r1"), "Reviewed #7 in 2 parts. #8: Cancelled.");
}
