use crate::acting::{Acting, ACTING_OFF};
use crate::acting_ops::{bad, broad_folder, forbidden, now_ms, text_arg, Room};
use crate::codex_fence::CodexFence;
use crate::identity::Launches;
use crate::launch_spawn::CodexLaunches;
use crate::layout::Layout;
use crate::left_turns::{written_since, Left, LeftTurns};
use crate::network_turns::{Follow, Turn};
use crate::outbox_ops::OutboxOps;
use crate::turn_failures::{told_reason, TurnFailures};
use notchling_engine::contract::commands::Ground;
use notchling_engine::contract::Tool;
use notchling_engine::control::{Command, Launcher, RealLauncher};
use notchling_engine::sessions::{Agent, AgentGroup};
use notchling_engine::tools::codex::chrome_store::{self, ChromeStore};
use notchling_engine::tools::codex::copies::{rollout_now, Places};
use notchling_engine::tools::codex::events::lost_network;
use notchling_engine::tools::codex::list::{find_rollout, session as row_of, starting};
use notchling_engine::tools::codex::models;
use notchling_engine::tools::codex::plan::{
    augmented_path, find_binary, find_fixture_binary, path_with_binary_folder, valid_effort,
    valid_model, valid_session_id, Pick, MAX_PROMPT_BYTES,
};
use notchling_engine::tools::codex::process::{RealSpawner, ToolSpawner};
use notchling_engine::tools::codex::runs::{
    CodexRuns, Request, RunFolders, SendError, Sent, TurnEvent, TurnSink,
};
use notchling_engine::tools::codex::turn_lane::TurnLanes;
use notchling_engine::transcript::codex::{meta, turn_end, TurnEnd};
use notchling_local_api::{ops, topics, ApiError, ErrorCode, OpSpec};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use lanes::CodexAccountLookup;

pub const CODEX_OPS: [&str; 4] = [
    ops::CODEX_SEND,
    ops::CODEX_STOP,
    ops::CODEX_DELETE,
    ops::CODEX_CHROME,
];

const ID_PREFIX: &str = "codex:";

const REPLY_WAIT: Duration = Duration::from_millis(4_500);

const DELETE_TIMEOUT: Duration = Duration::from_secs(60);
const STOP_SETTLE: Duration = Duration::from_secs(3);
const CLOSE_WAIT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug)]
pub struct CodexSetup {
    pub codex_home: PathBuf,
    pub home: PathBuf,
    pub data_dir: PathBuf,
    pub fixture: bool,
}

pub trait JobLink: Send + Sync {
    fn session_started(&self, job: &str, session: &str);
    fn start_failed(&self, job: &str, why: &str);
}

pub type Resolver = Box<dyn Fn() -> Option<(PathBuf, String)> + Send + Sync>;

pub struct CodexOps {
    acting: Arc<Acting>,
    runs: CodexRuns,
    launcher: Arc<dyn Launcher>,
    setup: CodexSetup,
    resolve: Resolver,
    room: Arc<dyn Room>,
    reply_wait_ms: AtomicU64,
    outbox: OnceLock<Arc<OutboxOps>>,
    fence: OnceLock<CodexFence>,
    job_link: OnceLock<Arc<dyn JobLink>>,
    follow: Arc<OnceLock<Follow>>,
    failures: Arc<OnceLock<Arc<TurnFailures>>>,
    left: OnceLock<Arc<LeftTurns>>,
    lanes: Arc<OnceLock<Arc<dyn TurnLanes>>>,
    home_keeper: Arc<HomeKeeper>,
    store_lanes: OnceLock<Arc<StoreLanes>>,
    accounts_changed: OnceLock<Arc<dyn Fn() + Send + Sync>>,
    account_lookup: Arc<OnceLock<CodexAccountLookup>>,
    sink: Arc<RoomSink>,
    #[cfg(test)]
    on_bring_home: OnceLock<Arc<dyn Fn() + Send + Sync>>,
    #[cfg(test)]
    on_resolved: OnceLock<Arc<dyn Fn() + Send + Sync>>,
}

