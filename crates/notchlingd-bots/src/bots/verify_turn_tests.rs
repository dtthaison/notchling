use super::*;
use crate::bots_review::MAX_WALLS;
use crate::bots_review_ports::ReviewError;
use crate::bots_verify::head::HeadVerdict;
use crate::bots_verify::tests::{
    earlier, issue, open_range, rig_with, Rig, BUG, FEATURE, NOW_MS, OTHER, PROJECT, REPO,
    SAME_TITLE,
};
use crate::bots_verify::AfterVerdict;
use notchling_work::bots::verdict_state::VerdictRow;
use notchling_work::github::{Api, Error, FakeGitHub, GraphQl, Repo};
use notchling_work::github::{Request, Response, Transport};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

fn poll(r: &Rig, watch: &mut RepoWatch, number: u64) -> Result<(), Refusal> {
    let event = notchling_work::github::watch::Event {
        kind: notchling_work::github::watch::EventKind::IssueNew,
        repo: REPO.into(),
        number,
        updated_at: "2026-12-01T10:00:00Z".into(),
    };
    watch.queue(&event, false);
    r.ops.store.put_watch_state(REPO, &watch.to_json()).unwrap();
    let target = r.target();
    let polled = r.verifier.fetch(&target, number).unwrap();
    r.verifier.start_pending(&target, polled, watch, NOW_MS)
}

fn judged(r: &Rig) -> Vec<u64> {
    let number = |prompt: String| {
        let (_, after) = prompt.split_once("Body of ")?;
        let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    };
    let asked = r.judge.asked().into_iter();
    asked.filter_map(|(_, prompt)| number(prompt)).collect()
}

struct Then<F>(F);

impl<F: Fn(u64) + Send + Sync> AfterVerdict for Then<F> {
    fn verdict(&self, _target: &Target, _before: Option<&VerdictRow>, row: &VerdictRow) {
        (self.0)(row.number)
    }
}

pub fn while_two_run(r: &Rig, act: impl Fn() + Send + Sync + 'static) {
    let jobs = r.jobs.clone();
    r.verifier
        .set_after(Arc::new(Then(move |number| match number {
            10 => {
                let second = lock(&jobs).pop().expect("a second worker");
                second();
            }
            11 => act(),
            _ => {}
        })));
    let mut watch = RepoWatch::default();
    for number in [10, 11, 12, 13] {
        assert_eq!(poll(r, &mut watch, number), Ok(()), "{number}");
        r.say(OTHER);
    }
    let first = lock(&r.jobs).remove(0);
    first();
}

#[test]
fn a_person_goes_before_the_checks_that_wait() {
    let r = rig_with("verify-person-first", "maintainer", true);
    open_range(&r, &[9, 10, 11, 12, 13]);
    let target = r.target();
    let mut watch = RepoWatch::default();
    for number in [10, 11, 12, 13] {
        assert_eq!(poll(&r, &mut watch, number), Ok(()), "{number}");
    }
    assert_eq!(r.verifier.start(&target, 9), Ok(Place::Now));
    assert_eq!(lock(&r.jobs).len(), 2);
    r.run_jobs();
    assert_eq!(judged(&r)[0], 9);
}

#[test]
fn a_check_a_person_asks_for_while_it_waits_moves_to_the_front() {
    let r = rig_with("verify-move-up", "maintainer", true);
    open_range(&r, &[9, 10, 11, 12, 13]);
    r.say(OTHER);
    let said = Arc::new(Mutex::new(Vec::new()));
    let (answers, verifier, target) = (said.clone(), r.verifier.clone(), r.target());
    while_two_run(&r, move || {
        for number in [9, 13, 10, 11] {
            lock(&answers).push(verifier.start(&target, number));
        }
    });
    assert_eq!(
        *lock(&said),
        [
            Ok(Place::Queued),
            Ok(Place::Queued),
            Err(Refusal::Busy),
            Err(Refusal::Busy)
        ]
    );
    assert_eq!(judged(&r), [10, 11, 13, 9, 12]);
    let who = crate::github_watch::verdicts_key(PROJECT);
    assert_eq!(r.ops.store.quota_used(&who, "verdicts", NOW_MS).unwrap(), 5);
}

