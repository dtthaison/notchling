use super::backend::BridgeBackend;
use super::connection::{lock, Connection};
use super::extras::{wire_image, Extras};
use super::foreign::{self, AcpPermission, ForeignRow, Tool};
use super::inbox::InboxOutcome;
use super::model::*;
use super::relay::Relay;
use super::wire::BridgeFailure;
use notchling_engine::inbox::{ActionId, Item};
use notchling_engine::tools::folder::FolderCache;
use notchling_engine::transcript::{
    agent, chat, codex, conversation, model::Conversation, snapshot,
};
use notchling_protocol::generated as wire;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

static FOLDERS: OnceLock<FolderCache> = OnceLock::new();

const ENRICH_WITHIN_MS: f64 = 6.0 * 3_600_000.0;

#[derive(Debug, Clone, Default)]
pub struct ForeignLive {
    pub codex_running: HashSet<String>,
    pub agy_working: HashSet<String>,
    pub permissions: HashMap<String, AcpPermission>,
    pub conversations: HashMap<String, Conversation>,
    pub waiting: HashMap<String, Vec<foreign::Waiting>>,
    pub compacting: HashSet<String>,
}

pub(super) struct ForeignChat {
    pub row: ForeignRow,
    pub conversation: Conversation,
    pub running: bool,
    pub waiting: Vec<foreign::Waiting>,
}

pub trait Sources: Send + Sync {
    fn claude_sessions(&self) -> Vec<Session>;
    fn takeover_state(&self, _session: &Session) -> Option<TakeoverState> {
        None
    }
    fn limits(&self) -> Vec<Limit> {
        Vec::new()
    }
    fn foreign_rows(&self) -> Vec<ForeignRow> {
        Vec::new()
    }
    fn removed_row(&self, _id: &str) -> Option<ForeignRow> {
        None
    }
    fn closed_rows(&self) -> HashMap<String, f64> {
        HashMap::new()
    }
    fn foreign_live(&self, _rows: &[ForeignRow]) -> ForeignLive {
        ForeignLive::default()
    }
    fn commands(&self, _session: &Session) -> Vec<Command> {
        Vec::new()
    }
    fn command_list(&self, session: &Session) -> wire::CommandsListResponseData {
        wire::CommandsListResponseData {
            commands: self.commands(session),
            reason: None,
            complete: None,
        }
    }
    fn models(&self) -> Vec<ModelChoice> {
        Vec::new()
    }
    fn model_allowed(&self, _id: &str) -> bool {
        false
    }
    fn context_window(&self, _model: &str) -> Option<u64> {
        None
    }
    fn projects_dir(&self) -> Option<PathBuf> {
        None
    }
    fn request_approval(&self, _device_name: &str, _platform: &str, _address: &str) -> bool {
        false
    }
    fn relay(&self) -> Option<Arc<dyn Relay>> {
        None
    }
    fn cluster_machines(&self) -> Vec<wire::ClusterMachine> {
        Vec::new()
    }
    fn cluster_promote(
        &self,
        _node: &str,
        _confirmed: bool,
    ) -> Result<serde_json::Value, BridgeFailure> {
        Err(BridgeFailure::invalid("This Mac isn't in a cluster."))
    }
    fn inbox_items(&self) -> Vec<Item> {
        Vec::new()
    }
    fn inbox_answer(
        &self,
        _item_id: &str,
        _action: ActionId,
    ) -> Result<InboxOutcome, BridgeFailure> {
        Err(BridgeFailure::not_found("No such inbox item."))
    }
    fn work(
        &self,
        _op: &str,
        _args: serde_json::Value,
    ) -> Result<serde_json::Value, BridgeFailure> {
        Err(BridgeFailure::invalid("This Mac has no bots."))
    }
    fn follow_remote(&self, _session: &Session) {}
    fn now_ms(&self) -> f64;
}

pub trait Acting: Send + Sync {
    fn is_on(&self) -> bool {
        true
    }
    fn send_message(&self, text: &str, session: &Session) -> Result<(), BridgeFailure>;
    fn send_now(&self, session: &Session) -> Result<(), BridgeFailure>;
    fn run_command(&self, _command: &str, _session: &Session) -> Result<(), BridgeFailure> {
        Err(BridgeFailure::invalid(
            "This backend can't run slash commands.",
        ))
    }
    fn respond(
        &self,
        prompt: &PendingPrompt,
        response: &PromptResponse,
    ) -> Result<(), BridgeFailure>;
    fn new_session(&self, cwd: &Path, model: Option<&str>) -> Result<(), BridgeFailure>;
    fn new_session_with_model(&self, _cwd: &Path, _model_id: &str) -> Result<(), BridgeFailure> {
        Err(BridgeFailure::invalid(
            "This backend can't pick a model by id.",
        ))
    }
    fn take_over(
        &self,
        session: &Session,
        stop_original: bool,
    ) -> Result<TakeoverOutcome, BridgeFailure>;
}

