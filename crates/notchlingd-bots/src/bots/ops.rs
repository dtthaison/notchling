use crate::acting_ops::Room;
use crate::bots_bind::LiveRuns;
use crate::bots_build_ports::Publish;
use crate::bots_dispatch::Dispatcher;
use crate::bots_ports::ProjectStop;
use crate::consent_ops::ConsentOps;
use crate::inbox_ops::InboxOps;
use crate::op_group::OpGroup;
use crate::switches::SwitchFlag;
use crate::vault_caller::Processes;
use crate::work_acts::WorkApply;
use notchling_engine::consent::{WORK_APPROVE, WORK_PRIORITY, WORK_REJECT, WORK_RETRY, WORK_STEER};
use notchling_local_api::{ops, topics, ApiError, Caller, ErrorCode, OpSpec, Tier};
use notchling_work::bots::outputs::OutputStore;
use notchling_work::bots::{BotStore, Instance, StoreError};
use serde_json::{json, Value};
use std::sync::{Arc, OnceLock, Weak};

pub(crate) const UNVERIFIED: &str = "unverified";

pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

pub struct BotsOps {
    pub(crate) me: Weak<BotsOps>,
    pub store: Arc<BotStore>,
    pub(crate) consent: Arc<ConsentOps>,
    pub switch: Arc<SwitchFlag>,
    pub(crate) now: Clock,
    pub(crate) writer: std::sync::Mutex<()>,
    pub(crate) stopper: OnceLock<Arc<dyn ProjectStop>>,
    pub(crate) inbox: OnceLock<Arc<InboxOps>>,
    pub(crate) room: OnceLock<Arc<dyn Room>>,
    pub(crate) outputs: OnceLock<Arc<OutputStore>>,
    pub(crate) live: OnceLock<Arc<dyn LiveRuns>>,
    dispatcher: OnceLock<Weak<Dispatcher>>,
    pub(crate) processes: OnceLock<Arc<dyn Processes>>,
    pub(crate) checks: OnceLock<Arc<crate::bots_checks::NodeChecks>>,
    pub(crate) place: crate::bots_checks_place::ChecksPlace,
    pub(crate) publisher: OnceLock<Arc<dyn Publish>>,
}

pub(crate) fn bad(text: &str) -> ApiError {
    ApiError::bad_request(text)
}

pub(crate) fn refuse(text: &str, reason: &str) -> ApiError {
    ApiError::new(ErrorCode::Forbidden, text).with_reason(reason)
}

pub(crate) fn text_of<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())
}

pub(crate) fn need<'a>(args: &'a Value, key: &str, usage: &str) -> Result<&'a str, ApiError> {
    text_of(args, key).ok_or_else(|| bad(usage))
}

pub(crate) fn store_error(e: StoreError) -> ApiError {
    match e {
        StoreError::Missing => bad("There is no such item.").with_reason("no_item"),
        StoreError::Refused(r) => bad(&format!("That is not possible now: {r}."))
            .with_reason("refused")
            .with_field("from", json!(r.from.as_text()))
            .with_field("event", json!(r.event)),
        StoreError::Trigger(t) => bad(&t.to_string()).with_reason("bad_trigger"),
        StoreError::Db(e) => ApiError::internal(e),
    }
}

pub(crate) fn instance_json(i: &Instance, paused: bool) -> Value {
    let mut out = json!({
        "bot": i.bot,
        "project": i.project,
        "organization": i.organization,
        "level": i.level.as_str(),
        "follow": i.follow.as_str(),
        "template": {"id": i.template.id, "version": i.template.version, "hash": i.template.hash},
        "paused": paused,
    });
    crate::bots_locked::mark(&mut out, &i.bot);
    out
}