#[test]
fn a_persons_waiting_check_judges_the_issue_as_it_is_at_its_turn() {
    let r = rig_with("verify-fresh", "maintainer", true);
    open_range(&r, &[9, 12, 13]);
    r.say(OTHER);
    let target = r.target();
    for number in [9, 12, 13] {
        assert!(r.verifier.start(&target, number).is_ok(), "{number}");
    }
    r.put(9, "Another title");
    r.put_as(12, "Issue 12", "closed", false);
    r.github.transport().fail(
        "repos/octo/hello/issues/13",
        Error::Unavailable("no network"),
    );
    for number in [9, 12, 13] {
        assert!(r.verifier.read(&target, number).is_ok(), "{number}");
    }
    r.run_jobs();
    let asked = r.judge.asked();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].1.contains("Another title"), "{}", asked[0].1);
    assert_eq!(r.numbers(), [9, 13]);
    let failed = r.stored(13).unwrap();
    assert_eq!(failed.outcome, "failed");
    assert_eq!(failed.detail, "github");
    let who = crate::github_watch::verdicts_key(PROJECT);
    assert_eq!(r.ops.store.quota_used(&who, "verdicts", NOW_MS).unwrap(), 1);
}

#[test]
fn a_waiting_check_is_dropped_when_the_project_has_another_repository() {
    let r = rig_with("verify-moved", "maintainer", true);
    open_range(&r, &[12]);
    let target = r.target();
    assert_eq!(r.verifier.start(&target, 12), Ok(Place::Now));
    let mut moved = r.ops.store.project_repo(PROJECT).unwrap().unwrap();
    moved.repo = "octo/elsewhere".into();
    r.ops.store.set_project_repo(&moved).unwrap();
    r.run_jobs();
    assert!(r.judge.asked().is_empty());
    assert!(r.numbers().is_empty());
    assert!(!r.verifier.flying(&target.repo, 12));
}

fn head_beside(r: &Rig, then: impl Fn(&Verifier) + Send + Sync + 'static) -> HeadVerdict {
    let limit = std::time::Duration::from_secs(5);
    let (sent, answer) = std::sync::mpsc::channel();
    let sent = Mutex::new(sent);
    let waited = Arc::new(AtomicBool::new(false));
    let seen = waited.clone();
    let (verifier, target) = (r.verifier.clone(), r.target());
    while_two_run(r, move || {
        let (sent, own, to) = (lock(&sent).clone(), verifier.clone(), target.clone());
        std::thread::spawn(move || sent.send(own.verify_head(&to, 9)));
        let until = std::time::Instant::now() + limit;
        while !verifier.flying(&target.repo, 9) || verifier.start(&target, 9) != Ok(Place::Queued) {
            assert!(std::time::Instant::now() < until, "the head never waited");
            std::thread::yield_now();
        }
        then(&verifier);
        seen.store(true, Ordering::SeqCst);
    });
    assert!(waited.load(Ordering::SeqCst), "the head never waited");
    answer.recv_timeout(limit).expect("an answer")
}

#[test]
fn a_heads_check_waits_in_the_same_line() {
    let r = rig_with("verify-head-line", "maintainer", true);
    open_range(&r, &[9, 10, 11, 12, 13]);
    r.say(OTHER);
    let judge = r.judge.clone();
    let found = head_beside(&r, move |_| assert_eq!(judge.asked().len(), 2));
    let HeadVerdict::Row(row) = found else {
        panic!("{found:?}");
    };
    assert_eq!((row.number, row.outcome.as_str()), (9, "other"));
    assert_eq!(judged(&r), [10, 11, 9, 12, 13]);
}

#[test]
fn a_stop_lets_go_of_the_checks_that_wait() {
    let r = rig_with("verify-stop-line", "maintainer", true);
    open_range(&r, &[9, 10, 11, 12, 13]);
    let found = head_beside(&r, |verifier| {
        verifier.stop(Some(PROJECT));
        let repo = Repo::parse(REPO).unwrap();
        for number in [9, 12, 13] {
            assert!(!verifier.flying(&repo, number), "{number}");
        }
    });
    assert_eq!(found, HeadVerdict::Busy);
    assert_eq!(judged(&r), [10, 11]);
}

