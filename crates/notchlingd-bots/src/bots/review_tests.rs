use crate::bots_digest::{digest_id, digest_item, Digest, DigestSink, ReviewDigest, Summary};
use crate::bots_first_asks::FirstAsks;
use crate::bots_ports::{Clock, FakeClock};
use crate::bots_recipe::{CancelToken, Recipe, RecipeOutcome, RunCtx};
use crate::bots_review::{wanted, ReviewHeads, REVIEW_DAILY_CAP};
use crate::bots_review_ports::{
    FakeReviewer, FakeSetupNotices, ReviewError, ReviewRequest, Reviewed, Reviewer, Setup,
};
use crate::bots_review_real::resets_at_of;
use notchling_work::bots::outputs::{sha_of, OutputStore};
use notchling_work::bots::review::{parse, Finding, Findings, Severity, Verdict};
use notchling_work::bots::review_state::{Poll, ProjectRepo, ReviewRow};
use notchling_work::bots::{
    BotStore, CatchUp, Follow, Instance, Level, Overlap, Run, TemplateRef, Trigger, TriggerKind,
};
use notchling_work::github::{
    Error, FakeGitHub, GitHub, PollState, Pull, Repo, GH_NOT_FOUND, GH_SIGNED_OUT,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

const SHA_A: &str = "1111111111111111111111111111111111111111";
const SHA_B: &str = "2222222222222222222222222222222222222222";
const SHA_C: &str = "3333333333333333333333333333333333333333";
const PULLS: &str = "repos/octo/hello/pulls";
const DIFF: &str = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,1 +1,2 @@\n fn a() {}\n+fn b() {}\n";

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_dir() -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("nl-rev-d-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

struct Spec {
    number: u64,
    sha: &'static str,
    author: &'static str,
    draft: bool,
    labels: &'static [&'static str],
}

fn spec(number: u64, sha: &'static str) -> Spec {
    Spec {
        number,
        sha,
        author: "octo",
        draft: false,
        labels: &[],
    }
}

fn pulls_json(specs: &[Spec]) -> String {
    let rows: Vec<String> = specs
        .iter()
        .map(|s| {
            let labels: Vec<String> = s
                .labels
                .iter()
                .map(|l| format!("{{\"name\":\"{l}\"}}"))
                .collect();
            format!(
                "{{\"number\":{},\"title\":\"T{}\",\"body\":\"B\",\"draft\":{},\"updated_at\":\"2026-11-28T10:00:00Z\",\"head\":{{\"sha\":\"{}\",\"ref\":\"f\"}},\"base\":{{\"sha\":\"{}\",\"ref\":\"main\"}},\"user\":{{\"login\":\"{}\"}},\"labels\":[{}]}}",
                s.number,
                s.number,
                s.draft,
                s.sha,
                SHA_C,
                s.author,
                labels.join(",")
            )
        })
        .collect();
    format!("[{}]", rows.join(","))
}

fn finding(severity: Severity) -> Finding {
    Finding {
        file: "src/a.rs".into(),
        line: 2,
        claim: "A claim".into(),
        evidence: "+fn b() {}".into(),
        severity,
    }
}

fn reviewed(severities: &[Severity]) -> Result<Reviewed, ReviewError> {
    Ok(Reviewed {
        findings: Findings {
            verdict: if severities.is_empty() {
                Verdict::Merge
            } else {
                Verdict::Changes
            },
            findings: severities.iter().map(|s| finding(*s)).collect(),
        },
        model: "m1".into(),
    })
}

struct Rig {
    store: Arc<BotStore>,
    github: Arc<FakeGitHub>,
    outputs: Arc<OutputStore>,
    pub dir: PathBuf,
    pub clock: Arc<FakeClock>,
}

impl Rig {
    fn new() -> Rig {
        let dir = temp_dir();
        let store = Arc::new(BotStore::in_memory_for_tests());
        store
            .set_project_repo(&ProjectRepo {
                project: "p1".into(),
                repo: "octo/hello".into(),
                root: "/tmp/hello".into(),
                trusted: vec!["friend".into()],
            })
            .unwrap();
        Rig {
            store,
            github: Arc::new(FakeGitHub::fake()),
            outputs: Arc::new(OutputStore::new(&dir)),
            dir,
            clock: FakeClock::at(1_000),
        }
    }

    fn list(&self, specs: &[Spec], etag: Option<&str>) {
        self.github.transport().ok(PULLS, &pulls_json(specs), etag);
    }

    fn diff(&self, number: u64, text: &str) {
        self.github
            .transport()
            .ok(&format!("{PULLS}/{number}"), text, None);
    }

    fn recipe(&self, reviewer: Arc<dyn Reviewer>) -> ReviewHeads {
        let github: Arc<dyn GitHub> = self.github.clone();
        ReviewHeads::new(github, reviewer, self.outputs.clone())
    }

    fn ctx(&self, run: &str) -> RunCtx {
        let instance = Instance {
            bot: "reviewer".into(),
            project: "p1".into(),
            organization: "Personal".into(),
            level: Level::ReviewOnly,
            follow: Follow::Follow,
            template: TemplateRef {
                id: "review-only".into(),
                version: 1,
                hash: "h".into(),
            },
        };
        let trigger = Trigger {
            id: "t1".into(),
            bot: "reviewer".into(),
            project: "p1".into(),
            kind: TriggerKind::Manual,
            recipe: "review_heads".into(),
            active_hours: None,
            overlap: Overlap::Skip,
            catch_up: CatchUp::Merge,
            budget_share: 0,
            on: true,
            since: 0,
        };
        RunCtx {
            run: Run {
                id: run.into(),
                item: None,
                trigger: Some("t1".into()),
                machine: "m".into(),
                tool: "agy".into(),
                model: String::new(),
                idem_key: run.into(),
                started: 0,
                ended: None,
                outcome: None,
            },
            trigger,
            instance,
            store: self.store.clone(),
            clock: self.clock.clone(),
            bound: Default::default(),
            held: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn tick(&self, recipe: &ReviewHeads, run: &str) -> RecipeOutcome {
        let ctx = self.ctx(run);
        let _ = self.store.start_run(&ctx.run);
        recipe.run(ctx, CancelToken::new())
    }

    fn diff_requests(&self) -> usize {
        self.github
            .transport()
            .requests()
            .iter()
            .filter(|r| r.key().contains("/pulls/") && r.accept == "application/vnd.github.diff")
            .count()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn one_head_is_reviewed_once_across_ticks() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.diff(7, DIFF);
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[Severity::High])]));
    let recipe = rig.recipe(reviewer.clone());
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Issues);
    assert_eq!(rig.tick(&recipe, "r2"), RecipeOutcome::Pass);
    assert_eq!(reviewer.calls(), vec![(7, SHA_A.to_string())]);
}

