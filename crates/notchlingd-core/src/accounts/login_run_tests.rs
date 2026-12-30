use crate::accounts_login::{
    Check, LoginDesk, LoginSessions, Logins, Place, SignInPage, SignedIn, Spawn, State,
};
use crate::acting_ops::Room;
use crate::limits_ops_tests::TempDir;
use notchling_local_api::topics;
use notchling_locale as t;
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

const JOB: &str = "6ce4c19c";

#[derive(Default)]
struct Fake {
    log: Mutex<Vec<String>>,
    checks: Mutex<VecDeque<Check>>,
    last: Mutex<Option<Check>>,
    busy: bool,
    typed: Mutex<bool>,
    page: Mutex<Option<Result<SignedIn, String>>>,
    events: Mutex<Vec<(String, Value)>>,
}

impl Fake {
    fn note(&self, what: &str) {
        self.log.lock().unwrap().push(what.to_string());
    }

    fn count(&self, what: &str) -> usize {
        self.log
            .lock()
            .unwrap()
            .iter()
            .filter(|l| *l == what)
            .count()
    }

    fn answers(&self, checks: &[Check]) {
        self.checks.lock().unwrap().extend(checks.iter().cloned());
    }

    fn page(&self, end: SignedIn) {
        *self.page.lock().unwrap() = Some(Ok(end));
    }
}

impl LoginDesk for Fake {
    fn check(&self, _account: &str) -> Check {
        self.note("check");
        let next = self.checks.lock().unwrap().pop_front();
        let mut last = self.last.lock().unwrap();
        if let Some(next) = next {
            *last = Some(next);
        }
        last.clone().unwrap_or(Check::Expired)
    }

    fn changed(&self) {
        self.note("changed");
    }

    fn busy(&self, _config_dir: Option<&str>) -> bool {
        self.busy
    }

    fn renew(&self, _config_dir: Option<&str>) {
        self.note("renew");
    }

    fn sign_in(&self, _account: &str) -> Result<SignInPage, String> {
        self.note("sign_in");
        let end = self
            .page
            .lock()
            .unwrap()
            .clone()
            .unwrap_or(Ok(SignedIn::Cancelled))?;
        Ok(SignInPage {
            url: "https://claude.com/cai/oauth/authorize?x=1".into(),
            wait: Box::new(move || end),
        })
    }
}

impl LoginSessions for Fake {
    fn open(&self, _place: &Place) -> Result<Option<String>, String> {
        self.note("open");
        Ok(Some(JOB.to_string()))
    }

    fn untouched(&self, job: &str) -> bool {
        assert_eq!(job, JOB);
        !*self.typed.lock().unwrap()
    }

    fn close(&self, job: &str) -> bool {
        self.note(&format!("close {job}"));
        true
    }
}