const READS: [&str; 6] = [
    ops::BOTS_LIST,
    ops::BOTS_GET,
    ops::BOTS_TRIGGERS,
    ops::BOTS_RUNS,
    ops::BOTS_TEMPLATES,
    ops::BOTS_REVIEWS,
];
const PROJECT_READS: [&str; 2] = [ops::PROJECTS_LIST, ops::PROJECTS_GET];
const WORK_READS: [&str; 3] = [ops::WORK_LIST, ops::WORK_GET, ops::WORK_PROOF];
const WORK_ACTS: [&str; 12] = [
    ops::WORK_PROPOSE,
    ops::WORK_TASK_ADD,
    ops::WORK_TASK_UPDATE,
    ops::WORK_NOTE,
    ops::WORK_REPORT,
    ops::WORK_STOP,
    ops::WORK_PARK,
    ops::WORK_APPROVE,
    ops::WORK_REJECT,
    ops::WORK_RETRY,
    ops::WORK_PRIORITY_SET,
    ops::WORK_STEER,
];
const APP_OPS: [&str; 2] = [ops::BOTS_INSTALL, ops::BOTS_FEEDBACK];
const CHANGE_ACTS: [&str; 5] = [
    ops::BOTS_CHECKS_PROBE,
    ops::BOTS_TRIGGER_ADD,
    ops::BOTS_TRIGGER_UPDATE,
    ops::BOTS_TRIGGER_REMOVE,
    ops::BOTS_LEVEL_SET,
];

impl BotsOps {
    pub fn new(
        store: Arc<BotStore>,
        consent: Arc<ConsentOps>,
        switch: Arc<SwitchFlag>,
        now: Clock,
    ) -> Arc<BotsOps> {
        let ops = Arc::new_cyclic(|me| BotsOps {
            me: me.clone(),
            store,
            consent: consent.clone(),
            switch,
            now,
            writer: std::sync::Mutex::new(()),
            stopper: OnceLock::new(),
            inbox: OnceLock::new(),
            room: OnceLock::new(),
            outputs: OnceLock::new(),
            live: OnceLock::new(),
            dispatcher: OnceLock::new(),
            processes: OnceLock::new(),
            checks: OnceLock::new(),
            place: Default::default(),
            publisher: OnceLock::new(),
        });
        let handler = WorkApply::handler(&ops);
        for kind in [
            WORK_APPROVE,
            WORK_REJECT,
            WORK_RETRY,
            WORK_PRIORITY,
            WORK_STEER,
        ] {
            consent.register(kind, handler.clone());
        }
        ops
    }

    pub fn bind_inbox(&self, inbox: Arc<InboxOps>) {
        let _ = self.inbox.set(inbox);
    }

    pub fn bind_publisher(&self, publisher: Arc<dyn Publish>) {
        let _ = self.publisher.set(publisher);
    }

    pub fn bind_room(&self, room: Arc<dyn Room>) {
        let _ = self.room.set(room);
    }

    pub fn bind_stopper(&self, stopper: Arc<dyn ProjectStop>) {
        let _ = self.stopper.set(stopper);
    }

    pub fn bind_dispatcher(&self, dispatcher: &Arc<Dispatcher>) {
        let _ = self.dispatcher.set(Arc::downgrade(dispatcher));
    }

    pub(crate) fn dispatcher(&self) -> Option<Arc<Dispatcher>> {
        self.dispatcher.get().and_then(Weak::upgrade)
    }

    pub fn bind_outputs(&self, outputs: Arc<OutputStore>) {
        let _ = self.outputs.set(outputs);
    }

    pub(crate) fn now(&self) -> i64 {
        (self.now)()
    }

    pub(crate) fn gate(&self) -> Result<(), ApiError> {
        self.switch.check()
    }

    pub(crate) fn organization(&self, caller: &Caller) -> Option<String> {
        if caller.tier == Tier::App {
            return None;
        }
        self.consent.who(caller).organization
    }

    pub(crate) fn sees(&self, caller: &Caller, project: &str) -> Result<bool, ApiError> {
        let Some(org) = self.organization(caller) else {
            return Ok(true);
        };
        let seen = self
            .store
            .list_instances(Some(project), None)
            .map_err(store_error)?;
        Ok(seen.iter().all(|i| i.organization == org))
    }