pub const ACTING_OFF: &str =
    "The Mac isn't allowed to control sessions yet. Turn Sessions on in Settings > Permissions on the Mac.";

pub struct ActingOff;

fn off<T>() -> Result<T, BridgeFailure> {
    Err(BridgeFailure::invalid(ACTING_OFF))
}

impl Acting for ActingOff {
    fn is_on(&self) -> bool {
        false
    }
    fn send_message(&self, _: &str, _: &Session) -> Result<(), BridgeFailure> {
        off()
    }
    fn send_now(&self, _: &Session) -> Result<(), BridgeFailure> {
        off()
    }
    fn run_command(&self, _: &str, _: &Session) -> Result<(), BridgeFailure> {
        off()
    }
    fn respond(&self, _: &PendingPrompt, _: &PromptResponse) -> Result<(), BridgeFailure> {
        off()
    }
    fn new_session(&self, _: &Path, _: Option<&str>) -> Result<(), BridgeFailure> {
        off()
    }
    fn new_session_with_model(&self, _: &Path, _: &str) -> Result<(), BridgeFailure> {
        off()
    }
    fn take_over(&self, _: &Session, _: bool) -> Result<TakeoverOutcome, BridgeFailure> {
        off()
    }
}

pub struct LiveBackend<S: Sources, A: Acting> {
    pub sources: S,
    pub acting: A,
    prompt_seen: Mutex<HashMap<String, f64>>,
    pub(super) extras: Extras,
}

impl<S: Sources, A: Acting> LiveBackend<S, A> {
    pub fn new(sources: S, acting: A) -> LiveBackend<S, A> {
        LiveBackend {
            sources,
            acting,
            prompt_seen: Mutex::new(HashMap::new()),
            extras: Extras::real(notchling_platform::paths::home().unwrap_or_default()),
        }
    }

    pub fn with_extras(mut self, extras: Extras) -> LiveBackend<S, A> {
        self.extras = extras;
        self
    }

    fn first_seen(&self, row_id: &str, rpc_id: &str, now_ms: f64) -> f64 {
        let mut seen = lock(&self.prompt_seen);
        if seen.len() > 50 {
            seen.retain(|_, at| now_ms - *at < 3_600_000.0);
        }
        *seen.entry(format!("{row_id}:{rpc_id}")).or_insert(now_ms)
    }

    fn foreign_sessions(&self, now_ms: f64) -> Vec<Session> {
        let rows = foreign::visible(
            &self.sources.foreign_rows(),
            &self.sources.closed_rows(),
            now_ms,
            foreign::MAX_AGE_MS,
            foreign::PER_TOOL,
        );
        if rows.is_empty() {
            return Vec::new();
        }
        let live = self.sources.foreign_live(&rows);
        rows.iter()
            .filter_map(|row| {
                let (tool, id) = foreign::parse(&row.id)?;
                let pending = live.permissions.get(&row.id).map(|p| {
                    foreign::prompt(p, &row.id, self.first_seen(&row.id, &p.rpc_id, now_ms))
                });
                let working = match tool {
                    Tool::Codex => live.codex_running.contains(&id) || row.working,
                    Tool::Agy => live.agy_working.contains(&id),
                    Tool::Notchling => row.working,
                };
                let mut session = foreign::session(row, working, pending)?;
                session.compacting = live.compacting.contains(&row.id);
                match (tool, &row.transcript_path) {
                    (Tool::Codex, Some(path)) if now_ms - row.since_ms < ENRICH_WITHIN_MS => {
                        foreign::enrich(&mut session, &codex::latest(path));
                    }
                    (Tool::Notchling, Some(path)) if now_ms - row.since_ms < ENRICH_WITHIN_MS => {
                        foreign::enrich(&mut session, &agent::latest(path));
                    }
                    _ => {
                        if let Some(conversation) = live.conversations.get(&row.id) {
                            foreign::enrich(&mut session, conversation);
                        }
                    }
                }
                Some(session)
            })
            .collect()
    }