#[test]
fn a_new_etag_cannot_make_a_restart_review_the_same_head_again() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.list(&[spec(7, SHA_A)], Some("W/\"e2\""));
    rig.diff(7, DIFF);
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    assert_eq!(
        rig.tick(&rig.recipe(reviewer.clone()), "r1"),
        RecipeOutcome::Pass
    );
    let saved = rig.store.poll("reviewer", "p1").unwrap();
    assert_eq!(saved.etag.as_deref(), Some("W/\"e1\""));
    assert!(saved.state.contains(SHA_A));
    let restarted = rig.recipe(reviewer.clone());
    assert_eq!(rig.tick(&restarted, "r2"), RecipeOutcome::Pass);
    assert_eq!(reviewer.calls().len(), 1);
    assert_eq!(rig.diff_requests(), 1);
    let again = rig.store.poll("reviewer", "p1").unwrap();
    assert_eq!(again.etag.as_deref(), Some("W/\"e2\""));
}

#[test]
fn a_lost_poll_state_cannot_review_a_saved_head_twice() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.diff(7, DIFF);
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[Severity::Low])]));
    let recipe = rig.recipe(reviewer.clone());
    rig.tick(&recipe, "r1");
    rig.store
        .set_poll("reviewer", "p1", &Poll::default())
        .unwrap();
    assert_eq!(rig.tick(&recipe, "r2"), RecipeOutcome::Pass);
    assert_eq!(reviewer.calls().len(), 1);
    assert_eq!(rig.store.undigested_reviews("p1").unwrap().len(), 1);
}

#[test]
fn not_modified_costs_no_review_and_no_diff_request() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.diff(7, DIFF);
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    let recipe = rig.recipe(reviewer.clone());
    rig.tick(&recipe, "r1");
    let before = rig.github.transport().requests().len();
    assert_eq!(rig.tick(&recipe, "r2"), RecipeOutcome::Pass);
    let requests = rig.github.transport().requests();
    assert_eq!(requests.len(), before + 1);
    assert!(requests.last().unwrap().etag.is_some());
    assert_eq!(rig.diff_requests(), 1);
    assert_eq!(reviewer.calls().len(), 1);
}

