use super::*;
use crate::bots_dispatch::{Parts, JITTER_LOW_MS};
use crate::bots_plan_card_port::NoPlanCards;
use crate::bots_ports::{FakeClock, FixedJitter, LimitsGate, NoCards, NoNotices, Reading};
use crate::bots_recipe::Recipes;
use crate::bots_review_ports::{FakeReviewer, ReviewError, Reviewed};
use crate::switches::Switches;
use notchling_engine::bots::outputs::OutputStore;
use notchling_engine::bots::review::{Findings, Verdict};
use notchling_engine::bots::review_post::ReviewSettings;
use notchling_engine::bots::review_state::ProjectRepo;
use notchling_engine::bots::{
    CatchUp, Follow, Grant, Instance, Overlap, TemplateRef, Trigger, TriggerKind,
};
use notchling_engine::github::{FakeGitHub, GitHub};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

pub(crate) const SHA_A: &str = "1111111111111111111111111111111111111111";
const SHA_B: &str = "2222222222222222222222222222222222222222";
const BASE: &str = "3333333333333333333333333333333333333333";
pub(crate) const PULLS: &str = "repos/octo/hello/pulls";
pub(crate) const DIFF: &str = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,1 +1,2 @@\n fn a() {}\n+fn b() {}\n";
const START: i64 = 10 * 3_600_000;
const MINUTE: i64 = 60_000;
pub(crate) const WAIT: Duration = Duration::from_secs(10);
const FAR: i64 = 1 << 50;

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct Room;

impl LimitsGate for Room {
    fn reading(&self, _tool: &str) -> Option<Reading> {
        Some(Reading::room())
    }
}

pub(crate) fn pulls(sha: &str) -> String {
    format!(
        "[{{\"number\":7,\"title\":\"T\",\"body\":\"B\",\"draft\":false,\"updated_at\":\"2026-11-28T10:00:00Z\",\"head\":{{\"sha\":\"{sha}\",\"ref\":\"f\"}},\"base\":{{\"sha\":\"{BASE}\",\"ref\":\"main\"}},\"user\":{{\"login\":\"octo\"}},\"labels\":[]}}]"
    )
}

fn clean() -> Result<Reviewed, ReviewError> {
    Ok(Reviewed {
        findings: Findings {
            verdict: Verdict::Merge,
            findings: Vec::new(),
        },
        model: "m1".into(),
    })
}

