use crate::acting::ACTING_OFF;
use crate::acting_ops::{ActingOps, Room};
use crate::bridge_cluster::PhoneCluster;
use crate::bridge_failures::{failure, send_failure};
use crate::catalog_ops::CatalogService;
use crate::cluster_callers::bridge_caller;
use crate::every_session::EverySession;
use crate::inbox_ops::InboxOps;
use crate::op_group::OpGroup;
use crate::prompts::{Kind, Prompt};
use notchling_bridge::agents;
use notchling_bridge::inbox::InboxOutcome;
use notchling_bridge::live::{Acting, ForeignLive, Sources};
use notchling_bridge::relay::Relay;
use notchling_cluster::Qualified;
use notchling_engine::bridge::foreign::{self, ForeignRow};
use notchling_engine::bridge::model::{
    ClusterMachine, Command, CommandsListResponseData, Control, ModelChoice, PendingPrompt,
    PromptKind, PromptQuestion, PromptResponse, Session, TakeoverOutcome,
};
use notchling_engine::bridge::BridgeFailure;
use notchling_engine::catalog::{Tier as ModelTier, Tool};
use notchling_engine::inbox::{ActionId, Item};
use notchling_engine::sessions::{Agent, AgentTarget};
use notchling_local_api::{ops, topics, ErrorCode};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const PHONE_ANSWERED_BY: &str = "phone";

pub const APPROVAL_WAIT: Duration = Duration::from_secs(120);

pub struct Approvals {
    room: Arc<dyn Room>,
    waiting: Mutex<HashMap<String, SyncSender<bool>>>,
    next: Mutex<u64>,
    wait: Duration,
}

impl Approvals {
    pub fn new(room: Arc<dyn Room>, wait: Duration) -> Approvals {
        Approvals {
            room,
            waiting: Mutex::new(HashMap::new()),
            next: Mutex::new(0),
            wait,
        }
    }

    pub fn request(&self, name: &str, platform: &str, address: &str) -> bool {
        if !self.room.can_follow(topics::BRIDGE) {
            return false;
        }
        let id = {
            let mut next = lock(&self.next);
            *next += 1;
            format!("pair-{}", *next)
        };
        let (tx, rx) = sync_channel(1);
        lock(&self.waiting).insert(id.clone(), tx);
        self.room.publish(
            topics::BRIDGE,
            topics::BRIDGE_PAIR_REQUEST,
            &json!({"request": id, "name": name, "platform": platform, "address": address}),
        );
        let allowed = rx.recv_timeout(self.wait).unwrap_or(false);
        lock(&self.waiting).remove(&id);
        allowed
    }

    pub fn answer(&self, id: &str, allow: bool) -> bool {
        match lock(&self.waiting).remove(id) {
            Some(tx) => tx.try_send(allow).is_ok(),
            None => false,
        }
    }

    pub fn refuse_all(&self) {
        for (_, tx) in lock(&self.waiting).drain() {
            let _ = tx.try_send(false);
        }
    }
}

pub struct DaemonSources {
    pub sessions: Arc<Mutex<Value>>,
    pub acting: Arc<ActingOps>,
    pub approvals: Arc<Approvals>,
    pub inbox: Arc<InboxOps>,
    pub work: Arc<crate::bridge_work::WorkBridge>,
    pub every: Arc<EverySession>,
    pub cluster: Arc<PhoneCluster>,
    pub projects_dir: PathBuf,
    pub gate: crate::checks_gate_run::GateBoard,
    pub session_asks: Arc<OnceLock<Arc<crate::session_asks::SessionAsks>>>,
}

fn agents_of(list: &Value) -> Vec<Agent> {
    serde_json::from_value(list.clone()).unwrap_or_default()
}

impl Sources for DaemonSources {
    fn claude_sessions(&self) -> Vec<Session> {
        let mut rows = agents_of(&lock(&self.sessions));
        rows.extend(self.cluster.agents());
        let mut sessions = agents::sessions(&rows);
        let mut prompts: Vec<PendingPrompt> =
            self.acting.prompts().list().iter().map(pending).collect();
        prompts.extend(self.cluster.prompts());
        prompts.sort_by(|a, b| a.created_ms.total_cmp(&b.created_ms));
        for prompt in prompts {
            if let Some(session) = sessions
                .iter_mut()
                .find(|s| s.id == prompt.session_id && s.pending.is_none())
            {
                session.pending = Some(prompt);
            }
        }
        let badges = self.work.bot_badges();
        for session in sessions.iter_mut().filter(|s| s.node.is_none()) {
            if let Some((_, badge)) = badges
                .iter()
                .find(|(root, _)| std::path::Path::new(&session.cwd).starts_with(root))
            {
                session.bot = serde_json::from_value(badge.clone()).ok();
            }
        }
        let board = lock(&self.gate);
        for session in &mut sessions {
            session.gate = board.get(&session.id).cloned();
        }
        drop(board);
        sessions
    }