#[test]
fn a_new_head_on_the_same_pull_is_reviewed() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.list(&[spec(7, SHA_B)], Some("W/\"e2\""));
    rig.diff(7, DIFF);
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    let recipe = rig.recipe(reviewer.clone());
    rig.tick(&recipe, "r1");
    rig.tick(&recipe, "r2");
    assert_eq!(
        reviewer.calls(),
        vec![(7, SHA_A.to_string()), (7, SHA_B.to_string())]
    );
}

#[test]
fn outside_pull_is_skipped_unless_labelled() {
    let rig = Rig::new();
    let mut outside = spec(8, SHA_B);
    outside.author = "stranger";
    let mut labelled = spec(9, SHA_C);
    labelled.author = "stranger";
    labelled.labels = &["notchling:review"];
    let mut friend = spec(10, SHA_A);
    friend.author = "friend";
    rig.list(&[outside, labelled, friend], Some("W/\"e1\""));
    rig.diff(9, DIFF);
    rig.diff(10, DIFF);
    rig.github.transport().ok(
        "repos/octo/hello/issues/9/timeline?per_page=100&page=1",
        r#"[{"event":"labeled","created_at":"2026-11-28T10:00:00Z","label":{"name":"notchling:review"},"actor":{"login":"octo","type":"User"}}]"#,
        None,
    );
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    let recipe = rig.recipe(reviewer.clone());
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Pass);
    let numbers: Vec<u64> = reviewer.calls().iter().map(|c| c.0).collect();
    assert_eq!(numbers, vec![9, 10]);
    let state = PollState::from_json(&rig.store.poll("reviewer", "p1").unwrap().state);
    let repo = Repo::parse("octo/hello").unwrap();
    assert_eq!(state.last_head(&repo, 8), None);
}

#[test]
fn drafts_by_bots_are_skipped_and_other_drafts_are_not() {
    let repo = Repo::parse("octo/hello").unwrap();
    let rig = Rig::new();
    let mut bot_draft = spec(1, SHA_A);
    bot_draft.author = "builder[bot]";
    bot_draft.draft = true;
    let mut own_draft = spec(2, SHA_B);
    own_draft.draft = true;
    rig.list(&[bot_draft, own_draft], None);
    let pulls = rig.github.open_pulls(&repo, None).unwrap().fresh().unwrap();
    let kept: Vec<u64> = pulls
        .iter()
        .filter(|p| wanted(p, &repo, &[]))
        .map(|p: &Pull| p.number)
        .collect();
    assert_eq!(kept, vec![2]);
}

#[test]
fn usage_limit_parks_the_run_and_keeps_the_head_for_later() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.diff(7, DIFF);
    let reviewer = Arc::new(FakeReviewer::new(vec![
        Err(ReviewError::Limit { resets_at: 5_000 }),
        reviewed(&[Severity::Medium]),
    ]));
    let recipe = rig.recipe(reviewer.clone());
    assert_eq!(
        rig.tick(&recipe, "r1"),
        RecipeOutcome::LimitHit { resets_at: 5_000 }
    );
    assert!(rig.store.undigested_reviews("p1").unwrap().is_empty());
    assert_eq!(rig.tick(&recipe, "r2"), RecipeOutcome::Issues);
    assert_eq!(reviewer.calls().len(), 2);
    assert_eq!(rig.store.undigested_reviews("p1").unwrap().len(), 1);
}

struct CancelsOnFirst {
    inner: FakeReviewer,
}

impl Reviewer for CancelsOnFirst {
    fn review(
        &self,
        request: &ReviewRequest,
        cancel: &CancelToken,
    ) -> Result<Reviewed, ReviewError> {
        let done = self.inner.review(request, cancel);
        cancel.cancel();
        done
    }
}

