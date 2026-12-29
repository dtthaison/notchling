use crate::acting_ops::bad;
use crate::agent_runner::AgentHosts;
use crate::agy_ops::AgyOps;
use crate::codex_ops::CodexOps;
use crate::outbox_courier::{Courier, NOTHING};
use crate::outbox_ops::{Flight, OutboxOps, Pull};
use notchling_engine::contract::channel::Ability;
use notchling_engine::outbox::{Facts, Job, Row, Tried, TryEnd, TURN_SETTLE_MS};
use notchling_engine::tools::notchling_agent::{Delivery as Handoff, Route};
use notchling_engine::transcript::agent::landed::Landed;
use notchling_local_api::ApiError;
use serde_json::{json, Value};
use std::sync::{Arc, OnceLock, Weak};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Delivery {
    Busy,
    Failed(String),
    Cut,
    TakenBack,
    Withdrawn,
}

const STARTED: Tried = Tried {
    pasted: true,
    entered: true,
};

pub fn runner_facts(now_ms: i64, busy: bool) -> Facts {
    Facts {
        now_ms,
        job: Job::Live { status: None },
        dialog_on_screen: false,
        queue_waiting: 0,
        safe: busy,
        turn_over_since_ms: (!busy).then_some(now_ms - TURN_SETTLE_MS),
    }
}

fn ended(delivered: Result<(), Delivery>) -> (TryEnd, Tried, Option<String>) {
    match delivered {
        Ok(()) => (TryEnd::Ok, STARTED, None),
        Err(Delivery::Busy | Delivery::Withdrawn) => (TryEnd::NotIdle, NOTHING, None),
        Err(Delivery::Cut) => (TryEnd::Cut, STARTED, None),
        Err(Delivery::TakenBack) => (TryEnd::TakenBack, NOTHING, None),
        Err(Delivery::Failed(why)) => (TryEnd::AttachFailed, NOTHING, Some(why)),
    }
}

fn bare<'a>(row: &'a Row, prefix: &str) -> &'a str {
    row.session.strip_prefix(prefix).unwrap_or(&row.session)
}

pub struct CodexCourier {
    ops: Arc<CodexOps>,
}

impl CodexCourier {
    pub fn new(ops: Arc<CodexOps>) -> CodexCourier {
        CodexCourier { ops }
    }
}

impl Courier for CodexCourier {
    fn facts(&self, row: &Row, now_ms: i64) -> Facts {
        runner_facts(now_ms, self.ops.is_busy(bare(row, "codex:")))
    }

    fn deliver(&self, row: &Row, _guarded: bool) -> (TryEnd, Tried, Option<String>) {
        let by = crate::control_stops::stopper_of_row(row);
        crate::control_stops::with_stopper(by, || {
            ended(
                self.ops
                    .start_turn(bare(row, "codex:"), &row.text, row.options.as_ref()),
            )
        })
    }

    fn close(&self, _session: &str) {}

    fn stop(&self) {
        self.ops.runs().stop_waiting();
    }

    fn verifies(&self) -> bool {
        false
    }
}

pub struct AgyCourier {
    ops: Arc<AgyOps>,
}

impl AgyCourier {
    pub fn new(ops: Arc<AgyOps>) -> AgyCourier {
        AgyCourier { ops }
    }
}

impl Courier for AgyCourier {
    fn facts(&self, row: &Row, now_ms: i64) -> Facts {
        runner_facts(now_ms, self.ops.is_busy(bare(row, "agy:")))
    }

    fn deliver(&self, row: &Row, _guarded: bool) -> (TryEnd, Tried, Option<String>) {
        let by = crate::control_stops::stopper_of_row(row);
        crate::control_stops::with_stopper(by, || {
            ended(
                self.ops
                    .deliver(&attempt_of(row), bare(row, "agy:"), &row.text),
            )
        })
    }

    fn close(&self, _session: &str) {}

    fn stop(&self) {
        self.ops.stop_waiting();
    }

    fn verifies(&self) -> bool {
        false
    }
}

