use super::*;
use crate::bots_ops::tests::{rig as ops_rig, Rig as OpsRig};
use crate::inbox_ops_tests::{rig as inbox_rig, Rig as InboxRig};
use notchling_engine::forge::{FakeForge as FakeWrites, ForgeCall};
use notchling_work::bots::review_state::ProjectRepo;
use notchling_work::github::Untrusted;

pub(crate) const APP: &str = "notchling-agents[bot]";
pub(crate) const REPO: &str = "acme/app";
pub(crate) const PROJECT: &str = "acme/app";

pub(crate) fn pull(number: u64, author: &str, draft: bool) -> Pull {
    Pull {
        number,
        head_sha: format!("{number:040x}"),
        head_repo: None,
        head_ref: format!("agent/{number}"),
        base_ref: "main".into(),
        author: author.into(),
        association: String::new(),
        is_draft: draft,
        closed: false,
        labels: Vec::new(),
        updated_at: "2026-12-03T00:00:00Z".into(),
        title_hash: "h".into(),
        title: Untrusted::new(format!("Fix thing {number}")),
        body: Untrusted::new(String::new()),
    }
}

pub(crate) fn green() -> CheckSummary {
    CheckSummary {
        total: 2,
        passed: 2,
        ..Default::default()
    }
}

pub(crate) fn red() -> CheckSummary {
    CheckSummary {
        total: 2,
        passed: 1,
        failed: 1,
        failing: vec!["unit tests".into()],
        ..Default::default()
    }
}

pub(crate) fn running() -> CheckSummary {
    CheckSummary {
        total: 2,
        passed: 1,
        pending: 1,
        ..Default::default()
    }
}

#[derive(Default)]
pub(crate) struct FakeForge {
    pub pulls: Mutex<Vec<Pull>>,
    pub checks: Mutex<HashMap<u64, CheckSummary>>,
}

impl FakeForge {
    pub fn put(&self, pull: Pull, checks: CheckSummary) {
        lock(&self.checks).insert(pull.number, checks);
        lock(&self.pulls).push(pull);
    }

    pub fn recheck(&self, number: u64, checks: CheckSummary) {
        lock(&self.checks).insert(number, checks);
    }
}

impl Forge for FakeForge {
    fn pulls(&self, _repo: &Repo) -> Result<Vec<Pull>, Error> {
        Ok(lock(&self.pulls).clone())
    }

    fn files(&self, _repo: &Repo, _number: u64) -> Result<u64, Error> {
        Ok(3)
    }

    fn checks(&self, _repo: &Repo, sha: &str) -> Result<CheckSummary, Error> {
        let number = u64::from_str_radix(sha, 16).unwrap_or(0);
        Ok(lock(&self.checks).get(&number).cloned().unwrap_or_default())
    }
}

type Job = Box<dyn FnOnce() + Send>;

pub(crate) struct Rig {
    pub ops: OpsRig,
    pub inbox: InboxRig,
    pub forge: Arc<FakeForge>,
    pub writes: Arc<FakeWrites>,
    pub jobs: Arc<Mutex<Vec<Job>>>,
    pub cards: Arc<MergeCards>,
}

pub(crate) fn rig(tag: &str) -> Rig {
    let ops = ops_rig(tag, true);
    ops.install("maintainer", PROJECT);
    ops.store
        .set_project_repo(&ProjectRepo {
            project: PROJECT.into(),
            repo: REPO.into(),
            root: "/tmp/none".into(),
            trusted: vec![],
        })
        .expect("repo");
    let inbox = inbox_rig();
    let forge = Arc::new(FakeForge::default());
    let writes = Arc::new(FakeWrites::new());
    let jobs: Arc<Mutex<Vec<Job>>> = Arc::new(Mutex::new(Vec::new()));
    let queue = jobs.clone();
    let spawn: Spawn = Arc::new(move |job| lock(&queue).push(job));
    let cards = MergeCards::new(
        ops.store.clone(),
        inbox.ops.clone(),
        forge.clone(),
        writes.clone(),
        spawn,
        {
            let tick = std::sync::atomic::AtomicI64::new(5_000);
            Arc::new(move || tick.fetch_add(1, Ordering::SeqCst))
        },
    );
    Rig {
        ops,
        inbox,
        forge,
        writes,
        jobs,
        cards,
    }
}

