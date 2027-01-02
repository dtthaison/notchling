use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use notchling_engine::cost_profile::probe;
use notchling_engine::tools::agy_sidecar::deliver::START_CALL_WITHIN;
use notchling_local_api::{
    ops as api_ops, Client, ClientError, ClientKind, ConnectOptions, CALL_TIMEOUT, SOCKET_NAME,
};
use serde_json::{json, Value};

use crate::acting::{self, ops, Acting, AskAnswer, Request};
use crate::chat::data::DataRoot;
use crate::session_source::Link;
use crate::switches::restart::{Area, RestartNotice, Said};
use crate::unanswered::Unanswered;

pub trait Transport: Send + Sync {
    fn call(&self, op: &str, args: Value) -> Result<Value, ClientError>;

    fn close(&self) {}
}

pub struct Socket {
    pub socket: PathBuf,
    pub version: String,
}

pub const SESSION_CALL_TIMEOUT: Duration = Duration::from_secs(60);
pub const CODE_CALL_TIMEOUT: Duration = Duration::from_secs(300);
pub const CHECKS_RUN_CALL_TIMEOUT: Duration =
    Duration::from_secs(notchling_engine::checks::config::MAX_BUDGET_SECONDS + 60);
pub const LANE_SERVICE_CALL_TIMEOUT: Duration = Duration::from_secs(90);
pub const RESUME_CALL_TIMEOUT: Duration = Duration::from_secs(90);
pub const PROMOTE_CALL_TIMEOUT: Duration = Duration::from_secs(90);
pub const TAILSCALE_CALL_TIMEOUT: Duration = Duration::from_secs(90);
pub const MACHINES_APPLY_CALL_TIMEOUT: Duration = Duration::from_secs(3600);
pub const CLAUDE_MCP_CALL_TIMEOUT: Duration = Duration::from_secs(130);
pub const MODELS_CALL_TIMEOUT: Duration = Duration::from_secs(120);
pub const DELIVERY_CALL_TIMEOUT: Duration = Duration::from_secs(150);
pub const OUTBOX_CHANGE_CALL_TIMEOUT: Duration =
    Duration::from_secs(CALL_TIMEOUT.as_secs() + notchling_engine::outbox::CLAIM_WAIT.as_secs());
pub const DELIVERY_PROPOSE_CALL_TIMEOUT: Duration = Duration::from_secs(360);
pub const ENDPOINT_PROBE_CALL_TIMEOUT: Duration = Duration::from_secs(150);
pub const COST_PLAN_CALL_TIMEOUT: Duration =
    Duration::from_secs(CALL_TIMEOUT.as_secs() + probe::PLAN_WAIT.as_secs());
pub const COST_APPLY_CALL_TIMEOUT: Duration =
    Duration::from_secs(CALL_TIMEOUT.as_secs() + 2 * probe::PLAN_WAIT.as_secs());

pub fn call_timeout_for(op: &str, args: &Value) -> Duration {
    let forwarded = notchling_cluster::policy::RULES
        .iter()
        .filter(|rule| rule.op == op)
        .find_map(|rule| rule.id_field)
        .and_then(|field| args.get(field)?.as_str())
        .is_some_and(|id| notchling_cluster::Qualified::parse(id).is_some());
    let own = call_timeout(op);
    if op == api_ops::AGY_SEND && args.get("id").is_none() {
        return own.max(START_CALL_WITHIN);
    }
    if forwarded {
        own.max(SESSION_CALL_TIMEOUT)
    } else {
        own
    }
}