    pub(super) fn foreign_chat(&self, row_id: &str) -> Result<ForeignChat, BridgeFailure> {
        let row = self
            .sources
            .foreign_rows()
            .into_iter()
            .find(|r| r.id == row_id)
            .ok_or_else(|| BridgeFailure::not_found("No such session."))?;
        let (tool, id) =
            foreign::parse(row_id).ok_or_else(|| BridgeFailure::not_found("No such session."))?;
        let mut live = self.sources.foreign_live(std::slice::from_ref(&row));
        let (conversation, running) = match tool {
            Tool::Codex => {
                let path = row
                    .transcript_path
                    .as_deref()
                    .ok_or_else(|| BridgeFailure::not_found("Transcript not found yet."))?;
                (codex::read(path), live.codex_running.contains(&id))
            }
            Tool::Agy => (
                live.conversations.remove(row_id).unwrap_or_default(),
                live.agy_working.contains(&id),
            ),
            Tool::Notchling => {
                let path = row
                    .transcript_path
                    .as_deref()
                    .ok_or_else(|| BridgeFailure::not_found("Transcript not found yet."))?;
                (agent::read(path), row.working)
            }
        };
        Ok(ForeignChat {
            conversation,
            running,
            waiting: live.waiting.remove(row_id).unwrap_or_default(),
            row,
        })
    }

    fn foreign_messages(&self, row_id: &str) -> Result<Vec<ChatMessage>, BridgeFailure> {
        let chat = self.foreign_chat(row_id)?;
        let mut messages =
            foreign::messages(&chat.conversation, row_id, chat.row.since_ms, chat.running);
        foreign::append_waiting(&mut messages, row_id, &chat.waiting);
        Ok(messages)
    }

    pub(super) fn find(&self, id: &str) -> Result<Session, BridgeFailure> {
        self.sessions()
            .into_iter()
            .find(|s| s.id == id)
            .ok_or_else(|| BridgeFailure::not_found("No such session."))
    }
}

impl<S: Sources, A: Acting> BridgeBackend for LiveBackend<S, A> {
    fn removed_session(&self, id: &str) -> Option<Session> {
        foreign::session(&self.sources.removed_row(id)?, false, None)
    }

    fn sessions(&self) -> Vec<Session> {
        let now = self.sources.now_ms();
        let limits = self.sources.limits();
        let mut list: Vec<Session> = self
            .sources
            .claude_sessions()
            .into_iter()
            .map(|mut session| {
                if session.control == Control::ViewOnly {
                    session.takeover = self.sources.takeover_state(&session);
                }
                enrich(&mut session, &limits, now, &|model| {
                    self.sources.context_window(model)
                });
                session
            })
            .collect();
        list.extend(self.foreign_sessions(now));
        for session in &mut list {
            session.folder_gone = session.node.is_none()
                && FOLDERS
                    .get_or_init(FolderCache::default)
                    .is_gone(&session.cwd);
        }
        list
    }

    fn chat_messages(
        &self,
        session_id: &str,
        subagent_id: Option<&str>,
    ) -> Result<Vec<ChatMessage>, BridgeFailure> {
        if foreign::parse(session_id).is_some() {
            return self.foreign_messages(session_id);
        }
        let session = self.find(session_id)?;
        if session.node.is_some() {
            self.sources.follow_remote(&session);
        }
        let path = match subagent_id {
            Some(sub) => session
                .subagents
                .iter()
                .find(|s| s.info.id == sub)
                .and_then(|s| s.transcript_path.clone()),
            None => session.transcript_path.clone(),
        };
        let path = path.ok_or_else(|| BridgeFailure::not_found("Transcript not found yet."))?;
        let read = chat::read_in(
            &path,
            subagent_id.is_none(),
            chat::DEFAULT_LIMIT,
            &self.extras.home,
        );
        Ok(read.messages.iter().map(chat_message).collect())
    }

    fn commands(&self, session_id: &str) -> Vec<Command> {
        match self.find(session_id) {
            Ok(session) => self.sources.commands(&session),
            Err(_) => Vec::new(),
        }
    }

    fn command_list(&self, session_id: &str) -> wire::CommandsListResponseData {
        match self.find(session_id) {
            Ok(session) => self.sources.command_list(&session),
            Err(_) => wire::CommandsListResponseData {
                commands: Vec::new(),
                reason: None,
                complete: None,
            },
        }
    }

    fn chat_image(
        &self,
        session_id: &str,
        image_id: &str,
        max_width: i64,
    ) -> Result<Vec<u8>, BridgeFailure> {
        self.picture(session_id, image_id, max_width)
    }

