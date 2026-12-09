use std::sync::Arc;
use std::time::Duration;

use notchling_local_api::{ops, ClientError};
use notchling_locale as t;
use serde_json::{json, Value};

use super::wire::{without_token, Request};
use crate::acting::DETACHED_MESSAGE;
use crate::actions::Transport;

pub const POLL: Duration = Duration::from_secs(2);
const MISSES_MAX: u8 = 3;

pub type Sender = Arc<dyn Fn(&Request) -> Result<Value, String> + Send + Sync>;

pub fn sender_over(transport: Option<Arc<dyn Transport>>) -> Sender {
    Arc::new(move |request| {
        let Some(transport) = &transport else {
            return Err(DETACHED_MESSAGE.into());
        };
        transport
            .call(request.op, request.args.clone())
            .map_err(|e| {
                let text = match e {
                    ClientError::Api(api) => api.message,
                    other => other.to_string(),
                };
                without_token(&text, &request.args)
            })
    })
}

#[derive(Default)]
pub struct Slot {
    pub run: Option<AddRun>,
    pub epoch: u64,
}

impl Slot {
    pub fn begin(&mut self, target: Target) -> Request {
        self.epoch += 1;
        let run = AddRun::new(target);
        let request = run.request();
        self.run = Some(run);
        request
    }

    pub fn again(&mut self) -> Option<Request> {
        let request = self.run.as_mut()?.retry()?;
        self.epoch += 1;
        Some(request)
    }

    pub fn close(&mut self) {
        self.epoch += 1;
        self.run = None;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Machine(String),
    Address {
        address: String,
        name: Option<String>,
    },
}

impl Target {
    pub fn address(typed: &str, name: &str) -> Option<Target> {
        let address = typed.trim();
        if address.is_empty() || address.chars().any(char::is_whitespace) {
            return None;
        }
        let name = name.trim();
        Some(Target::Address {
            address: address.to_owned(),
            name: (!name.is_empty()).then(|| name.to_owned()),
        })
    }

    pub fn label(&self) -> &str {
        match self {
            Target::Machine(name) => name,
            Target::Address { address, .. } => address,
        }
    }

