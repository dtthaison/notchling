use super::*;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(10);

fn row_of(rig: &Rig, pull: u64, sha: &str) -> ReviewRow {
    rig.store
        .undigested_reviews("p1")
        .unwrap()
        .into_iter()
        .find(|r| r.pull == pull && r.head_sha == sha)
        .expect("a saved row")
}

#[test]
fn a_review_that_keeps_failing_is_retried_once_then_marked_failed() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.diff(7, DIFF);
    let reviewer = Arc::new(FakeReviewer::new(vec![Err(ReviewError::Failed)]));
    let recipe = rig.recipe(reviewer.clone());
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Failed);
    assert!(rig.store.undigested_reviews("p1").unwrap().is_empty());
    rig.clock
        .set(1_000 + crate::bots_review::HEAD_BACKOFF_BASE_MS);
    assert_eq!(rig.tick(&recipe, "r2"), RecipeOutcome::Pass);
    let row = row_of(&rig, 7, SHA_A);
    assert_eq!(row.verdict, "failed");
    assert!(row.too_large);
    assert_eq!(row.total, 0);
    assert_eq!(rig.tick(&recipe, "r3"), RecipeOutcome::Pass);
    assert_eq!(rig.tick(&recipe, "r4"), RecipeOutcome::Pass);
    assert_eq!(reviewer.calls().len(), 2);
    assert_eq!(rig.store.undigested_reviews("p1").unwrap().len(), 1);
}

#[test]
fn a_reply_that_cannot_be_read_fails_the_head_at_once() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.diff(7, DIFF);
    let reviewer = Arc::new(FakeReviewer::new(vec![Err(ReviewError::Unparsable)]));
    let recipe = rig.recipe(reviewer.clone());
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Pass);
    assert_eq!(row_of(&rig, 7, SHA_A).verdict, "failed");
    assert_eq!(rig.tick(&recipe, "r2"), RecipeOutcome::Pass);
    assert_eq!(reviewer.calls().len(), 1);
}

#[test]
fn a_wall_seen_only_in_the_reply_counts_per_head_goes_last_and_fails_the_head_after_three() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A), spec(8, SHA_B)], Some("W/\"e1\""));
    rig.diff(7, DIFF);
    rig.diff(8, DIFF);
    let wall = Err(ReviewError::ReplyLimit { resets_at: 5_000 });
    let reviewer = Arc::new(FakeReviewer::new(vec![
        wall.clone(),
        reviewed(&[]),
        wall.clone(),
        wall,
    ]));
    let recipe = rig.recipe(reviewer.clone());
    assert_eq!(
        rig.tick(&recipe, "r1"),
        RecipeOutcome::LimitHit { resets_at: 5_000 }
    );
    assert!(rig.store.undigested_reviews("p1").unwrap().is_empty());
    assert_eq!(
        rig.tick(&recipe, "r2"),
        RecipeOutcome::LimitHit { resets_at: 5_000 }
    );
    assert_eq!(row_of(&rig, 8, SHA_B).verdict, "merge");
    assert_eq!(
        reviewer.calls(),
        vec![
            (7, SHA_A.to_string()),
            (8, SHA_B.to_string()),
            (7, SHA_A.to_string())
        ]
    );
    assert_eq!(rig.tick(&recipe, "r3"), RecipeOutcome::Pass);
    assert_eq!(row_of(&rig, 7, SHA_A).verdict, "failed");
    assert_eq!(rig.tick(&recipe, "r4"), RecipeOutcome::Pass);
    assert_eq!(reviewer.calls().len(), 4);
}

#[test]
fn a_diff_github_refuses_is_too_large_and_costs_no_model_run() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.github
        .transport()
        .status(&format!("{PULLS}/7"), 406, &[]);
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    let recipe = rig.recipe(reviewer.clone());
    let ctx = rig.ctx("r1");
    rig.store.start_run(&ctx.run).unwrap();
    assert_eq!(recipe.run(ctx, CancelToken::new()), RecipeOutcome::Pass);
    let row = row_of(&rig, 7, SHA_A);
    assert_eq!(row.verdict, "too_large");
    assert!(row.too_large);
    assert!(reviewer.calls().is_empty());
    assert_eq!(
        rig.store.run_note("r1").unwrap().as_deref(),
        Some("#7 is too large to review (GitHub didn't give its whole diff).")
    );
    assert_eq!(rig.tick(&recipe, "r2"), RecipeOutcome::Pass);
    assert_eq!(rig.store.undigested_reviews("p1").unwrap().len(), 1);
}

