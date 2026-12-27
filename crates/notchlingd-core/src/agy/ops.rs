use crate::acting::{Acting, ACTING_OFF};
use crate::acting_ops::{broad_folder, text_arg, Room};
use crate::agy_app::{AppSessions, NOT_SIDECAR};
use crate::agy_elsewhere::Elsewhere;
use crate::agy_phone::{LogReads, PhoneRead};
use crate::agy_sidecar_ops::SidecarLink;
use crate::agy_sink::{lock, now_secs, row_id, DaemonSink, Shared, Started};
use crate::catalog_ops::CatalogService;
use crate::identity::Launches;
use crate::launch_spawn::AcpLaunches;
use crate::layout::Layout;
use crate::left_turns::{written_since, Left, LeftTurns};
use crate::network_turns::{Follow, Turn};
use crate::outbox_ops::{OutboxOps, SendArgs};
use crate::outbox_runners::Delivery;
use crate::pages_ops::Titles;
use notchling_engine::contract::channel::{self, Ability, Channel};
use notchling_engine::contract::channels::SIDECAR;
use notchling_engine::contract::Tool;
use notchling_engine::outbox::Via;
use notchling_engine::search::index::TitledSession;
use notchling_engine::settings::Settings;
use notchling_engine::tools::acp::{RealSpawner, Spawner};
use notchling_engine::tools::agy::summaries::{self, Row};
use notchling_engine::tools::agy::{self, RunError, Runner, Timing};
use notchling_engine::tools::agy_sidecar::ids::{is_uuid, valid_model};
use notchling_engine::tools::codex::plan::MAX_PROMPT_BYTES;
use notchling_local_api::{ops, topics, ApiError, ErrorCode, OpSpec};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const CHANNEL_KEY: &str = "antigravityChannel";

pub const CHANNEL_WHY: &str = "channel";

const APP_ONLY: &str =
    "Antigravity is set to open in another app. Reply from Chat on the Mac, then press Send there.";

const COPY_REUSE: Duration = Duration::from_secs(3);

const DISPATCH_WAIT: Duration = Duration::from_secs(180);

const HELD_FRESH: Duration = Duration::from_secs(3);

pub const SESSIONS: &str = ops::AGY_SESSIONS;
pub const STATE: &str = ops::AGY_STATE;
pub const CONVERSATION: &str = ops::AGY_CONVERSATION;
pub const OPEN: &str = ops::AGY_OPEN;
pub const SEND: &str = ops::AGY_SEND;
pub const CANCEL: &str = ops::AGY_CANCEL;
pub const SET_OPTION: &str = ops::AGY_SET_OPTION;
pub const PERMISSION: &str = ops::AGY_PERMISSION;

pub const PERMISSION_PENDING: &str = topics::AGY_PERMISSION_PENDING;
pub const PERMISSION_RESOLVED: &str = topics::AGY_PERMISSION_RESOLVED;

static START_JOBS: AtomicU64 = AtomicU64::new(0);

pub(crate) const CONVERSATION_BYTES: usize = 512 * 1024;

pub const ACTING_OPS: [&str; 5] = [OPEN, SEND, CANCEL, SET_OPTION, PERMISSION];

pub const READ_OPS: [&str; 2] = [STATE, CONVERSATION];

#[derive(Clone, Debug)]
pub struct AgySetup {
    pub root: PathBuf,
    pub copy_dir: PathBuf,
    pub home: PathBuf,
    pub binary: Option<String>,
    pub start_wait: Duration,
    pub slow_start_wait: Duration,
    pub dispatch_wait: Duration,
    pub timing: Timing,
}

pub struct AgyOps {
    acting: Arc<Acting>,
    shared: Arc<Shared>,
    runner: Runner,
    setup: AgySetup,
    elsewhere: Arc<Elsewhere>,
    app: Arc<AppSessions>,
    logs: LogReads,
    outbox: OnceLock<Arc<OutboxOps>>,
    sidecar: OnceLock<Arc<SidecarLink>>,
    settings: OnceLock<PathBuf>,
    held: Mutex<HashMap<String, (Instant, bool)>>,
    left: OnceLock<Arc<LeftTurns>>,
}