impl CodexOps {
    pub fn new(
        acting: Arc<Acting>,
        setup: CodexSetup,
        spawner: Arc<dyn ToolSpawner>,
        launcher: Arc<dyn Launcher>,
        room: Arc<dyn Room>,
    ) -> CodexOps {
        let follow = Arc::new(OnceLock::new());
        let failures = Arc::new(OnceLock::new());
        let account_lookup = Arc::new(OnceLock::new());
        let lanes = Arc::new(OnceLock::new());
        let sink = Arc::new(RoomSink {
            room: room.clone(),
            sessions_dir: setup.codex_home.join("sessions"),
            follow: follow.clone(),
            failures: failures.clone(),
            account_lookup: account_lookup.clone(),
            lanes: lanes.clone(),
            runs: OnceLock::new(),
        });
        let found = setup.clone();
        let runs = CodexRuns::new(spawner, PathBuf::new(), None, sink.clone());
        let _ = sink.runs.set(runs.folders());
        let switch = acting.clone();
        runs.set_may_start(Arc::new(move || switch.is_on()));
        runs.set_codex_home(setup.codex_home.clone());
        runs.attach_chrome_store(ChromeStore::new(chrome_store::file(&setup.data_dir)));
        CodexOps {
            acting,
            runs,
            launcher,
            setup,
            resolve: Box::new(move || system_codex(&found)),
            room,
            reply_wait_ms: AtomicU64::new(REPLY_WAIT.as_millis() as u64),
            outbox: OnceLock::new(),
            fence: OnceLock::new(),
            job_link: OnceLock::new(),
            follow,
            failures,
            left: OnceLock::new(),
            lanes,
            home_keeper: Arc::default(),
            store_lanes: OnceLock::new(),
            accounts_changed: OnceLock::new(),
            account_lookup,
            sink,
            #[cfg(test)]
            on_bring_home: OnceLock::new(),
            #[cfg(test)]
            on_resolved: OnceLock::new(),
        }
    }

    pub fn attach_lanes(&self, lanes: Arc<dyn TurnLanes>) {
        self.runs.set_lanes(lanes.clone());
        let _ = self.lanes.set(lanes);
    }

    fn leave_alone(&self, session: &str) -> bool {
        if let Some(follow) = self.follow.get() {
            follow(&row_id(session), Turn::Ended);
        }
        self.left
            .get()
            .is_some_and(|left| left.stop(&row_id(session)))
    }

    pub fn mark(&self, row: &str) -> Option<u64> {
        let session = row.strip_prefix("codex:")?;
        let rollout = self.rollout(session)?;
        std::fs::metadata(rollout).ok().map(|file| file.len())
    }

    pub fn attach_left(&self, left: Arc<LeftTurns>) {
        let _ = self.left.set(left);
    }

    pub(crate) fn left_running(&self, session: &str) -> bool {
        self.left
            .get()
            .is_some_and(|left| left.holds(&row_id(session)))
    }

    pub fn left_turn(&self, row: &str, since_ms: i64, alive: bool) -> Option<Left> {
        let session = row.strip_prefix("codex:")?;
        if alive {
            return Some(Left::Running);
        }
        let mut candidates: Vec<(bool, PathBuf)> = Vec::new();
        if let Some(rollout) = find_rollout(&self.sessions_dir(), session) {
            candidates.push((false, rollout));
        }
        if let Some(lanes) = self.lanes.get() {
            for home in lanes.lane_homes() {
                let sessions = home.join("sessions");
                if std::fs::symlink_metadata(&sessions)
                    .is_ok_and(|meta| !meta.file_type().is_symlink() && meta.is_dir())
                {
                    if let Some(rollout) = find_rollout(&sessions, session) {
                        candidates.push((true, rollout));
                    }
                }
            }
        }
        let newest = candidates
            .into_iter()
            .filter(|(_, rollout)| written_since(rollout, since_ms))
            .max_by_key(|(is_lane, rollout)| {
                let modified = std::fs::metadata(rollout)
                    .and_then(|meta| meta.modified())
                    .ok();
                (modified, *is_lane)
            })
            .map(|(_, rollout)| rollout);
        let end = newest.and_then(|rollout| turn_end(&rollout.to_string_lossy()));
        Some(match end {
            Some(TurnEnd::Complete) => Left::Finished,
            Some(TurnEnd::Aborted) => Left::Ended,
            None => Left::CutOff,
        })
    }

