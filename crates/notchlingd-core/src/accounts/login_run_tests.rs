use crate::accounts_login::{
    Check, LoginDesk, LoginSessions, Logins, Place, SignInPage, SignedIn, Spawn, State, Used, Why,
    BUSY_CHECKS, CLAIM_CHECKS, CLEAN_CHECKS, CLEAN_FOR_MS, GONE_AFTER_MS, SHOWN_FOR_MS,
};
use crate::acting_ops::Room;
use crate::limits_ops_tests::TempDir;
use notchling_engine::limits::renew::{Claim, Claims};
use notchling_local_api::topics;
use notchling_locale as t;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

const JOB: &str = "6ce4c19c";
const URL: &str = "https://claude.com/cai/oauth/authorize?x=1";

struct Fake {
    log: Mutex<Vec<String>>,
    checks: Mutex<VecDeque<Check>>,
    last: Mutex<Check>,
    busy: AtomicBool,
    busy_after_renew: AtomicBool,
    claims: Claims,
    used: Mutex<VecDeque<Used>>,
    use_now: Mutex<Used>,
    starts: Mutex<Result<Option<String>, String>>,
    named: Mutex<Option<String>>,
    closes: AtomicBool,
    close_next: Mutex<VecDeque<bool>>,
    on_end: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    slow: Mutex<Option<Box<dyn Fn() + Send>>>,
    opens: AtomicBool,
    page: Mutex<Result<SignedIn, Why>>,
    at_page: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    events: Mutex<Vec<(String, Value)>>,
}

impl Default for Fake {
    fn default() -> Fake {
        Fake {
            log: Mutex::default(),
            checks: Mutex::default(),
            last: Mutex::new(Check::Expired),
            busy: AtomicBool::new(false),
            busy_after_renew: AtomicBool::new(false),
            claims: Claims::default(),
            used: Mutex::default(),
            use_now: Mutex::new(Used::No),
            starts: Mutex::new(Ok(Some(JOB.to_string()))),
            named: Mutex::new(None),
            closes: AtomicBool::new(true),
            close_next: Mutex::default(),
            on_end: Mutex::new(None),
            slow: Mutex::new(None),
            opens: AtomicBool::new(true),
            page: Mutex::new(Ok(SignedIn::Cancelled)),
            at_page: Mutex::new(None),
            events: Mutex::default(),
        }
    }
}

impl Fake {
    fn note(&self, what: &str) {
        self.log.lock().unwrap().push(what.to_string());
    }

    fn count(&self, what: &str) -> usize {
        let log = self.log.lock().unwrap();
        log.iter().filter(|l| *l == what).count()
    }

    fn closed(&self) -> usize {
        self.count(&format!("close {JOB}"))
    }

    fn answers(&self, checks: &[Check]) {
        self.checks.lock().unwrap().extend(checks.iter().cloned());
    }

    fn page(&self, end: SignedIn) {
        *self.page.lock().unwrap() = Ok(end);
    }

    fn used_now(&self, used: Used) {
        *self.use_now.lock().unwrap() = used;
    }

    fn ends(&self) -> Vec<Value> {
        let events = self.events.lock().unwrap();
        events
            .iter()
            .filter(|(event, _)| event == topics::ACCOUNTS_LOGIN_ENDED)
            .map(|(_, data)| data.clone())
            .collect()
    }
}

impl LoginDesk for Fake {
    fn check(&self, _place: &Place) -> Check {
        self.note("check");
        let mut last = self.last.lock().unwrap();
        if let Some(next) = self.checks.lock().unwrap().pop_front() {
            *last = next;
        }
        last.clone()
    }

    fn changed(&self) {
        self.note("changed");
    }

    fn claim(&self, config_dir: Option<&str>) -> Option<Claim> {
        self.note("claim");
        self.claims.take(config_dir)
    }

    fn busy(&self, _config_dir: Option<&str>) -> bool {
        self.busy.load(Ordering::SeqCst)
    }