#[test]
fn checks_that_wait_count_towards_the_days_verdicts() {
    let r = rig_with("verify-owed", "maintainer", true);
    open_range(&r, &[9, 10, 11]);
    let mut settings = r.ops.store.verify_settings(PROJECT).unwrap();
    settings.caps.insert("verdicts".into(), 2);
    r.ops.store.put_verify_settings(PROJECT, &settings).unwrap();
    let target = r.target();
    assert_eq!(r.verifier.start(&target, 9), Ok(Place::Now));
    assert_eq!(r.verifier.start(&target, 10), Ok(Place::Now));
    assert_eq!(r.verifier.start(&target, 11), Err(Refusal::Busy));
    let mut watch = RepoWatch::default();
    assert_eq!(poll(&r, &mut watch, 11), Err(Refusal::Busy));
    r.run_jobs();
    assert_eq!(judged(&r), [10, 9]);
    let who = crate::github_watch::verdicts_key(PROJECT);
    assert_eq!(r.ops.store.quota_used(&who, "verdicts", NOW_MS).unwrap(), 2);
}

#[test]
fn a_persons_check_spends_its_verdict_when_it_starts() {
    let r = rig_with("verify-cancel-quota", "maintainer", true);
    open_range(&r, &[12]);
    let target = r.target();
    let who = crate::github_watch::verdicts_key(PROJECT);
    let used = || r.ops.store.quota_used(&who, "verdicts", NOW_MS).unwrap();
    assert_eq!(r.verifier.start(&target, 12), Ok(Place::Now));
    assert_eq!(used(), 0);
    assert_eq!(r.verifier.stop(Some(PROJECT)), 1);
    r.run_jobs();
    assert!(r.judge.asked().is_empty());
    assert_eq!(used(), 0);
    assert_eq!(r.verifier.start(&target, 12), Ok(Place::Now));
    r.run_jobs();
    assert_eq!(r.judge.asked().len(), 1);
    assert_eq!(used(), 1);
}