    pub fn processes(&self) -> Vec<(String, u32)> {
        let running = self.runs.processes().into_iter();
        running.map(|(id, pid)| (row_id(&id), pid)).collect()
    }

    pub fn attach_failures(&self, failures: Arc<TurnFailures>) {
        let _ = self.failures.set(failures);
    }

    pub fn follow_turns(&self, follow: Follow) {
        let _ = self.follow.set(follow);
    }

    pub fn for_daemon(
        layout: &Layout,
        acting: Arc<Acting>,
        room: Arc<dyn Room>,
        claude: &Path,
    ) -> CodexOps {
        CodexOps::for_daemon_with(layout, acting, room, claude, &Launches::default())
    }

    pub fn for_daemon_with(
        layout: &Layout,
        acting: Arc<Acting>,
        room: Arc<dyn Room>,
        claude: &Path,
        launches: &Launches,
    ) -> CodexOps {
        let ops = CodexOps::new(
            acting,
            CodexSetup {
                codex_home: layout.codex_dir(),
                home: layout.home(),
                data_dir: layout.data_dir.clone(),
                fixture: layout.fixture,
            },
            Arc::new(CodexLaunches::new(
                Arc::new(RealSpawner),
                launches.clone(),
                crate::launch_spawn::Probe::system(),
            )),
            Arc::new(RealLauncher::with_claude(claude.to_path_buf())),
            room,
        );
        ops.set_fence(CodexFence::real(&layout.cluster_dir()));
        ops
    }

    pub fn set_job_link(&self, link: Arc<dyn JobLink>) {
        let _ = self.job_link.set(link);
    }

    pub fn set_fence(&self, fence: CodexFence) {
        let _ = self.fence.set(fence);
    }

    pub(crate) fn fenced(&self, session: &str) -> Result<(), ApiError> {
        match self.fence.get() {
            Some(fence) => fence
                .clear(session)
                .map_err(|why| ApiError::new(ErrorCode::Failed, why)),
            None => Ok(()),
        }
    }

    pub fn with_resolver(mut self, resolve: Resolver) -> CodexOps {
        self.resolve = resolve;
        self
    }

    pub fn set_reply_wait(&self, wait: Duration) {
        let ms = u64::try_from(wait.as_millis()).unwrap_or(u64::MAX);
        self.reply_wait_ms.store(ms, Ordering::SeqCst);
    }

    pub fn runs(&self) -> &CodexRuns {
        &self.runs
    }

    pub fn working(&self) -> Vec<String> {
        self.runs
            .running()
            .iter()
            .map(|id| format!("codex:{id}"))
            .collect()
    }

    pub fn busy_turn(&self, row: &str) -> bool {
        row.strip_prefix("codex:")
            .is_some_and(|id| self.is_busy(id))
    }

    pub fn spec(&self, op: &str) -> Option<OpSpec> {
        CODEX_OPS.contains(&op).then_some(OpSpec::APP)
    }

    pub fn close(&self) {
        self.home_keeper.close();
        self.runs.close_and_wait(CLOSE_WAIT);
    }

    pub fn acting_off(&self) {
        self.runs.stop_all();
    }

