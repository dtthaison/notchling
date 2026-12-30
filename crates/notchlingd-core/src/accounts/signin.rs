use crate::acting_ops::{bad, Room};
use crate::switches::SwitchFlag;
use notchling_engine::accounts::claude::signin::{reply, Callback, SignIn};
use notchling_engine::accounts::claude::{account_value, ClaudeAccount, ClaudeAccounts};
use notchling_engine::accounts::Login;
use notchling_local_api::{topics, ApiError};
use serde_json::{json, Value};
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub const SIGN_IN_FOR: Duration = Duration::from_secs(10 * 60);
const ANSWER_WAIT: Duration = Duration::from_secs(60);
const REQUEST_LIMIT: usize = 16 * 1024;

struct Job {
    login: String,
    stop: AtomicBool,
    outcome: Mutex<Option<Value>>,
    ended: Condvar,
}

impl Job {
    fn end(&self, outcome: Value) {
        let mut slot = self.outcome.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_none() {
            *slot = Some(outcome);
        }
        self.ended.notify_all();
    }
}

pub type Added = Arc<dyn Fn() + Send + Sync>;
pub type Outcome = Box<dyn FnOnce() -> Value + Send>;
pub const OTHER_ACCOUNT: &str = "other_account";

pub struct Refused {
    pub error: String,
    pub reason: Option<&'static str>,
}

impl From<String> for Refused {
    fn from(error: String) -> Refused {
        Refused {
            error,
            reason: None,
        }
    }
}

type Keep = Box<dyn FnOnce(&ClaudeAccounts, &Login) -> Result<ClaudeAccount, Refused> + Send>;
type Ended = Box<dyn FnOnce(&Job, Value) + Send>;

#[derive(Default)]
pub struct SignIns {
    current: Mutex<Option<Arc<Job>>>,
    next: AtomicU64,
}

impl SignIns {
    pub fn begin(
        &self,
        store: Arc<ClaudeAccounts>,
        flag: Arc<SwitchFlag>,
        room: Arc<dyn Room>,
        random: [u8; 64],
        added: Added,
    ) -> Result<Value, ApiError> {
        let keep: Keep = Box::new(move |store, oauth| {
            let account = store.add(oauth).map_err(|e| e.0)?;
            added();
            Ok(account)
        });
        let ended: Ended = Box::new(move |job, mut data| {
            data["login"] = json!(job.login);
            room.publish(topics::ACCOUNTS, topics::ACCOUNTS_ADD_ENDED, &data);
            job.end(data);
        });
        let (job, url) = self.open(store, flag, random, keep, ended)?;
        Ok(json!({"login": job.login, "url": url}))
    }

    pub fn begin_again(
        &self,
        store: Arc<ClaudeAccounts>,
        flag: Arc<SwitchFlag>,
        random: [u8; 64],
        keep: impl FnOnce(&ClaudeAccounts, &Login) -> Result<ClaudeAccount, Refused> + Send + 'static,
    ) -> Result<(String, Outcome), ApiError> {
        let ended: Ended = Box::new(|job, data| job.end(data));
        let (job, url) = self.open(store, flag, random, Box::new(keep), ended)?;
        let outcome: Outcome = Box::new(move || {
            let slot = job.outcome.lock().unwrap_or_else(|e| e.into_inner());
            let (slot, _) = job
                .ended
                .wait_timeout_while(slot, SIGN_IN_FOR + ANSWER_WAIT, |o| o.is_none())
                .unwrap_or_else(|e| e.into_inner());
            slot.clone()
                .unwrap_or_else(|| json!({"state": "cancelled"}))
        });
        Ok((url, outcome))
    }