#[test]
fn cancel_stops_before_the_next_pull_and_keeps_the_finished_one() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A), spec(8, SHA_B)], Some("W/\"e1\""));
    rig.diff(7, DIFF);
    rig.diff(8, DIFF);
    let reviewer = Arc::new(CancelsOnFirst {
        inner: FakeReviewer::new(vec![reviewed(&[])]),
    });
    let recipe = rig.recipe(reviewer.clone());
    let outcome = recipe.run(rig.ctx("r1"), CancelToken::new());
    assert_eq!(outcome, RecipeOutcome::Failed);
    assert_eq!(reviewer.inner.calls(), vec![(7, SHA_A.to_string())]);
    assert_eq!(rig.store.undigested_reviews("p1").unwrap().len(), 1);
    let saved = rig.store.poll("reviewer", "p1").unwrap();
    assert_eq!(saved.etag, None);
    let plain = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    assert_eq!(
        rig.tick(&rig.recipe(plain.clone()), "r2"),
        RecipeOutcome::Pass
    );
    assert_eq!(plain.calls(), vec![(8, SHA_B.to_string())]);
}

#[test]
fn a_list_github_would_not_give_leaves_its_reason_on_the_run() {
    let rig = Rig::new();
    rig.github
        .transport()
        .fail(PULLS, Error::Unreadable("installation token"));
    let ctx = rig.ctx("r1");
    rig.store.start_run(&ctx.run).unwrap();
    let recipe = rig.recipe(Arc::new(FakeReviewer::new(vec![])));
    let outcome = recipe.run(ctx, CancelToken::new());
    assert_eq!(outcome, RecipeOutcome::Failed);
    assert_eq!(
        rig.store.run_note("r1").unwrap().as_deref(),
        Some("GitHub reply unreadable: installation token")
    );
}

#[test]
fn a_reason_cut_in_the_middle_of_an_email_keeps_none_of_it() {
    let rig = Rig::new();
    let ctx = rig.ctx("r1");
    rig.store.start_run(&ctx.run).unwrap();
    let words = "word ".repeat(56);
    ctx.keep_reason(&format!("{words}carol.jones@private.example.com"));
    let note = rig.store.run_note("r1").unwrap().unwrap();
    assert!(!note.contains("jones"), "{note}");
}

#[test]
fn the_reviewers_note_is_kept_without_addresses_or_keys() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.diff(7, DIFF);
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    let key = concat!("glpat", "-FakeFakeFake12345678");
    reviewer.set_note(&format!(
        "agy g failed: \"{key}\", carol.jones@private.example.com; used codex gpt-a"
    ));
    let ctx = rig.ctx("r1");
    rig.store.start_run(&ctx.run).unwrap();
    rig.recipe(reviewer).run(ctx, CancelToken::new());
    let note = rig.store.run_note("r1").unwrap().expect("a note");
    assert!(!note.contains("jones"), "{note}");
    assert!(!note.contains("FakeFake"), "{note}");
    assert!(note.ends_with("used codex gpt-a"), "{note}");
}

#[test]
fn a_cancelled_token_reviews_nothing() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.diff(7, DIFF);
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    let cancel = CancelToken::new();
    cancel.cancel();
    let outcome = rig.recipe(reviewer.clone()).run(rig.ctx("r1"), cancel);
    assert_eq!(outcome, RecipeOutcome::Failed);
    assert!(reviewer.calls().is_empty());
}

#[test]
fn the_report_blob_is_saved_under_its_own_sha() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.diff(7, DIFF);
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[
        Severity::High,
        Severity::Low,
    ])]));
    rig.tick(&rig.recipe(reviewer), "r1");
    let rows = rig.store.outputs_of_run("r1").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].kind, "review_report");
    assert_eq!(rows[0].trust, "bot");
    assert_eq!(rows[0].bot, "reviewer");
    assert_eq!(rows[0].project, "p1");
    let bytes = rig.outputs.read(&rows[0].sha).unwrap();
    assert_eq!(sha_of(&bytes), rows[0].sha);
    assert_eq!(rows[0].size as usize, bytes.len());
    let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(value["pull"], 7);
    assert_eq!(value["head"], SHA_A);
    assert_eq!(value["model"], "m1");
    assert_eq!(value["findings"].as_array().unwrap().len(), 2);
    let review = &rig.store.undigested_reviews("p1").unwrap()[0];
    assert_eq!((review.total, review.high, review.low), (2, 1, 1));
    assert_eq!(review.output, rows[0].sha);
}

