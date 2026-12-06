use crate::tools::acp::Permission;
use serde_json::{json, Value};
use std::fmt;
use std::sync::Arc;

pub const MAX_HOSTS: usize = 8;

pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;

#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub idle: f64,
    pub load: f64,
    pub permission: f64,
    pub kill_after: f64,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            idle: 600.0,
            load: 60.0,
            permission: 600.0,
            kill_after: 5.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Started,
    Working,
    Chunk,
    TurnEnded {
        stop: Option<String>,
        error: Option<String>,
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
    pub network: Option<String>,
}

impl Pick {
    pub fn to_meta(&self) -> Value {
        let mut meta = json!({"endpoint": self.endpoint});
        for (key, value) in [
            ("model", &self.model),
            ("mode", &self.mode),
            ("effort", &self.effort),
            ("network", &self.network),
        ] {
            if let Some(value) = value {
                meta[key] = json!(value);
            }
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