fn approve(number: u64) -> ForgeCall {
    ForgeCall::Approve {
        repo: REPO.into(),
        number,
    }
}

fn merge(number: u64, auto: bool) -> ForgeCall {
    ForgeCall::Merge {
        repo: REPO.into(),
        number,
        auto,
    }
}

impl Rig {
    pub fn items(&self) -> Vec<Item> {
        self.inbox
            .ops
            .items()
            .into_iter()
            .filter(|i| i.id.starts_with(ID_PREFIX))
            .collect()
    }

    pub fn card_of(&self, number: u64) -> Item {
        let suffix = format!("#{number}:");
        self.items()
            .into_iter()
            .find(|i| i.id.contains(&suffix))
            .expect("a card")
    }

    pub fn run_jobs(&self) {
        let jobs: Vec<Job> = std::mem::take(&mut *lock(&self.jobs));
        for job in jobs {
            job();
        }
    }

    pub fn gh_calls(&self) -> Vec<ForgeCall> {
        self.writes.calls()
    }
}

fn actions(item: &Item) -> Vec<ActionId> {
    item.actions.iter().map(|a| a.id).collect()
}

#[test]
fn a_card_for_each_open_pull_the_app_opened_and_none_for_the_rest() {
    let r = rig("merge-cards");
    r.forge.put(pull(1, APP, false), green());
    r.forge.put(pull(2, APP, true), green());
    r.forge.put(pull(3, "someone", false), green());
    r.forge.put(pull(4, "dependabot[bot]", false), green());
    r.forge.put(pull(5, APP, false), red());
    r.forge.put(pull(6, APP, false), running());
    r.cards.refresh();
    let numbers: Vec<u64> = r
        .items()
        .iter()
        .map(|i| i.open.as_ref().unwrap()["pr"]["number"].as_u64().unwrap())
        .collect();
    assert_eq!(numbers, vec![1]);
    let ok = r.card_of(1);
    assert_eq!(actions(&ok), vec![ActionId::Done, ActionId::Open]);
    assert!(ok.title.contains("#1") && ok.title.contains("Fix thing 1"));
    assert!(ok.detail.contains("Checks passing") && ok.detail.contains("3 files changed"));
    assert_eq!(
        ok.open.as_ref().unwrap()["url"],
        "https://github.com/acme/app/pull/1"
    );
    assert!(ok.needs_user());
    assert!(r.gh_calls().is_empty());
}

#[test]
fn a_card_comes_when_the_checks_pass_and_a_second_pass_changes_nothing() {
    let r = rig("merge-update");
    r.forge.put(pull(1, APP, false), running());
    r.cards.refresh();
    assert!(r.items().is_empty());
    r.forge.recheck(1, green());
    r.cards.refresh();
    let first = r.card_of(1);
    assert!(first.detail.contains("Checks passing"));
    r.cards.refresh();
    assert_eq!(r.items().len(), 1);
    assert_eq!(r.card_of(1).id, first.id);
}

#[test]
fn a_card_goes_when_a_check_fails_and_comes_back_under_a_fresh_id() {
    let r = rig("merge-red-again");
    r.forge.put(pull(1, APP, false), green());
    r.cards.refresh();
    let first = r.card_of(1).id;
    for not_passing in [red(), running()] {
        r.forge.recheck(1, not_passing);
        r.cards.refresh();
        assert!(r.items().is_empty());
        r.cards.refresh();
        assert!(r.items().is_empty());
    }
    assert!(r.inbox.ops.decide(&first, ActionId::Done, "mac").is_err());
    r.forge.recheck(1, green());
    r.cards.refresh();
    assert_eq!(r.items().len(), 1);
    assert_ne!(r.card_of(1).id, first);
    r.run_jobs();
    assert!(r.gh_calls().is_empty());
}