#[test]
fn a_big_diff_is_reported_as_too_large_without_a_model_call() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    let mut big = String::from("diff --git a/x b/x\n--- a/x\n+++ b/x\n@@\n");
    for n in 0..2_100 {
        big.push_str(&format!("+line {n}\n"));
    }
    rig.diff(7, &big);
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    let ctx = rig.ctx("r1");
    rig.store.start_run(&ctx.run).unwrap();
    let recipe = rig.recipe(reviewer.clone());
    assert_eq!(recipe.run(ctx, CancelToken::new()), RecipeOutcome::Pass);
    assert!(reviewer.calls().is_empty());
    let review = &rig.store.undigested_reviews("p1").unwrap()[0];
    assert!(review.too_large);
    assert_eq!(review.verdict, "too_large");
    let bytes = rig.outputs.read(&review.output).unwrap();
    let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(value["tooLarge"], true);
    assert_eq!(
        rig.store.run_note("r1").unwrap().as_deref(),
        Some("#7 is too large to review: one change holds more than 2000 changed lines or 200000 bytes, the most one review reads.")
    );
}

#[test]
fn the_daily_cap_stops_model_reviews_and_the_next_day_resumes_them() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.diff(7, DIFF);
    for _ in 0..REVIEW_DAILY_CAP {
        assert!(rig
            .store
            .take_quota("project:p1", "review.model", REVIEW_DAILY_CAP, 1_000)
            .unwrap());
    }
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[Severity::High])]));
    let recipe = rig.recipe(reviewer.clone());
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Pass);
    assert!(reviewer.calls().is_empty());
    assert_eq!(rig.store.poll("reviewer", "p1").unwrap().etag, None);
    rig.clock.set(1_000 + 86_400_000);
    assert_eq!(rig.tick(&recipe, "r2"), RecipeOutcome::Issues);
    assert_eq!(reviewer.calls().len(), 1);
}

#[test]
fn a_failed_or_unreadable_review_leaves_the_head_for_the_next_tick() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.diff(7, DIFF);
    let reviewer = Arc::new(FakeReviewer::new(vec![
        Err(ReviewError::Failed),
        reviewed(&[]),
    ]));
    let recipe = rig.recipe(reviewer.clone());
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Failed);
    assert_eq!(rig.store.poll("reviewer", "p1").unwrap().etag, None);
    rig.clock
        .set(1_000 + crate::bots_review::HEAD_BACKOFF_BASE_MS);
    assert_eq!(rig.tick(&recipe, "r2"), RecipeOutcome::Pass);
    assert_eq!(reviewer.calls().len(), 2);
}

#[test]
fn a_project_with_no_repository_is_blocked() {
    let rig = Rig::new();
    let mut ctx = rig.ctx("r1");
    ctx.instance.project = "other".into();
    let recipe = rig.recipe(Arc::new(FakeReviewer::new(vec![])));
    assert_eq!(recipe.run(ctx, CancelToken::new()), RecipeOutcome::Blocked);
}

#[derive(Default)]
struct Sink {
    posted: Mutex<Vec<Digest>>,
}

impl DigestSink for Sink {
    fn post(&self, digest: &Digest) -> bool {
        self.posted.lock().unwrap().push(digest.clone());
        true
    }
}

fn review_row(pull: u64, high: u32, low: u32, too_large: bool) -> ReviewRow {
    ReviewRow {
        project: "p1".into(),
        repo: "octo/hello".into(),
        pull,
        head_sha: format!("{pull:040}"),
        run: "r1".into(),
        output: "ab".into(),
        verdict: "changes".into(),
        total: high + low,
        high,
        medium: 0,
        low,
        too_large,
        created_ms: 1,
        model: None,
    }
}

fn digest_run(rig: &Rig, sink: &Arc<Sink>) -> RecipeOutcome {
    let recipe = ReviewDigest::new(sink.clone());
    recipe.run(rig.ctx("d1"), CancelToken::new())
}

#[test]
fn the_digest_groups_counts_once_and_marks_them_digested() {
    let rig = Rig::new();
    rig.store.add_review(&review_row(1, 2, 1, false)).unwrap();
    rig.store.add_review(&review_row(2, 0, 3, false)).unwrap();
    rig.store.add_review(&review_row(3, 0, 0, true)).unwrap();
    let sink = Arc::new(Sink::default());
    assert_eq!(digest_run(&rig, &sink), RecipeOutcome::Issues);
    let posted = sink.posted.lock().unwrap().clone();
    assert_eq!(posted.len(), 1);
    assert_eq!(
        posted[0].summary,
        Summary {
            reviewed: 3,
            findings: 6,
            high: 2,
            medium: 0,
            low: 4,
            too_large: 1
        }
    );
    assert_eq!(posted[0].id, digest_id("p1", rig.clock.now_ms()));
    assert_eq!(digest_run(&rig, &sink), RecipeOutcome::Pass);
    assert_eq!(sink.posted.lock().unwrap().len(), 1);
}