pub(crate) fn attempt_of(row: &Row) -> String {
    format!(
        "{}-{}-{}",
        row.id,
        row.tries,
        row.attempt_ms.unwrap_or_default()
    )
}

struct AgyFlight(Weak<AgyOps>);

impl Flight for AgyFlight {
    fn withdraw(&self, row: &Row) -> Pull {
        self.0.upgrade().map_or(Pull::Never, |agy| {
            agy.withdraw(&attempt_of(row), bare(row, "agy:"))
        })
    }

    fn started(&self, row: &Row) -> bool {
        self.0
            .upgrade()
            .is_some_and(|agy| agy.has_prompt(&attempt_of(row), bare(row, "agy:")))
    }

    fn pullable(&self, row: &Row) -> bool {
        self.0
            .upgrade()
            .is_some_and(|agy| agy.pullable(&attempt_of(row), bare(row, "agy:")))
    }
}

pub trait Hosted: Send + Sync {
    fn known(&self, id: &str) -> bool;
    fn working(&self, id: &str) -> bool;
    fn open(&self, id: &str) -> bool;
    fn answers(&self, id: &str) -> bool;
    fn prompt(
        &self,
        id: &str,
        text: &str,
        outbox: &str,
        delivery: Handoff,
    ) -> Result<Route, ApiError>;
    fn take_back(&self, id: &str, outbox: &str) -> Result<Back, ApiError>;
    fn landed(&self, id: &str, outbox: &str) -> Landed;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Back {
    Taken,
    Absent,
    Delivered,
}

impl Back {
    pub fn gone(self) -> bool {
        self != Back::Delivered
    }
}

impl Hosted for AgentHosts {
    fn known(&self, id: &str) -> bool {
        AgentHosts::known(self, id)
    }

    fn working(&self, id: &str) -> bool {
        self.is_working(id)
    }

    fn open(&self, id: &str) -> bool {
        self.is_open(id)
    }

    fn answers(&self, id: &str) -> bool {
        AgentHosts::answers(self, id)
    }

    fn prompt(
        &self,
        id: &str,
        text: &str,
        outbox: &str,
        delivery: Handoff,
    ) -> Result<Route, ApiError> {
        AgentHosts::prompt(self, id, text, outbox, delivery)
    }

    fn take_back(&self, id: &str, outbox: &str) -> Result<Back, ApiError> {
        AgentHosts::take_back(self, id, outbox)
    }

    fn landed(&self, id: &str, outbox: &str) -> Landed {
        AgentHosts::landed(self, id, outbox)
    }
}

#[derive(Default)]
pub struct HostedSlot {
    host: OnceLock<Weak<dyn Hosted>>,
}

impl HostedSlot {
    pub fn set(&self, host: Arc<dyn Hosted>) {
        let _ = self.host.set(Arc::downgrade(&host));
    }

    fn with<R>(&self, absent: R, then: impl FnOnce(&Arc<dyn Hosted>) -> R) -> R {
        match self.host.get().and_then(Weak::upgrade) {
            Some(host) => then(&host),
            None => absent,
        }
    }
}

impl Hosted for HostedSlot {
    fn known(&self, id: &str) -> bool {
        self.with(false, |h| h.known(id))
    }

    fn working(&self, id: &str) -> bool {
        self.with(false, |h| h.working(id))
    }

    fn open(&self, id: &str) -> bool {
        self.with(false, |h| h.open(id))
    }

    fn answers(&self, id: &str) -> bool {
        self.with(false, |h| h.answers(id))
    }

    fn prompt(
        &self,
        id: &str,
        text: &str,
        outbox: &str,
        delivery: Handoff,
    ) -> Result<Route, ApiError> {
        self.with(Err(bad("Notchling Agent can't run here.")), |h| {
            h.prompt(id, text, outbox, delivery)
        })
    }

    fn take_back(&self, id: &str, outbox: &str) -> Result<Back, ApiError> {
        self.with(Ok(Back::Absent), |h| h.take_back(id, outbox))
    }