fn bad(message: impl Into<String>) -> ApiError {
    ApiError::bad_request(message)
}

fn failed(message: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::Failed, message)
}

fn run_error(e: RunError) -> ApiError {
    match e {
        RunError::Refused(why) => bad(why),
        RunError::NotAllowed => ApiError::new(ErrorCode::Forbidden, ACTING_OFF),
        other => failed(other.to_string()),
    }
}

impl AgyOps {
    pub fn new(
        acting: Arc<Acting>,
        room: Arc<dyn Room>,
        spawner: Arc<dyn Spawner>,
        setup: AgySetup,
    ) -> AgyOps {
        let shared = Arc::new(Shared::new(room));
        let switch = acting.clone();
        let runner = Runner::new(
            spawner,
            setup.binary.clone(),
            Arc::new(DaemonSink {
                shared: Arc::downgrade(&shared),
            }),
            Arc::new(now_secs),
            setup.timing,
        );
        runner.set_may_start(Arc::new(move || switch.is_on()));
        let _ = shared.runner.set(runner.clone());
        let elsewhere = Arc::new(Elsewhere::new(
            setup.root.clone(),
            setup.home.clone(),
            runner.clone(),
            shared.clone(),
        ));
        let app = Arc::new(AppSessions::new(
            setup.root.clone(),
            setup.copy_dir.clone(),
            shared.clone(),
        ));
        AgyOps {
            acting,
            shared,
            runner,
            logs: LogReads::new(setup.root.clone()),
            setup,
            elsewhere,
            app,
            outbox: OnceLock::new(),
            sidecar: OnceLock::new(),
            settings: OnceLock::new(),
            held: Mutex::new(HashMap::new()),
            left: OnceLock::new(),
        }
    }

    pub fn with_settings(self, path: PathBuf) -> AgyOps {
        self.set_settings(path);
        self
    }

    pub(crate) fn set_settings(&self, path: PathBuf) {
        let _ = self.settings.set(path);
    }

