use super::*;
use crate::bots_ops::tests::{rig as ops_rig, Rig as OpsRig};
use crate::inbox_ops_tests::{rig as inbox_rig, Rig as InboxRig};
use crate::op_group::OpGroup;
use notchling_engine::forge::{FakeForge as FakeWrites, ForgeCall};
use notchling_work::bots::review_state::ProjectRepo;
use notchling_work::delivery::train::gates::CHECK as GATE;
use notchling_work::github::RunState::{self, Failed, Passed, Pending};
use notchling_work::github::{FakeTransport, Untrusted};

pub(crate) const APP: &str = "notchling-agents[bot]";
pub(crate) const REPO: &str = "acme/app";
pub(crate) const PROJECT: &str = "acme/app";

pub(crate) fn pull(number: u64, author: &str, draft: bool) -> Pull {
    Pull {
        merged: false,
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

pub(crate) fn reported(runs: &[(&str, RunState)]) -> CheckSummary {
    let count = |state: RunState| runs.iter().filter(|(_, s)| *s == state).count() as u64;
    let gate = |state: Option<RunState>| {
        runs.iter()
            .filter(|(name, s)| *name == GATE && state.is_none_or(|state| *s == state))
            .count() as u64
    };
    let failing = runs.iter().filter(|(_, s)| *s == Failed);
    CheckSummary {
        total: runs.len() as u64,
        passed: count(Passed),
        failed: count(Failed),
        pending: count(Pending),
        failing: failing.map(|(name, _)| name.to_string()).collect(),
        truncated: false,
        approval_pending: gate(Some(Pending)),
        gate: gate(None),
        runs: runs
            .iter()
            .map(|(name, state)| (name.to_string(), *state))
            .collect(),
    }
}

pub(crate) fn green() -> CheckSummary {
    reported(&[("unit tests", Passed), ("lint", Passed)])
}

pub(crate) fn red() -> CheckSummary {
    reported(&[("unit tests", Failed), ("lint", Passed)])
}

pub(crate) fn running() -> CheckSummary {
    reported(&[("unit tests", Pending), ("lint", Passed)])
}

#[derive(Default)]
pub(crate) struct FakeForge {
    pub pulls: Mutex<Vec<Pull>>,
    pub checks: Mutex<HashMap<u64, CheckSummary>>,
    pub script: Mutex<std::collections::VecDeque<CheckSummary>>,
    pub listed: Mutex<Vec<String>>,
    pub list_unreadable: AtomicBool,
    pub enforced: Mutex<Vec<String>>,
    pub enforced_fails: Mutex<Option<Error>>,
    pub statuses: Mutex<Reports>,
    pub statuses_fail: Mutex<Option<Error>>,
}

fn whole(names: &Mutex<Vec<String>>) -> Required {
    Required {
        names: lock(names).clone(),
        complete: true,
    }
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

    fn required(&self, _repo: &Repo, _branch: &str) -> Result<Required, Error> {
        if self.list_unreadable.load(Ordering::SeqCst) {
            return Err(Error::Server(502));
        }
        Ok(whole(&self.listed))
    }

    fn enforced(&self, _repo: &Repo, _branch: &str) -> Result<Required, Error> {
        match lock(&self.enforced_fails).clone() {
            Some(error) => Err(error),
            None => Ok(whole(&self.enforced)),
        }
    }

    fn statuses(&self, _repo: &Repo, _sha: &str) -> Result<Reports, Error> {
        match lock(&self.statuses_fail).clone() {
            Some(error) => Err(error),
            None => Ok(lock(&self.statuses).clone()),
        }
    }

    fn checks(&self, _repo: &Repo, sha: &str) -> Result<CheckSummary, Error> {
        if let Some(next) = lock(&self.script).pop_front() {
            return Ok(next);
        }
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
    pub clock: Arc<std::sync::atomic::AtomicI64>,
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
    let clock = Arc::new(std::sync::atomic::AtomicI64::new(5_000));
    let cards = MergeCards::new(
        ops.store.clone(),
        inbox.ops.clone(),
        forge.clone(),
        writes.clone(),
        spawn,
        {
            let tick = clock.clone();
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
        clock,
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
        head: format!("{number:040x}"),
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
    r.looks();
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
    r.looks();
    let first = r.card_of(1);
    assert!(first.detail.contains("Checks passing"));
    r.cards.refresh();
    assert_eq!(r.items().len(), 1);
    assert_eq!(r.card_of(1).id, first.id);
}

#[test]
fn a_card_goes_when_a_check_fails_and_comes_back_when_they_pass() {
    let r = rig("merge-red-again");
    r.forge.put(pull(1, APP, false), green());
    r.looks();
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
    assert_eq!(r.card_of(1).id, first);
    r.run_jobs();
    assert!(r.gh_calls().is_empty());
}

#[test]
fn the_check_that_waits_for_the_users_approval_does_not_hold_the_card_back() {
    let r = rig("merge-gate-waits");
    let waits = reported(&[("unit tests", Passed), (GATE, Pending)]);
    r.forge.put(pull(1, APP, false), waits);
    r.looks();
    assert!(r.card_of(1).detail.contains("Checks passing"));
    let both = reported(&[("unit tests", Passed), (GATE, Pending), ("lint", Pending)]);
    r.forge.recheck(1, both);
    r.cards.refresh();
    assert!(r.items().is_empty());
}

#[test]
fn a_merged_or_closed_pull_takes_its_card_away() {
    let r = rig("merge-gone");
    r.forge.put(pull(1, APP, false), green());
    r.looks();
    assert_eq!(r.items().len(), 1);
    lock(&r.forge.pulls).clear();
    r.cards.refresh();
    assert!(r.items().is_empty());
}

#[test]
fn approve_and_merge_asks_the_forge_to_approve_then_auto_merge() {
    let r = rig("merge-click");
    r.forge.put(pull(7, APP, false), green());
    r.looks();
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
    r.looks();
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
    r.looks();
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
        {
            let tick = r.clock.clone();
            Arc::new(move || tick.load(Ordering::SeqCst))
        },
    );
    r.forge.put(pull(7, APP, false), green());
    r.looks_at(&cards);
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
    r.looks();
    let card = r.card_of(7);
    r.inbox.ops.decide(&card.id, ActionId::Done, "mac").unwrap();
    r.run_jobs();
    assert_eq!(r.gh_calls().len(), 1);
    let kept = r.card_of(7);
    assert!(kept.needs_user());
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
    r.looks();
    assert_eq!(r.items().len(), 1, "the old head's card makes room");
    assert!(r.items()[0].id.ends_with(&sha(99)));
}

#[test]
fn approve_all_runs_each_pull_once() {
    let r = rig("merge-all");
    r.forge.put(pull(1, APP, false), green());
    r.forge.put(pull(2, APP, false), green());
    r.looks();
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
    r.looks();
    assert!(r.items().is_empty());
}

#[test]
fn a_card_raised_before_a_restart_answers_again() {
    let r = rig("merge-restart");
    r.forge.put(pull(7, APP, false), green());
    r.looks();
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

const TEN_MINUTES: i64 = 600_000;

impl Rig {
    pub fn later(&self, ms: i64) {
        self.clock.fetch_add(ms, Ordering::SeqCst);
    }

    pub fn looks(&self) {
        self.looks_at(&self.cards);
    }

    pub fn looks_at(&self, cards: &MergeCards) {
        cards.refresh();
        self.later(SECOND_LOOK_MS);
        cards.refresh();
    }
}

#[test]
fn a_pull_no_check_reports_on_gets_a_card_after_ten_minutes() {
    let r = rig("merge-silent");
    r.forge.put(pull(7, APP, false), CheckSummary::default());
    r.forge
        .put(pull(8, APP, false), reported(&[(GATE, Pending)]));
    r.looks();
    assert!(r.items().is_empty());
    r.later(TEN_MINUTES);
    r.looks();
    assert_eq!(r.items().len(), 2);
    for number in [7, 8] {
        let card = r.card_of(number);
        assert!(
            card.detail.contains("No checks reported"),
            "{}",
            card.detail
        );
        assert_eq!(actions(&card), vec![ActionId::Done, ActionId::Open]);
        assert!(card.needs_user());
    }
}

#[test]
fn ten_red_pulls_do_not_hide_a_green_one() {
    let r = rig("merge-past-ten");
    for number in 1..=10 {
        r.forge.put(pull(number, APP, false), red());
    }
    r.forge.put(pull(11, APP, false), green());
    r.looks();
    assert_eq!(r.items().len(), 1);
    assert!(r.card_of(11).needs_user());
    r.forge.recheck(11, red());
    r.cards.refresh();
    assert!(r.items().is_empty());
}

#[test]
fn a_merge_the_card_allows_goes_through_while_our_gate_waits() {
    let r = rig("merge-plain-gate");
    r.writes.fail(
        "merge_pull_auto",
        "7",
        ForgeError::invalid("Pull request Auto merge is not allowed for this repository"),
    );
    let waits = reported(&[("unit tests", Passed), (GATE, Pending)]);
    r.forge.put(pull(7, APP, false), waits);
    r.looks();
    let card = r.card_of(7);
    r.inbox.ops.decide(&card.id, ActionId::Done, "mac").unwrap();
    r.run_jobs();
    assert_eq!(
        r.gh_calls(),
        vec![approve(7), merge(7, true), merge(7, false)]
    );
    assert_eq!(r.card_of(7).outcome.unwrap().state, OutcomeState::Applied);
}

#[test]
fn the_first_card_takes_two_green_looks_and_a_rerun_keeps_its_id() {
    let r = rig("merge-two-looks");
    r.forge.put(pull(1, APP, false), green());
    r.cards.refresh();
    assert!(r.items().is_empty());
    r.later(SECOND_LOOK_MS);
    r.cards.refresh();
    let first = r.card_of(1).id;
    OpGroup::call(
        &*r.inbox.ops,
        &crate::consent_testkit::app_caller(),
        notchling_local_api::ops::INBOX_SEEN,
        &json!({"ids": [first]}),
    )
    .unwrap();
    r.forge.recheck(1, running());
    r.cards.refresh();
    assert!(r.items().is_empty());
    r.forge.recheck(1, green());
    r.cards.refresh();
    assert_eq!(r.card_of(1).id, first);
    assert!(r.card_of(1).seen);
}

#[test]
fn a_card_is_never_left_without_the_entry_that_answers_it() {
    let (done, finished) = std::sync::mpsc::channel();
    let racing = std::thread::spawn(move || {
        let r = rig("merge-race");
        r.forge.put(pull(1, APP, false), green());
        r.looks();
        let started = std::time::Instant::now();
        let mut rounds = 0;
        let mut dead = 0;
        while rounds < 600 && started.elapsed().as_secs() < 10 && dead == 0 {
            rounds += 1;
            r.forge.recheck(1, running());
            r.cards.refresh();
            let script = [green(), running()];
            lock(&r.forge.script).extend(script);
            let gate = std::sync::Barrier::new(2);
            std::thread::scope(|scope| {
                for _ in 0..2 {
                    scope.spawn(|| {
                        gate.wait();
                        r.cards.refresh();
                    });
                }
            });
            let tracked = lock(&r.cards.tracked);
            dead += r
                .items()
                .iter()
                .filter(|item| item.state == State::Open)
                .filter(|item| {
                    !tracked
                        .values()
                        .any(|t| t.id == item.id && t.phase == Phase::Open)
                })
                .count();
        }
        let _ = done.send(dead);
    });
    let dead = finished
        .recv_timeout(std::time::Duration::from_secs(90))
        .expect("the race finished");
    assert_eq!(dead, 0, "a card nothing answers");
    assert!(racing.join().is_ok());
}

fn sha(number: u64) -> String {
    format!("{number:040x}")
}

fn on_github(
    required: &str,
    pages: &[&str],
    tag: &str,
    more: impl FnOnce(&FakeTransport),
) -> (Rig, Arc<MergeCards>) {
    use notchling_work::github::{FakeGitHub, Response};
    let r = rig(tag);
    let github = FakeGitHub::fake();
    let head = sha(7);
    let listed = json!([{
        "number": 7, "title": "Fix thing 7", "body": "", "draft": false, "state": "open",
        "updated_at": "2026-12-03T00:00:00Z",
        "head": {"sha": head, "ref": "agent/7", "repo": {"full_name": REPO}},
        "base": {"sha": sha(1), "ref": "main"},
        "user": {"login": APP}, "labels": []
    }]);
    let fake = github.transport();
    fake.ok("repos/acme/app/pulls?state", &listed.to_string(), None);
    fake.ok("repos/acme/app/pulls/7/files", "[]", None);
    fake.ok(
        "repos/acme/app/contents/.notchling/delivery.json",
        &format!(r#"{{"version": 1, "approvers": ["octo"], "checks": {{"pr": {required}}}}}"#),
        None,
    );
    let runs = format!("repos/acme/app/commits/{head}/check-runs");
    for (index, body) in pages.iter().enumerate() {
        let page = index + 1;
        let route = match page {
            1 => runs.clone(),
            _ => format!("{runs}?per_page=100&page={page}"),
        };
        let link = format!("<https://api.github.com/x?page={}>; rel=\"next\"", page + 1);
        let headers: &[(&str, &str)] = if page < pages.len() {
            &[("link", link.as_str())]
        } else {
            &[]
        };
        fake.respond(&route, Response::new(200, headers, body));
    }
    more(fake);
    let clock = r.clock.clone();
    let cards = MergeCards::new(
        r.ops.store.clone(),
        r.inbox.ops.clone(),
        Arc::new(GhForge::new(Arc::new(github))),
        r.writes.clone(),
        Arc::new(|job: Job| job()),
        Arc::new(move || clock.fetch_add(1, Ordering::SeqCst)),
    );
    (r, cards)
}

fn no_rules(fake: &FakeTransport) {
    fake.ok("repos/acme/app/rules/branches/main", "[]", None);
    fake.ok(
        "repos/acme/app/branches/main",
        r#"{"protected": false}"#,
        None,
    );
    fake.ok(
        &format!("repos/acme/app/commits/{}/status", sha(7)),
        r#"{"state": "pending", "statuses": [], "total_count": 0}"#,
        None,
    );
}

#[test]
fn the_project_s_required_checks_decide_and_every_page_is_read() {
    let first = r#"{"total_count": 3, "check_runs": [
        {"id": 1, "name": "unit", "status": "completed", "conclusion": "success"}]}"#;
    let second = r#"{"total_count": 3, "check_runs": [
        {"id": 2, "name": "optional lint", "status": "completed", "conclusion": "failure"},
        {"id": 3, "name": "delivery-gate", "status": "queued", "conclusion": null}]}"#;
    let (r, cards) = on_github(r#"["unit"]"#, &[first, second], "merge-required", no_rules);
    r.looks_at(&cards);
    let card = r.card_of(7);
    assert!(card.detail.contains("Checks passing"), "{}", card.detail);
}

#[test]
fn a_required_check_that_never_reports_is_said_after_ten_minutes() {
    let only = r#"{"total_count": 1, "check_runs": [
        {"id": 1, "name": "unit", "status": "completed", "conclusion": "success"}]}"#;
    let (r, cards) = on_github(
        r#"["unit", "e2e"]"#,
        &[only],
        "merge-required-missing",
        no_rules,
    );
    r.looks_at(&cards);
    assert!(r.items().is_empty());
    r.later(TEN_MINUTES);
    r.looks_at(&cards);
    let card = r.card_of(7);
    assert!(
        card.detail.contains("Not every check reported"),
        "{}",
        card.detail
    );
}

#[path = "merge_hold_tests.rs"]
mod hold;

#[test]
fn a_merge_press_with_no_cards_left_says_why() {
    let gone = MergeResponder {
        cards: Weak::new(),
        why: Default::default(),
    };
    assert!(!gone.answered(&Item::default(), ActionId::Done));
    assert_eq!(
        gone.refusal_note().as_deref(),
        Some(notchling_locale::inbox::refused_stopping())
    );
}