    fn landed(&self, id: &str, outbox: &str) -> Landed {
        self.with(Landed::No, |h| h.landed(id, outbox))
    }
}

pub(crate) fn delivery_of(options: Option<&Value>) -> Handoff {
    match options
        .and_then(|o| o.get("delivery"))
        .and_then(Value::as_str)
    {
        Some("steer") => Handoff::Steer,
        _ => Handoff::Queue,
    }
}

pub(crate) fn delivery_options(
    args: &Value,
    options: Option<Value>,
) -> Result<Option<Value>, ApiError> {
    let word = match args.get("delivery") {
        None | Some(Value::Null) => None,
        Some(Value::String(word)) if word == "queue" || word == "steer" => Some(word.clone()),
        Some(_) => return Err(bad("delivery is queue or steer")),
    };
    let by = args
        .get("by")
        .and_then(Value::as_str)
        .filter(|b| !b.is_empty());
    if word.is_none() && by.is_none() {
        return Ok(options);
    }
    let mut options = options.unwrap_or_else(|| json!({}));
    if let Some(word) = word {
        options["delivery"] = json!(word);
    }
    if let Some(by) = by {
        options["by"] = json!(by);
    }
    Ok(Some(options))
}

pub struct NotchlingCourier {
    host: Arc<dyn Hosted>,
}

impl NotchlingCourier {
    pub fn new(host: Arc<dyn Hosted>) -> NotchlingCourier {
        NotchlingCourier { host }
    }
}

impl Courier for NotchlingCourier {
    fn facts(&self, row: &Row, now_ms: i64) -> Facts {
        let id = bare(row, "notchling:");
        let job = if !self.host.known(id) {
            Job::Missing {
                since_ms: row.queued_ms,
            }
        } else {
            let status = if self.host.working(id) {
                "working"
            } else {
                "idle"
            };
            Job::Live {
                status: Some(status.to_string()),
            }
        };
        Facts {
            now_ms,
            job,
            dialog_on_screen: false,
            queue_waiting: 0,
            safe: false,
            turn_over_since_ms: None,
        }
    }

    fn deliver(&self, row: &Row, _guarded: bool) -> (TryEnd, Tried, Option<String>) {
        let delivery = delivery_of(row.options.as_ref());
        let by = crate::control_stops::stopper_of_row(row);
        let sent = crate::control_stops::with_stopper(by, || {
            self.host
                .prompt(bare(row, "notchling:"), &row.text, &row.id, delivery)
        });
        match sent {
            Ok(_) => (TryEnd::Ok, STARTED, None),
            Err(e) => (TryEnd::AttachFailed, NOTHING, Some(e.message)),
        }
    }

    fn close(&self, _session: &str) {}

    fn verifies(&self) -> bool {
        true
    }
}

pub fn link_notchling(outbox: &Arc<OutboxOps>, host: &Arc<dyn Hosted>) {
    outbox.set_notchling(host.clone());
}

pub fn link_codex(outbox: &Arc<OutboxOps>, codex: &Arc<CodexOps>) {
    codex.attach_outbox(outbox.clone());
    outbox.set_codex_home(codex.codex_home().to_path_buf());
    let weak = Arc::downgrade(codex);
    outbox.set_codex_check(Arc::new(move |session| {
        weak.upgrade()
            .map_or(Ok(()), |codex| codex.check_session(session))
    }));
}

pub fn link_agy(outbox: &Arc<OutboxOps>, agy: &Arc<AgyOps>) {
    agy.attach_outbox(outbox.clone());
    outbox.set_agy_flight(Arc::new(AgyFlight(Arc::downgrade(agy))));
    let weak = Arc::downgrade(agy);
    outbox.set_agy_check(Arc::new(move |session| {
        weak.upgrade()
            .map_or(Ok(()), |agy| agy.check_session(session))
    }));
    let weak = Arc::downgrade(agy);
    outbox.set_agy_gate(Arc::new(move |phone| {
        weak.upgrade()
            .map_or(Ok(()), |agy| agy.allow(Ability::Reply, phone))
    }));
}

#[cfg(test)]
#[path = "runners_tests.rs"]
mod tests;