    fn viz(&self, session_id: &str, include_entity: bool) -> Result<BridgeViz, BridgeFailure> {
        self.viz_bundle(session_id, include_entity)
    }

    fn web_snapshot(&self, url: &str, width: i64) -> Result<Vec<u8>, BridgeFailure> {
        self.extras.snapshots.snapshot(url, width)
    }

    fn send_message(&self, text: &str, session: &Session) -> Result<(), BridgeFailure> {
        self.acting.send_message(text, session)
    }

    fn acting_on(&self) -> bool {
        self.acting.is_on()
    }

    fn send_now(&self, session: &Session) -> Result<(), BridgeFailure> {
        self.acting.send_now(session)
    }

    fn run_command(&self, command: &str, session: &Session) -> Result<(), BridgeFailure> {
        self.acting.run_command(command, session)
    }

    fn pending_prompt(&self, request_id: &str) -> Option<PendingPrompt> {
        if let Some((row_id, rpc_id)) = foreign::parse_prompt(request_id) {
            let row = self
                .sources
                .foreign_rows()
                .into_iter()
                .find(|r| r.id == row_id)?;
            let live = self.sources.foreign_live(std::slice::from_ref(&row));
            let permission = live
                .permissions
                .get(&row_id)
                .filter(|p| p.rpc_id == rpc_id)?;
            let created = self.first_seen(&row_id, &rpc_id, self.sources.now_ms());
            return Some(foreign::prompt(permission, &row_id, created));
        }
        self.sources
            .claude_sessions()
            .into_iter()
            .find_map(|s| s.pending.filter(|p| p.id == request_id))
    }

    fn respond(
        &self,
        prompt: &PendingPrompt,
        response: &PromptResponse,
    ) -> Result<(), BridgeFailure> {
        self.acting.respond(prompt, response)
    }

    fn new_session(&self, cwd: &Path, model: Option<&str>) -> Result<(), BridgeFailure> {
        self.acting.new_session(cwd, model)
    }

    fn models(&self) -> Vec<ModelChoice> {
        self.sources.models()
    }

    fn model_allowed(&self, id: &str) -> bool {
        self.sources.model_allowed(id)
    }

    fn new_session_with_model(&self, cwd: &Path, model_id: &str) -> Result<(), BridgeFailure> {
        self.acting.new_session_with_model(cwd, model_id)
    }

    fn take_over(
        &self,
        session: &Session,
        stop_original: bool,
    ) -> Result<TakeoverOutcome, BridgeFailure> {
        self.acting.take_over(session, stop_original)
    }

    fn recent_projects(&self) -> Vec<String> {
        let sessions = self.sessions();
        let projects = self.sources.projects_dir();
        recent_projects(&sessions, projects.as_deref(), 30, &|p| {
            Path::new(p).is_dir()
        })
    }

    fn request_approval(&self, device_name: &str, platform: &str, address: &str) -> bool {
        self.sources
            .request_approval(device_name, platform, address)
    }

    fn start_phone(
        &self,
        connection: &Arc<Connection>,
        options: &PhoneOptions,
    ) -> Result<(), BridgeFailure> {
        self.extras.streamer.start(connection, options)
    }

    fn stop_phone(&self, connection: &Arc<Connection>) {
        self.extras.streamer.stop(connection);
    }

    fn relay(&self) -> Option<Arc<dyn Relay>> {
        self.sources.relay()
    }

    fn cluster_machines(&self) -> Vec<wire::ClusterMachine> {
        self.sources.cluster_machines()
    }

    fn cluster_promote(
        &self,
        node: &str,
        confirmed: bool,
    ) -> Result<serde_json::Value, BridgeFailure> {
        self.sources.cluster_promote(node, confirmed)
    }

    fn inbox_items(&self) -> Vec<Item> {
        self.sources.inbox_items()
    }

    fn inbox_answer(&self, item_id: &str, action: ActionId) -> Result<InboxOutcome, BridgeFailure> {
        self.sources.inbox_answer(item_id, action)
    }

    fn work(&self, op: &str, args: serde_json::Value) -> Result<serde_json::Value, BridgeFailure> {
        self.sources.work(op, args)
    }
}