    pub(crate) fn channel(&self) -> &'static dyn Channel {
        let value = self
            .settings
            .get()
            .and_then(|path| Settings::open(path).ok())
            .and_then(|settings| settings.get_str(CHANNEL_KEY));
        channel::chosen(Tool::Antigravity, value.as_deref())
    }

    pub fn attach_sidecar(&self, link: Arc<SidecarLink>) {
        let _ = self.sidecar.set(link);
    }

    pub(crate) fn sidecar_chosen(&self) -> bool {
        self.channel().id() == SIDECAR
    }

    fn sidecar_link(&self) -> Result<&Arc<SidecarLink>, ApiError> {
        self.sidecar
            .get()
            .ok_or_else(|| failed("the Antigravity sidecar is not set up in this daemon"))
    }

    pub(crate) fn allow(&self, ability: Ability, phone: bool) -> Result<(), ApiError> {
        let chosen = self.channel();
        let refused = if phone {
            channel::refusal(chosen, Ability::Phone)
        } else {
            None
        }
        .or_else(|| channel::refusal(chosen, ability))
        .or_else(|| chosen.mode().user_sends().then(|| APP_ONLY.to_string()));
        match refused {
            Some(message) => Err(bad(message).with_data(json!({"why": CHANNEL_WHY}))),
            None => Ok(()),
        }
    }

    pub fn phone_read(&self, session: &str, row_working: bool) -> PhoneRead {
        if self.app.is_app(session) {
            let read = self.app.read(session, CONVERSATION_BYTES);
            return PhoneRead::bounded(read.conversation, read.working, CONVERSATION_BYTES);
        }
        if self.runner.is_open(session) && !self.runner.is_loading(session) {
            if let Some(open) = self.runner.peek_conversation(session) {
                let working = self.runner.is_working(session);
                return PhoneRead::bounded(open, working, CONVERSATION_BYTES);
            }
        }
        if let Some(holder) = self.elsewhere.watched(session) {
            let (held, working) = self.elsewhere.conversation(session, &holder);
            return PhoneRead::bounded(held, working, CONVERSATION_BYTES);
        }
        let log = self.logs.get(session, CONVERSATION_BYTES);
        PhoneRead {
            conversation: log.0.clone(),
            working: row_working,
            omitted: log.1,
        }
    }

    #[cfg(any(test, feature = "testkit"))]
    pub fn log_reads(&self) -> usize {
        self.logs.reads()
    }

    pub fn attach_catalog(&self, catalog: Arc<CatalogService>) {
        let _ = self.shared.catalog.set(catalog);
    }

    pub fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            SESSIONS => Some(OpSpec::AGENT_READ),
            op if READ_OPS.contains(&op) || ACTING_OPS.contains(&op) => Some(OpSpec::APP),
            _ => None,
        }
    }

    pub fn call(&self, op: &str, args: &Value) -> Result<Value, ApiError> {
        if ACTING_OPS.contains(&op) && !self.acting.is_on() {
            return Err(ApiError::new(ErrorCode::Forbidden, ACTING_OFF));
        }
        match op {
            SESSIONS => Ok(self.sessions()),
            STATE => self.state(args),
            CONVERSATION => self.conversation(args),
            OPEN => self.open(args),
            SEND => self.send(args),
            CANCEL => {
                let session = self.session_arg(args)?;
                self.shared.told(&session, Turn::Ended);
                if self.stop_left(&session) {
                    return Ok(json!({"cancelled": true}));
                }
                if self.sidecar_chosen() {
                    if let Some(refused) = channel::refusal(self.channel(), Ability::SoftStop) {
                        return Err(bad(refused).with_data(json!({"why": CHANNEL_WHY})));
                    }
                    self.sidecar_link()?.stop(&session)?;
                    return Ok(json!({"cancelled": true, "soft": true}));
                }
                self.runner.cancel(&session);
                Ok(json!({"cancelled": true}))
            }
            SET_OPTION => {
                let session = self.session_arg(args)?;
                let option = text_arg(args, "option")?;
                let value = text_arg(args, "value")?;
                self.runner
                    .set_option(&session, option, value)
                    .map_err(run_error)?;
                Ok(json!({"requested": true}))
            }
            PERMISSION => self.permission(args),
            _ => Err(ApiError::internal(format!("{op} has no handler"))),
        }
    }

    #[cfg(any(test, feature = "testkit"))]
    pub fn elsewhere(&self) -> &Arc<Elsewhere> {
        &self.elsewhere
    }

    pub fn titles(self: &Arc<Self>) -> Titles {
        let ops = self.clone();
        Arc::new(move || ops.titled_sessions())
    }

    fn titled_sessions(&self) -> Vec<TitledSession> {
        self.rows()
            .into_iter()
            .map(|r| TitledSession {
                id: r.id,
                title: r.title,
                folder: r.folder,
                modified: r.modified,
            })
            .collect()
    }

    pub fn prompts(&self) -> Vec<Value> {
        lock(&self.shared.pending).values().cloned().collect()
    }

    pub fn acting_off(&self) {
        self.runner.close_all();
        self.drain_pending("acting_off");
    }

    pub(crate) fn stop_waiting(&self) {
        self.runner.stop_waiting();
    }

    pub fn close(&self) {
        if let Some(link) = self.sidecar.get() {
            link.close();
        }
        self.runner.close_all();
        self.drain_pending("closed");
    }

    pub fn reap(&self) {
        self.runner.reap();
    }

    pub fn mark(&self, row: &str) -> Option<u64> {
        let session = row.strip_prefix("agy:")?;
        summaries::steps(&self.setup.root, &self.setup.copy_dir, COPY_REUSE, session)
    }

    pub fn attach_left(&self, left: Arc<LeftTurns>) {
        let _ = self.left.set(left);
    }

    fn left_running(&self, session: &str) -> bool {
        self.left
            .get()
            .is_some_and(|left| left.holds(&row_id(session)))
    }

    fn stop_left(&self, session: &str) -> bool {
        self.left
            .get()
            .is_some_and(|left| left.stop(&row_id(session)))
    }

    pub fn left_turn(&self, row: &str, since_ms: i64, alive: bool) -> Option<Left> {
        let session = row.strip_prefix("agy:")?;
        let log = agy::elsewhere::log_path(&self.setup.root, session);
        let ended = written_since(&log, since_ms) && !agy::elsewhere::from_log_file(&log, None).1;
        Some(match (ended, alive) {
            (true, _) => Left::Finished,
            (false, true) => Left::Running,
            (false, false) => Left::CutOff,
        })
    }

    pub fn processes(&self) -> Vec<(String, u32)> {
        let working = self.runner.processes().into_iter();
        let bare = |id: &str| id.strip_prefix("agy:").unwrap_or(id).to_owned();
        working.map(|(id, pid)| (row_id(&bare(&id)), pid)).collect()
    }

    pub fn follow_turns(&self, follow: Follow) {
        let _ = self.shared.follow.set(follow);
    }

    pub fn working(&self) -> Vec<String> {
        self.runner
            .working()
            .iter()
            .map(|id| format!("agy:{}", id.strip_prefix("agy:").unwrap_or(id)))
            .collect()
    }

    pub fn stoppable(&self) -> Vec<String> {
        let mut turns = self.working();
        let chosen = self.channel();
        if chosen.id() == SIDECAR && channel::refusal(chosen, Ability::SoftStop).is_none() {
            let running = self.app.rows().into_iter().filter(|row| row.running);
            turns.extend(running.map(|row| row.row_id()));
        }
        turns
    }

    pub fn busy_turn(&self, row: &str) -> bool {
        row.strip_prefix("agy:").is_some_and(|id| {
            self.runner.is_working(id)
                || self.left_running(id)
                || self.elsewhere.check(id).is_some()
        })
    }

    pub fn working_count(&self) -> usize {
        self.runner.working().len()
    }

    fn drain_pending(&self, by: &str) {
        let left = std::mem::take(&mut *lock(&self.shared.pending));
        for (id, data) in left {
            let data = json!({"id": id, "sessionId": data["sessionId"], "tool": "agy",
                              "outcome": "cancelled", "by": by});
            self.shared
                .publish_both(PERMISSION_RESOLVED, topics::PROMPT_RESOLVED, &data);
        }
    }

    fn rows(&self) -> Vec<Row> {
        summaries::rows_cached(
            &self.setup.root,
            &self.setup.copy_dir,
            now_secs(),
            COPY_REUSE,
        )
    }

    fn sessions(&self) -> Value {
        let working = self.runner.working();
        let mut out: Vec<Value> = Vec::new();
        let mut listed: Vec<String> = Vec::new();
        for row in self.rows() {
            listed.push(row.id.clone());
            let name = self.runner.title(&row.id).unwrap_or(row.title.clone());
            out.push(session_json(
                &row.row_id(),
                &name,
                &row.folder,
                row.modified,
                working.contains(&row.id),
            ));
        }
        for (id, s) in lock(&self.shared.started).iter() {
            if !listed.contains(id) && self.runner.is_open(id) {
                let name = self.runner.title(id).unwrap_or(s.name.clone());
                out.push(session_json(
                    &row_id(id),
                    &name,
                    &s.folder,
                    s.at,
                    working.contains(id),
                ));
            }
        }
        for row in self.app.rows() {
            if !listed.contains(&row.id) {
                out.push(session_json(
                    &row.row_id(),
                    &row.title,
                    &row.folder,
                    row.modified,
                    row.running,
                ));
            }
        }
        out.sort_by(|a, b| since(b).total_cmp(&since(a)));
        Value::Array(out)
    }

    fn state(&self, args: &Value) -> Result<Value, ApiError> {
        let session = self.session_arg(args)?;
        if self.app.is_app(&session) {
            let read = self.app.read(&session, CONVERSATION_BYTES);
            return Ok(json!({
                "id": row_id(&session),
                "open": true,
                "loading": false,
                "loadError": null,
                "working": read.working,
                "elsewhere": null,
                "title": read.title,
                "folder": read.folder,
                "app": true,
                "config": [],
                "commands": [],
                "permission": null,
            }));
        }
        let r = &self.runner;
        let elsewhere = self.elsewhere.watched(&session);
        let working = match &elsewhere {
            Some(holder) => self.elsewhere.conversation(&session, holder).1,
            None => r.is_working(&session),
        };
        Ok(json!({
            "id": row_id(&session),
            "open": r.is_open(&session),
            "loading": r.is_loading(&session),
            "loadError": r.load_error(&session),
            "working": working,
            "elsewhere": elsewhere.map(|h| h.note()),
            "title": r.title(&session),
            "folder": r.folder(&session),
            "config": r.config(&session).iter().map(|o| o.to_json()).collect::<Vec<_>>(),
            "commands": r.commands(&session).iter().map(|c| c.to_json()).collect::<Vec<_>>(),
            "permission": r.permission(&session).map(|p| p.to_json()),
        }))
    }

    fn conversation(&self, args: &Value) -> Result<Value, ApiError> {
        let session = self.session_arg(args)?;
        if self.app.is_app(&session) {
            let read = self.app.read(&session, CONVERSATION_BYTES);
            let conversation =
                serde_json::to_value(read.conversation).map_err(|e| failed(e.to_string()))?;
            return Ok(json!({
                "id": row_id(&session),
                "open": true,
                "loading": false,
                "loadError": null,
                "working": read.working,
                "conversation": conversation,
                "truncated": read.omitted > 0,
                "omitted": read.omitted,
            }));
        }
        let peek = match args.get("peek") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(peek)) => *peek,
            Some(_) => return Err(bad("peek is true or false")),
        };
        let r = &self.runner;
        if let Some(holder) = self.elsewhere.watched(&session) {
            let (held, working) = self.elsewhere.conversation(&session, &holder);
            let (held, omitted) = held.bounded(CONVERSATION_BYTES);
            let conversation = serde_json::to_value(held).map_err(|e| failed(e.to_string()))?;
            return Ok(json!({
                "id": row_id(&session),
                "open": false,
                "loading": false,
                "loadError": null,
                "working": working,
                "conversation": conversation,
                "truncated": omitted > 0,
                "omitted": omitted,
                "elsewhere": holder.note(),
            }));
        }
        let held = if peek {
            r.peek_conversation(&session)
        } else {
            r.conversation(&session)
        };
        let open = held.is_some();
        let (held, omitted) = held.unwrap_or_default().bounded(CONVERSATION_BYTES);
        let conversation = serde_json::to_value(held).map_err(|e| failed(e.to_string()))?;
        Ok(json!({
            "id": row_id(&session),
            "open": open,
            "loading": r.is_loading(&session),
            "loadError": r.load_error(&session),
            "working": r.is_working(&session),
            "conversation": conversation,
            "truncated": omitted > 0,
            "omitted": omitted,
        }))
    }

    pub(crate) fn stop_session(&self, args: &Value) -> Result<Value, ApiError> {
        let session = self.session_arg(args)?;
        if self.app.is_app(&session) {
            return Err(bad(notchling_locale::chat::session_agy_desktop_stop()));
        }
        if self.stop_left(&session) {
            self.shared.told(&session, Turn::Ended);
            return Ok(json!({"stopped": true}));
        }
        if let Some(holder) = self.elsewhere.check(&session) {
            return Err(failed(holder.note()));
        }
        self.shared.told(&session, Turn::Ended);
        self.folder_for(&session)?;
        let stopped = self.runner.is_open(&session);
        self.runner.close(&session);
        Ok(json!({"stopped": stopped}))
    }

    pub(crate) fn remove_session(
        &self,
        args: &Value,
        launcher: &dyn notchling_engine::control::Launcher,
    ) -> Result<Value, ApiError> {
        let session = self.session_arg(args)?;
        if self.app.is_app(&session) {
            return Err(bad(notchling_locale::chat::session_agy_desktop_remove()));
        }
        if !is_uuid(&session) || !self.rows().iter().any(|row| row.id == session) {
            return Err(bad("No such session.").with_reason("no_session"));
        }
        if self.runner.is_working(&session) || self.elsewhere.check(&session).is_some() {
            return Err(bad(notchling_locale::chat::session_remove_running()));
        }
        let command = self
            .setup
            .binary
            .as_deref()
            .and_then(|binary| {
                agy::session_actions::remove_command(binary, &self.setup.home, &session)
            })
            .ok_or_else(|| failed(agy::runner::NO_BINARY))?;
        self.shared.told(&session, Turn::Ended);
        self.runner.close(&session);
        let done = launcher
            .run(&command, Duration::from_secs(3))
            .map_err(|e| failed(e.to_string()))?;
        if done.code != 0 {
            let output = done.combined();
            let reason = output.lines().rev().find(|line| !line.trim().is_empty());
            return Err(failed(
                reason.unwrap_or(notchling_locale::chat::session_remove_failed()),
            ));
        }
        if let Some(outbox) = self.outbox.get() {
            outbox.remove_session(&row_id(&session));
        }
        lock(&self.shared.started).remove(&session);
        self.shared.room.publish(
            topics::TOOLS,
            topics::SESSION_CHANGED,
            &json!({"id": row_id(&session), "session": session, "row": Value::Null, "deleted": true}),
        );
        Ok(json!({"removed": true}))
    }

    fn open(&self, args: &Value) -> Result<Value, ApiError> {
        let session = self.session_arg(args)?;
        if self.app.is_app(&session) {
            return Ok(self.app.open(&session));
        }
        let folder = self.folder_for(&session)?;
        if let Some(holder) = self.elsewhere.check(&session) {
            return Ok(json!({"id": row_id(&session), "loading": false,
                             "elsewhere": holder.note()}));
        }
        let opened = self.runner.open(&session, &folder, false);
        self.settle();
        opened.map_err(run_error)?;
        Ok(json!({"id": row_id(&session), "loading": true}))
    }

    fn send(&self, args: &Value) -> Result<Value, ApiError> {
        let ability = if args.get("id").is_some() {
            Ability::Reply
        } else {
            Ability::Start
        };
        self.allow(ability, false)?;
        let text = text_arg(args, "text")?;
        if text.trim().is_empty() {
            return Err(bad("the message is empty"));
        }
        if text.len() > MAX_PROMPT_BYTES {
            return Err(bad(format!(
                "the message is over {} KB",
                MAX_PROMPT_BYTES / 1024
            )));
        }
        if args.get("id").is_some() {
            let session = self.session_arg(args)?;
            if !self.sidecar_chosen() && self.app.is_app(&session) {
                return Err(failed(NOT_SIDECAR));
            }
            if let Some(outbox) = self.outbox.get() {
                let row = outbox.send(&SendArgs {
                    id: row_id(&session),
                    text: text.to_string(),
                    clear_box: false,
                    options: None,
                    via: Via::Chat,
                })?;
                return Ok(json!({"id": row_id(&session), "sent": true, "outboxId": row.id}));
            }
            let folder = self.folder_for(&session)?;
            if let Some(holder) = self.elsewhere.check(&session) {
                return Err(failed(holder.note()));
            }
            let sent = self.runner.prompt(&session, text, &folder);
            self.settle();
            sent.map_err(run_error)?;
            return Ok(json!({"id": row_id(&session), "sent": true}));
        }
        let folder = text_arg(args, "draft_folder")
            .map_err(|_| bad("id or draft_folder is needed"))?
            .to_string();
        let path = Path::new(&folder);
        if !path.is_absolute() || !path.is_dir() {
            return Err(bad(
                "draft_folder is an absolute path to a folder that exists",
            ));
        }
        let real = std::fs::canonicalize(path)
            .map_err(|_| bad("draft_folder is an absolute path to a folder that exists"))?;
        if broad_folder(&real, &self.setup.home) {
            return Err(bad(
                "a new session never starts in the root or the home folder",
            ));
        }
        if self.sidecar_chosen() {
            return self.sidecar_start(args, text);
        }
        let wait = match args.get("draft") {
            Some(Value::String(_)) => self.setup.slow_start_wait,
            _ => self.setup.start_wait,
        };
        let started = self.runner.start(&folder, wait);
        self.settle();
        let session = started.map_err(run_error)?;
        lock(&self.shared.started).insert(
            session.clone(),
            Started {
                name: summaries::title(text),
                folder: folder.clone(),
                at: now_secs(),
            },
        );
        let sent = self.runner.prompt(&session, text, &folder);
        self.settle();
        sent.map_err(run_error)?;
        Ok(json!({"id": row_id(&session), "sent": true}))
    }

    fn sidecar_start(&self, args: &Value, text: &str) -> Result<Value, ApiError> {
        let optional = |key: &str| -> Result<Option<String>, ApiError> {
            match args.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(v)) if !v.is_empty() => Ok(Some(v.clone())),
                Some(_) => Err(bad(format!("{key} is text"))),
            }
        };
        let model = optional("model")?;
        if model.as_deref().is_some_and(|m| !valid_model(m)) {
            return Err(bad("that is not a model name Antigravity takes"));
        }
        let title = optional("title")?.unwrap_or_else(|| summaries::title(text));
        let job = format!("start-{}-{:x}", now_secs(), text.len());
        let job = format!("{job}-{}", START_JOBS.fetch_add(1, Ordering::SeqCst));
        let session = self
            .sidecar_link()?
            .start(&job, text, model.as_deref(), Some(&title))?;
        self.app.started(&session, &title);
        Ok(json!({"id": row_id(&session), "sent": true}))
    }

    pub(crate) fn attach_outbox(&self, outbox: Arc<OutboxOps>) {
        let _ = self.outbox.set(outbox);
    }

    pub(crate) fn check_session(&self, session: &str) -> Result<(), ApiError> {
        if self.sidecar_chosen() {
            return if is_uuid(session) {
                Ok(())
            } else {
                Err(bad("No such session."))
            };
        }
        if self.app.is_app(session) {
            return Err(failed(NOT_SIDECAR));
        }
        self.folder_for(session)
            .map_err(|_| bad("No such session."))?;
        match self.elsewhere.check(session) {
            Some(holder) => Err(failed(holder.note())),
            None => Ok(()),
        }
    }

    pub(crate) fn is_busy(&self, session: &str) -> bool {
        if self.sidecar_chosen() {
            return false;
        }
        self.runner.is_working(session) || self.left_running(session) || self.held(session)
    }

    fn held(&self, session: &str) -> bool {
        let cached = lock(&self.held).get(session).copied();
        if let Some((_, held)) = cached.filter(|(at, _)| at.elapsed() < HELD_FRESH) {
            return held;
        }
        let held = self.elsewhere.check(session).is_some();
        let mut cache = lock(&self.held);
        cache.retain(|_, (at, _)| at.elapsed() < HELD_FRESH);
        cache.insert(session.to_string(), (Instant::now(), held));
        held
    }

    pub(crate) fn deliver(&self, job: &str, session: &str, text: &str) -> Result<(), Delivery> {
        if let Err(refused) = self.allow(Ability::Reply, false) {
            return Err(Delivery::Failed(refused.message));
        }
        if !self.acting.is_on() {
            return Err(Delivery::Busy);
        }
        if self.sidecar_chosen() {
            let link = self
                .sidecar_link()
                .map_err(|e| Delivery::Failed(e.message))?;
            return link.reply(job, session, text);
        }
        if self.app.is_app(session) {
            return Err(Delivery::Failed(NOT_SIDECAR.to_owned()));
        }
        let folder = self
            .folder_for(session)
            .map_err(|e| Delivery::Failed(e.message))?;
        if self.left_running(session) || self.elsewhere.check(session).is_some() {
            return Err(Delivery::Busy);
        }
        let wait = self.setup.dispatch_wait;
        let sent = self
            .runner
            .dispatch_tagged(job, session, text, &folder, wait);
        let off = !self.acting.is_on();
        if off {
            self.acting_off();
        }
        match sent {
            Ok(()) if off => Err(Delivery::Cut),
            Ok(()) => Ok(()),
            Err(RunError::Pending) => Err(Delivery::Cut),
            Err(RunError::Busy | RunError::NotAllowed) => Err(Delivery::Busy),
            Err(_) if off => Err(Delivery::Busy),
            Err(RunError::TakenBack) => Err(Delivery::TakenBack),
            Err(RunError::Withdrawn) => Err(Delivery::Withdrawn),
            Err(other) => Err(Delivery::Failed(run_error(other).message)),
        }
    }

    pub(crate) fn withdraw(&self, job: &str, session: &str) -> bool {
        self.sidecar.get().is_some_and(|link| link.withdraw(job))
            || self.runner.withdraw(session, job)
    }

    pub(crate) fn has_prompt(&self, job: &str, session: &str) -> bool {
        self.runner.has_prompt(session, job)
    }

    fn settle(&self) {
        if !self.acting.is_on() {
            self.acting_off();
        }
    }

    fn permission(&self, args: &Value) -> Result<Value, ApiError> {
        let session = self.session_arg(args)?;
        let rpc = text_arg(args, "rpc_id")?;
        let option = match args.get("option_id") {
            None | Some(Value::Null) => None,
            Some(Value::String(o)) => Some(o.as_str()),
            Some(_) => return Err(bad("option_id is text")),
        };
        let outcome = self
            .runner
            .answer(&session, rpc, option)
            .map_err(|e| match e {
                RunError::Refused(why) if why.starts_with("no permission") => {
                    crate::agent_cards::already()
                }
                other => run_error(other),
            })?;
        Ok(json!({"outcome": outcome}))
    }

    fn session_arg(&self, args: &Value) -> Result<String, ApiError> {
        let id = text_arg(args, "id")?;
        id.strip_prefix("agy:")
            .filter(|s| valid_session(s))
            .map(String::from)
            .ok_or_else(|| bad("id is an Antigravity row id, agy:<session>"))
    }

    fn folder_for(&self, session: &str) -> Result<String, ApiError> {
        if let Some(folder) = self.runner.folder(session) {
            return Ok(folder);
        }
        self.rows()
            .into_iter()
            .chain(self.app.rows())
            .find(|r| r.id == session)
            .map(|r| r.folder)
            .ok_or_else(|| bad(format!("no Antigravity session {session}")))
    }
}