#[test]
fn the_check_that_waits_for_the_users_approval_does_not_hold_the_card_back() {
    let r = rig("merge-gate-waits");
    let waits = CheckSummary {
        total: 2,
        passed: 1,
        pending: 1,
        approval_pending: 1,
        ..Default::default()
    };
    r.forge.put(pull(1, APP, false), waits);
    r.cards.refresh();
    assert!(r.card_of(1).detail.contains("Checks passing"));
    let both = CheckSummary {
        total: 3,
        passed: 1,
        pending: 2,
        approval_pending: 1,
        ..Default::default()
    };
    r.forge.recheck(1, both);
    r.cards.refresh();
    assert!(r.items().is_empty());
}

#[test]
fn a_merged_or_closed_pull_takes_its_card_away() {
    let r = rig("merge-gone");
    r.forge.put(pull(1, APP, false), green());
    r.cards.refresh();
    assert_eq!(r.items().len(), 1);
    lock(&r.forge.pulls).clear();
    r.cards.refresh();
    assert!(r.items().is_empty());
}

#[test]
fn approve_and_merge_asks_the_forge_to_approve_then_auto_merge() {
    let r = rig("merge-click");
    r.forge.put(pull(7, APP, false), green());
    r.cards.refresh();
    let card = r.card_of(7);
    let done = r.inbox.ops.decide(&card.id, ActionId::Done, "mac").unwrap();
    assert!(done.answered);
    assert!(r.gh_calls().is_empty());
    r.run_jobs();
    assert_eq!(r.gh_calls(), vec![approve(7), merge(7, true)]);
    let after = r.card_of(7);
    assert_eq!(after.state, State::Answered);
    assert_eq!(after.outcome.unwrap().state, OutcomeState::Applied);
    r.cards.refresh();
    assert_eq!(r.items().len(), 1);
    assert_eq!(r.gh_calls().len(), 2);
}

#[test]
fn auto_merge_off_merges_plainly_only_when_the_checks_passed() {
    let auto_off =
        || ForgeError::invalid("Pull request Auto merge is not allowed for this repository");
    let r = rig("merge-plain");
    r.writes.fail("merge_pull_auto", "7", auto_off());
    r.forge.put(pull(7, APP, false), green());
    r.cards.refresh();
    let card = r.card_of(7);
    r.inbox.ops.decide(&card.id, ActionId::Done, "mac").unwrap();
    r.run_jobs();
    assert_eq!(
        r.gh_calls(),
        vec![approve(7), merge(7, true), merge(7, false)]
    );
    assert_eq!(r.card_of(7).outcome.unwrap().state, OutcomeState::Applied);

    let r = rig("merge-plain-running");
    r.writes.fail("merge_pull_auto", "8", auto_off());
    r.forge.put(pull(8, APP, false), green());
    r.cards.refresh();
    let card = r.card_of(8);
    r.inbox.ops.decide(&card.id, ActionId::Done, "mac").unwrap();
    r.forge.recheck(8, running());
    r.run_jobs();
    assert_eq!(r.gh_calls().len(), 2);
    let failed = r.card_of(8).outcome.unwrap();
    assert_eq!(failed.state, OutcomeState::Failed);
    assert!(failed.reason.unwrap().contains("Auto merge is not allowed"));
}

#[test]
fn a_missing_gh_says_gh_not_found_on_the_card() {
    use notchling_engine::forge::github::CliForge;
    use notchling_engine::machines::runner::{CommandResult, ScriptedRunner, NOT_FOUND};
    let r = rig("merge-no-gh");
    let runner = Arc::new(ScriptedRunner::new());
    runner.on(
        |_| true,
        CommandResult::new(NOT_FOUND, "", "No such file or directory (os error 2)"),
    );
    let cards = MergeCards::new(
        r.ops.store.clone(),
        r.inbox.ops.clone(),
        r.forge.clone(),
        Arc::new(CliForge::shared(runner.clone(), FORGE_CLI, WRITE_SECS).quiet()),
        {
            let queue = r.jobs.clone();
            Arc::new(move |job| lock(&queue).push(job))
        },
        Arc::new(|| 9_000),
    );
    r.forge.put(pull(7, APP, false), green());
    cards.refresh();
    let card = r.card_of(7);
    r.inbox.ops.decide(&card.id, ActionId::Done, "mac").unwrap();
    r.run_jobs();
    assert_eq!(runner.calls().len(), 1);
    let outcome = r.card_of(7).outcome.unwrap();
    assert_eq!(outcome.state, OutcomeState::Failed);
    assert_eq!(outcome.reason.as_deref(), Some("gh not found"));
}