    pub fn call(&self, op: &str, args: &Value) -> Result<Value, ApiError> {
        if !self.acting.is_on() {
            return Err(forbidden(ACTING_OFF));
        }
        match op {
            ops::CODEX_SEND => self.send(args),
            ops::CODEX_STOP => self.stop(args),
            ops::CODEX_DELETE => self.delete(args),
            ops::CODEX_CHROME => self.chrome(args),
            _ => Err(ApiError::internal(format!("{op} has no handler"))),
        }
    }

    pub(super) fn rollout(&self, session: &str) -> Option<PathBuf> {
        rollout_with(&self.sessions_dir(), self.lanes.get(), session)
    }

    fn sessions_dir(&self) -> PathBuf {
        self.setup.codex_home.join("sessions")
    }

    pub(crate) fn codex_home(&self) -> &std::path::Path {
        &self.setup.codex_home
    }

    fn session_arg(args: &Value) -> Result<String, ApiError> {
        let id = text_arg(args, "id")?;
        let session = id
            .strip_prefix(ID_PREFIX)
            .ok_or_else(|| bad("id is a Codex row id (codex:<session>)"))?;
        if !valid_session_id(session) {
            return Err(bad("that isn't a Codex session id"));
        }
        Ok(session.to_string())
    }

    fn send(&self, args: &Value) -> Result<Value, ApiError> {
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
        let home = &self.setup.codex_home;
        let ground = Ground {
            codex_home: Some(home),
            ..Ground::at(home, "")
        };
        crate::command_routes::refuse_listed(Tool::Codex, text, &ground)?;
        let pick = self.pick(args)?;
        let draft = Self::draft_arg(args, args.get("draft_folder").is_some())?;
        let (session, folder, draft_account) = match (args.get("id"), args.get("draft_folder")) {
            (Some(_), None) => {
                if args.get("account").is_some() {
                    return Err(
                        bad("account goes with draft_folder, not an existing session")
                            .with_reason("usage"),
                    );
                }
                let session = Self::session_arg(args)?;
                self.fenced(&session)?;
                if let Some(outbox) = self.outbox.get() {
                    return self.enqueue(outbox, &session, text, &pick);
                }
                let folder = self.folder_of(&session)?;
                self.check_writer(&session)?;
                (Some(session), folder, None)
            }
            (None, Some(_)) => {
                let folder = self.draft_folder(text_arg(args, "draft_folder")?)?;
                let draft_account = self.check_draft_account(&folder, args)?;
                (None, folder, draft_account)
            }
            _ => {
                return Err(bad(
                    "pass id (a session) or draft_folder (a new one), not both",
                ))
            }
        };
        let (codex, path) = (self.resolve)().ok_or_else(|| {
            ApiError::new(
                ErrorCode::Failed,
                "Couldn't find the codex command. Install the Codex CLI first.",
            )
            .with_reason("not_installed")
        })?;
        self.runs.set_command(codex, Some(path));
        self.runs.set_network(self.network_allowed());
        self.runs.set_chrome(self.chrome_default());
        let request = Request {
            text: text.to_string(),
            session,
            folder,
            pick,
            chrome: args.get("chrome").and_then(Value::as_bool),
            draft: draft.clone(),
            start_account: draft_account,
        };
        if request.session.is_none() {
            let named = Named {
                draft,
                start: Self::short_arg(args, "start", "start is the app's id for this start")?,
            };
            let job = Self::short_arg(args, "job", "job is the id of a cluster job")?;
            if args.get("check").and_then(Value::as_bool) == Some(true) {
                return Ok(json!({"checked": true, "network": self.network_allowed()}));
            }
            if args.get("wait").and_then(Value::as_bool) == Some(true) {
                return self.runs.send(request).map(sent_json).map_err(send_error);
            }
            return self.send_new(request, named, job);
        }
        let target_session = request.session.clone();
        let before = target_session.as_deref().and_then(|session| {
            crate::control_stops::stop_before_in(
                self.outbox.get().map(Arc::as_ref),
                &row_id(session),
            )
        });
        let sent = self.runs.send(request).map(sent_json).map_err(send_error)?;
        if let Some(session) = target_session {
            crate::control_stops::clear_stop_after_in(
                self.outbox.get().map(Arc::as_ref),
                &row_id(&session),
                before,
            );
        }
        Ok(sent)
    }