    fn foreign_rows(&self) -> Vec<ForeignRow> {
        self.every.rows_now(self.now_ms() as i64)
    }

    fn removed_row(&self, id: &str) -> Option<ForeignRow> {
        self.every.removed_row(id)
    }

    fn foreign_live(&self, rows: &[ForeignRow]) -> ForeignLive {
        let mut live = self.every.live(rows, self.now_ms() as i64);
        for row in rows {
            if let Some(waiting) = self.acting.agent_waiting(&row.id) {
                live.permissions.insert(row.id.clone(), waiting);
            }
            if self.acting.agent_compacting(&row.id) {
                live.compacting.insert(row.id.clone());
            }
        }
        if !rows.is_empty() {
            live.waiting = waiting_messages(&outbox_list(&self.acting));
        }
        live
    }

    fn commands(&self, session: &Session) -> Vec<Command> {
        self.command_list(session).commands
    }

    fn command_list(&self, session: &Session) -> CommandsListResponseData {
        let Some(asks) = self.session_asks.get() else {
            return CommandsListResponseData {
                commands: Vec::new(),
                reason: Some("not_loaded".to_string()),
                complete: None,
            };
        };
        commands_from_asks(asks, &session.id)
    }

    fn projects_dir(&self) -> Option<PathBuf> {
        Some(self.projects_dir.clone())
    }

    fn models(&self) -> Vec<ModelChoice> {
        self.acting
            .catalog()
            .models(Tool::Claude)
            .into_iter()
            .filter(|m| m.tier == ModelTier::Current)
            .map(|m| ModelChoice {
                id: m.id,
                name: m.name,
            })
            .collect()
    }

    fn model_allowed(&self, id: &str) -> bool {
        self.acting.catalog().is_allowed(Tool::Claude, id)
    }

    fn context_window(&self, model: &str) -> Option<u64> {
        self.acting.catalog().context_window(Tool::Claude, model)
    }

    fn request_approval(&self, device_name: &str, platform: &str, address: &str) -> bool {
        self.approvals.request(device_name, platform, address)
    }

    fn inbox_items(&self) -> Vec<Item> {
        self.inbox.phone_items()
    }

    fn inbox_answer(&self, item_id: &str, action: ActionId) -> Result<InboxOutcome, BridgeFailure> {
        self.inbox
            .decide_for_phone(item_id, action, PHONE_ANSWERED_BY)
            .map_err(|e| match e.code {
                ErrorCode::Failed if e.message == crate::inbox_ops::NO_SUCH_ITEM => {
                    BridgeFailure::not_found("No such item in the inbox.")
                }
                ErrorCode::Internal => BridgeFailure::internal(e.message),
                _ => BridgeFailure::invalid(e.message),
            })
    }

    fn work(&self, op: &str, args: Value) -> Result<Value, BridgeFailure> {
        self.work.call(op, args)
    }

    fn relay(&self) -> Option<Arc<dyn Relay>> {
        self.cluster.relay()
    }

    fn cluster_machines(&self) -> Vec<ClusterMachine> {
        let Ok(status) = self.cluster.call(ops::CLUSTER_STATUS, &json!({})) else {
            return Vec::new();
        };
        let own_set = self.cluster.relay().and_then(|relay| relay.stale_ms());
        crate::bridge_machines::machines(&status, own_set, self.now_ms() as i64)
    }

    fn cluster_promote(&self, node: &str, confirmed: bool) -> Result<Value, BridgeFailure> {
        if !self.cluster.attached() {
            return Err(BridgeFailure::invalid("This Mac isn't in a cluster."));
        }
        let mut args = json!({"node": node});
        if confirmed {
            args["confirmed"] = json!(true);
        }
        self.cluster
            .call(ops::CLUSTER_PROMOTE, &args)
            .map_err(failure)
    }

    fn follow_remote(&self, session: &Session) {
        self.cluster.follow(&session.id, self.now_ms() as u64);
    }

    fn now_ms(&self) -> f64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as f64)
            .unwrap_or(0.0)
    }
}