pub fn call_timeout(op: &str) -> Duration {
    if op == ops::CLUSTER_DISPATCH
        || op == ops::CLUSTER_RETURN
        || op == api_ops::CLUSTER_TAKE_BACK
        || op == api_ops::CLUSTER_CONTINUE_HERE
    {
        CODE_CALL_TIMEOUT
    } else if op == api_ops::CLUSTER_PROMOTE {
        PROMOTE_CALL_TIMEOUT
    } else if op == api_ops::MACHINES_APPLY {
        MACHINES_APPLY_CALL_TIMEOUT
    } else if op == api_ops::TAILSCALE_SWITCH {
        TAILSCALE_CALL_TIMEOUT
    } else if op == api_ops::CLAUDE_MCP_LIST
        || op == api_ops::CLAUDE_MCP_ADD
        || op == api_ops::CLAUDE_MCP_REMOVE
    {
        CLAUDE_MCP_CALL_TIMEOUT
    } else if op == api_ops::MODELS_UPDATE || op == api_ops::MODELS_CHECK {
        MODELS_CALL_TIMEOUT
    } else if op == api_ops::CHECKS_RUN
        || op == api_ops::CHECKS_SETUP_APPLY
        || op == api_ops::CHECKS_SETUP_UNDO_APPLY
    {
        CHECKS_RUN_CALL_TIMEOUT
    } else if op == api_ops::DELIVERY_CONFIG_PROPOSE {
        DELIVERY_PROPOSE_CALL_TIMEOUT
    } else if op == api_ops::DELIVERY_METRICS
        || op == api_ops::DELIVERY_CONFIG_GET
        || op == api_ops::DELIVERY_CONFIG_SET
        || op == api_ops::DELIVERY_CONFIG_PREVIEW
        || op == api_ops::DELIVERY_TRAIN_RUN
        || op == api_ops::CHECKS_SCORECARD
        || op == api_ops::CHECKS_SETUP_UNDO_PLAN
    {
        DELIVERY_CALL_TIMEOUT
    } else if op == api_ops::AGENT_ENDPOINT_TEST || op == api_ops::AGENT_ENDPOINT_SAVE {
        ENDPOINT_PROBE_CALL_TIMEOUT
    } else if op == api_ops::COST_SETUP_PLAN {
        COST_PLAN_CALL_TIMEOUT
    } else if op == api_ops::COST_SETUP_APPLY || op == api_ops::COST_SETUP_CHECK {
        COST_APPLY_CALL_TIMEOUT
    } else if op == ops::OUTBOX_EDIT || op == ops::OUTBOX_HOLD {
        OUTBOX_CHANGE_CALL_TIMEOUT
    } else if op == ops::LANES_RESTART_SERVICE {
        LANE_SERVICE_CALL_TIMEOUT
    } else if op == ops::SESSION_RESUME {
        RESUME_CALL_TIMEOUT
    } else if (op.starts_with("session.") && op != ops::SESSION_SEND)
        || op == ops::FOLDER_TRUST
        || op == ops::CLUSTER_FOLLOW
        || op == ops::SHELL_STOP
        || op == api_ops::CLUSTER_MOVE_HOME
        || op == api_ops::CLUSTER_MOVE_NOW
        || op == api_ops::CLUSTER_SIDE_COPY_HIDE
    {
        SESSION_CALL_TIMEOUT
    } else {
        CALL_TIMEOUT
    }
}

impl Transport for Socket {
    fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
        let options = ConnectOptions {
            timeout: call_timeout_for(op, &args),
            ..ConnectOptions::default()
        };
        let mut client =
            Client::connect_with(&self.socket, ClientKind::App, &self.version, &options)?;
        client.call(op, args)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandsError {
    Unsupported,
    NotLoaded,
    Unavailable,
}

const UNANSWERED: &str = "unanswered";

#[derive(Clone, Debug, PartialEq)]
pub struct SendFailure {
    pub message: String,
    pub data: Option<Value>,
}

impl SendFailure {
    pub fn unanswered(&self) -> bool {
        let reason = self.data.as_ref().and_then(|data| data.get("reason"));
        reason.and_then(Value::as_str) == Some(UNANSWERED)
    }

    fn broke(error: ClientError) -> SendFailure {
        let lost = matches!(
            error,
            ClientError::Timeout
                | ClientError::Closed
                | ClientError::Io(_)
                | ClientError::Protocol(_)
        );
        let data = lost.then(|| json!({ "reason": UNANSWERED }));
        SendFailure {
            message: acting::failure_message(error),
            data,
        }
    }

    fn said(message: &str) -> SendFailure {
        SendFailure {
            message: message.to_owned(),
            data: None,
        }
    }
}

pub struct Actions {
    transport: Option<Box<dyn Transport>>,
    said: Mutex<Acting>,
    unanswered: Mutex<Unanswered>,
    restart: Option<Arc<RestartNotice>>,
}

impl Actions {
    pub fn over(transport: Box<dyn Transport>) -> Actions {
        Actions {
            transport: Some(transport),
            said: Mutex::new(Acting::Off),
            unanswered: Mutex::default(),
            restart: None,
        }
    }

    pub fn with_restart(mut self, notice: Arc<RestartNotice>) -> Actions {
        self.restart = Some(notice);
        self
    }

    pub fn fixed(acting: Acting) -> Actions {
        Actions {
            transport: None,
            said: Mutex::new(acting),
            unanswered: Mutex::default(),
            restart: None,
        }
    }