    pub(crate) fn chrome_report(&self, args: &Value) -> Option<Value> {
        let session = Self::session_arg(args).ok()?;
        self.check_known(&session).ok()?;
        let on = self
            .runs
            .chrome_choice(&session)
            .unwrap_or_else(|| self.chrome_default());
        Some(json!({
            "offered": true,
            "task": null,
            "detected": {"on": on, "basis": "session"},
        }))
    }

    fn chrome(&self, args: &Value) -> Result<Value, ApiError> {
        let session = Self::session_arg(args)?;
        let on = args
            .get("on")
            .and_then(Value::as_bool)
            .ok_or_else(|| bad("on is true or false"))?;
        self.check_known(&session)?;
        self.runs.set_session_chrome(&session, on);
        Ok(json!({"id": row_id(&session), "on": on, "applies": "next_turn"}))
    }

    fn stop(&self, args: &Value) -> Result<Value, ApiError> {
        let session = Self::session_arg(args)?;
        let by = crate::control_stops::current_stopper(None);
        crate::control_stops::record_stop_with(
            self.outbox.get().map(Arc::as_ref),
            &row_id(&session),
            by,
            || {
                let left = self.leave_alone(&session);
                Ok(json!({"stopped": self.runs.stop(&session) || left}))
            },
        )
    }

    pub fn is_row_running(&self, id: &str) -> bool {
        id.strip_prefix(ID_PREFIX).is_some_and(|s| self.is_busy(s))
    }

    pub(crate) fn stop_session(&self, args: &Value) -> Result<Value, ApiError> {
        let session = Self::session_arg(args)?;
        if !self.left_running(&session) {
            self.check_session(&session)?;
        }
        self.stop(args)
    }

    pub(crate) fn remove_session(&self, args: &Value) -> Result<Value, ApiError> {
        let session = Self::session_arg(args)?;
        self.check_writer(&session)?;
        let result = self.delete(args)?;
        Ok(match result.get("state") {
            Some(state) => json!({"removed": false, "state": state}),
            None => json!({"removed": result["deleted"]}),
        })
    }

    fn delete(&self, args: &Value) -> Result<Value, ApiError> {
        let session = Self::session_arg(args)?;
        if self.rollout(&session).is_none() {
            return Err(bad(format!("no Codex session {session}")));
        }
        let (codex, path) = (self.resolve)()
            .ok_or_else(|| ApiError::new(ErrorCode::Failed, "Couldn't find the codex command."))?;
        self.leave_alone(&session);
        self.delete_session(session, codex, path)
    }

    fn folder_of(&self, session: &str) -> Result<String, ApiError> {
        if self.runs.is_running(session) {
            return Ok(String::new());
        }
        let rollout = self
            .rollout(session)
            .ok_or_else(|| bad(format!("no Codex session {session}")))?;
        let cwd = meta(&rollout.to_string_lossy())
            .map(|m| m.cwd)
            .filter(|c| !c.is_empty())
            .ok_or_else(|| bad("that session's file names no folder"))?;
        if !Path::new(&cwd).is_absolute() || !Path::new(&cwd).is_dir() {
            return Err(bad(format!("the session's folder {cwd} is gone")));
        }
        Ok(cwd)
    }

    fn draft_folder(&self, folder: &str) -> Result<String, ApiError> {
        let path = Path::new(folder);
        if !path.is_absolute() {
            return Err(bad("draft_folder is an absolute path"));
        }
        let real =
            std::fs::canonicalize(path).map_err(|_| bad(format!("{folder} doesn't exist")))?;
        if !real.is_dir() {
            return Err(bad(format!("{folder} isn't a folder")));
        }
        if broad_folder(&real, &self.setup.home) {
            return Err(bad(
                "a new session never starts in the root or the home folder",
            ));
        }
        Ok(real.to_string_lossy().into_owned())
    }