#[test]
fn a_digest_with_no_findings_posts_nothing_but_is_marked() {
    let rig = Rig::new();
    rig.store.add_review(&review_row(1, 0, 0, false)).unwrap();
    let sink = Arc::new(Sink::default());
    assert_eq!(digest_run(&rig, &sink), RecipeOutcome::Pass);
    assert!(sink.posted.lock().unwrap().is_empty());
    assert!(rig.store.undigested_reviews("p1").unwrap().is_empty());
}

#[test]
fn the_digest_item_carries_the_counts_and_no_rating_buttons() {
    let digest = Digest {
        id: digest_id("p1", 0),
        project: "p1".into(),
        summary: Summary {
            reviewed: 2,
            findings: 4,
            high: 1,
            medium: 1,
            low: 2,
            too_large: 0,
        },
        at_ms: 0,
        posted: 0,
        review_url: None,
    };
    let item = digest_item(&digest);
    assert!(!item.id.starts_with(crate::bots_real::CARD_PREFIX));
    assert!(item.title.contains('2'));
    assert!(item.detail.contains('4'));
    let ids: Vec<_> = item.actions.iter().map(|a| a.id).collect();
    assert_eq!(ids, vec![notchling_engine::inbox::ActionId::Done]);
}

#[test]
fn the_limit_text_gives_a_reset_time() {
    let text = "Gemini can't run now. Antigravity: quota reached, resets in 2h 15m.";
    assert_eq!(resets_at_of(text, 1_000), Some(1_000 + 8_100_000));
    assert_eq!(
        resets_at_of("X can't run now. Pool: quota reached", 0),
        Some(3_600_000)
    );
    assert_eq!(resets_at_of("something else broke", 0), None);
}

#[test]
fn strict_parse_keeps_prose_out_of_a_saved_report() {
    assert!(parse("Sure! Here is the review.").is_err());
}

struct PickedTool(Option<&'static str>);

impl Reviewer for PickedTool {
    fn review(&self, _: &ReviewRequest, _: &CancelToken) -> Result<Reviewed, ReviewError> {
        Err(ReviewError::Failed)
    }

    fn tool(&self) -> Option<String> {
        self.0.map(str::to_string)
    }
}

#[test]
fn the_gate_tool_is_the_review_pick_and_none_without_one() {
    let rig = Rig::new();
    assert_eq!(
        rig.recipe(Arc::new(PickedTool(Some("codex")))).tool(),
        "codex"
    );
    assert_eq!(rig.recipe(Arc::new(PickedTool(None))).tool(), "none");
}

#[path = "review_heads_tests.rs"]
mod heads;

#[path = "review_reasons_tests.rs"]
mod reasons;

#[test]
fn without_a_model_pick_nothing_is_spent_and_one_notice_a_day_is_raised() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.diff(7, DIFF);
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[Severity::High])]));
    reviewer.set_ready(false);
    let notices = Arc::new(FakeSetupNotices::default());
    let recipe = rig.recipe(reviewer.clone()).with_notices(notices.clone());
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Blocked);
    assert_eq!(rig.tick(&recipe, "r2"), RecipeOutcome::Blocked);
    assert!(reviewer.calls().is_empty());
    assert!(rig
        .store
        .take_quota("project:p1", "review.model", 1, 1_000)
        .unwrap());
    assert_eq!(rig.diff_requests(), 0);
    assert_eq!(notices.seen(), vec![(Setup::NoPick, 0)]);
    rig.clock.set(1_000 + 86_400_000);
    rig.tick(&recipe, "r3");
    assert_eq!(notices.seen().len(), 2);
    reviewer.set_ready(true);
    assert_eq!(rig.tick(&recipe, "r4"), RecipeOutcome::Issues);
}

struct FullNow {
    inner: FakeReviewer,
    asks: FirstAsks,
    waited: Mutex<Vec<bool>>,
    room: AtomicBool,
}

impl Reviewer for FullNow {
    fn has_room(&self) -> bool {
        let waited = self.asks.of("review", 1.0).is_some();
        self.waited.lock().unwrap().push(waited);
        self.asks.waits("review", 1.0);
        self.room.load(Ordering::SeqCst)
    }