    fn renew(&self, config_dir: Option<&str>) {
        self.note("renew");
        assert!(
            self.claims.take(config_dir).is_none(),
            "a renewer holds the claim on its place"
        );
        if self.busy_after_renew.load(Ordering::SeqCst) {
            self.busy.store(true, Ordering::SeqCst);
        }
    }

    fn sign_in(&self, _place: &Place) -> Result<SignInPage, Why> {
        self.note("sign_in");
        let end = self.page.lock().unwrap().clone()?;
        let at_page = self.at_page.lock().unwrap().take();
        Ok(SignInPage {
            url: URL.into(),
            wait: Box::new(move || {
                if let Some(at_page) = at_page {
                    at_page();
                }
                end
            }),
        })
    }

    fn open(&self, url: &str) -> bool {
        assert_eq!(url, URL);
        self.note("page");
        self.opens.load(Ordering::SeqCst)
    }

    fn cancel(&self) {
        self.note("cancel");
    }
}

impl LoginSessions for Fake {
    fn open(&self, _place: &Place, name: &str) -> Result<Option<String>, String> {
        self.note("open");
        *self.named.lock().unwrap() = Some(name.to_string());
        self.starts.lock().unwrap().clone()
    }

    fn find(&self, name: &str) -> Option<String> {
        self.note("find");
        let named = self.named.lock().unwrap();
        (named.as_deref() == Some(name)).then(|| JOB.to_string())
    }

    fn used(&self, job: &str) -> Used {
        assert_eq!(job, JOB);
        let next = self.used.lock().unwrap().pop_front();
        next.unwrap_or(*self.use_now.lock().unwrap())
    }

    fn close(&self, job: &str) -> bool {
        self.note(&format!("close {job}"));
        if let Some(slow) = self.slow.lock().unwrap().as_ref() {
            slow();
        }
        let next = self.close_next.lock().unwrap().pop_front();
        next.unwrap_or(self.closes.load(Ordering::SeqCst))
    }
}

impl Room for Fake {
    fn publish(&self, _topic: &str, event: &str, data: &Value) {
        self.events
            .lock()
            .unwrap()
            .push((event.to_string(), data.clone()));
        let on_end = self.on_end.lock().unwrap().take();
        if let Some(on_end) = on_end {
            on_end();
        }
    }

    fn publish_to(&self, _owner: &str, _topic: &str, _event: &str, _data: &Value) {}

    fn publish_by_tier(&self, topic: &str, event: &str, app: &Value, _agents: &Value) {
        self.publish(topic, event, app);
    }

    fn can_answer(&self) -> bool {
        true
    }

    fn can_follow(&self, _topic: &str) -> bool {
        true
    }

    fn followed(&self, _topic: &str) -> bool {
        false
    }

    fn can_answer_prompts(&self) -> bool {
        false
    }

    fn follow_prompts(&self, _node: &str, _lease_ms: u64) {}

    fn attach_prompt_push(&self, _push: Arc<dyn crate::cluster_forward::PromptPush>) {}
}

type Held = Arc<Mutex<Vec<Box<dyn FnOnce() + Send>>>>;

struct Rig {
    dir: TempDir,
    fake: Arc<Fake>,
    logins: Arc<Logins>,
    clock: Arc<AtomicI64>,
}

