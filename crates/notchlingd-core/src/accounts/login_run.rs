use crate::acting_ops::Room;
use notchling_local_api::topics;
use notchling_locale::accounts as words;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

pub const RENEW_CHECKS: u32 = 10;
pub const RENEW_GAP_MS: u64 = 1000;
const RECORD: &str = "started.json";
const MAIN: &str = "main";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub account: String,
    pub lane: Option<String>,
    pub config_dir: Option<String>,
    pub folder: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Check {
    Good,
    Expired,
    Unreadable(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignedIn {
    Yes,
    Cancelled,
    No(String),
}

pub struct SignInPage {
    pub url: String,
    pub wait: Box<dyn FnOnce() -> SignedIn + Send>,
}

pub trait LoginDesk: Send + Sync {
    fn check(&self, account: &str) -> Check;
    fn changed(&self);
    fn busy(&self, config_dir: Option<&str>) -> bool;
    fn renew(&self, config_dir: Option<&str>);
    fn sign_in(&self, account: &str) -> Result<SignInPage, String>;
}

pub trait LoginSessions: Send + Sync {
    fn open(&self, place: &Place) -> Result<Option<String>, String>;
    fn untouched(&self, job: &str) -> bool;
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
    pub account: String,
    pub lane: Option<String>,
    pub folder: String,
    pub state: State,
    pub job: Option<String>,
    pub url: Option<String>,
    pub message: String,
}

impl Progress {
    pub fn running(&self) -> bool {
        matches!(self.state, State::Working | State::SignIn)
    }

    pub fn to_json(&self) -> Value {
        let mut out = json!({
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

pub type Spawn = Arc<dyn Fn(Box<dyn FnOnce() + Send>) + Send + Sync>;
pub type Pause = Arc<dyn Fn(u64) + Send + Sync>;

pub struct Logins {
    desk: Arc<dyn LoginDesk>,
    sessions: Arc<dyn LoginSessions>,
    room: Arc<dyn Room>,
    records: PathBuf,
    spawn: Spawn,
    pause: Pause,
    runs: Mutex<HashMap<String, Progress>>,
    writing: Mutex<()>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Stopped<'a> {
    logins: &'a Logins,
    account: &'a str,
}

impl Drop for Stopped<'_> {
    fn drop(&mut self) {
        if self.logins.running(self.account) {
            self.logins.finish(
                self.account,
                State::Failed,
                words::login_stopped().to_string(),
            );
        }
    }
}

fn signed_in() -> (State, String) {
    (State::SignedIn, words::login_signed_in().to_string())
}

fn failed(why: &str) -> (State, String) {
    (State::Failed, words::login_failed(why))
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
            records,
            spawn: Arc::new(|job| {
                std::thread::spawn(job);
            }),
            pause: Arc::new(|ms| std::thread::sleep(Duration::from_millis(ms))),
            runs: Mutex::new(HashMap::new()),
            writing: Mutex::new(()),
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

    pub fn start(self: &Arc<Self>, place: Place) -> Progress {
        let account = place.account.clone();
        let progress = {
            let mut runs = lock(&self.runs);
            if let Some(run) = runs.get(&account).filter(|r| r.running()) {
                return run.clone();
            }
            let progress = Progress {
                account: account.clone(),
                lane: place.lane.clone(),
                folder: place.folder.clone(),
                state: State::Working,
                job: None,
                url: None,
                message: words::login_working().to_string(),
            };
            runs.insert(account.clone(), progress.clone());
            progress
        };
        self.desk.changed();
        let logins = self.clone();
        (self.spawn)(Box::new(move || logins.drive(&place)));
        lock(&self.runs).get(&account).cloned().unwrap_or(progress)
    }

    pub fn running(&self, account: &str) -> bool {
        lock(&self.runs).get(account).is_some_and(Progress::running)
    }

    pub fn shown(&self) -> Value {
        let runs = lock(&self.runs);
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

    fn finish(&self, account: &str, state: State, message: String) {
        self.update(account, |run| {
            run.state = state;
            run.url = None;
            run.message = message.clone();
        });
        self.desk.changed();
        let data = json!({"account": account, "state": state.wire(), "message": message});
        self.room
            .publish(topics::ACCOUNTS, topics::ACCOUNTS_LOGIN_ENDED, &data);
    }

    fn drive(&self, place: &Place) {
        let _stopped = Stopped {
            logins: self,
            account: &place.account,
        };
        let (state, message) = self.run(place);
        self.finish(&place.account, state, message);
    }

    fn run(&self, place: &Place) -> (State, String) {
        match self.desk.check(&place.account) {
            Check::Good => return signed_in(),
            Check::Unreadable(why) => return failed(&why),
            Check::Expired => {}
        }
        let config_dir = place.config_dir.as_deref();
        if !self.desk.busy(config_dir) {
            self.desk.renew(config_dir);
            match self.desk.check(&place.account) {
                Check::Good => return signed_in(),
                Check::Unreadable(why) => return failed(&why),
                Check::Expired => {}
            }
        }
        match self.renew_by_session(place) {
            Check::Good => signed_in(),
            Check::Unreadable(why) => failed(&why),
            Check::Expired => self.sign_in(place),
        }
    }

    fn renew_by_session(&self, place: &Place) -> Check {
        let key = place.lane.as_deref().unwrap_or(MAIN);
        let earlier = self
            .recorded()
            .remove(key)
            .filter(|job| self.sessions.untouched(job));
        let opened = match earlier {
            Some(_) => None,
            None => self.sessions.open(place).ok().flatten(),
        };
        let mut seen = Check::Expired;
        if let Some(job) = &opened {
            self.record(key, Some(job));
            self.update(&place.account, |run| run.job = Some(job.clone()));
            for _ in 0..RENEW_CHECKS {
                (self.pause)(RENEW_GAP_MS);
                seen = self.desk.check(&place.account);
                if seen == Check::Good {
                    break;
                }
            }
        }
        if let Some(job) = opened.or(earlier) {
            if self.sessions.untouched(&job) && self.sessions.close(&job) {
                self.record(key, None);
                self.update(&place.account, |run| run.job = None);
            }
        }
        seen
    }

    fn sign_in(&self, place: &Place) -> (State, String) {
        let page = match self.desk.sign_in(&place.account) {
            Ok(page) => page,
            Err(why) => return failed(&why),
        };
        self.update(&place.account, |run| {
            run.state = State::SignIn;
            run.url = Some(page.url.clone());
            run.message = words::login_sign_in().to_string();
        });
        self.desk.changed();
        match (page.wait)() {
            SignedIn::Yes => match self.desk.check(&place.account) {
                Check::Expired => failed(words::login_still_expired()),
                Check::Good | Check::Unreadable(_) => signed_in(),
            },
            SignedIn::Cancelled => (State::Failed, words::login_cancelled().to_string()),
            SignedIn::No(why) => failed(&why),
        }
    }

    fn recorded(&self) -> HashMap<String, String> {
        std::fs::read_to_string(self.records.join(RECORD))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn record(&self, key: &str, job: Option<&str>) {
        let _writing = lock(&self.writing);
        let mut records = self.recorded();
        match job {
            Some(job) => records.insert(key.to_string(), job.to_string()),
            None => records.remove(key),
        };
        if std::fs::create_dir_all(&self.records).is_ok() {
            let _ = std::fs::write(self.records.join(RECORD), json!(records).to_string());
        }
    }
}