    fn open(
        &self,
        store: Arc<ClaudeAccounts>,
        flag: Arc<SwitchFlag>,
        random: [u8; 64],
        keep: Keep,
        ended: Ended,
    ) -> Result<(Arc<Job>, String), ApiError> {
        self.cancel_all();
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| ApiError::internal(format!("couldn't listen for the sign-in: {e}")))?;
        let port = listener
            .local_addr()
            .map_err(|e| ApiError::internal(e.to_string()))?
            .port();
        listener
            .set_nonblocking(true)
            .map_err(|e| ApiError::internal(e.to_string()))?;
        let sign_in = SignIn::new(random, port);
        let url = sign_in.page_url();
        let login = format!("signin-{}", self.next.fetch_add(1, Ordering::SeqCst) + 1);
        let job = Arc::new(Job {
            login,
            stop: AtomicBool::new(false),
            outcome: Mutex::new(None),
            ended: Condvar::new(),
        });
        *self.current.lock().unwrap_or_else(|e| e.into_inner()) = Some(job.clone());
        let listening = job.clone();
        std::thread::Builder::new()
            .name("accounts-signin".into())
            .spawn(move || {
                let outcome = listen(&listener, &sign_in, &listening, &store, &flag, keep);
                ended(&listening, outcome);
            })
            .map_err(|e| {
                job.end(json!({"state": "cancelled"}));
                ApiError::internal(e.to_string())
            })?;
        Ok((job, url))
    }

    pub fn finish(&self, login: &str, cancel: bool, wait: Duration) -> Result<Value, ApiError> {
        let job = self
            .current
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .filter(|j| j.login == login)
            .ok_or_else(|| {
                bad("no sign-in with that id is going (start one with accounts.add.begin)")
            })?;
        if cancel {
            job.stop.store(true, Ordering::SeqCst);
        }
        let slot = job.outcome.lock().unwrap_or_else(|e| e.into_inner());
        let (slot, _) = job
            .ended
            .wait_timeout_while(slot, wait, |o| o.is_none())
            .unwrap_or_else(|e| e.into_inner());
        Ok(slot
            .clone()
            .unwrap_or_else(|| json!({"login": login, "state": "waiting"})))
    }

    pub fn outcome(&self, login: &str) -> Option<Option<Value>> {
        let job = self
            .current
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .filter(|j| j.login == login)?;
        let slot = job.outcome.lock().unwrap_or_else(|e| e.into_inner());
        Some(slot.clone())
    }

    pub fn running(&self) -> bool {
        self.current
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|job| {
                !job.stop.load(Ordering::SeqCst)
                    && job
                        .outcome
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .is_none()
            })
    }

    pub fn cancel_all(&self) {
        if let Some(job) = self
            .current
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            job.stop.store(true, Ordering::SeqCst);
        }
    }
}

fn listen(
    listener: &TcpListener,
    sign_in: &SignIn,
    job: &Job,
    store: &ClaudeAccounts,
    flag: &SwitchFlag,
    keep: Keep,
) -> Value {
    let deadline = Instant::now() + SIGN_IN_FOR;
    loop {
        if job.stop.load(Ordering::SeqCst) || !flag.is_on() {
            return json!({"state": "cancelled"});
        }
        if Instant::now() >= deadline {
            return json!({"state": "failed", "error": "The sign-in took too long. Try again."});
        }
        let stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            Err(e) => {
                return json!({"state": "failed", "error": format!("The sign-in stopped listening: {e}")})
            }
        };
        let Some(code) = answer(stream, sign_in) else {
            continue;
        };
        if !flag.is_on() {
            return json!({"state": "cancelled"});
        }
        let now = (store.env().now_ms)();
        let oauth = match sign_in.exchange(store.env().http.as_ref(), &code, now) {
            Ok(oauth) => oauth,
            Err(error) => return json!({"state": "failed", "error": error}),
        };
        return match keep(store, &oauth) {
            Ok(account) => json!({"state": "added", "account": account_value(&account)}),
            Err(refused) => {
                let mut data = json!({"state": "failed", "error": refused.error});
                if let Some(reason) = refused.reason {
                    data["reason"] = json!(reason);
                }
                data
            }
        };
    }
}

fn answer(mut stream: TcpStream, sign_in: &SignIn) -> Option<notchling_engine::accounts::Secret> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut data = Vec::new();
    let mut chunk = [0u8; 2048];
    while data.len() < REQUEST_LIMIT && !data.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => data.extend_from_slice(&chunk[..n]),
        }
    }
    let head = String::from_utf8_lossy(&data);
    match sign_in.callback(&head) {
        Callback::Code(code) => {
            let _ = stream.write_all(reply(true).as_bytes());
            Some(code)
        }
        Callback::NotOurs => {
            let _ = stream.write_all(reply(false).as_bytes());
            None
        }
    }
}