    fn review(
        &self,
        request: &ReviewRequest,
        cancel: &CancelToken,
    ) -> Result<Reviewed, ReviewError> {
        self.inner.review(request, cancel)
    }
}

#[test]
fn each_pull_request_waits_for_room_by_itself_and_costs_nothing_meanwhile() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A), spec(8, SHA_A)], Some("W/\"e1\""));
    for number in [7, 8] {
        rig.diff(number, DIFF);
    }
    let reviewer = Arc::new(FullNow {
        inner: FakeReviewer::new(vec![reviewed(&[Severity::High])]),
        asks: FirstAsks::default(),
        waited: Mutex::default(),
        room: AtomicBool::new(false),
    });
    let recipe = rig.recipe(reviewer.clone());
    rig.tick(&recipe, "r1");
    rig.tick(&recipe, "r2");
    assert!(reviewer.inner.calls().is_empty());
    assert_eq!(rig.diff_requests(), 0);
    let waited = reviewer.waited.lock().unwrap().clone();
    assert_eq!(waited, [false, false, true, true]);
    reviewer.room.store(true, Ordering::SeqCst);
    assert_eq!(rig.tick(&recipe, "r3"), RecipeOutcome::Issues);
}

#[test]
fn a_missing_gh_is_one_notice_a_day_and_a_blocked_run() {
    let rig = Rig::new();
    rig.github
        .transport()
        .fail(PULLS, Error::Unavailable(GH_NOT_FOUND));
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    let notices = Arc::new(FakeSetupNotices::default());
    let recipe = rig.recipe(reviewer.clone()).with_notices(notices.clone());
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Blocked);
    assert_eq!(rig.tick(&recipe, "r2"), RecipeOutcome::Blocked);
    assert_eq!(notices.seen(), vec![(Setup::NoGh, 0)]);
    assert!(reviewer.calls().is_empty());
}

#[test]
fn a_signed_out_gh_is_one_notice_a_day_and_a_blocked_run() {
    let rig = Rig::new();
    rig.github
        .transport()
        .fail(PULLS, Error::Unavailable(GH_SIGNED_OUT));
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    let notices = Arc::new(FakeSetupNotices::default());
    let recipe = rig.recipe(reviewer.clone()).with_notices(notices.clone());
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Blocked);
    assert_eq!(rig.tick(&recipe, "r2"), RecipeOutcome::Blocked);
    assert_eq!(notices.seen(), vec![(Setup::NoAuth, 0)]);
    assert!(reviewer.calls().is_empty());
}

#[test]
fn a_project_without_a_repository_is_one_notice_a_day_and_a_blocked_run() {
    let mut rig = Rig::new();
    rig.store = Arc::new(BotStore::in_memory_for_tests());
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    let notices = Arc::new(FakeSetupNotices::default());
    let recipe = rig.recipe(reviewer.clone()).with_notices(notices.clone());
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Blocked);
    assert_eq!(rig.tick(&recipe, "r2"), RecipeOutcome::Blocked);
    assert_eq!(notices.seen(), vec![(Setup::NoRepo, 0)]);
    rig.clock.set(1_000 + 86_400_000);
    rig.tick(&recipe, "r3");
    assert_eq!(notices.seen().len(), 2);
}

#[test]
fn review_a_head_with_a_pipeline_review_is_not_reviewed_again_by_the_poller() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A), spec(8, SHA_B)], Some("W/\"e1\""));
    rig.diff(8, DIFF);
    let row = ReviewRow {
        project: "p1".into(),
        repo: String::new(),
        pull: 0,
        head_sha: SHA_A.into(),
        run: "r0".into(),
        output: "o0".into(),
        verdict: "merge".into(),
        total: 0,
        high: 0,
        medium: 0,
        low: 0,
        too_large: false,
        created_ms: 1,
        model: None,
    };
    assert!(rig.store.add_pipeline_review(&row).unwrap());
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    let recipe = rig.recipe(reviewer.clone());
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Pass);
    assert_eq!(reviewer.calls(), vec![(8, SHA_B.to_string())]);
    assert_eq!(rig.diff_requests(), 1);
}

#[path = "review_authors_tests.rs"]
mod authors;

#[path = "review_fix_tests.rs"]
mod fixes;

#[path = "review_in_parts_tests.rs"]
mod in_parts;

#[path = "review_part_limits_tests.rs"]
mod part_limits;