impl Room for Fake {
    fn publish(&self, _topic: &str, event: &str, data: &Value) {
        self.events
            .lock()
            .unwrap()
            .push((event.to_string(), data.clone()));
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
}

fn inline() -> Spawn {
    Arc::new(|job| job())
}

fn held() -> (Spawn, Held) {
    let jobs: Held = Arc::default();
    let kept = jobs.clone();
    (Arc::new(move |job| kept.lock().unwrap().push(job)), jobs)
}

fn rig_with(tag: &str, fake: Fake, spawn: Spawn) -> Rig {
    let dir = TempDir::new(tag);
    let fake = Arc::new(fake);
    let logins = Logins::new(
        fake.clone(),
        fake.clone(),
        fake.clone(),
        dir.path("login-sessions"),
    )
    .with_spawn(spawn)
    .with_pause(Arc::new(|_| {}));
    Rig {
        dir,
        fake,
        logins: Arc::new(logins),
    }
}

fn rig(tag: &str) -> Rig {
    rig_with(tag, Fake::default(), inline())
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
    let end = r.logins.start(place());
    assert_eq!(end.state, State::SignedIn);
    assert_eq!(end.message, t::accounts::login_signed_in());
    assert_eq!(r.fake.count("renew") + r.fake.count("open"), 0);
}

#[test]
fn claude_code_renewing_on_request_leaves_no_session() {
    let r = rig("run-renew");
    r.fake.answers(&[Check::Expired, Check::Good]);
    let end = r.logins.start(place());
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
    let end = r.logins.start(place());
    assert_eq!(end.state, State::SignedIn);
    assert_eq!(r.fake.count("open"), 1);
    assert_eq!(r.fake.count(&format!("close {JOB}")), 1);
    assert_eq!(r.fake.count("sign_in"), 0);
    assert_eq!(end.job, None, "the removed session isn't named any more");
}

#[test]
fn a_login_claude_code_cannot_renew_goes_to_the_browser() {
    let r = rig("run-browser");
    r.fake.page(SignedIn::Yes);
    let mut checks = vec![Check::Expired; 12];
    checks.push(Check::Good);
    r.fake.answers(&checks);
    let end = r.logins.start(place());
    assert_eq!(end.state, State::SignedIn, "{end:?}");
    assert_eq!(r.fake.count(&format!("close {JOB}")), 1);
    assert_eq!(r.fake.count("sign_in"), 1);
    let states: Vec<String> = r
        .fake
        .events
        .lock()
        .unwrap()
        .iter()
        .filter(|(event, _)| event == topics::ACCOUNTS_LOGIN_ENDED)
        .map(|(_, data)| data["state"].as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(states, ["signed_in"], "one end is published");
}

#[test]
fn a_sign_in_as_another_account_ends_with_its_reason() {
    let r = rig("run-wrong");
    let why = t::accounts::login_wrong_account("b@example.com", "w@example.com");
    r.fake.page(SignedIn::No(why.clone()));
    let end = r.logins.start(place());
    assert_eq!(end.state, State::Failed);
    assert_eq!(end.message, t::accounts::login_failed(&why));
    assert_eq!(end.url, None);
}

#[test]
fn a_cancelled_sign_in_says_so() {
    let r = rig("run-cancel");
    r.fake.page(SignedIn::Cancelled);
    let end = r.logins.start(place());
    assert_eq!(end.state, State::Failed);
    assert_eq!(end.message, t::accounts::login_cancelled());
}

#[test]
fn a_read_that_says_nothing_about_the_login_opens_nothing() {
    let r = rig("run-unreadable");
    r.fake.answers(&[Check::Unreadable("No answer.".into())]);
    let end = r.logins.start(place());
    assert_eq!(end.state, State::Failed);
    assert_eq!(end.message, t::accounts::login_failed("No answer."));
    assert_eq!(r.fake.count("open") + r.fake.count("sign_in"), 0);
}

#[test]
fn a_second_click_while_one_is_under_way_opens_nothing_new() {
    let (spawn, jobs) = held();
    let r = rig_with("run-twice", Fake::default(), spawn);
    let first = r.logins.start(place());
    let second = r.logins.start(place());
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
fn an_earlier_unused_login_session_is_not_doubled() {
    let r = rig("run-earlier");
    r.dir.write(
        "login-sessions/started.json",
        &format!(r#"{{"work":"{JOB}"}}"#),
    );
    r.logins.start(place());
    assert_eq!(r.fake.count("open"), 0);
    assert_eq!(r.fake.count(&format!("close {JOB}")), 1);
}

#[test]
fn a_session_someone_typed_in_stays() {
    let r = rig("run-typed");
    *r.fake.typed.lock().unwrap() = true;
    r.fake
        .answers(&[Check::Expired, Check::Expired, Check::Good]);
    let end = r.logins.start(place());
    assert_eq!(end.state, State::SignedIn);
    assert_eq!(r.fake.count("open"), 1);
    assert_eq!(r.fake.count(&format!("close {JOB}")), 0);
    assert_eq!(end.job.as_deref(), Some(JOB));
}

#[test]
fn a_busy_lane_is_not_asked_by_a_second_renewer() {
    let r = rig_with(
        "run-busy",
        Fake {
            busy: true,
            ..Fake::default()
        },
        inline(),
    );
    r.fake.answers(&[Check::Expired, Check::Good]);
    let end = r.logins.start(place());
    assert_eq!(end.state, State::SignedIn);
    assert_eq!(r.fake.count("renew"), 0);
    assert_eq!(r.fake.count("open"), 1);
}