#[test]
fn a_failing_diff_fetch_is_capped_too() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.github.transport().fail(
        &format!("{PULLS}/7"),
        notchling_work::github::Error::Timeout,
    );
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    let recipe = rig.recipe(reviewer.clone());
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Failed);
    rig.clock
        .set(1_000 + crate::bots_review::HEAD_BACKOFF_BASE_MS);
    assert_eq!(rig.tick(&recipe, "r2"), RecipeOutcome::Pass);
    assert_eq!(row_of(&rig, 7, SHA_A).verdict, "failed");
    assert!(reviewer.calls().is_empty());
}

struct Held {
    entered: Sender<()>,
    release: Mutex<Receiver<()>>,
    inner: FakeReviewer,
}

impl Reviewer for Held {
    fn review(
        &self,
        request: &ReviewRequest,
        cancel: &CancelToken,
    ) -> Result<Reviewed, ReviewError> {
        let _ = self.entered.send(());
        let _ = self.release.lock().unwrap().recv_timeout(WAIT);
        self.inner.review(request, cancel)
    }
}

#[test]
fn two_triggers_cannot_review_the_same_head_at_once() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.diff(7, DIFF);
    let (entered_tx, entered_rx) = channel();
    let (release_tx, release_rx) = channel();
    let held = Arc::new(Held {
        entered: entered_tx,
        release: Mutex::new(release_rx),
        inner: FakeReviewer::new(vec![reviewed(&[Severity::Low])]),
    });
    let recipe = rig.recipe(held.clone());
    std::thread::scope(|scope| {
        let first = scope.spawn(|| rig.tick(&recipe, "r1"));
        entered_rx
            .recv_timeout(WAIT)
            .expect("the first run is in the model");
        assert_eq!(rig.tick(&recipe, "r2"), RecipeOutcome::Pass);
        assert_eq!(held.inner.calls().len(), 0);
        release_tx.send(()).unwrap();
        assert_eq!(first.join().unwrap(), RecipeOutcome::Issues);
    });
    assert_eq!(held.inner.calls().len(), 1);
    assert_eq!(rig.store.undigested_reviews("p1").unwrap().len(), 1);
}

fn pull_json(number: u64, sha: &'static str) -> String {
    let text = pulls_json(&[spec(number, sha)]);
    text[1..text.len() - 1].to_string()
}

#[test]
fn a_head_that_moved_while_waiting_is_skipped_not_saved_under_the_old_head() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    let route = format!("{PULLS}/7");
    rig.github.transport().ok(&route, DIFF, None);
    rig.github
        .transport()
        .ok(&route, &pull_json(7, SHA_B), None);
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[Severity::High])]));
    let recipe = rig.recipe(reviewer.clone());
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Pass);
    assert!(reviewer.calls().is_empty());
    assert!(rig.store.undigested_reviews("p1").unwrap().is_empty());
    assert!(!rig.store.has_review("p1", "octo/hello", 7, SHA_A).unwrap());
    assert_eq!(rig.store.poll("reviewer", "p1").unwrap().etag, None);
}

#[test]
fn a_head_that_did_not_move_is_reviewed_under_itself() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    let route = format!("{PULLS}/7");
    rig.github.transport().ok(&route, DIFF, None);
    rig.github
        .transport()
        .ok(&route, &pull_json(7, SHA_A), None);
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    let recipe = rig.recipe(reviewer.clone());
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Pass);
    assert_eq!(reviewer.calls(), vec![(7, SHA_A.to_string())]);
    assert!(rig.store.has_review("p1", "octo/hello", 7, SHA_A).unwrap());
}

fn one_pull(rig: &Rig, spec: Spec) {
    let list = pulls_json(&[spec]);
    let one = list
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_string();
    rig.github.transport().ok(&format!("{PULLS}/7"), &one, None);
    rig.diff(7, DIFF);
    rig.github.transport().ok(&format!("{PULLS}/7"), &one, None);
}