pub fn enrich(
    session: &mut Session,
    limits: &[Limit],
    now_ms: f64,
    window: &dyn Fn(&str) -> Option<u64>,
) {
    if session.tool != "claude" || session.state == SessionState::Exited {
        return;
    }
    let Some(path) = session.transcript_path.clone() else {
        return;
    };
    if now_ms - session.last_activity_ms() >= ENRICH_WITHIN_MS {
        return;
    }
    if session.state == SessionState::Running {
        session.activity = snapshot::read(&path).activity;
    }
    let read = conversation::read(&path);
    let reply = read.items.iter().rev().find_map(|item| match &item.kind {
        notchling_engine::transcript::model::ItemKind::Assistant { text } => {
            Some((item.id.clone(), text.clone()))
        }
        _ => None,
    });
    if let Some((id, text)) = reply {
        session.last_message = Some(LastMessage {
            id,
            text: text.trim().chars().take(240).collect(),
        });
    }
    let facts = &read.facts;
    if facts.context_tokens == 0 && limits.is_empty() {
        return;
    }
    session.facts = Some(Facts {
        context_tokens: (facts.context_tokens > 0).then_some(facts.context_tokens as i64),
        context_window: facts
            .model
            .as_deref()
            .and_then(window)
            .and_then(|w| i64::try_from(w).ok()),
        model: facts.model.clone(),
        effort: facts.effort.clone(),
        limits: limits.to_vec(),
    });
}

pub fn chat_message(message: &chat::ChatMessage) -> ChatMessage {
    let steps: Vec<wire::ToolStep> = message
        .steps
        .iter()
        .map(|s| wire::ToolStep {
            name: s.name.clone(),
            summary: s.summary.clone(),
            output: s.output.clone(),
            path: s.path.clone(),
            diff: (!s.diff.is_empty()).then(|| s.diff.iter().map(|d| d.wire()).collect()),
        })
        .collect();
    ChatMessage {
        id: foreign::stable_uuid(&message.id),
        role: match message.role {
            chat::ChatRole::User => wire::ChatRole::User,
            chat::ChatRole::Assistant => wire::ChatRole::Assistant,
            chat::ChatRole::Tools => wire::ChatRole::Tools,
        },
        text: message.text.clone(),
        time: message.timestamp * 1000.0,
        tool_summary: message.tool_summary.clone(),
        queued: message.queued,
        images: message.images.iter().map(wire_image).collect(),
        kind: match message.kind {
            chat::ChatKind::Text => None,
            chat::ChatKind::Shell => Some(wire::ChatKind::Shell),
            chat::ChatKind::Compaction => Some(wire::ChatKind::Compaction),
        },
        steps: (!steps.is_empty()).then_some(steps),
        output: message.output.clone(),
        pastes: (!message.pastes.is_empty()).then(|| message.pastes.clone()),
        media: None,
    }
}

pub fn recent_projects(
    sessions: &[Session],
    projects_dir: Option<&Path>,
    limit: usize,
    exists: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut result: Vec<String> = Vec::new();
    let mut add = |path: String, result: &mut Vec<String>| {
        if !path.is_empty() && path != "/" && !seen.contains(&path) && exists(&path) {
            seen.insert(path.clone());
            result.push(path);
        }
    };
    let mut ordered: Vec<&Session> = sessions.iter().collect();
    ordered.sort_by(|a, b| b.last_activity_ms().total_cmp(&a.last_activity_ms()));
    for session in ordered.into_iter().filter(|s| s.node.is_none()) {
        add(session.cwd.clone(), &mut result);
    }
    let mut entries: Vec<(String, std::time::SystemTime)> = projects_dir
        .and_then(|dir| std::fs::read_dir(dir).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            Some((
                e.file_name().to_str()?.to_string(),
                e.metadata().ok()?.modified().ok()?,
            ))
        })
        .collect();
    entries.sort_by_key(|e| std::cmp::Reverse(e.1));
    for (name, _) in entries {
        if result.len() >= limit {
            break;
        }
        if let Some(path) = decode_project_dir(&name, exists) {
            add(path, &mut result);
        }
    }
    result.truncate(limit);
    result
}

pub fn decode_project_dir(name: &str, exists: &dyn Fn(&str) -> bool) -> Option<String> {
    let parts: Vec<&str> = name.strip_prefix('-')?.split('-').collect();
    fn search(
        parts: &[&str],
        index: usize,
        base: &str,
        exists: &dyn Fn(&str) -> bool,
    ) -> Option<String> {
        if index == parts.len() {
            return Some(base.to_string());
        }
        let mut folder = String::new();
        for (end, part) in parts.iter().enumerate().skip(index) {
            if end > index {
                folder.push('-');
            }
            folder.push_str(part);
            let candidate = format!("{base}/{folder}");
            if exists(&candidate) {
                if let Some(found) = search(parts, end + 1, &candidate, exists) {
                    return Some(found);
                }
            }
        }
        None
    }
    search(&parts, 0, "", exists)
}