    pub fn for_run(root: Option<&DataRoot>) -> Actions {
        match root.filter(|r| r.fixture.is_none()) {
            Some(root) => Actions::over(Box::new(Socket {
                socket: root.data_dir.join(SOCKET_NAME),
                version: env!("CARGO_PKG_VERSION").to_string(),
            })),
            None => Actions::fixed(Acting::Detached),
        }
    }

    fn said(&self) -> Acting {
        *self.said.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set(&self, acting: Acting) {
        *self.said.lock().unwrap_or_else(|e| e.into_inner()) = acting;
    }

    pub fn acting(&self, attached: bool) -> Acting {
        match self.transport {
            Some(_) => acting::effective(attached, self.said()),
            None => self.said(),
        }
    }

    pub fn acting_over(&self, link: Option<Link>) -> Acting {
        let attached = link.is_some_and(Link::attached);
        let broke = attached && self.unanswered().restarting(Instant::now());
        match self.transport {
            Some(_) if broke || link == Some(Link::Restarting) => Acting::Restarting,
            _ => self.acting(attached),
        }
    }

    pub fn slow_over(&self, link: Option<Link>) -> bool {
        let slow = match link {
            Some(Link::Slow) => !self.unanswered().broke(),
            Some(Link::Daemon) => self.unanswered().slow(),
            _ => false,
        };
        slow && self.transport.is_some()
    }

    pub fn asks_again(&self) -> bool {
        let turned_off = self.transport.is_some() && self.said() == Acting::Detached;
        turned_off || self.unanswered().asks_again(Instant::now())
    }

    fn after(&self, error: &ClientError) -> Option<Acting> {
        let closed = acting::is_closed(error) || acting::is_refused(error);
        let only_once = closed && !self.unanswered().broke();
        acting::after_error(error).filter(|_| !only_once)
    }

    fn unanswered(&self) -> MutexGuard<'_, Unanswered> {
        self.unanswered.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn call(&self, transport: &dyn Transport, op: &str, args: Value) -> Result<Value, ClientError> {
        let answer = transport.call(op, args);
        self.unanswered().note(&answer, Instant::now());
        answer
    }

    pub fn refresh(&self) -> Acting {
        let Some(transport) = &self.transport else {
            return self.said();
        };
        let now = match self.call(transport.as_ref(), ops::DAEMON_STATUS, json!({})) {
            Ok(status) => acting::from_status(&status),
            Err(e) => self.after(&e).unwrap_or_else(|| self.said()),
        };
        self.set(now);
        if let Some(notice) = &self.restart {
            let said = match now {
                Acting::On => Said::On,
                Acting::Off => Said::Off,
                Acting::Detached | Acting::Restarting => Said::Detached,
            };
            notice.observe(Area::Acting, said);
        }
        now
    }

    pub fn choose(&self, on: bool) -> Result<Acting, String> {
        self.choose_as(on, false)
    }

    pub fn choose_as(&self, on: bool, restored: bool) -> Result<Acting, String> {
        let Some(transport) = &self.transport else {
            return Err(Acting::Detached.message().unwrap_or_default().to_owned());
        };
        let args = if restored {
            json!({ "on": on, "restored": true })
        } else {
            json!({ "on": on })
        };
        match self.call(transport.as_ref(), ops::SETTINGS_SET_ACTING, args) {
            Ok(reply) => {
                let now = acting::from_status(&reply);
                self.set(now);
                if let Some(notice) = &self.restart {
                    notice.changed(Area::Acting, on, restored);
                }
                Ok(now)
            }
            Err(e) => {
                if let Some(acting) = self.after(&e) {
                    self.set(acting);
                }
                Err(acting::failure_message(e))
            }
        }
    }

    pub fn send(&self, request: &Request) -> Result<Value, String> {
        self.send_full(request).map_err(|failure| failure.message)
    }

    pub fn send_full(&self, request: &Request) -> Result<Value, SendFailure> {
        let said = self.said();
        let Some(transport) = &self.transport else {
            return Err(SendFailure::said(
                Acting::Detached.message().unwrap_or_default(),
            ));
        };
        if let Some(message) = said.message() {
            return Err(SendFailure::said(message));
        }
        self.call(transport.as_ref(), request.op, request.args.clone())
            .map_err(|e| {
                if let Some(acting) = self.after(&e) {
                    self.set(acting);
                }
                match e {
                    ClientError::Api(api) => SendFailure {
                        message: api.message,
                        data: api.data,
                    },
                    other => SendFailure::broke(other),
                }
            })
    }

    pub fn ask_answer(&self, id: &str, answer: AskAnswer) -> Result<Value, String> {
        self.send(&Request::ask_answer(id, answer))
    }

    pub fn ask_dismiss(&self, id: &str) -> Result<Value, String> {
        self.send(&Request::ask_dismiss(id))
    }

    pub fn read_full(&self, request: &Request) -> Result<Value, SendFailure> {
        let Some(transport) = &self.transport else {
            return Err(SendFailure::said(
                Acting::Detached.message().unwrap_or_default(),
            ));
        };
        self.call(transport.as_ref(), request.op, request.args.clone())
            .map_err(|e| match e {
                ClientError::Api(api) => SendFailure {
                    message: api.message,
                    data: api.data,
                },
                other => {
                    if let Some(Acting::Detached) = self.after(&other) {
                        self.set(Acting::Detached);
                    }
                    SendFailure::said(&acting::failure_message(other))
                }
            })
    }

    pub fn read(&self, request: &Request) -> Result<Value, String> {
        let Some(transport) = &self.transport else {
            return Err(Acting::Detached.message().unwrap_or_default().to_owned());
        };
        self.call(transport.as_ref(), request.op, request.args.clone())
            .map_err(|e| {
                if let Some(Acting::Detached) = self.after(&e) {
                    self.set(Acting::Detached);
                }
                acting::failure_message(e)
            })
    }

    pub fn read_commands(&self, request: &Request) -> Result<Value, CommandsError> {
        let Some(transport) = &self.transport else {
            return Err(CommandsError::Unavailable);
        };
        self.call(transport.as_ref(), request.op, request.args.clone())
            .map_err(|error| match error {
                ClientError::Api(api) if api.code == notchling_local_api::ErrorCode::UnknownOp => {
                    CommandsError::Unsupported
                }
                ClientError::Api(api)
                    if api
                        .data
                        .as_ref()
                        .and_then(|d| d.get("reason"))
                        .and_then(Value::as_str)
                        == Some("not_loaded") =>
                {
                    CommandsError::NotLoaded
                }
                other => {
                    if let Some(Acting::Detached) = self.after(&other) {
                        self.set(Acting::Detached);
                    }
                    CommandsError::Unavailable
                }
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acting::{off_message, Decision};
    use crate::switches::restart::Area;
    use crate::testutil::Noted;
    use notchling_local_api::{ApiError, ErrorCode};
    use std::sync::Arc;

    #[test]
    fn a_save_is_waited_for_longer_than_the_daemon_may_hold_it() {
        for op in [ops::OUTBOX_EDIT, ops::OUTBOX_HOLD] {
            assert!(call_timeout(op) > Duration::from_secs(15), "{op}");
        }
    }

    #[test]
    fn a_call_for_a_row_on_another_machine_waits_for_the_forward() {
        let remote = serde_json::json!({"id": "fedcba9876543210/codex:abc"});
        let local = serde_json::json!({"id": "codex:abc"});
        for op in [ops::SESSION_SEND, api_ops::CODEX_SEND, api_ops::CODEX_STOP] {
            assert_eq!(call_timeout_for(op, &remote), SESSION_CALL_TIMEOUT, "{op}");
            assert_eq!(call_timeout_for(op, &local), call_timeout(op), "{op}");
        }
        let outbox = serde_json::json!({"session": "fedcba9876543210/codex:abc"});
        let own = serde_json::json!({"session": "codex:abc"});
        for op in [
            ops::OUTBOX_LIST,
            ops::OUTBOX_EDIT,
            ops::OUTBOX_REMOVE,
            ops::OUTBOX_HOLD,
            ops::OUTBOX_RESEND,
            ops::OUTBOX_DISCARD,
        ] {
            assert_eq!(call_timeout_for(op, &outbox), SESSION_CALL_TIMEOUT, "{op}");
            assert_eq!(call_timeout_for(op, &own), call_timeout(op), "{op}");
        }
        assert_eq!(
            call_timeout_for(api_ops::CLUSTER_DISPATCH, &remote),
            CODE_CALL_TIMEOUT
        );
    }

    #[test]
    fn the_delivery_calls_that_reach_github_or_wait_for_consent_get_the_command_lines_wait() {
        for op in [
            api_ops::DELIVERY_METRICS,
            api_ops::DELIVERY_CONFIG_GET,
            api_ops::DELIVERY_CONFIG_SET,
            api_ops::DELIVERY_CONFIG_PREVIEW,
            api_ops::DELIVERY_TRAIN_RUN,
        ] {
            assert_eq!(call_timeout(op), DELIVERY_CALL_TIMEOUT, "{op}");
        }
        assert!(DELIVERY_CALL_TIMEOUT >= Duration::from_secs(150));
        assert_eq!(call_timeout(api_ops::DELIVERY_STATUS), CALL_TIMEOUT);
    }

    #[test]
    fn a_check_run_waits_past_the_longest_budget_a_set_may_have() {
        let longest = Duration::from_secs(notchling_engine::checks::config::MAX_BUDGET_SECONDS);
        assert_eq!(call_timeout(api_ops::CHECKS_RUN), CHECKS_RUN_CALL_TIMEOUT);
        assert_eq!(
            call_timeout(api_ops::CHECKS_SETUP_APPLY),
            CHECKS_RUN_CALL_TIMEOUT
        );
        assert_eq!(
            call_timeout(api_ops::CHECKS_SETUP_UNDO_APPLY),
            CHECKS_RUN_CALL_TIMEOUT
        );
        assert!(CHECKS_RUN_CALL_TIMEOUT > longest);
        assert_eq!(call_timeout(api_ops::CHECKS_CONFIG_GET), CALL_TIMEOUT);
    }

    #[test]
    fn the_undo_plan_is_waited_for_while_git_reads_every_job_branch() {
        assert_eq!(
            call_timeout(api_ops::CHECKS_SETUP_UNDO_PLAN),
            DELIVERY_CALL_TIMEOUT
        );
    }

    #[test]
    fn the_scorecards_are_waited_for_while_every_older_one_is_scanned_again() {
        assert_eq!(
            call_timeout(api_ops::CHECKS_SCORECARD),
            DELIVERY_CALL_TIMEOUT
        );
    }

    #[test]
    fn proposing_a_delivery_change_waits_past_the_vault_approval_and_the_github_writes() {
        let approval = Duration::from_secs(300);
        assert_eq!(
            call_timeout(api_ops::DELIVERY_CONFIG_PROPOSE),
            DELIVERY_PROPOSE_CALL_TIMEOUT
        );
        assert!(DELIVERY_PROPOSE_CALL_TIMEOUT >= approval + Duration::from_secs(60));
        assert!(DELIVERY_PROPOSE_CALL_TIMEOUT > DELIVERY_CALL_TIMEOUT);
    }

    #[test]
    fn a_new_antigravity_conversation_waits_longer_than_the_sidecar_can_take() {
        let start = serde_json::json!({"draft_folder": "/tmp/x", "text": "hi"});
        let reply =
            serde_json::json!({"id": "agy:457369a9-35a1-40f8-92b9-26b6398b78a1", "text": "hi"});
        assert_eq!(
            call_timeout_for(api_ops::AGY_SEND, &start),
            START_CALL_WITHIN
        );
        assert!(START_CALL_WITHIN > Duration::from_secs(200));
        assert_eq!(call_timeout_for(api_ops::AGY_SEND, &reply), CALL_TIMEOUT);
        assert_eq!(call_timeout(api_ops::AGY_SEND), CALL_TIMEOUT);
    }

    #[test]
    fn a_lane_service_restart_waits_longer_than_the_daemons_stop_and_wait() {
        assert_eq!(
            call_timeout(ops::LANES_RESTART_SERVICE),
            LANE_SERVICE_CALL_TIMEOUT
        );
        assert!(
            LANE_SERVICE_CALL_TIMEOUT.as_secs()
                > notchling_engine::control::lane_service::STOP_TIMEOUT_SECS
                    + notchling_engine::control::lane_service::END_WAIT_MS / 1000
        );
    }

    #[test]
    fn a_resume_outlives_the_restart_it_waits_for() {
        let restart = notchling_engine::control::session::START_STOP_TIMEOUT_SECS;
        for id in ["job-a", "0123456789abcdef/job-a"] {
            let waits = call_timeout_for(ops::SESSION_RESUME, &json!({"id": id}));
            assert_eq!(waits, RESUME_CALL_TIMEOUT, "{id}");
            assert!(waits.as_secs() >= restart + 30, "{id}");
        }
    }

    #[test]
    fn calls_that_type_into_a_session_wait_longer_than_the_daemon_does() {
        for op in [
            ops::SESSION_REPLY,
            ops::SESSION_ANSWER,
            ops::SESSION_PERMISSION,
            ops::SESSION_INTERRUPT,
            ops::SESSION_TAKE_BACK,
            ops::SESSION_COMMAND,
            ops::SESSION_NEW,
            ops::FOLDER_TRUST,
            ops::SESSION_MOVE,
            ops::SESSION_STOP,
            ops::SESSION_REMOVE,
            ops::CLUSTER_FOLLOW,
            ops::SHELL_STOP,
        ] {
            assert_eq!(call_timeout(op), SESSION_CALL_TIMEOUT, "{op}");
        }
        for op in [
            ops::CLUSTER_DISPATCH,
            ops::CLUSTER_RETURN,
            api_ops::CLUSTER_TAKE_BACK,
            api_ops::CLUSTER_CONTINUE_HERE,
        ] {
            assert_eq!(call_timeout(op), CODE_CALL_TIMEOUT, "{op}");
        }
        for op in [
            api_ops::CLUSTER_MOVE_HOME,
            api_ops::CLUSTER_MOVE_NOW,
            api_ops::CLUSTER_SIDE_COPY_HIDE,
        ] {
            assert_eq!(call_timeout(op), SESSION_CALL_TIMEOUT, "{op}");
        }
        assert_eq!(call_timeout(api_ops::CLUSTER_PROMOTE), PROMOTE_CALL_TIMEOUT);
        for op in [
            api_ops::CLAUDE_MCP_LIST,
            api_ops::CLAUDE_MCP_ADD,
            api_ops::CLAUDE_MCP_REMOVE,
        ] {
            assert!(call_timeout(op) >= Duration::from_secs(130), "{op}");
        }
        for op in [api_ops::AGENT_ENDPOINT_TEST, api_ops::AGENT_ENDPOINT_SAVE] {
            assert_eq!(call_timeout(op), ENDPOINT_PROBE_CALL_TIMEOUT, "{op}");
        }
        assert_eq!(call_timeout(api_ops::AGENT_ENDPOINTS), CALL_TIMEOUT);
        assert!(PROMOTE_CALL_TIMEOUT > Duration::from_secs(60));
        for op in [
            ops::SESSION_SEND,
            ops::OUTBOX_LIST,
            ops::OUTBOX_REMOVE,
            ops::OUTBOX_RESEND,
            ops::OUTBOX_DISCARD,
            api_ops::ASK_ANSWER,
            api_ops::ASK_DISMISS,
        ] {
            assert_eq!(call_timeout(op), notchling_local_api::CALL_TIMEOUT, "{op}");
        }
        assert!(SESSION_CALL_TIMEOUT >= std::time::Duration::from_secs(60));
        assert_eq!(
            call_timeout(ops::DAEMON_STATUS),
            notchling_local_api::CALL_TIMEOUT
        );
        assert_eq!(
            call_timeout(ops::SETTINGS_SET_ACTING),
            notchling_local_api::CALL_TIMEOUT
        );
    }

    #[test]
    fn machine_changes_and_network_switches_wait_for_the_steps_they_run() {
        let step = Duration::from_secs(
            notchling_engine::machines::engine::SLOW_TIMEOUT
                + notchling_engine::machines::tailscale::SWITCH_SECS,
        );
        use notchling_engine::machines::engine::{CHEAP_TIMEOUT, SLOW_TIMEOUT};
        let install = Duration::from_secs(
            notchling_engine::machines::steps_tailscale_linux::INSTALL_SECS
                + CHEAP_TIMEOUT
                + CHEAP_TIMEOUT
                + SLOW_TIMEOUT
                + 300,
        );
        assert!(call_timeout(api_ops::MACHINES_APPLY) >= Duration::from_secs(330));
        assert!(call_timeout(api_ops::MACHINES_APPLY) >= step);
        assert!(call_timeout(api_ops::MACHINES_APPLY) >= install);
        assert!(call_timeout(api_ops::TAILSCALE_SWITCH) >= Duration::from_secs(90));
        assert_eq!(
            call_timeout_for(
                api_ops::MACHINES_APPLY,
                &serde_json::json!({"consentId": "a"})
            ),
            call_timeout(api_ops::MACHINES_APPLY)
        );
        assert_eq!(
            call_timeout(api_ops::MACHINES_LIST),
            notchling_local_api::CALL_TIMEOUT
        );
    }

    #[test]
    fn cost_calls_that_run_the_codex_probes_wait_for_all_of_them() {
        let probe = notchling_engine::cost_profile::probe::WAIT;
        let one_plan = probe * 3;
        for op in [api_ops::COST_SETUP_PLAN, api_ops::COST_SETUP_CHECK] {
            assert!(call_timeout(op) > one_plan, "{op}");
        }
        assert!(call_timeout(api_ops::COST_SETUP_APPLY) > one_plan * 2);
        assert_eq!(
            call_timeout(api_ops::COST_PROFILE_GET),
            notchling_local_api::CALL_TIMEOUT
        );
        assert_eq!(
            call_timeout(api_ops::COST_SETUP_UNDO),
            notchling_local_api::CALL_TIMEOUT
        );
    }

    type Calls = Arc<Mutex<Vec<(String, Value)>>>;
    type Script = Box<dyn Fn(&str) -> Result<Value, ClientError> + Send + Sync>;

    struct Fake {
        calls: Calls,
        answer: Script,
    }

    impl Transport for Fake {
        fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
            self.calls.lock().unwrap().push((op.to_owned(), args));
            (self.answer)(op)
        }
    }

    fn fake(
        answer: impl Fn(&str) -> Result<Value, ClientError> + Send + Sync + 'static,
    ) -> (Actions, Calls) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let actions = Actions::over(Box::new(Fake {
            calls: calls.clone(),
            answer: Box::new(answer),
        }));
        (actions, calls)
    }

    #[test]
    fn nothing_is_sent_until_the_daemon_says_acting_is_on() {
        let (actions, calls) = fake(|_| Ok(json!({"version": "0.1.0"})));
        assert_eq!(actions.acting(true), Acting::Off);
        let err = actions
            .send(&Request::permission("s1", Decision::Allow))
            .unwrap_err();
        assert_eq!(err, off_message());
        assert!(calls.lock().unwrap().is_empty());
        assert_eq!(actions.refresh(), Acting::Off);
        assert_eq!(calls.lock().unwrap().len(), 1);
        assert!(actions.send(&Request::stop("s1")).is_err());
        assert_eq!(calls.lock().unwrap().len(), 1);
    }

    #[test]
    fn ask_answers_and_dismissals_go_out_only_while_acting_is_on() {
        let (actions, calls) = fake(|op| match op {
            "daemon.status" => Ok(json!({"acting": true})),
            "ask.answer" => Ok(json!({"answered": true})),
            _ => Ok(json!({"dismissed": true})),
        });
        assert_eq!(
            actions.ask_answer("q1", AskAnswer::Choice(1)).unwrap_err(),
            off_message()
        );
        assert_eq!(actions.ask_dismiss("q1").unwrap_err(), off_message());
        assert!(calls.lock().unwrap().is_empty());
        assert_eq!(actions.refresh(), Acting::On);
        assert_eq!(
            actions.ask_answer("q1", AskAnswer::Choice(1)).unwrap(),
            json!({"answered": true})
        );
        actions.ask_answer("q2", AskAnswer::Text("yes")).unwrap();
        assert_eq!(
            actions.ask_dismiss("q3").unwrap(),
            json!({"dismissed": true})
        );
        let sent: Vec<(String, Value)> = calls.lock().unwrap().iter().skip(1).cloned().collect();
        assert_eq!(
            sent,
            [
                ("ask.answer".to_owned(), json!({"id": "q1", "choice": 1})),
                ("ask.answer".to_owned(), json!({"id": "q2", "text": "yes"})),
                ("ask.dismiss".to_owned(), json!({"id": "q3"})),
            ]
        );
    }

    #[test]
    fn on_sends_and_the_off_refusal_turns_it_off_again() {
        let (actions, calls) = fake(|op| match op {
            "daemon.status" => Ok(json!({"acting": true})),
            _ => Err(ClientError::Api(ApiError::new(
                ErrorCode::Forbidden,
                "acting is off: turn Sessions on in Settings > Permissions",
            ))),
        });
        assert_eq!(actions.refresh(), Acting::On);
        assert_eq!(actions.acting(true), Acting::On);
        assert_eq!(actions.acting(false), Acting::Detached);
        let err = actions.send(&Request::reply("s1", "hi")).unwrap_err();
        assert_eq!(
            err,
            "acting is off: turn Sessions on in Settings > Permissions"
        );
        assert_eq!(actions.acting(true), Acting::Off);
        let sent: Vec<String> = calls.lock().unwrap().iter().map(|c| c.0.clone()).collect();
        assert_eq!(sent, ["daemon.status", "session.reply"]);
    }

    #[test]
    fn a_refusal_brings_the_daemons_data_to_the_caller_and_a_clearing_reply_is_asked_as_such() {
        let data = json!({"why": "not_cleared", "box": "a draft"});
        let carried = data.clone();
        let (actions, calls) = fake(move |op| match op {
            "daemon.status" => Ok(json!({"acting": true})),
            _ => Err(ClientError::Api(
                ApiError::new(ErrorCode::Failed, "box holds text").with_data(carried.clone()),
            )),
        });
        assert_eq!(actions.refresh(), Acting::On);
        let failure = actions
            .send_full(&Request::reply("s1", "hi").clearing_box())
            .unwrap_err();
        assert_eq!(failure.message, "box holds text");
        assert_eq!(failure.data, Some(data));
        assert_eq!(
            actions.send(&Request::reply("s1", "hi")).unwrap_err(),
            "box holds text"
        );
        let calls = calls.lock().unwrap();
        assert_eq!(calls[1].1["clear_box"], json!(true));
        assert_eq!(calls[2].1.get("clear_box"), None);
    }

    #[test]
    fn a_remembered_choice_never_turns_acting_on_it_only_offers_the_notice() {
        let (actions, calls) = fake(|op| match op {
            "daemon.status" => Ok(json!({"acting": false})),
            _ => Ok(json!({"acting": true})),
        });
        let kept = Noted::with(&[Area::Acting]);
        let notice = kept.notice();
        let actions = actions.with_restart(notice.clone());
        assert_eq!(actions.refresh(), Acting::Off);
        assert_eq!(actions.refresh(), Acting::Off);
        assert_eq!(
            calls.lock().unwrap().clone(),
            vec![
                ("daemon.status".to_owned(), json!({})),
                ("daemon.status".to_owned(), json!({}))
            ]
        );
        assert_eq!(notice.state().offer(), [Area::Acting]);
        assert_eq!(actions.choose(true), Ok(Acting::On));
        assert_eq!(notice.state().offer(), []);
        assert_eq!(
            calls.lock().unwrap().last().cloned(),
            Some(("settings.set_acting".to_owned(), json!({"on": true})))
        );
    }

    #[test]
    fn a_choice_is_kept_and_a_restore_is_not_a_choice() {
        let (actions, _) = fake(|_| Ok(json!({"acting": true})));
        let kept = Noted::default();
        let notice = kept.notice();
        let actions = actions.with_restart(notice.clone());
        actions.choose_as(true, true).unwrap();
        assert!(notice.flush(Duration::from_secs(10)));
        assert_eq!(kept.on(), []);
        actions.choose(true).unwrap();
        assert!(notice.flush(Duration::from_secs(10)));
        assert_eq!(kept.on(), [Area::Acting]);
        actions.choose(false).unwrap();
        assert!(notice.flush(Duration::from_secs(10)));
        assert_eq!(kept.on(), []);
    }

    #[test]
    fn a_daemon_that_went_away_detaches() {
        let (actions, _) =
            fake(|_| Err(ClientError::NotRunning(std::io::ErrorKind::NotFound.into())));
        assert_eq!(actions.refresh(), Acting::Detached);
        assert!(actions.send(&Request::stop("s1")).is_err());
    }

    #[test]
    fn a_read_needs_no_acting_and_a_refusal_changes_nothing() {
        let (actions, calls) = fake(|op| match op {
            "agy.conversation" => Ok(json!({"open": false})),
            _ => Err(ClientError::Api(ApiError::bad_request("no such session"))),
        });
        let read = Request {
            op: "agy.conversation",
            args: json!({"id": "agy:s1", "peek": true}),
        };
        assert_eq!(actions.acting(true), Acting::Off);
        assert_eq!(actions.read(&read).unwrap(), json!({"open": false}));
        assert_eq!(calls.lock().unwrap().len(), 1, "sent, acting off or not");
        let bad = Request {
            op: "agy.state",
            args: json!({"id": "x"}),
        };
        assert_eq!(actions.read(&bad).unwrap_err(), "no such session");
        assert_eq!(actions.acting(true), Acting::Off);
        let (gone, _) = fake(|_| Err(ClientError::Closed));
        assert!(gone.read(&read).is_err());
        assert!(gone.read(&read).is_err());
        assert_eq!(gone.acting(true), Acting::Detached);
        assert!(Actions::fixed(Acting::On).read(&read).is_err());
    }

    #[test]
    fn a_fixed_one_never_sends() {
        let actions = Actions::fixed(Acting::On);
        assert_eq!(actions.acting(false), Acting::On);
        assert!(actions.send(&Request::stop("s1")).is_err());
        assert_eq!(actions.refresh(), Acting::On);
        let detached = Actions::for_run(None);
        assert_eq!(detached.acting(true), Acting::Detached);
        let fixture = DataRoot::for_render(None);
        assert_eq!(
            Actions::for_run(Some(&fixture)).acting(true),
            Acting::Detached
        );
    }
}

#[cfg(test)]
#[path = "actions_busy_tests.rs"]
mod busy_tests;

#[cfg(test)]
#[path = "actions_restarting_tests.rs"]
mod restarting_tests;