pub(crate) fn valid_session(session: &str) -> bool {
    !session.is_empty() && !session.contains(['/', '\\'])
}

fn since(row: &Value) -> f64 {
    row["sinceMs"].as_f64().unwrap_or(0.0)
}

fn session_json(id: &str, name: &str, folder: &str, modified: f64, working: bool) -> Value {
    json!({
        "id": id,
        "name": name,
        "project": Path::new(folder).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        "cwd": folder,
        "sinceMs": modified * 1000.0,
        "working": working,
    })
}

impl AgyOps {
    pub fn for_daemon(layout: &Layout, acting: Arc<Acting>, room: Arc<dyn Room>) -> AgyOps {
        AgyOps::for_daemon_with(layout, acting, room, &Launches::default())
    }

    pub fn for_daemon_with(
        layout: &Layout,
        acting: Arc<Acting>,
        room: Arc<dyn Room>,
        launches: &Launches,
    ) -> AgyOps {
        let home = layout.home();
        let binary = if layout.fixture {
            let own = home.join(".local/bin/agy");
            own.is_file().then_some(own)
        } else {
            agy::find_binary(&home)
        };
        let settings = layout.data_dir.join("settings.json");
        AgyOps::new(
            acting,
            room,
            Arc::new(AcpLaunches::new(
                Arc::new(RealSpawner::new(&home)),
                launches.clone(),
                crate::launch_spawn::Probe::system(),
            )),
            AgySetup {
                root: layout.antigravity_dir(),
                copy_dir: layout.antigravity_copy_dir(),
                home,
                binary: binary.map(|p| p.to_string_lossy().into_owned()),
                start_wait: Duration::from_secs(4),
                slow_start_wait: DISPATCH_WAIT,
                dispatch_wait: DISPATCH_WAIT,
                timing: Timing::default(),
            },
        )
        .with_settings(settings)
    }
}

#[cfg(any(test, feature = "testkit"))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "ops_tests.rs"]
pub mod tests;

#[cfg(test)]
#[path = "ops_app_tests.rs"]
mod app_tests;