pub fn pending(prompt: &Prompt) -> PendingPrompt {
    let kind = match (prompt.kind, &prompt.question) {
        (Kind::Question, Some(question)) => PromptKind::Question(
            question
                .items
                .iter()
                .map(|i| PromptQuestion {
                    header: i.header.clone(),
                    question: i.question.clone(),
                    options: i.options.clone(),
                    multi_select: i.multi_select,
                })
                .collect(),
        ),
        _ => PromptKind::Permission,
    };
    PendingPrompt {
        id: prompt.id.clone(),
        session_id: prompt.session_id.clone(),
        kind,
        tool_name: prompt
            .event
            .get("tool_name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        summary: prompt.summary(),
        created_ms: prompt.created_ms as f64,
    }
}

pub struct DaemonActing {
    pub ops: Arc<ActingOps>,
    pub sessions: Arc<Mutex<Value>>,
    pub cluster: Arc<PhoneCluster>,
}

fn outbox_list(acting: &ActingOps) -> Value {
    acting
        .outbox()
        .and_then(|outbox| {
            outbox
                .call(&bridge_caller(), ops::OUTBOX_LIST, &json!({}))
                .ok()
        })
        .unwrap_or_default()
}

fn waiting_messages(listed: &Value) -> HashMap<String, Vec<foreign::Waiting>> {
    let mut by_session: HashMap<String, Vec<foreign::Waiting>> = HashMap::new();
    for row in listed.as_array().into_iter().flatten() {
        let held = matches!(
            row["state"].as_str(),
            Some("queued" | "waiting" | "in_queue")
        );
        let (Some(session), Some(id), Some(text)) = (
            row["session"].as_str(),
            row["id"].as_str(),
            row["text"].as_str(),
        ) else {
            continue;
        };
        if held {
            by_session
                .entry(session.to_string())
                .or_default()
                .push(foreign::Waiting {
                    id: id.to_string(),
                    text: text.to_string(),
                    queued_ms: row["queuedMs"].as_f64().unwrap_or_default(),
                });
        }
    }
    by_session
}

impl DaemonActing {
    fn call(&self, op: &str, args: Value) -> Result<Value, BridgeFailure> {
        self.ops.call(&bridge_caller(), op, &args).map_err(failure)
    }

    fn forward(&self, node: &str, op: &str, args: Value) -> Result<(), BridgeFailure> {
        if !self.ops.is_on() {
            return Err(BridgeFailure::invalid(ACTING_OFF));
        }
        if !self.cluster.attached() {
            return Err(BridgeFailure::not_reachable(format!(
                "{node} is not reachable from the phone yet."
            )));
        }
        self.cluster.call(op, &args).map(|_| ()).map_err(failure)
    }

    fn remote_row(&self, session: &Session) -> Result<Option<(String, String)>, BridgeFailure> {
        let Some(node) = &session.node else {
            return Ok(None);
        };
        match &session.control {
            Control::Job(id) => Ok(Some((node.name.clone(), id.clone()))),
            _ => Err(BridgeFailure::view_only("This session is view only.")),
        }
    }

    fn row_of(&self, session: &Session) -> Result<String, BridgeFailure> {
        let Control::Job(job) = &session.control else {
            return Err(BridgeFailure::view_only("This session is view only."));
        };
        if foreign::parse(job).is_some() {
            return Ok(job.clone());
        }
        agents_of(&lock(&self.sessions))
            .into_iter()
            .find(|a| matches!(&a.target, AgentTarget::Job(j) if j == job))
            .map(|a| a.id)
            .ok_or_else(|| BridgeFailure::not_found("Session not found."))
    }
}

impl Acting for DaemonActing {
    fn is_on(&self) -> bool {
        self.ops.is_on()
    }

    fn send_message(&self, text: &str, session: &Session) -> Result<(), BridgeFailure> {
        if let Some((node, id)) = self.remote_row(session)? {
            return self.forward(&node, ops::SESSION_REPLY, json!({"id": id, "text": text}));
        }
        let id = self.row_of(session)?;
        let outbox = self
            .ops
            .outbox()
            .ok_or_else(|| BridgeFailure::internal("Couldn't save the message."))?;
        outbox
            .call(
                &bridge_caller(),
                ops::SESSION_SEND,
                &json!({"id": id, "text": text, "via": "phone"}),
            )
            .map(|_| ())
            .map_err(send_failure)
    }

    fn send_now(&self, session: &Session) -> Result<(), BridgeFailure> {
        if let Some((node, id)) = self.remote_row(session)? {
            return self.forward(&node, ops::SESSION_INTERRUPT, json!({"id": id}));
        }
        let id = self.row_of(session)?;
        self.call(ops::SESSION_INTERRUPT, json!({"id": id}))
            .map(|_| ())
    }

    fn run_command(&self, command: &str, session: &Session) -> Result<(), BridgeFailure> {
        if let Some((node, id)) = self.remote_row(session)? {
            return self.forward(
                &node,
                ops::SESSION_COMMAND,
                json!({"id": id, "command": command}),
            );
        }
        let id = self.row_of(session)?;
        self.call(ops::SESSION_COMMAND, json!({"id": id, "command": command}))
            .map(|_| ())
    }

    fn respond(
        &self,
        prompt: &PendingPrompt,
        response: &PromptResponse,
    ) -> Result<(), BridgeFailure> {
        let (op, args) = match (response, &prompt.kind) {
            (PromptResponse::Allow, _) => (
                ops::SESSION_PERMISSION,
                json!({"id": prompt.id, "decision": "allow"}),
            ),
            (PromptResponse::Deny, _) => (
                ops::SESSION_PERMISSION,
                json!({"id": prompt.id, "decision": "deny"}),
            ),
            (PromptResponse::Answers(answers), PromptKind::Question(items)) => (
                ops::SESSION_ANSWER,
                json!({"id": prompt.id, "answers": answer_json(answers, items)}),
            ),
            (PromptResponse::Answers(_), PromptKind::Permission) => {
                return Err(BridgeFailure::invalid(
                    "This is a permission request, not a question.",
                ))
            }
        };
        if Qualified::parse(&prompt.id).is_some() {
            return self.forward("That node", op, args);
        }
        self.call(op, args).map(|_| ())
    }

    fn new_session(&self, cwd: &Path, model: Option<&str>) -> Result<(), BridgeFailure> {
        let mut args = json!({"folder": cwd.to_string_lossy()});
        if let Some(full) = model.and_then(|short| model_id(short, self.ops.catalog())) {
            args["flags"] = json!(["--model", full]);
        }
        self.call(ops::SESSION_NEW, args).map(|_| ())
    }

    fn new_session_with_model(&self, cwd: &Path, model_id: &str) -> Result<(), BridgeFailure> {
        let args = json!({"folder": cwd.to_string_lossy(), "flags": ["--model", model_id]});
        self.call(ops::SESSION_NEW, args).map(|_| ())
    }

    fn take_over(&self, _: &Session, _: bool) -> Result<TakeoverOutcome, BridgeFailure> {
        Err(BridgeFailure::invalid(
            "The Mac can't take over a session from the phone yet.",
        ))
    }
}

pub(crate) fn model_id(short: &str, catalog: &CatalogService) -> Option<String> {
    catalog.newest_of(short)
}

pub(crate) fn answer_json(answers: &[String], items: &[PromptQuestion]) -> Value {
    Value::Array(
        answers
            .iter()
            .zip(items)
            .map(
                |(answer, item)| match item.options.iter().position(|o| o == answer) {
                    Some(i) => json!([i + 1]),
                    None => json!(answer),
                },
            )
            .collect(),
    )
}

pub(crate) fn commands_from_asks(
    asks: &crate::session_asks::SessionAsks,
    id: &str,
) -> CommandsListResponseData {
    match asks.commands_for_phone(id) {
        Ok((rows, complete)) => CommandsListResponseData {
            commands: rows.iter().filter_map(command_of_json).collect(),
            reason: None,
            complete: Some(complete),
        },
        Err(err) => CommandsListResponseData {
            commands: Vec::new(),
            reason: err
                .data
                .as_ref()
                .and_then(|d| d.get("reason"))
                .and_then(Value::as_str)
                .map(String::from)
                .or_else(|| Some("not_loaded".to_string())),
            complete: None,
        },
    }
}

fn command_of_json(row: &Value) -> Option<Command> {
    let text = |key: &str| row.get(key).and_then(Value::as_str).map(String::from);
    Some(Command {
        name: text("name")?,
        description: text("description").unwrap_or_default(),
        argument_hint: text("argumentHint"),
        route: text("route"),
        route_with_value: text("routeWithValue"),
        source: text("source"),
        available: row.get("available").and_then(Value::as_bool),
    })
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
#[path = "backend_tests.rs"]
mod tests;