    pub(crate) fn visible(&self, caller: &Caller, project: &str) -> Result<(), ApiError> {
        if self.sees(caller, project)? {
            Ok(())
        } else {
            Err(bad("There is no such project.").with_reason("no_project"))
        }
    }

    pub(crate) fn caller_key(&self, caller: &Caller) -> String {
        let who = self.consent.who(caller);
        match who.session {
            Some(session) if who.verified => format!("session:{session}"),
            _ => UNVERIFIED.to_string(),
        }
    }
}

impl OpGroup for BotsOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        if READS.contains(&op)
            || WORK_READS.contains(&op)
            || PROJECT_READS.contains(&op)
            || matches!(op, ops::BOTS_CHECKS | ops::BOTS_MARKS | ops::BOTS_PLACEMENT)
        {
            return Some(OpSpec::AGENT_READ);
        }
        if WORK_ACTS.contains(&op)
            || CHANGE_ACTS.contains(&op)
            || matches!(
                op,
                ops::BOTS_STOP
                    | ops::BOTS_PROPOSE
                    | ops::PROJECTS_SET
                    | ops::BOTS_GRANT_REQUEST
                    | ops::BOTS_RENEW_REQUEST
                    | ops::BOTS_MARK_SET
            )
        {
            return Some(OpSpec::AGENT_ACTS);
        }
        APP_OPS.contains(&op).then_some(OpSpec::APP)
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::BOTS_LIST => self.list(caller, args),
            ops::BOTS_GET => self.get(caller, args),
            ops::BOTS_TRIGGERS => self.triggers(caller, args),
            ops::BOTS_RUNS => self.runs(caller, args),
            ops::BOTS_TEMPLATES => Ok(self.templates()),
            ops::BOTS_REVIEWS => self.reviews(caller, args),
            ops::BOTS_FEEDBACK => self.feedback(caller, args),
            ops::BOTS_STOP => self.stop(caller, args),
            ops::BOTS_PROPOSE => self.propose(caller, args),
            ops::BOTS_INSTALL => self.install(caller, args),
            ops::BOTS_TRIGGER_ADD => self.trigger_add(caller, args),
            ops::BOTS_TRIGGER_UPDATE => self.trigger_update(caller, args),
            ops::BOTS_TRIGGER_REMOVE => self.trigger_remove(caller, args),
            ops::BOTS_LEVEL_SET => self.level_set(caller, args),
            ops::BOTS_CHECKS
            | ops::BOTS_CHECKS_PROBE
            | ops::BOTS_MARKS
            | ops::BOTS_MARK_SET
            | ops::BOTS_PLACEMENT => self.checks_op(caller, op, args),
            ops::PROJECTS_LIST => self.projects_list(caller),
            ops::PROJECTS_GET => self.projects_get(caller, args),
            ops::PROJECTS_SET if args.get("issuePolicy").is_some() => {
                ConsentOps::app_only(caller)?;
                self.projects_set(caller, args)
            }
            ops::PROJECTS_SET if args.get("planShortcut").is_some() => {
                self.shortcut_set(caller, args)
            }
            ops::BOTS_GRANT_REQUEST => self.grant_request(caller, args),
            ops::BOTS_RENEW_REQUEST => self.renew_request(caller, args),
            ops::PROJECTS_SET => {
                ConsentOps::app_only(caller)?;
                self.projects_set(caller, args)
            }
            other if other.starts_with("work.") => self.work(caller, other, args, None),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }

    fn topics(&self) -> &[&'static str] {
        &[topics::WORK]
    }

    fn topic_tier(&self, topic: &str) -> Option<Tier> {
        (topic == topics::WORK).then_some(Tier::App)
    }
}

#[cfg(any(test, feature = "testkit"))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "ops_tests.rs"]
pub mod tests;