#[test]
fn review_one_reviews_a_wanted_pull_once_and_skips_one_no_one_trusted() {
    use crate::bots_review::OneReview;
    let rig = Rig::new();
    one_pull(&rig, spec(7, SHA_A));
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[Severity::Low])]));
    let recipe = rig.recipe(reviewer.clone());
    let ctx = rig.ctx("one");
    let cancel = CancelToken::new();
    assert_eq!(recipe.review_one(&ctx, &cancel, 7), OneReview::Reviewed);
    assert_eq!(row_of(&rig, 7, SHA_A).low, 1);
    assert_eq!(recipe.review_one(&ctx, &cancel, 7), OneReview::AlreadyDone);
    assert_eq!(reviewer.calls(), vec![(7, SHA_A.to_string())]);

    let stranger = Rig::new();
    one_pull(
        &stranger,
        Spec {
            author: "someone",
            ..spec(7, SHA_B)
        },
    );
    let unused = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    let recipe = stranger.recipe(unused.clone());
    assert_eq!(
        recipe.review_one(&stranger.ctx("one"), &CancelToken::new(), 7),
        OneReview::NotWanted
    );
    assert!(unused.calls().is_empty());
}

#[test]
fn a_bots_draft_asked_for_by_number_is_reviewed_and_a_strangers_is_not() {
    use crate::bots_review::OneReview;
    let rig = Rig::new();
    let mut mapped = rig.store.project_repo("p1").unwrap().unwrap();
    mapped.trusted = vec!["builder[bot]".into()];
    rig.store.set_project_repo(&mapped).unwrap();
    let draft = |author, sha| Spec {
        author,
        draft: true,
        ..spec(7, sha)
    };
    one_pull(&rig, draft("builder[bot]", SHA_A));
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    let recipe = rig.recipe(reviewer.clone());
    let asked = recipe.review_one(&rig.ctx("one"), &CancelToken::new(), 7);
    assert_eq!(asked, OneReview::Reviewed);
    assert_eq!(reviewer.calls(), vec![(7, SHA_A.to_string())]);

    let stranger = Rig::new();
    one_pull(&stranger, draft("someone[bot]", SHA_B));
    let unused = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    let recipe = stranger.recipe(unused.clone());
    let asked = recipe.review_one(&stranger.ctx("one"), &CancelToken::new(), 7);
    assert_eq!(asked, OneReview::NotWanted);
    let note = stranger.store.run_note("one").ok().flatten();
    assert!(unused.calls().is_empty(), "{note:?}");
}

fn saved_row(repo: &str, pull: u64, verdict: &str) -> ReviewRow {
    ReviewRow {
        project: "p1".into(),
        repo: repo.into(),
        pull,
        head_sha: SHA_A.into(),
        run: "r0".into(),
        output: "o0".into(),
        verdict: verdict.into(),
        total: 0,
        high: 0,
        medium: 0,
        low: 0,
        too_large: verdict == "failed",
        created_ms: 1,
        model: None,
    }
}

#[test]
fn a_draft_the_builder_reviewed_before_its_push_is_still_reviewed_when_asked_for() {
    use crate::bots_review::OneReview;
    let rig = Rig::new();
    let mut mapped = rig.store.project_repo("p1").unwrap().unwrap();
    mapped.trusted = vec!["builder[bot]".into()];
    rig.store.set_project_repo(&mapped).unwrap();
    let step = saved_row("", 0, "merge");
    assert!(rig.store.add_pipeline_review(&step).unwrap());
    one_pull(
        &rig,
        Spec {
            author: "builder[bot]",
            draft: true,
            ..spec(7, SHA_A)
        },
    );
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[Severity::Low])]));
    let recipe = rig.recipe(reviewer.clone());
    let asked = recipe.review_one(&rig.ctx("one"), &CancelToken::new(), 7);
    assert_eq!(asked, OneReview::Reviewed);
    assert_eq!(reviewer.calls(), vec![(7, SHA_A.to_string())]);
    assert_eq!(row_of(&rig, 7, SHA_A).low, 1);
}

#[test]
fn a_review_that_failed_is_tried_again_when_asked_for() {
    use crate::bots_review::OneReview;
    let rig = Rig::new();
    let failed = saved_row("octo/hello", 7, "failed");
    assert!(rig.store.add_review(&failed).unwrap());
    rig.store.mark_digested("p1", 2).unwrap();
    one_pull(&rig, spec(7, SHA_A));
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[Severity::Low])]));
    let recipe = rig.recipe(reviewer.clone());
    let asked = || recipe.review_one(&rig.ctx("one"), &CancelToken::new(), 7);
    assert_eq!(asked(), OneReview::Reviewed);
    let row = row_of(&rig, 7, SHA_A);
    assert_eq!((row.verdict.as_str(), row.low), ("changes", 1));
    assert!(!row.too_large);
    assert_eq!(asked(), OneReview::AlreadyDone);
    assert_eq!(reviewer.calls().len(), 1);
}