    pub fn request(&self) -> Request {
        let args = match self {
            Target::Machine(name) => json!({"machine": name}),
            Target::Address { address, name } => {
                let mut args = json!({"address": address});
                if let Some(name) = name {
                    args["name"] = json!(name);
                }
                args
            }
        };
        Request {
            op: ops::CLUSTER_ADD,
            args,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dot {
    Done,
    Waiting,
    Failed,
}

impl Dot {
    fn of(status: &str) -> Dot {
        match status {
            "done" => Dot::Done,
            "failed" => Dot::Failed,
            _ => Dot::Waiting,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepRow {
    pub title: String,
    pub dot: Dot,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub state: String,
    pub steps: Vec<StepRow>,
    pub health: Option<String>,
}

impl Status {
    pub fn parse(reply: &Value) -> Option<Status> {
        let state = reply.get("state")?.as_str()?.to_owned();
        let steps = reply
            .get("steps")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|step| StepRow {
                title: step["title"]
                    .as_str()
                    .or_else(|| step["id"].as_str())
                    .unwrap_or_default()
                    .to_owned(),
                dot: Dot::of(step["status"].as_str().unwrap_or_default()),
                reason: step["reason"]
                    .as_str()
                    .filter(|r| !r.is_empty())
                    .map(str::to_owned),
            })
            .collect();
        let health = reply["health"]["line"]
            .as_str()
            .filter(|line| !line.is_empty())
            .map(str::to_owned);
        Some(Status {
            state,
            steps,
            health,
        })
    }

    fn closed(&self) -> bool {
        !matches!(self.state.as_str(), "waiting" | "opened" | "applying")
    }

    fn failed(&self) -> bool {
        self.steps.iter().any(|s| s.dot == Dot::Failed)
    }

    pub fn finished(&self) -> bool {
        self.closed() || self.failed()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    Sending,
    Tracking {
        id: String,
        status: Option<Status>,
        misses: u8,
    },
    Refused(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddRun {
    pub target: Target,
    pub phase: Phase,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub title: String,
    pub line: Option<String>,
    pub problem: bool,
    pub steps: Vec<StepRow>,
    pub health: Option<String>,
    pub retry: bool,
}

impl AddRun {
    pub fn new(target: Target) -> AddRun {
        AddRun {
            target,
            phase: Phase::Sending,
        }
    }

    pub fn request(&self) -> Request {
        self.target.request()
    }

    pub fn sending(&self) -> bool {
        self.phase == Phase::Sending
    }

    pub fn retry(&mut self) -> Option<Request> {
        matches!(self.phase, Phase::Refused(_)).then(|| {
            self.phase = Phase::Sending;
            self.request()
        })
    }

    pub fn answered(&mut self, reply: Result<Value, String>) {
        if self.phase != Phase::Sending {
            return;
        }
        self.phase = match reply {
            Err(error) => Phase::Refused(error),
            Ok(reply) => match reply["request"]["id"].as_str().filter(|id| !id.is_empty()) {
                Some(id) => Phase::Tracking {
                    id: id.to_owned(),
                    status: Status::parse(&reply),
                    misses: 0,
                },
                None => Phase::Refused(t::cluster::add_by_gone().to_owned()),
            },
        };
    }

    pub fn polling(&self) -> bool {
        match &self.phase {
            Phase::Tracking { status, .. } => status.as_ref().is_none_or(|s| !s.finished()),
            _ => false,
        }
    }

    pub fn poll_request(&self) -> Option<Request> {
        let Phase::Tracking { id, .. } = &self.phase else {
            return None;
        };
        self.polling().then(|| Request {
            op: ops::CLUSTER_ADD_STATUS,
            args: json!({"id": id}),
        })
    }

    pub fn polled(&mut self, reply: Result<Value, String>) {
        let Phase::Tracking { status, misses, .. } = &mut self.phase else {
            return;
        };
        match reply {
            Ok(reply) => match Status::parse(&reply) {
                Some(next) => {
                    *status = Some(next);
                    *misses = 0;
                }
                None => self.phase = Phase::Refused(t::cluster::add_by_gone().to_owned()),
            },
            Err(error) => {
                *misses += 1;
                if *misses >= MISSES_MAX {
                    self.phase = Phase::Refused(t::cluster::add_by_lost(&error));
                }
            }
        }
    }

    pub fn card(&self) -> Card {
        let mut card = Card {
            title: t::cluster::add_by_card_title(self.target.label()),
            line: None,
            problem: false,
            steps: Vec::new(),
            health: None,
            retry: false,
        };
        match &self.phase {
            Phase::Sending => card.line = Some(t::cluster::add_by_sending().to_owned()),
            Phase::Refused(why) => {
                card.line = Some(why.clone());
                card.problem = true;
                card.retry = true;
            }
            Phase::Tracking { status, .. } => match status {
                None => card.line = Some(t::cluster::add_by_allow().to_owned()),
                Some(status) => {
                    card.steps = status.steps.clone();
                    card.health = status.health.clone();
                    let (line, problem) = line_of(status);
                    card.line = line;
                    card.problem = problem;
                }
            },
        }
        card
    }
}

pub fn preview_run() -> AddRun {
    let mut run = AddRun::new(Target::Address {
        address: "deploy@app-3.example.org".to_owned(),
        name: Some("app-3".to_owned()),
    });
    run.answered(Ok(json!({"state": "waiting", "request": {"id": "c1"}})));
    run.polled(Ok(json!({
        "state": "applying",
        "steps": [
            {"title": "Check the machine", "status": "done", "reason": null},
            {"title": "Install Notchling", "status": "waiting", "reason": null},
            {"title": "Join the cluster", "status": "failed",
                "reason": "The machine can't reach the primary over Tailscale."},
        ],
        "health": {"member": false, "line": "app-3 is not a member yet."},
    })));
    run
}

fn line_of(status: &Status) -> (Option<String>, bool) {
    let said = |text: &str, problem: bool| (Some(text.to_owned()), problem);
    match status.state.as_str() {
        "waiting" | "opened" => said(t::cluster::add_by_allow(), false),
        "denied" | "cancelled" => said(t::cluster::add_by_denied(), true),
        "expired" => said(t::cluster::add_by_expired(), true),
        "withdrawn" => said(t::cluster::add_by_withdrawn(), true),
        "failed" => said(t::cluster::add_by_failed(), true),
        _ if status.failed() => said(t::cluster::add_by_failed(), true),
        "applying" => said(t::cluster::add_by_running(), false),
        _ if !status.steps.is_empty() && status.steps.iter().all(|s| s.dot == Dot::Done) => {
            said(t::cluster::add_by_done(), false)
        }
        _ => (None, false),
    }
}
