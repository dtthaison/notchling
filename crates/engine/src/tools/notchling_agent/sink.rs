use crate::tools::acp::Permission;
use serde_json::{json, Value};
use std::fmt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;

pub const MAX_HOSTS: usize = 8;

pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;

#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub idle: f64,
    pub load: f64,
    pub permission: f64,
    pub kill_after: f64,
    pub compact: f64,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            idle: 600.0,
            load: 60.0,
            permission: 600.0,
            kill_after: 5.0,
            compact: 600.0,
        }
    }
}

const MAX_WAIT: f64 = 3_600.0;

fn span(wait: f64, default: f64) -> std::time::Duration {
    let wait = if wait.is_finite() { wait } else { default };
    std::time::Duration::from_secs_f64(wait.clamp(0.0, MAX_WAIT))
}

impl Timing {
    pub fn load_wait(&self) -> std::time::Duration {
        span(self.load, Timing::default().load)
    }

    pub fn kill_wait(&self) -> std::time::Duration {
        span(self.kill_after, Timing::default().kill_after)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Started,
    Working,
    Compacting,
    Chunk,
    TurnEnded {
        stop: Option<String>,
        error: Option<String>,
    },
    Compacted {
        stop: Option<String>,
        compacted: Option<bool>,
        error: Option<String>,
        reason: Option<String>,
    },
    Permission(Box<Permission>),
    PermissionGone {
        rpc_id: String,
        outcome: String,
    },
    Ask {
        rpc_id: String,
        question: String,
        options: Vec<String>,
    },
    AskGone {
        rpc_id: String,
        answered: bool,
    },
    Config,
    Closed,
}

pub trait Sink: Send + Sync {
    fn changed(&self, session: &str, change: Change);
}

pub(super) type Event = (String, Change);

const LOOK_AGAIN: Duration = Duration::from_secs(30);

pub(super) fn deliver(events: &Receiver<Event>, sink: &dyn Sink) {
    loop {
        match events.recv_timeout(LOOK_AGAIN) {
            Ok((session, change)) => {
                let _ = catch_unwind(AssertUnwindSafe(|| sink.changed(&session, change)));
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    Queue,
    Steer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Prompt,
    Queue,
    Steer,
    Loading,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pick {
    pub endpoint: String,
    pub model: Option<String>,
    pub mode: Option<String>,
    pub effort: Option<String>,
    pub network: Option<bool>,
}

impl Pick {
    pub fn to_meta(&self) -> Value {
        let mut meta = json!({"endpoint": self.endpoint});
        for (key, value) in [
            ("model", &self.model),
            ("mode", &self.mode),
            ("effort", &self.effort),
        ] {
            if let Some(value) = value {
                meta[key] = json!(value);
            }
        }
        if let Some(network) = self.network {
            meta["network"] = json!(network);
        }
        meta
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunError {
    NoBinary,
    Full(usize),
    Closing,
    Refused(String),
    Start(String),
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RunError::NoBinary => f.write_str("Couldn't find the notchling command."),
            RunError::Full(max) => write!(f, "{max} sessions are running"),
            RunError::Closing => f.write_str("the session is closing"),
            RunError::Refused(why) | RunError::Start(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for RunError {}