    fn pick(&self, args: &Value) -> Result<Pick, ApiError> {
        let word = |key: &str| -> Result<Option<String>, ApiError> {
            match args.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(s)) => Ok(Some(s.clone())),
                Some(_) => Err(bad(format!("{key} is a string"))),
            }
        };
        let (model, effort) = (word("model")?, word("effort")?);
        if model.as_deref().is_some_and(|m| !valid_model(m)) {
            return Err(bad("model is a model name like gpt-6.1-sol"));
        }
        if effort.as_deref().is_some_and(|e| !valid_effort(e)) {
            return Err(bad("effort is a level like low, medium, high or xhigh"));
        }
        if let (Some(model), Some(effort)) = (&model, &effort) {
            let known = models::load(&self.setup.codex_home);
            if !models::supports(&known, model, effort) {
                return Err(bad(format!("{model} doesn't offer the effort {effort}")));
            }
        }
        Ok(Pick { model, effort })
    }

    pub(crate) fn chrome_default(&self) -> bool {
        notchling_engine::settings::Settings::open(&self.setup.data_dir.join("settings.json"))
            .ok()
            .and_then(|s| s.get_bool("codexUseChrome"))
            .unwrap_or(false)
    }

    fn network_allowed(&self) -> bool {
        notchling_engine::settings::Settings::open(&self.setup.data_dir.join("settings.json"))
            .ok()
            .and_then(|s| s.get_bool("codexNetwork"))
            .unwrap_or(true)
    }
}

fn rollout_with(
    shared: &Path,
    lanes: Option<&Arc<dyn TurnLanes>>,
    session: &str,
) -> Option<PathBuf> {
    let homes = lanes.map(|lanes| lanes.lane_homes()).unwrap_or_default();
    let turn_home = lanes.and_then(|lanes| lanes.turn_home(session));
    let places = Places {
        shared_sessions: shared,
        lane_homes: &homes,
        turn_home: turn_home.as_deref(),
    };
    rollout_now(&places, session)
}

fn row_id(session: &str) -> String {
    format!("{ID_PREFIX}{session}")
}

fn system_codex(setup: &CodexSetup) -> Option<(PathBuf, String)> {
    let path = std::env::var("PATH").unwrap_or_default();
    locate(setup, &path, Path::is_file)
}

fn locate(
    setup: &CodexSetup,
    path: &str,
    is_file: impl Fn(&Path) -> bool,
) -> Option<(PathBuf, String)> {
    let codex = if setup.fixture {
        find_fixture_binary(&setup.home, is_file)?
    } else {
        find_binary(&setup.home, path, is_file)?
    };
    let path = path_with_binary_folder(&augmented_path(path, &setup.home), &codex);
    Some((codex, path))
}

struct RoomSink {
    room: Arc<dyn Room>,
    sessions_dir: PathBuf,
    follow: Arc<OnceLock<Follow>>,
    failures: Arc<OnceLock<Arc<TurnFailures>>>,
    account_lookup: Arc<OnceLock<CodexAccountLookup>>,
    lanes: Arc<OnceLock<Arc<dyn TurnLanes>>>,
    runs: OnceLock<RunFolders>,
}

impl RoomSink {
    fn agent(&self, session: &str, working: bool) -> Option<Agent> {
        let rollout = rollout_with(&self.sessions_dir, self.lanes.get(), session);
        rollout.and_then(|path| row_of(&path)).or_else(|| {
            let folder = self.runs.get()?.of(session).filter(|_| working)?;
            Some(starting(session, &folder, now_ms()))
        })
    }

    fn turn_began(&self, session: &str) {
        if let Some(failures) = self.failures.get() {
            failures.started(&row_id(session));
        }
    }