impl Rig {
    fn left(&self) -> Vec<Value> {
        std::fs::read_to_string(self.dir.path("login-sessions").join("started.json"))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn leave(&self, place: &str, job: Option<&str>) {
        let left = json!([{"name": "earlier", "place": place, "job": job, "at_ms": 0}]);
        self.dir
            .write("login-sessions/started.json", &left.to_string());
        *self.fake.named.lock().unwrap() = Some("earlier".into());
    }
}

fn inline() -> Spawn {
    Arc::new(|job| {
        job();
        true
    })
}

fn held() -> (Spawn, Held) {
    let jobs: Held = Arc::default();
    let kept = jobs.clone();
    let spawn: Spawn = Arc::new(move |job| {
        kept.lock().unwrap().push(job);
        true
    });
    (spawn, jobs)
}

fn rig_with(tag: &str, spawn: Spawn) -> Rig {
    let dir = TempDir::new(tag);
    let fake = Arc::new(Fake::default());
    let clock = Arc::new(AtomicI64::new(1));
    let now = clock.clone();
    let logins = Logins::new(
        fake.clone(),
        fake.clone(),
        fake.clone(),
        dir.path("login-sessions"),
    )
    .with_spawn(spawn)
    .with_clock(Arc::new(move || now.load(Ordering::SeqCst)))
    .with_pause(Arc::new(|_| {}));
    Rig {
        dir,
        fake,
        logins: Arc::new(logins),
        clock,
    }
}

fn rig(tag: &str) -> Rig {
    rig_with(tag, inline())
}

fn place() -> Place {
    Place {
        account: "acc-w".into(),
        lane: Some("work".into()),
        config_dir: Some("lanes/work".into()),
        folder: "w/api".into(),
    }
}

#[test]
fn a_login_that_already_works_starts_nothing() {
    let r = rig("run-good");
    r.fake.answers(&[Check::Good]);
    let end = r.logins.start(place(), None);
    assert_eq!(end.state, State::SignedIn);
    assert_eq!(end.message, t::accounts::login_signed_in());
    assert_eq!(r.fake.count("renew") + r.fake.count("open"), 0);
}

#[test]
fn claude_code_renewing_on_request_leaves_no_session() {
    let r = rig("run-renew");
    r.fake.answers(&[Check::Expired, Check::Good]);
    let end = r.logins.start(place(), None);
    assert_eq!(end.state, State::SignedIn);
    assert_eq!(r.fake.count("renew"), 1);
    assert_eq!(r.fake.count("open"), 0);
    assert_eq!(r.fake.count("sign_in"), 0);
}

#[test]
fn a_login_renewed_by_the_start_removes_the_session_it_started() {
    let r = rig("run-start");
    r.fake
        .answers(&[Check::Expired, Check::Expired, Check::Expired, Check::Good]);
    let end = r.logins.start(place(), None);
    assert_eq!(end.state, State::SignedIn);
    assert_eq!(r.fake.count("open"), 1);
    assert_eq!(r.fake.closed(), 1);
    assert_eq!(r.fake.count("sign_in"), 0);
    assert_eq!(end.job, None, "the removed session isn't named any more");
    assert!(r.left().is_empty());
}

#[test]
fn a_session_that_is_not_ready_yet_is_asked_about_again_and_removed() {
    let r = rig("run-slow-state");
    r.fake
        .answers(&[Check::Expired, Check::Expired, Check::Good]);
    r.fake
        .used
        .lock()
        .unwrap()
        .extend([Used::Gone, Used::Unknown, Used::Unknown]);
    let end = r.logins.start(place(), None);
    assert_eq!(end.state, State::SignedIn);
    assert_eq!(r.fake.closed(), 1);
    assert_eq!(end.job, None);
    assert!(r.left().is_empty());
}

#[test]
fn a_session_that_stays_is_removed_by_the_next_log_in_or_the_next_start() {
    let r = rig("run-kept");
    r.fake
        .answers(&[Check::Expired, Check::Expired, Check::Good]);
    r.fake.used_now(Used::Unknown);
    r.logins.start(place(), None);
    assert_eq!(r.fake.closed(), 0, "nobody can say yet that it is unused");
    assert_eq!(r.left().len(), 1);
    assert_eq!(r.left()[0]["job"], JOB);

    r.fake.used_now(Used::No);
    r.fake.closes.store(false, Ordering::SeqCst);
    r.logins.start(place(), None);
    let tried = r.fake.closed();
    assert_eq!(tried, 1 + CLEAN_CHECKS as usize);
    assert_eq!(r.left().len(), 1, "a failed stop or rm is tried again");

    r.fake.closes.store(true, Ordering::SeqCst);
    r.logins.start(place(), None);
    let tried = tried + 1;
    assert_eq!(
        r.fake.closed(),
        tried,
        "even when the login is good at once"
    );
    assert!(r.left().is_empty());

    r.leave("home", Some(JOB));
    r.logins.start(place(), None);
    assert_eq!(r.fake.closed(), tried, "another lane's is left to its own");
    r.logins.sweep();
    assert_eq!(r.fake.closed(), tried + 1);
    assert!(r.left().is_empty());
}

#[test]
fn a_start_that_timed_out_is_found_by_its_name_and_removed() {
    let r = rig("run-timed-out");
    *r.fake.starts.lock().unwrap() = Err("claude took too long.".into());
    r.fake.page(SignedIn::Yes);
    r.logins.start(place(), None);
    assert_eq!(r.fake.closed(), 1);
    assert!(r.left().is_empty());

    r.leave("work", None);
    r.logins.sweep();
    assert_eq!(r.fake.closed(), 2, "after a restart too");
    assert!(r.left().is_empty());
}

#[test]
fn a_session_that_is_gone_is_forgotten_after_a_while() {
    let r = rig("run-gone");
    r.leave("work", Some(JOB));
    r.fake.used_now(Used::Gone);
    r.logins.sweep();
    assert_eq!(r.left().len(), 1);
    r.clock.store(GONE_AFTER_MS, Ordering::SeqCst);
    r.logins.sweep();
    assert!(r.left().is_empty());
    assert_eq!(r.fake.closed(), 0);
}

#[test]
fn a_session_someone_typed_in_stays() {
    let r = rig("run-typed");
    r.fake.used_now(Used::Yes);
    r.fake
        .answers(&[Check::Expired, Check::Expired, Check::Good]);
    let end = r.logins.start(place(), None);
    assert_eq!(end.state, State::SignedIn);
    assert_eq!(r.fake.count("open"), 1);
    assert_eq!(r.fake.closed(), 0);
    assert_eq!(end.job.as_deref(), Some(JOB));
    r.logins.sweep();
    assert_eq!(r.fake.closed(), 0);
    assert!(r.left().is_empty(), "it is the person's session now");
}

#[test]
fn a_login_claude_code_cannot_renew_goes_to_the_browser() {
    let r = rig("run-browser");
    r.fake.page(SignedIn::Yes);
    let mut checks = vec![Check::Expired; 12];
    checks.push(Check::Good);
    r.fake.answers(&checks);
    let end = r.logins.start(place(), None);
    assert_eq!(end.state, State::SignedIn, "{end:?}");
    assert_eq!(r.fake.closed(), 1);
    assert_eq!(r.fake.count("sign_in"), 1);
    assert_eq!(r.fake.count("page"), 1);
    let ends = r.fake.ends();
    assert_eq!(ends.len(), 1, "one end is published");
    assert_eq!(ends[0]["state"], "signed_in");
    assert_eq!(ends[0]["run"], end.run);
}

#[test]
fn a_sign_in_as_another_account_names_it_on_the_row_only() {
    let r = rig("run-wrong");
    let why = t::accounts::login_wrong_account("b@example.com", "w@example.com");
    r.fake.page(SignedIn::No(Why::other_account(&why)));
    let end = r.logins.start(place(), None);
    assert_eq!(end.state, State::Failed);
    assert_eq!(end.message, t::accounts::login_failed(&why));
    assert_eq!(end.url, None);
    let ended = r.fake.ends().remove(0);
    let agents = ended["agentMessage"].as_str().unwrap_or_default();
    assert_eq!(
        agents,
        t::accounts::login_failed(t::accounts::login_other_private())
    );
    assert!(!agents.contains('@'), "{agents}");
}

#[test]
fn another_accounts_login_in_the_place_is_never_signed_in() {
    let why = Why::other_account("b@example.com is signed in there.");
    let good_at = [0, 1, 2, 4];
    for (n, before) in good_at.into_iter().enumerate() {
        let r = rig(&format!("run-other-{n}"));
        r.fake.answers(&vec![Check::Expired; before]);
        r.fake.answers(&[Check::NotHere(why.clone())]);
        let end = r.logins.start(place(), None);
        assert_eq!(end.state, State::Failed, "{before}");
        assert_eq!(end.message, t::accounts::login_failed(&why.row));
        assert_eq!(r.fake.count("sign_in"), 0);
    }
    let r = rig("run-other-after-page");
    r.fake.page(SignedIn::Yes);
    r.fake.answers(&vec![Check::Expired; 12]);
    r.fake.answers(&[Check::NotHere(why.clone())]);
    assert_eq!(r.logins.start(place(), None).state, State::Failed);
    assert_eq!(r.fake.count("sign_in"), 1);
}

#[test]
fn a_cancelled_sign_in_says_so() {
    let r = rig("run-cancel");
    let end = r.logins.start(place(), None);
    assert_eq!(end.state, State::Failed);
    assert_eq!(end.message, t::accounts::login_cancelled());
}

#[test]
fn a_page_that_does_not_open_ends_the_run() {
    let r = rig("run-no-page");
    r.fake.opens.store(false, Ordering::SeqCst);
    let end = r.logins.start(place(), None);
    assert_eq!(end.state, State::Failed);
    assert_eq!(
        end.message,
        t::accounts::login_failed(t::accounts::login_no_page())
    );
    assert_eq!(r.fake.count("cancel"), 1);
}

#[test]
fn a_waiting_page_opens_again_or_is_cancelled_only_while_it_waits() {
    let r = rig("run-again");
    assert!(r.logins.open_again("acc-w").is_none());
    assert!(r.logins.cancel("acc-w").is_none());
    let seen: Arc<Mutex<Vec<Option<bool>>>> = Arc::default();
    let (tell, fake, logins) = (seen.clone(), r.fake.clone(), r.logins.clone());
    *r.fake.at_page.lock().unwrap() = Some(Box::new(move || {
        let again = || logins.open_again("acc-w").map(|opened| opened.is_ok());
        tell.lock().unwrap().push(again());
        fake.opens.store(false, Ordering::SeqCst);
        tell.lock().unwrap().push(again());
        logins.cancel("acc-w");
    }));
    r.logins.start(place(), None);
    assert_eq!(*seen.lock().unwrap(), [Some(true), Some(false)]);
    assert_eq!(r.fake.count("page"), 3);
    assert_eq!(r.fake.count("cancel"), 1);
    assert!(r.logins.open_again("acc-w").is_none());
    r.logins.cancel("acc-w");
    assert_eq!(r.fake.count("cancel"), 1, "nothing waits any more");

    let (spawn, _jobs) = held();
    let r = rig_with("run-again-early", spawn);
    r.logins.start(place(), None);
    let early = r.logins.open_again("acc-w").unwrap().unwrap();
    assert_eq!(early.state, State::Working, "no page yet");
    assert_eq!(r.fake.count("page"), 0);
    assert_eq!(r.logins.cancel("acc-w").unwrap().state, State::Working);
    assert_eq!(r.fake.count("cancel"), 0);
}

#[test]
fn a_read_that_says_nothing_about_the_login_opens_nothing() {
    let r = rig("run-unreadable");
    r.fake
        .answers(&[Check::Unreadable(Why::plain("No answer."))]);
    let end = r.logins.start(place(), None);
    assert_eq!(end.state, State::Failed);
    assert_eq!(end.message, t::accounts::login_failed("No answer."));
    assert_eq!(r.fake.count("open") + r.fake.count("sign_in"), 0);
}

#[test]
fn a_second_click_while_one_is_under_way_opens_nothing_new() {
    let (spawn, jobs) = held();
    let r = rig_with("run-twice", spawn);
    let first = r.logins.start(place(), None);
    let second = r.logins.start(place(), None);
    assert_eq!(first.state, State::Working);
    assert_eq!(second, first);
    assert_eq!(jobs.lock().unwrap().len(), 1);
    assert!(r.logins.running("acc-w"));
    let job = jobs.lock().unwrap().pop().unwrap();
    job();
    assert!(!r.logins.running("acc-w"));
    assert_eq!(r.fake.count("open"), 1);
}

#[test]
fn a_run_that_gets_no_thread_ends_as_failed() {
    let r = rig_with("run-no-thread", Arc::new(|_| false));
    let end = r.logins.start(place(), None);
    assert_eq!(end.state, State::Failed);
    assert_eq!(end.message, t::accounts::login_stopped());
    assert!(!r.logins.running("acc-w"));
    assert_eq!(r.fake.ends().len(), 1);
}

#[test]
fn a_busy_lane_gets_no_second_renewer() {
    let r = rig("run-busy");
    r.fake.busy.store(true, Ordering::SeqCst);
    r.fake.answers(&[Check::Expired, Check::Good]);
    let end = r.logins.start(place(), None);
    assert_eq!(end.state, State::SignedIn, "its own session renewed it");
    assert_eq!(r.fake.count("renew") + r.fake.count("open"), 0);

    let r = rig("run-busy-expired");
    r.fake.busy.store(true, Ordering::SeqCst);
    r.logins.start(place(), None);
    assert_eq!(r.fake.count("renew") + r.fake.count("open"), 0);
    assert_eq!(r.fake.count("check"), 1 + BUSY_CHECKS as usize);
    assert_eq!(r.fake.count("sign_in"), 1);
}

#[test]
fn a_session_opened_while_claude_code_was_asked_gets_no_second_one() {
    let r = rig("run-busy-later");
    r.fake.busy_after_renew.store(true, Ordering::SeqCst);
    r.logins.start(place(), None);
    assert_eq!(r.fake.count("renew"), 1);
    assert_eq!(r.fake.count("open"), 0);
    assert_eq!(r.fake.count("sign_in"), 1);
}

#[test]
fn a_place_refresh_is_renewing_is_waited_for_and_never_shared() {
    let r = rig("run-claimed");
    let refresh = r.fake.claims.take(Some("lanes/work"));
    r.logins.start(place(), None);
    assert_eq!(r.fake.count("claim"), 1 + CLAIM_CHECKS as usize);
    assert_eq!(r.fake.count("renew") + r.fake.count("open"), 0);
    drop(refresh);
    r.logins.start(place(), None);
    assert_eq!(r.fake.count("renew"), 1);
    assert!(
        r.fake.claims.take(Some("lanes/work")).is_some(),
        "the claim ends with the run"
    );
}

#[test]
fn a_run_that_ended_is_shown_for_a_while_only() {
    let r = rig("run-shown");
    r.fake.answers(&[Check::Good]);
    r.logins.start(place(), None);
    assert_eq!(r.logins.shown()["acc-w"]["state"], "signed_in");
    r.clock.fetch_add(SHOWN_FOR_MS - 1, Ordering::SeqCst);
    assert_eq!(r.logins.shown()["acc-w"]["state"], "signed_in");
    r.clock.fetch_add(1, Ordering::SeqCst);
    assert_eq!(r.logins.shown(), json!({}));

    let (spawn, _jobs) = held();
    let r = rig_with("run-shown-long", spawn);
    r.logins.start(place(), None);
    r.clock.fetch_add(SHOWN_FOR_MS * 9, Ordering::SeqCst);
    assert_eq!(r.logins.shown()["acc-w"]["state"], "working");
}

#[test]
fn a_session_that_does_not_close_at_once_is_tried_again_in_the_same_run() {
    let r = rig("run-close-again");
    r.fake
        .answers(&[Check::Expired, Check::Expired, Check::Good]);
    r.fake.close_next.lock().unwrap().extend([false, false]);
    let end = r.logins.start(place(), None);
    assert_eq!(end.state, State::SignedIn);
    assert_eq!(r.fake.closed(), 3);
    assert_eq!(end.job, None);
    assert!(r.left().is_empty());
}

#[test]
fn a_session_that_never_closes_is_given_up_after_its_tries_or_its_time() {
    let r = rig("run-never-closes");
    r.fake
        .answers(&[Check::Expired, Check::Expired, Check::Good]);
    r.fake.closes.store(false, Ordering::SeqCst);
    let end = r.logins.start(place(), None);
    assert_eq!(r.fake.closed(), 2 * CLEAN_CHECKS as usize);
    assert_eq!(end.job.as_deref(), Some(JOB));
    assert_eq!(r.left().len(), 1);

    let slow = rig("run-slow-closes");
    slow.leave("work", Some(JOB));
    slow.fake.closes.store(false, Ordering::SeqCst);
    let clock = slow.clock.clone();
    *slow.fake.slow.lock().unwrap() = Some(Box::new(move || {
        clock.fetch_add(CLEAN_FOR_MS, Ordering::SeqCst);
    }));
    slow.logins.sweep();
    assert_eq!(slow.fake.closed(), 1, "a slow stop uses up the time");
}

#[test]
fn a_session_left_before_the_page_is_removed_once_the_page_is_done() {
    let r = rig("run-after-page");
    r.fake.used_now(Used::Unknown);
    let fake = r.fake.clone();
    *r.fake.at_page.lock().unwrap() = Some(Box::new(move || {
        assert_eq!(fake.closed(), 0);
        fake.used_now(Used::No);
    }));
    let end = r.logins.start(place(), None);
    assert_eq!(end.state, State::Failed);
    assert_eq!(r.fake.closed(), 1);
    assert_eq!(end.job, None);
    assert!(r.left().is_empty());
    assert_eq!(r.fake.ends().len(), 1);
}

#[test]
fn a_run_that_starts_while_the_last_one_leaves_is_not_ended_by_it() {
    let (spawn, jobs) = held();
    let r = rig_with("run-next", spawn);
    r.fake.answers(&[Check::Good]);
    let first = r.logins.start(place(), None);
    let logins = r.logins.clone();
    *r.fake.on_end.lock().unwrap() = Some(Box::new(move || {
        logins.start(place(), None);
    }));
    let job = jobs.lock().unwrap().pop().unwrap();
    job();
    assert!(r.logins.running("acc-w"), "the new run still works");
    let ends = r.fake.ends();
    assert_eq!(ends.len(), 1, "{ends:?}");
    assert_eq!(ends[0]["run"], first.run);
    assert_eq!(ends[0]["state"], "signed_in");
}

#[test]
fn a_run_over_two_places_goes_to_the_expired_one_main_first() {
    let main = || Place {
        lane: None,
        config_dir: None,
        folder: "w/main".into(),
        ..place()
    };
    let other = Check::NotHere(Why::plain("other"));
    let unread = Check::Unreadable(Why::plain("unread"));
    let rows = [
        (vec![Check::Expired], None, true),
        (vec![Check::Good, Check::Expired], Some("work"), true),
        (vec![unread.clone(), Check::Expired], Some("work"), true),
        (vec![Check::Good, Check::Good], None, true),
        (vec![Check::Good, unread.clone()], Some("work"), false),
        (vec![unread, other], Some("work"), false),
    ];
    for (n, (seen, lane, good)) in rows.into_iter().enumerate() {
        let r = rig(&format!("run-two-{n}"));
        let renews = seen.contains(&Check::Expired);
        r.fake.answers(&seen);
        if renews {
            r.fake.answers(&[Check::Good]);
        }
        let end = r.logins.start(main(), Some(place()));
        assert_eq!(end.lane.as_deref(), lane, "{n}");
        let folder = if lane.is_some() { "w/api" } else { "w/main" };
        assert_eq!(end.folder, folder, "{n}");
        assert_eq!(end.state == State::SignedIn, good, "{n}: {end:?}");
        assert_eq!(r.fake.count("renew"), usize::from(renews), "{n}");
        assert_eq!(r.fake.ends().len(), 1);
    }
}