#[test]
fn a_failed_approve_keeps_the_card_with_the_reason_and_does_not_merge() {
    let r = rig("merge-fail");
    r.writes.fail(
        "approve_pull",
        "7",
        ForgeError::invalid("GraphQL: could not approve\nmore"),
    );
    r.forge.put(pull(7, APP, false), green());
    r.cards.refresh();
    let card = r.card_of(7);
    r.inbox.ops.decide(&card.id, ActionId::Done, "mac").unwrap();
    r.run_jobs();
    assert_eq!(r.gh_calls().len(), 1);
    let kept = r.card_of(7);
    let outcome = kept.outcome.unwrap();
    assert_eq!(outcome.state, OutcomeState::Failed);
    assert_eq!(
        outcome.reason.as_deref(),
        Some("GraphQL: could not approve")
    );
    r.cards.refresh();
    assert_eq!(r.items().len(), 1);
    r.forge.pulls.lock().unwrap()[0].head_sha = format!("{:040x}", 99);
    r.forge.recheck(99, green());
    r.cards.refresh();
    assert_eq!(r.items().len(), 2);
}

#[test]
fn approve_all_runs_each_pull_once() {
    let r = rig("merge-all");
    r.forge.put(pull(1, APP, false), green());
    r.forge.put(pull(2, APP, false), green());
    r.cards.refresh();
    for item in r.items() {
        let first = r.inbox.ops.decide(&item.id, ActionId::Done, "mac").unwrap();
        assert!(first.answered);
        let again = r.inbox.ops.decide(&item.id, ActionId::Done, "mac").unwrap();
        assert!(!again.answered);
    }
    r.run_jobs();
    let calls = r.gh_calls();
    assert_eq!(calls.len(), 4);
    for n in [1, 2] {
        let reviews = calls.iter().filter(|c| **c == approve(n)).count();
        let merges = calls.iter().filter(|c| **c == merge(n, true)).count();
        assert_eq!((reviews, merges), (1, 1));
    }
}

#[test]
fn a_failing_or_running_pull_gets_no_card() {
    let r = rig("merge-failing-none");
    r.forge.put(pull(5, APP, false), red());
    r.forge.put(pull(6, APP, false), running());
    r.forge.put(pull(7, APP, false), CheckSummary::default());
    r.cards.refresh();
    assert!(r.items().is_empty());
}

#[test]
fn a_card_raised_before_a_restart_answers_again() {
    let r = rig("merge-restart");
    r.forge.put(pull(7, APP, false), green());
    r.cards.refresh();
    let before = r.card_of(7).id;
    let again = MergeCards::new(
        r.ops.store.clone(),
        r.inbox.ops.clone(),
        r.forge.clone(),
        r.writes.clone(),
        {
            let queue = r.jobs.clone();
            Arc::new(move |job| lock(&queue).push(job))
        },
        Arc::new(|| 9_000),
    );
    again.refresh();
    assert_eq!(r.items().len(), 1);
    assert_eq!(r.card_of(7).id, before);
    assert!(
        r.inbox
            .ops
            .decide(&before, ActionId::Done, "mac")
            .unwrap()
            .answered
    );
    r.run_jobs();
    assert_eq!(r.gh_calls().len(), 2);
}

#[test]
fn the_app_is_a_bot_login_and_a_named_login_must_match() {
    assert!(opened_by_app("notchling-agents[bot]", None));
    assert!(!opened_by_app("dependabot[bot]", None));
    assert!(!opened_by_app("maker", None));
    assert!(!opened_by_app("maker", Some("maker")));
    assert!(opened_by_app(
        "notchling-agents[bot]",
        Some("Notchling-Agents")
    ));
    assert!(!opened_by_app(
        "dependabot[bot]",
        Some("notchling-agents[bot]")
    ));
}