    fn turn_failed(&self, session: Option<&str>, why: &str) -> String {
        let why = told_reason(why);
        if let Some((failures, session)) = self.failures.get().zip(session) {
            failures.failed(&row_id(session), &why, now_ms());
        }
        why
    }

    fn told(&self, session: &str, turn: Turn) {
        if let Some(follow) = self.follow.get() {
            follow(&row_id(session), turn);
        }
    }

    fn row(&self, session: &str, working: bool) -> Value {
        let Some(mut agent) = self.agent(session, working) else {
            return Value::Null;
        };
        (agent.group, agent.label) = if working {
            (AgentGroup::Working, "Working".to_string())
        } else {
            (AgentGroup::Completed, "Idle".to_string())
        };
        let mut value = serde_json::to_value(agent).unwrap_or(Value::Null);
        if let Some(lookup) = self.account_lookup.get() {
            let row = row_id(session);
            lookup(&row).mark(&row, &mut value);
        }
        value
    }

    fn changed(&self, session: &str, working: bool) {
        row_accounts::publish_rows(
            self.room.as_ref(),
            topics::TOOLS,
            topics::SESSION_CHANGED,
            &json!({"id": row_id(session), "session": session, "row": self.row(session, working)}),
        );
    }

    fn turn(&self, data: &Value) {
        self.room.publish(topics::TOOLS, topics::CODEX_TURN, data);
    }
}

impl TurnSink for RoomSink {
    fn event(&self, event: TurnEvent) {
        match event {
            TurnEvent::Started { session } => {
                self.turn_began(&session);
                self.turn(&json!({"id": row_id(&session), "session": session, "state": "started"}));
                self.changed(&session, true);
                self.told(&session, Turn::Started);
            }
            TurnEvent::Queued { session, waiting } => {
                self.turn(&json!({
                    "id": row_id(&session), "session": session, "state": "queued", "waiting": waiting
                }));
            }
            TurnEvent::Ended { session, failure } => {
                let state = if failure.is_some() { "failed" } else { "ended" };
                let turn = match failure.as_deref() {
                    Some(why) if lost_network(why) => Turn::CutOff,
                    _ => Turn::Ended,
                };
                let mut data = json!({
                    "id": session.as_deref().map(row_id), "session": session, "state": state
                });
                if let Some(error) = failure {
                    data["error"] = json!(self.turn_failed(session.as_deref(), &error));
                }
                self.turn(&data);
                if let Some(session) = session {
                    self.changed(&session, false);
                    self.told(&session, turn);
                }
            }
        }
    }
}

#[path = "lanes.rs"]
mod lanes;
pub use lanes::{masked_label, CodexAccountsLookup, StoreLanes};

#[path = "away.rs"]
mod away;

#[path = "home_keeper.rs"]
mod home_keeper;
use home_keeper::HomeKeeper;

#[path = "owner.rs"]
mod owner;
pub(crate) use owner::{OwnerRefusal, Owners};

#[path = "row_accounts.rs"]
mod row_accounts;
pub use row_accounts::{keep_accounts, publish_rows, PinnedRows};

#[path = "move_ops.rs"]
mod move_ops;

#[path = "start_account.rs"]
mod start_account;

#[path = "move_asks.rs"]
pub(crate) mod move_asks;

#[path = "slow.rs"]
mod slow;
use slow::{send_error, sent_json, Named};

#[cfg(any(test, feature = "testkit"))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "ops_tests.rs"]
pub mod tests;

#[cfg(test)]
#[path = "command_tests.rs"]
mod command_tests;

#[cfg(test)]
#[path = "fence_tests.rs"]
mod fence_tests;

#[cfg(test)]
#[path = "chrome_tests.rs"]
mod chrome_tests;

#[cfg(all(test, unix))]
#[path = "lanes_tests.rs"]
mod lanes_tests;

#[cfg(all(test, unix))]
#[path = "move_tests.rs"]
mod move_tests;

#[cfg(all(test, unix))]
#[path = "start_account_tests.rs"]
mod start_account_tests;