pub(crate) struct Rig {
    pub(crate) store: Arc<BotStore>,
    pub(crate) switches: Arc<Switches>,
    pub(crate) dispatcher: Arc<Dispatcher>,
    pub(crate) poll: Arc<ReviewPoll>,
    pub(crate) reviewer: Arc<FakeReviewer>,
    pub(crate) github: Arc<FakeGitHub>,
    pub(crate) heads: Arc<ReviewHeads>,
    clock: Arc<FakeClock>,
    dir: PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.dispatcher.close();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub(crate) fn rig() -> Rig {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("nl-rev-poll-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let store = Arc::new(BotStore::in_memory_for_tests());
    store
        .set_project_repo(&ProjectRepo {
            project: "p1".into(),
            repo: "octo/hello".into(),
            root: "/tmp/hello".into(),
            trusted: Vec::new(),
        })
        .expect("repo");
    store
        .upsert_instance(&Instance {
            bot: BOT.into(),
            project: "p1".into(),
            organization: "personal".into(),
            level: Level::Active,
            follow: Follow::Pin,
            template: TemplateRef {
                id: "reviewer".into(),
                version: 1,
                hash: "h".into(),
            },
        })
        .expect("instance");
    store
        .upsert_grant(&Grant {
            bot: BOT.into(),
            project: "p1".into(),
            tools: Vec::new(),
            paths: Vec::new(),
            network: Vec::new(),
            commands: Vec::new(),
            card_id: "c1".into(),
            expires_at: FAR,
        })
        .expect("grant");
    store
        .add_trigger(&Trigger {
            id: "heads".into(),
            bot: BOT.into(),
            project: "p1".into(),
            kind: TriggerKind::Manual,
            recipe: HEADS_RECIPE.into(),
            active_hours: None,
            overlap: Overlap::Skip,
            catch_up: CatchUp::Merge,
            budget_share: 0,
            on: true,
            since: 0,
        })
        .expect("trigger");
    let github = Arc::new(FakeGitHub::fake());
    let reviewer = Arc::new(FakeReviewer::new(vec![clean(), clean()]));
    let reads: Arc<dyn GitHub> = github.clone();
    let heads = Arc::new(ReviewHeads::new(
        reads,
        reviewer.clone(),
        Arc::new(OutputStore::new(&dir)),
    ));
    let switches = Arc::new(Switches::off());
    let clock = FakeClock::at(START);
    let dispatcher = Dispatcher::new(Parts {
        store: store.clone(),
        clock: clock.clone(),
        limits: Arc::new(Room),
        recipes: Arc::new(Recipes::new().with(heads.clone())),
        notices: Arc::new(NoNotices),
        cards: Arc::new(NoCards),
        plans: Arc::new(NoPlanCards),
        jitter: Arc::new(FixedJitter(2 * JITTER_LOW_MS)),
        switches: switches.clone(),
        events: None,
    });
    switches.bots.set(true);
    let poll = ReviewPoll::new(store.clone(), &dispatcher);
    Rig {
        store,
        switches,
        dispatcher,
        poll,
        reviewer,
        github,
        heads,
        clock,
        dir,
    }
}

impl Rig {
    fn tick(&self, at: i64) -> Vec<String> {
        self.clock.set(at);
        let started = self.poll.tick(at);
        assert!(self.dispatcher.wait_idle(WAIT), "the run ends in time");
        started
    }

    fn runs(&self) -> usize {
        self.store.runs_of_trigger("heads", 50).expect("runs").len()
    }
}

#[test]
fn two_ticks_inside_the_interval_start_one_run() {
    let r = rig();
    r.github
        .transport()
        .ok(PULLS, &pulls(SHA_A), Some("W/\"e1\""));
    r.github.transport().ok(&format!("{PULLS}/7"), DIFF, None);
    assert_eq!(r.tick(START), vec!["p1".to_string()]);
    assert!(r.tick(START + 4 * MINUTE).is_empty());
    assert_eq!(r.runs(), 1);
    assert_eq!(r.store.review_polled("p1").unwrap(), START);
    assert_eq!(r.reviewer.calls(), vec![(7, SHA_A.to_string())]);
}

#[test]
fn the_project_interval_sets_how_often_the_poll_runs() {
    let r = rig();
    r.github
        .transport()
        .ok(PULLS, &pulls(SHA_A), Some("W/\"e1\""));
    r.github.transport().ok(&format!("{PULLS}/7"), DIFF, None);
    let slow = ReviewSettings {
        every_minutes: 10,
        ..ReviewSettings::default()
    };
    r.store.put_review_settings("p1", &slow).unwrap();
    assert_eq!(r.tick(START).len(), 1);
    assert!(r.tick(START + 5 * MINUTE).is_empty());
    assert_eq!(r.tick(START + 10 * MINUTE).len(), 1);
    assert_eq!(r.runs(), 2);
}

#[test]
fn the_bots_switch_off_starts_no_run() {
    let r = rig();
    r.github
        .transport()
        .ok(PULLS, &pulls(SHA_A), Some("W/\"e1\""));
    r.switches.bots.set(false);
    assert!(r.tick(START).is_empty());
    assert!(r.tick(START + 10 * MINUTE).is_empty());
    assert_eq!(r.runs(), 0);
    assert_eq!(r.store.review_polled("p1").unwrap(), 0);
    assert!(r.reviewer.calls().is_empty());
}

#[test]
fn a_new_head_after_the_interval_starts_one_review() {
    let r = rig();
    r.github
        .transport()
        .ok(PULLS, &pulls(SHA_A), Some("W/\"e1\""));
    r.github
        .transport()
        .ok(PULLS, &pulls(SHA_B), Some("W/\"e2\""));
    r.github.transport().ok(&format!("{PULLS}/7"), DIFF, None);
    assert_eq!(r.tick(START).len(), 1);
    assert!(r.tick(START + MINUTE).is_empty());
    assert_eq!(r.tick(START + 5 * MINUTE).len(), 1);
    assert_eq!(r.runs(), 2);
    assert_eq!(
        r.reviewer.calls(),
        vec![(7, SHA_A.to_string()), (7, SHA_B.to_string())]
    );
}

#[test]
fn a_run_already_going_counts_as_the_poll() {
    let r = rig();
    r.github
        .transport()
        .ok(PULLS, &pulls(SHA_A), Some("W/\"e1\""));
    let open = notchling_engine::bots::Run {
        id: "r-open".into(),
        item: None,
        trigger: Some("heads".into()),
        machine: "local".into(),
        tool: "agy".into(),
        model: String::new(),
        idem_key: "open".into(),
        started: START,
        ended: None,
        outcome: None,
    };
    r.store.start_run(&open).unwrap();
    assert!(r.tick(START).is_empty());
    assert_eq!(r.store.review_polled("p1").unwrap(), START);
    assert!(r.reviewer.calls().is_empty());
}

#[test]
fn one_head_maps_each_answer_to_a_run_outcome() {
    assert_eq!(outcome_of(OneReview::Reviewed), RecipeOutcome::Pass);
    assert_eq!(outcome_of(OneReview::AlreadyDone), RecipeOutcome::Pass);
    assert_eq!(outcome_of(OneReview::NotWanted), RecipeOutcome::Blocked);
    assert_eq!(outcome_of(OneReview::Capped), RecipeOutcome::Blocked);
    assert_eq!(outcome_of(OneReview::Limit), RecipeOutcome::Failed);
}