type Act = Arc<Mutex<Option<(&'static str, Box<dyn FnOnce() + Send>)>>>;

struct Interrupted {
    github: Arc<FakeGitHub>,
    act: Act,
}

impl Transport for Interrupted {
    fn get(&self, request: &Request) -> Result<Response, Error> {
        let act = lock(&self.act).take_if(|(route, _)| request.key().starts_with(*route));
        if let Some((_, act)) = act {
            act();
        }
        self.github.transport().get(request)
    }

    fn graphql(&self, request: &GraphQl) -> Result<Response, Error> {
        self.github.transport().graphql(request)
    }
}

pub struct Stopping {
    pub verifier: Arc<Verifier>,
    act: Act,
}

impl Stopping {
    pub fn new(r: &Rig) -> Stopping {
        let act = Act::default();
        let github = Interrupted {
            github: r.github.clone(),
            act: act.clone(),
        };
        let jobs = r.jobs.clone();
        let verifier = Verifier::new(
            r.ops.store.clone(),
            Arc::new(Api::new(github).with_clock(|| 1_700_000_000)),
            r.judge.clone(),
            r.repro.clone(),
            Arc::new(move |job| lock(&jobs).push(job)),
            Arc::new(|| NOW_MS),
        );
        Stopping { verifier, act }
    }

    pub fn run_and_stop_at(&self, r: &Rig, route: &'static str) {
        let verifier = self.verifier.clone();
        let stop = move || assert_eq!(verifier.stop(Some(PROJECT)), 1);
        *lock(&self.act) = Some((route, Box::new(stop)));
        r.run_jobs();
        assert!(lock(&self.act).is_none(), "{route} was never read");
    }
}

#[test]
fn a_check_stopped_while_it_reads_from_github_spends_and_stores_nothing() {
    let r = rig_with("turn-stop", "maintainer", true);
    open_range(&r, &[12]);
    let target = r.target();
    let who = crate::github_watch::verdicts_key(PROJECT);
    let used = || r.ops.store.quota_used(&who, "verdicts", NOW_MS).unwrap();
    let stopping = Stopping::new(&r);
    for route in [
        "repos/octo/hello/issues/12",
        "repos/octo/hello/issues?state=open",
        "repos/octo/hello/issues?state=closed",
    ] {
        assert_eq!(stopping.verifier.start(&target, 12), Ok(Place::Now));
        stopping.run_and_stop_at(&r, route);
        assert!(r.stored(12).is_none(), "{route}");
        assert_eq!(used(), 0, "{route}");
        assert!(!stopping.verifier.flying(&target.repo, 12));
    }
    r.say(OTHER);
    assert_eq!(stopping.verifier.start(&target, 12), Ok(Place::Now));
    r.run_jobs();
    assert_eq!(r.stored(12).unwrap().outcome, "other");
    assert_eq!(used(), 1);
}

#[test]
fn an_asked_check_the_limit_refuses_at_its_turn_says_so() {
    let r = rig_with("turn-refused", "maintainer", true);
    open_range(&r, &[12, 13]);
    let target = r.target();
    r.put_verdict(13, "reproduced", 5);
    for number in [12, 13] {
        assert_eq!(r.verifier.start(&target, number), Ok(Place::Now));
    }
    let mut settings = r.ops.store.verify_settings(PROJECT).unwrap();
    settings.caps.insert("verdicts".into(), 0);
    r.ops.store.put_verify_settings(PROJECT, &settings).unwrap();
    r.run_jobs();
    assert!(r.judge.asked().is_empty());
    let row = r.stored(12).expect("a row that says why");
    assert_eq!(row.outcome, "failed");
    assert_eq!(row.detail, "limit_reached");
    assert_eq!(r.stored(13).unwrap().outcome, "reproduced");
}

fn no_room() -> Result<String, ReviewError> {
    Err(ReviewError::Limit { resets_at: 9 })
}

#[test]
fn an_asked_check_no_account_has_room_for_says_so_and_can_run_again() {
    let r = rig_with("turn-no-account", "maintainer", true);
    open_range(&r, &[12, 13]);
    let target = r.target();
    r.put_verdict(13, "reproduced", 5);
    for number in [12, 13] {
        r.judge.reply(no_room());
        assert_eq!(r.verifier.start(&target, number), Ok(Place::Now));
    }
    r.run_jobs();
    let row = r.stored(12).expect("a row that says why");
    assert_eq!(row.outcome, "failed");
    assert_eq!(row.detail, "limit_reached");
    assert!(row.issue_hash.is_empty(), "it was not judged");
    assert_eq!(r.stored(13).unwrap().outcome, "reproduced");
}

#[test]
fn a_verdict_asked_for_a_pull_request_is_busy_while_no_account_has_room() {
    for refused in [no_room(), Err(ReviewError::ReplyLimit { resets_at: 9 })] {
        let r = rig_with("turn-head-no-account", "maintainer", false);
        open_range(&r, &[12]);
        r.judge.reply(refused);
        let found = r.verifier.verify_head(&r.target(), 12);
        assert_eq!(found, HeadVerdict::Busy);
        assert!(r.stored(12).is_none());
    }
}

#[test]
fn a_claim_refused_after_a_first_answer_is_no_wall() {
    let bug = issue(12, SAME_TITLE, "body");
    let same = [earlier(3, SAME_TITLE)];
    let feature = issue(12, "Add a theme", "body");
    for (tag, first, asked, others) in [
        ("turn-second-same", BUG, &bug, &same[..]),
        ("turn-second-fit", FEATURE, &feature, &[]),
        ("turn-second-try", "no verdict", &feature, &[]),
    ] {
        let r = rig_with(tag, "maintainer", false);
        for _ in 0..=MAX_WALLS {
            r.say(first);
            r.judge.reply(no_room());
            let found = r.verifier.verify_as(&r.target(), asked, others, false);
            assert!(found.is_none(), "{tag}: {found:?}");
        }
    }
}
