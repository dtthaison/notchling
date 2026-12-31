use crate::accounts_login_left::{Left, LeftSessions};
use crate::acting_ops::{now_ms, Room};
use notchling_engine::accounts::claude::LoginSeat;
use notchling_engine::limits::renew::Claim;
use notchling_local_api::topics;
use notchling_locale::accounts as words;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

pub const RENEW_CHECKS: u32 = 10;
pub const BUSY_CHECKS: u32 = 3;
pub const CLAIM_CHECKS: u32 = 40;
pub const CLEAN_CHECKS: u32 = 5;
pub const CLEAN_FOR_MS: i64 = 30_000;
pub const GAP_MS: u64 = 1000;
pub const SHOWN_FOR_MS: i64 = 600_000;
pub const GONE_AFTER_MS: i64 = 600_000;
const MAIN: &str = "main";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub account: String,
    pub lane: Option<String>,
    pub config_dir: Option<String>,
    pub folder: String,
}

impl Place {
    pub fn seat(&self) -> LoginSeat {
        match &self.lane {
            Some(name) => LoginSeat::Lane(name.clone()),
            None => LoginSeat::Main,
        }
    }

    fn key(&self) -> &str {
        self.lane.as_deref().unwrap_or(MAIN)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Why {
    pub row: String,
    pub agents: String,
}

impl Why {
    pub fn plain(text: &str) -> Why {
        Why {
            row: text.to_string(),
            agents: text.to_string(),
        }
    }

    pub fn private(text: &str) -> Why {
        Why {
            row: text.to_string(),
            agents: words::login_see_row().to_string(),
        }
    }

    pub fn other_account(text: &str) -> Why {
        Why {
            row: text.to_string(),
            agents: words::login_other_private().to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Check {
    Good,
    Expired,
    NotHere(Why),
    Unreadable(Why),
}

impl Check {
    fn rank(&self) -> u8 {
        match self {
            Check::Good => 0,
            Check::Unreadable(_) => 1,
            Check::NotHere(_) => 2,
            Check::Expired => 3,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignedIn {
    Yes,
    Cancelled,
    No(Why),
}

pub struct SignInPage {
    pub url: String,
    pub wait: Box<dyn FnOnce() -> SignedIn + Send>,
}

pub trait LoginDesk: Send + Sync {
    fn check(&self, place: &Place) -> Check;
    fn changed(&self);
    fn claim(&self, config_dir: Option<&str>) -> Option<Claim>;
    fn busy(&self, config_dir: Option<&str>) -> bool;
    fn renew(&self, config_dir: Option<&str>);
    fn sign_in(&self, place: &Place) -> Result<SignInPage, Why>;
    fn open(&self, url: &str) -> bool;
    fn cancel(&self);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Used {
    No,
    Yes,
    Gone,
    Unknown,
}

pub trait LoginSessions: Send + Sync {
    fn open(&self, place: &Place, name: &str) -> Result<Option<String>, String>;
    fn find(&self, name: &str) -> Option<String>;
    fn used(&self, job: &str) -> Used;
    fn close(&self, job: &str) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Working,
    SignIn,
    SignedIn,
    Failed,
}

impl State {
    pub fn wire(self) -> &'static str {
        match self {
            State::Working => "working",
            State::SignIn => "sign_in",
            State::SignedIn => "signed_in",
            State::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    pub run: u64,
    pub account: String,
    pub lane: Option<String>,
    pub folder: String,
    pub state: State,
    pub job: Option<String>,
    pub url: Option<String>,
    pub message: String,
    pub ended_ms: Option<i64>,
}

impl Progress {
    pub fn running(&self) -> bool {
        matches!(self.state, State::Working | State::SignIn)
    }

    pub fn to_json(&self) -> Value {
        let mut out = json!({
            "run": self.run,
            "jobId": self.job,
            "lane": self.lane,
            "folder": self.folder,
            "next": words::login_next(),
            "account": self.account,
            "state": self.state.wire(),
            "message": self.message,
        });
        if let Some(url) = &self.url {
            out["url"] = json!(url);
        }
        out
    }
}

pub type Spawn = Arc<dyn Fn(Box<dyn FnOnce() + Send>) -> bool + Send + Sync>;
pub type Pause = Arc<dyn Fn(u64) + Send + Sync>;
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

pub struct Logins {
    desk: Arc<dyn LoginDesk>,
    sessions: Arc<dyn LoginSessions>,
    room: Arc<dyn Room>,
    left: LeftSessions,
    spawn: Spawn,
    pause: Pause,
    clock: Clock,
    runs: Mutex<HashMap<String, Progress>>,
    next: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Stopped<'a> {
    logins: &'a Logins,
    account: &'a str,
    run: u64,
}

impl Drop for Stopped<'_> {
    fn drop(&mut self) {
        let last = self.logins.progress(self.account);
        if last.is_some_and(|last| last.run == self.run && last.running()) {
            self.logins
                .finish(self.account, State::Failed, stopped_short());
        }
    }
}

type Ended = (State, Why);

fn stopped_short() -> Why {
    Why::plain(words::login_stopped())
}

fn signed_in() -> Ended {
    (State::SignedIn, Why::plain(words::login_signed_in()))
}

fn failed(why: &Why) -> Ended {
    let why = Why {
        row: words::login_failed(&why.row),
        agents: words::login_failed(&why.agents),
    };
    (State::Failed, why)
}

impl Logins {
    pub fn new(
        desk: Arc<dyn LoginDesk>,
        sessions: Arc<dyn LoginSessions>,
        room: Arc<dyn Room>,
        records: PathBuf,
    ) -> Logins {
        Logins {
            desk,
            sessions,
            room,
            left: LeftSessions::new(records),
            spawn: Arc::new(|job| {
                std::thread::Builder::new()
                    .name("accounts-login".into())
                    .spawn(job)
                    .is_ok()
            }),
            pause: Arc::new(|ms| std::thread::sleep(Duration::from_millis(ms))),
            clock: Arc::new(now_ms),
            runs: Mutex::new(HashMap::new()),
            next: AtomicU64::new(1),
        }
    }

    pub fn with_spawn(mut self, spawn: Spawn) -> Logins {
        self.spawn = spawn;
        self
    }

    pub fn with_pause(mut self, pause: Pause) -> Logins {
        self.pause = pause;
        self
    }

    pub fn with_clock(mut self, clock: Clock) -> Logins {
        self.clock = clock;
        self
    }

    pub fn start(self: &Arc<Self>, place: Place, also: Option<Place>) -> Progress {
        let account = place.account.clone();
        let id = account.clone();
        let progress = {
            let mut runs = lock(&self.runs);
            if let Some(run) = runs.get(&account).filter(|r| r.running()) {
                return run.clone();
            }
            let progress = Progress {
                run: self.next.fetch_add(1, Ordering::SeqCst),
                account: account.clone(),
                lane: place.lane.clone(),
                folder: place.folder.clone(),
                state: State::Working,
                job: None,
                url: None,
                message: words::login_working().to_string(),
                ended_ms: None,
            };
            runs.insert(account.clone(), progress.clone());
            progress
        };
        self.desk.changed();
        let (logins, run) = (self.clone(), progress.run);
        let places: Vec<Place> = std::iter::once(place).chain(also).collect();
        if !(self.spawn)(Box::new(move || logins.drive(&account, &places, run))) {
            self.finish(&id, State::Failed, stopped_short());
        }
        self.progress(&id).unwrap_or(progress)
    }

    pub fn open_again(&self, account: &str) -> Option<Result<Progress, String>> {
        let run = self.progress(account).filter(Progress::running)?;
        if run.state == State::Working {
            return Some(Ok(run));
        }
        let opened = run.url.as_deref().is_some_and(|url| self.desk.open(url));
        Some(match opened {
            true => Ok(run),
            false => Err(words::login_no_page().to_string()),
        })
    }

    pub fn alone<T>(&self, config_dir: Option<&str>, work: impl FnOnce() -> T) -> Option<T> {
        let _claim = self.desk.claim(config_dir)?;
        (!self.desk.busy(config_dir)).then(work)
    }

    pub fn cancel(&self, account: &str) -> Option<Progress> {
        if self.at_the_page(account).is_some() {
            self.desk.cancel();
        }
        self.progress(account)
    }

    pub fn sweep(self: &Arc<Self>) {
        let left = self.left.all();
        if left.is_empty() {
            return;
        }
        let logins = self.clone();
        (self.spawn)(Box::new(move || {
            for left in &left {
                logins.clean(left, CLEAN_CHECKS);
            }
        }));
    }

    fn at_the_page(&self, account: &str) -> Option<Progress> {
        self.progress(account)
            .filter(|run| run.state == State::SignIn)
    }

    fn progress(&self, account: &str) -> Option<Progress> {
        lock(&self.runs).get(account).cloned()
    }

    pub fn running(&self, account: &str) -> bool {
        lock(&self.runs).get(account).is_some_and(Progress::running)
    }

    pub fn shown(&self) -> Value {
        let now = (self.clock)();
        let mut runs = lock(&self.runs);
        runs.retain(|_, run| run.ended_ms.is_none_or(|at| now - at < SHOWN_FOR_MS));
        let mut out = Map::new();
        for (account, run) in runs.iter() {
            out.insert(
                account.clone(),
                json!({"state": run.state.wire(), "message": run.message}),
            );
        }
        Value::Object(out)
    }

    fn update(&self, account: &str, change: impl FnOnce(&mut Progress)) {
        if let Some(run) = lock(&self.runs).get_mut(account) {
            change(run);
        }
    }

    fn finish(&self, account: &str, state: State, why: Why) {
        let mut number = 0;
        let now = (self.clock)();
        self.update(account, |run| {
            run.state = state;
            run.url = None;
            run.message = why.row.clone();
            run.ended_ms = Some(now);
            number = run.run;
        });
        self.desk.changed();
        let data = json!({"account": account, "run": number, "state": state.wire(),
            "message": why.row, "agentMessage": why.agents});
        self.room
            .publish(topics::ACCOUNTS, topics::ACCOUNTS_LOGIN_ENDED, &data);
    }

    fn drive(&self, account: &str, places: &[Place], run: u64) {
        let _stopped = Stopped {
            logins: self,
            account,
            run,
        };
        let Some((place, seen)) = self.worst_of(places) else {
            return;
        };
        self.update(account, |run| {
            run.lane = place.lane.clone();
            run.folder = place.folder.clone();
        });
        let (state, why) = self.run(place, seen);
        self.finish(account, state, why);
        let removed = self.clean_place(place, CLEAN_CHECKS);
        self.update(account, |last| {
            if last.run == run && removed.contains(&last.job) {
                last.job = None;
            }
        });
    }

    fn clean_place(&self, place: &Place, times: u32) -> Vec<Option<String>> {
        let mut left = self.left.all();
        left.retain(|l| l.place == place.key() && self.clean(l, times));
        left.into_iter().map(|l| l.job).collect()
    }

    fn worst_of<'a>(&self, places: &'a [Place]) -> Option<(&'a Place, Check)> {
        for place in places {
            self.clean_place(place, 1);
        }
        let mut worst: Option<(&Place, Check)> = None;
        for place in places {
            let seen = self.desk.check(place);
            if seen == Check::Expired {
                return Some((place, seen));
            }
            if worst.as_ref().is_none_or(|(_, w)| w.rank() < seen.rank()) {
                worst = Some((place, seen));
            }
        }
        worst
    }

    fn run(&self, place: &Place, seen: Check) -> Ended {
        let seen = match seen {
            Check::Expired => self.renewed(place),
            seen => seen,
        };
        match seen {
            Check::Good => signed_in(),
            Check::NotHere(why) | Check::Unreadable(why) => failed(&why),
            Check::Expired => self.sign_in(place),
        }
    }

    fn renewed(&self, place: &Place) -> Check {
        let dir = place.config_dir.as_deref();
        let mut claim = self.desk.claim(dir);
        if claim.is_none() {
            for _ in 0..CLAIM_CHECKS {
                (self.pause)(GAP_MS);
                claim = self.desk.claim(dir);
                if claim.is_some() {
                    break;
                }
            }
            let seen = self.desk.check(place);
            if seen != Check::Expired {
                return seen;
            }
        }
        if claim.is_none() || self.desk.busy(dir) {
            return self.recheck(place, BUSY_CHECKS);
        }
        self.desk.renew(dir);
        let seen = self.desk.check(place);
        if seen != Check::Expired {
            return seen;
        }
        if self.desk.busy(dir) {
            return self.recheck(place, BUSY_CHECKS);
        }
        self.renew_by_session(place)
    }

    fn recheck(&self, place: &Place, times: u32) -> Check {
        let mut seen = Check::Expired;
        for _ in 0..times {
            (self.pause)(GAP_MS);
            seen = self.desk.check(place);
            if matches!(seen, Check::Good | Check::NotHere(_)) {
                break;
            }
        }
        seen
    }

    fn renew_by_session(&self, place: &Place) -> Check {
        let at_ms = (self.clock)();
        let number = self.next.fetch_add(1, Ordering::SeqCst);
        let mut left = Left {
            name: format!("notchling-log-in-{at_ms}-{number}"),
            place: place.key().to_string(),
            job: None,
            at_ms,
        };
        let _held = self.left.hold(&left.name);
        self.left.put(&left);
        left.job = self.sessions.open(place, &left.name).ok().flatten();
        let checks = match left.job {
            Some(_) => RENEW_CHECKS,
            None => 1,
        };
        if left.job.is_some() {
            self.left.put(&left);
            self.update(&place.account, |run| run.job = left.job.clone());
        }
        let seen = self.recheck(place, checks);
        if self.clean_held(&left, CLEAN_CHECKS) {
            self.update(&place.account, |run| run.job = None);
        }
        seen
    }

    fn clean(&self, left: &Left, times: u32) -> bool {
        let held = self.left.hold(&left.name);
        held.is_some_and(|_held| self.clean_held(left, times))
    }

    fn clean_held(&self, left: &Left, times: u32) -> bool {
        let from = (self.clock)();
        let old = from - left.at_ms >= GONE_AFTER_MS;
        for turn in 0..times {
            if turn > 0 {
                if (self.clock)() - from >= CLEAN_FOR_MS {
                    break;
                }
                (self.pause)(GAP_MS);
            }
            let job = left.job.clone().or_else(|| self.sessions.find(&left.name));
            let used = job.as_deref().map_or(Used::Gone, |j| self.sessions.used(j));
            match (used, job) {
                (Used::Yes, _) => {
                    self.left.forget(&left.name);
                    return false;
                }
                (Used::No, Some(job)) if self.sessions.close(&job) => {
                    self.left.forget(&left.name);
                    return true;
                }
                (Used::Gone, _) if old => {
                    self.left.forget(&left.name);
                    return false;
                }
                _ => {}
            }
        }
        false
    }

    fn sign_in(&self, place: &Place) -> Ended {
        let page = match self.desk.sign_in(place) {
            Ok(page) => page,
            Err(why) => return failed(&why),
        };
        if !self.desk.open(&page.url) {
            self.desk.cancel();
            return failed(&Why::plain(words::login_no_page()));
        }
        self.update(&place.account, |run| {
            run.state = State::SignIn;
            run.url = Some(page.url.clone());
            run.message = words::login_sign_in().to_string();
        });
        self.desk.changed();
        match (page.wait)() {
            SignedIn::Yes => match self.desk.check(place) {
                Check::Expired => failed(&Why::plain(words::login_still_expired())),
                Check::NotHere(why) => failed(&why),
                Check::Good | Check::Unreadable(_) => signed_in(),
            },
            SignedIn::Cancelled => (State::Failed, Why::plain(words::login_cancelled())),
            SignedIn::No(why) => failed(&why),
        }
    }
}
