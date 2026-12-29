use crate::acting::{Acting, ACTING_OFF};
use crate::acting_events::{log_down, session_ref, who, PlayError};
use crate::agy_ops::AgyOps;
use crate::catalog_ops::CatalogService;
use crate::codex_ops::CodexOps;
use crate::hook_ops::Parents;
use crate::late_emit::Events;
use crate::outbox_ops::OutboxOps;
use crate::outbox_over::JobsOver;
use crate::prompts::{fit_list, Kind, Prompt, PromptStore};
use crate::screen_keep::keep_screen;
use crate::typing_locks::TypingLocks;
use notchling_engine::control::JobMove;
use notchling_engine::control::{
    Command, LaunchError, LaunchOutput, Launcher, NoSupervisors, PtyScript, Supervisors,
};
use notchling_engine::reply::exec::{
    execute_suggesting, Clearing, Failure, Outcome, Pty, QueueLog, ScreenCheck, TranscriptLog,
};
use notchling_engine::reply::plan::{self, Expected, Plan, PlanError};
use notchling_engine::reply::question::{PendingQuestion, QuestionItem};
use notchling_engine::reply::read::read_shell_output;
use notchling_engine::sessions::jobs::config_dir_for_job;
use notchling_engine::sessions::{
    agents_on_disk, fresh, Agent, AgentGroup, AgentTarget, Probes, Roots,
};
use notchling_engine::terminal::input_box;
use notchling_events::kinds::agents::{AnswerKind, PromptKind};
use notchling_events::kinds::choices::DoneOrFailed;
use notchling_local_api::{
    bound_identity, ops, topics, ApiError, Caller, ClientKind, ErrorCode, OpSpec, Tier,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const HOOK_WAIT: Duration = Duration::from_secs(290);

pub const STOPPING_FOR: Duration = Duration::from_secs(20);

pub const EXIT_WAIT: Duration = Duration::from_secs(10);
pub const ONE_EXIT_WAIT: Duration = Duration::from_secs(5);
const EXIT_POLL_MS: u64 = 100;

pub const ACTING_OPS: [&str; 18] = [
    ops::SESSION_REPLY,
    ops::SESSION_ANSWER,
    ops::SESSION_PERMISSION,
    ops::SESSION_INTERRUPT,
    ops::SESSION_STOP,
    ops::SESSION_REMOVE,
    ops::SESSION_TAKE_BACK,
    ops::SESSION_NEW,
    ops::FOLDER_TRUST,
    ops::AGENT_TRUST,
    ops::SESSION_MOVE,
    ops::SESSION_COMMAND,
    ops::SESSION_HELD_DISCARD,
    ops::SESSION_DIALOG_PICK,
    ops::SESSION_DIALOG_DISMISS,
    ops::AGENT_PERMISSION,
    ops::LANES_RESTART_SERVICE,
    ops::ACCOUNTS_LOGIN,
];

pub const CONTROL_OPS: [&str; 8] = [
    ops::SESSION_STOP,
    ops::SESSION_REMOVE,
    ops::SESSION_NEW,
    ops::FOLDER_TRUST,
    ops::SESSION_MOVE,
    ops::SESSION_COMMAND,
    ops::LANES_RESTART_SERVICE,
    ops::ACCOUNTS_LOGIN,
];

pub const TOPICS: [&str; 2] = [topics::PROMPTS, topics::SETTINGS];

pub trait Room: Send + Sync {
    fn publish(&self, topic: &str, event: &str, data: &Value);
    fn publish_to(&self, _owner: &str, _topic: &str, _event: &str, _data: &Value) {}
    fn publish_by_tier(&self, topic: &str, event: &str, _app: &Value, agents: &Value) {
        self.publish(topic, event, agents);
    }
    fn turned_off(&self) -> Vec<String> {
        Vec::new()
    }
    fn can_answer(&self) -> bool;
    fn can_follow(&self, topic: &str) -> bool;
    fn followed(&self, topic: &str) -> bool {
        self.can_follow(topic)
    }
    fn can_answer_prompts(&self) -> bool {
        self.can_answer()
    }
    fn follow_prompts(&self, _node: &str, _lease_ms: u64) {}
    fn attach_prompt_push(&self, _push: Arc<dyn crate::cluster_forward::PromptPush>) {}
}

pub trait Attacher: Send + Sync {
    fn attach(&self, job: &str, config_dir: Option<&str>) -> Result<Box<dyn Pty + Send>, ApiError>;
    fn screen_check(&self) -> &dyn ScreenCheck;
}

pub struct NoTerminal;

impl Attacher for NoTerminal {
    fn attach(
        &self,
        _job: &str,
        _config_dir: Option<&str>,
    ) -> Result<Box<dyn Pty + Send>, ApiError> {
        Err(unimplemented("this daemon types into no session"))
    }
    fn screen_check(&self) -> &dyn ScreenCheck {
        &notchling_engine::reply::exec::Markers
    }
}

fn unimplemented(message: &str) -> ApiError {
    ApiError::new(ErrorCode::Unimplemented, message)
}

pub fn forbidden(message: &str) -> ApiError {
    ApiError::new(ErrorCode::Forbidden, message)
}

pub fn switch_off(name: &str, message: &str) -> ApiError {
    forbidden(message)
        .with_reason("switch_off")
        .with_field("switch", json!(name))
        .with_field(
            "ask",
            json!({"command": "notchling ask -- …", "kind": "ask"}),
        )
}

pub fn bad(message: impl Into<String>) -> ApiError {
    ApiError::bad_request(message)
}

pub(crate) fn broad_folder(real: &std::path::Path, home: &std::path::Path) -> bool {
    let home = std::fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    real.parent().is_none() || real == home
}

pub type Pause = Box<dyn Fn(u64) + Send + Sync>;

struct NoLaunch;

impl Launcher for NoLaunch {
    fn run(&self, _command: &Command, _timeout: Duration) -> Result<LaunchOutput, LaunchError> {
        Err(LaunchError::Unsupported)
    }
    fn run_pty(&self, _script: &PtyScript) -> Result<bool, LaunchError> {
        Err(LaunchError::Unsupported)
    }
}

pub(crate) type StatusRead = Arc<dyn Fn(&Roots, &str) -> Option<String> + Send + Sync>;

pub type Holds = Arc<dyn Fn(&str) -> bool + Send + Sync>;

pub struct ActingOps {
    pub(crate) acting: Arc<Acting>,
    pub(crate) prompts: PromptStore,
    pub sessions: Arc<Mutex<Value>>,
    pub roots: Roots,
    pub room: Arc<dyn Room>,
    pub(crate) attacher: Box<dyn Attacher>,
    pub(crate) launcher: Arc<dyn Launcher>,
    pub(crate) supervisors: Arc<dyn Supervisors>,
    pub(crate) pause: Pause,
    typing: TypingLocks,
    pub(crate) respawns: crate::outbox_respawn::Respawns,
    pub(crate) tick: Duration,
    exit_wait_ms: AtomicU64,
    pub(crate) parent_of: Parents,
    stopping: Mutex<HashMap<String, Instant>>,
    pub(crate) refused: Mutex<HashMap<PathBuf, Instant>>,
    pub(crate) agy: OnceLock<Arc<AgyOps>>,
    pub(crate) codex: OnceLock<Arc<CodexOps>>,
    pub(crate) agents: OnceLock<Arc<crate::agent_runner::AgentHosts>>,
    catalog: OnceLock<Arc<CatalogService>>,
    outbox: OnceLock<Arc<OutboxOps>>,
    chrome: OnceLock<Arc<crate::chrome_ops::ChromeOps>>,
    reload: OnceLock<Arc<crate::reload_ops::ReloadOps>>,
    pub(crate) login: OnceLock<Arc<dyn crate::cluster_logins::LoginEnv>>,
    main_holds: OnceLock<Holds>,
    pub(crate) agent_data: Option<PathBuf>,
    screen_file: Option<PathBuf>,
    pub(crate) agent_home: Option<(PathBuf, PathBuf)>,
    pub(crate) reply_screen_file: Option<PathBuf>,
    pub(crate) attempts: crate::reply_attempts::Attempts,
    pub(crate) events: Option<Events>,
    status: StatusRead,
    pub(crate) over: JobsOver,
}

impl ActingOps {
    pub fn new(
        acting: Arc<Acting>,
        sessions: Arc<Mutex<Value>>,
        roots: Roots,
        room: Arc<dyn Room>,
        attacher: Box<dyn Attacher>,
    ) -> ActingOps {
        let over = JobsOver::new(roots.clone());
        ActingOps {
            acting,
            prompts: PromptStore::default(),
            sessions,
            roots,
            room,
            attacher,
            launcher: Arc::new(NoLaunch),
            supervisors: Arc::new(NoSupervisors),
            pause: Box::new(|ms| std::thread::sleep(Duration::from_millis(ms))),
            typing: TypingLocks::new(),
            respawns: crate::outbox_respawn::Respawns::default(),
            tick: Duration::from_millis(250),
            exit_wait_ms: AtomicU64::new(EXIT_WAIT.as_millis() as u64),
            parent_of: Box::new(crate::hook::parent_pid),
            stopping: Mutex::new(HashMap::new()),
            refused: Mutex::new(HashMap::new()),
            agy: OnceLock::new(),
            codex: OnceLock::new(),
            agents: OnceLock::new(),
            catalog: OnceLock::new(),
            outbox: OnceLock::new(),
            chrome: OnceLock::new(),
            reload: OnceLock::new(),
            login: OnceLock::new(),
            main_holds: OnceLock::new(),
            agent_data: None,
            screen_file: None,
            agent_home: None,
            reply_screen_file: None,
            attempts: crate::reply_attempts::Attempts::default(),
            events: None,
            over,
            status: Arc::new(|roots, job| fresh::job_status(roots, &Probes::from_proc(), job)),
        }
    }

    pub(crate) fn job_status(&self, job: &str) -> Option<String> {
        (self.status)(&self.roots, job)
    }

    pub(crate) fn job_tasks(&self, job: &str) -> Option<u32> {
        fresh::job_tasks(
            &self.roots,
            &Probes::from_proc(),
            job,
            &notchling_engine::control::job_state_path(&self.roots, job),
        )
    }

    #[cfg(any(test, feature = "testkit"))]
    pub(crate) fn with_status_reader(mut self, status: StatusRead) -> ActingOps {
        self.status = status;
        self
    }

    pub fn with_screen_file(mut self, file: PathBuf) -> ActingOps {
        self.screen_file = Some(file);
        self
    }

    pub fn with_reply_screen_file(mut self, file: PathBuf) -> ActingOps {
        self.reply_screen_file = Some(file);
        self
    }

    pub fn acting_switch(&self) -> Arc<Acting> {
        self.acting.clone()
    }

    pub fn attach_agy(&self, agy: Arc<AgyOps>) {
        let _ = self.agy.set(agy);
    }

    pub fn attach_codex(&self, codex: Arc<CodexOps>) {
        let _ = self.codex.set(codex);
    }

    pub fn attach_catalog(&self, catalog: Arc<CatalogService>) {
        let _ = self.catalog.set(catalog);
    }

    pub fn attach_chrome(&self, chrome: Arc<crate::chrome_ops::ChromeOps>) {
        let _ = self.chrome.set(chrome);
    }

    pub(crate) fn chrome(&self) -> Option<&Arc<crate::chrome_ops::ChromeOps>> {
        self.chrome.get()
    }

    pub fn attach_reload(&self, reload: Arc<crate::reload_ops::ReloadOps>) {
        let _ = self.reload.set(reload);
    }

    pub fn reload(&self) -> Option<&Arc<crate::reload_ops::ReloadOps>> {
        self.reload.get()
    }

    fn next_turn_report(&self, op: &str, args: &Value) -> Option<Value> {
        match op {
            notchling_local_api::ops::CODEX_CHROME => {
                self.codex.get().and_then(|c| c.chrome_report(args))
            }
            _ => None,
        }
    }

    fn chrome_state(&self, args: &Value) -> Result<Value, ApiError> {
        let id = text_arg(args, "id")?;
        let tool =
            crate::every_session::tool_of(id).ok_or_else(crate::every_session::unknown_tool)?;
        let own = notchling_engine::contract::Tool::parse(tool)
            .and_then(notchling_engine::contract::chrome::adapter)
            .filter(|a| a.next_turn_op.is_some());
        if let Some(adapter) = own {
            return self
                .next_turn_report(adapter.next_turn_op.unwrap_or_default(), args)
                .ok_or_else(|| bad("No such session."));
        }
        let agent = self.agent(args)?;
        let ack = args.get("ack").and_then(Value::as_bool).unwrap_or(false);
        let chrome = self
            .chrome()
            .ok_or_else(|| ApiError::internal("Chrome is not wired".to_string()))?;
        Ok(chrome.state(&agent, ack))
    }

    pub fn attach_outbox(&self, outbox: Arc<OutboxOps>) {
        let _ = self.outbox.set(outbox);
    }

    pub fn outbox(&self) -> Option<&Arc<OutboxOps>> {
        self.outbox.get()
    }

    pub fn attach_main_holds(&self, holds: Holds) {
        let _ = self.main_holds.set(holds);
    }

    pub(crate) fn main_holds(&self, account: &str) -> bool {
        self.main_holds.get().is_some_and(|holds| holds(account))
    }

    pub fn attach_login(&self, login: Arc<dyn crate::cluster_logins::LoginEnv>) {
        let _ = self.login.set(login);
    }

    pub fn catalog(&self) -> &CatalogService {
        self.catalog
            .get_or_init(|| Arc::new(CatalogService::built_in()))
    }

    #[cfg(any(test, feature = "testkit"))]
    pub fn age_stopping(&self, by: Duration) {
        age(&self.stopping, by);
    }

    #[cfg(any(test, feature = "testkit"))]
    pub fn age_refusals(&self, by: Duration) {
        age(&self.refused, by);
    }

    pub fn with_agent_home(mut self, home: PathBuf, trash: PathBuf) -> ActingOps {
        self.agent_home = Some((home, trash));
        self
    }

    pub fn with_launcher(mut self, launcher: Arc<dyn Launcher>, pause: Pause) -> ActingOps {
        self.launcher = launcher;
        self.pause = pause;
        self
    }

    pub fn with_supervisors(mut self, supervisors: Arc<dyn Supervisors>) -> ActingOps {
        self.supervisors = supervisors;
        self
    }

    pub fn with_agent_data(mut self, data_dir: PathBuf) -> ActingOps {
        self.agent_data = Some(data_dir);
        self
    }

    pub fn is_on(&self) -> bool {
        self.acting.is_on()
    }

    pub fn prompts(&self) -> &PromptStore {
        &self.prompts
    }

    fn prompts_mine(&self) -> Value {
        let Some(session) = bound_identity()
            .filter(|who| who.verified)
            .and_then(|who| who.session)
        else {
            return json!({"rows": [], "reason": "no_session"});
        };
        let mut list: Vec<Value> = self
            .prompts
            .list()
            .iter()
            .filter(|prompt| prompt.session_id == session)
            .map(Prompt::to_json)
            .collect();
        if let Some(agy) = self.agy.get() {
            list.extend(
                agy.prompts()
                    .into_iter()
                    .filter(|p| p["sessionId"].as_str() == Some(session.as_str())),
            );
        }
        json!({"rows": fit_list(list)})
    }

    pub fn prompt_session(&self, id: &str) -> Option<String> {
        self.prompts.get(id).map(|prompt| prompt.session_id)
    }

    pub fn close(&self) {
        for prompt in self.prompts.close() {
            self.resolved(&prompt, "pass", "stopping");
        }
    }

    pub fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::SETTINGS_SET_ACTING | ops::PROMPTS_LIST => Some(OpSpec::APP),
            ops::AGENT_STATE | ops::AGENT_TRUST | ops::AGENT_SET_OPTION => Some(OpSpec::APP),
            ops::SETTINGS_GET_ACTING | ops::PROMPTS_MINE => Some(OpSpec::AGENT_READ),
            ops::SESSION_QUESTION | ops::SESSION_RELOAD => Some(OpSpec::AGENT_ACTS),
            ops::HOOK_REQUEST => Some(OpSpec::AGENT_HOOK),
            ops::SESSION_SHELL_OUTPUT
            | ops::SESSION_DIALOG
            | ops::SESSION_CHROME
            | ops::SESSION_RELOAD_STATE => Some(OpSpec::APP),
            op if ACTING_OPS.contains(&op) => Some(OpSpec::APP),
            _ => None,
        }
    }

    pub fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        if ACTING_OPS.contains(&op) && !self.acting.is_on() {
            if op == ops::SESSION_REPLY {
                self.note_acting_off(args, who(caller, args).via);
            }
            return Err(switch_off("acting", ACTING_OFF));
        }
        match op {
            ops::SETTINGS_GET_ACTING => Ok(json!({"acting": self.acting.is_on()})),
            ops::SETTINGS_SET_ACTING => self.set_acting(args),
            ops::PROMPTS_LIST => {
                let mut list: Vec<Value> =
                    self.prompts.list().iter().map(Prompt::to_json).collect();
                if let Some(agy) = self.agy.get() {
                    list.extend(agy.prompts());
                }
                if let Some(agents) = self.agents.get() {
                    list.extend(agents.prompts());
                }
                Ok(Value::Array(fit_list(list)))
            }
            ops::PROMPTS_MINE => Ok(self.prompts_mine()),
            ops::AGENT_STATE => self.agent_state(args),
            ops::AGENT_TRUST => self.agent_trust(args),
            ops::AGENT_PERMISSION => self.agent_permission(caller, args),
            ops::AGENT_SET_OPTION => self.agent_set_option(args),
            ops::SESSION_QUESTION => self.question(caller, args),
            ops::SESSION_SHELL_OUTPUT => self.shell_output(caller, args),
            ops::SESSION_DIALOG => self.dialog(caller, args),
            ops::SESSION_DIALOG_PICK => self.dialog_pick(caller, args),
            ops::SESSION_DIALOG_DISMISS => self.dialog_dismiss(caller, args),
            ops::SESSION_CHROME => {
                app_only(caller)?;
                self.chrome_state(args)
            }
            ops::SESSION_RELOAD => self.reload_call(caller, args),
            ops::SESSION_RELOAD_STATE => {
                app_only(caller)?;
                self.reload_state(args)
            }
            ops::HOOK_REQUEST => self.hook_request(caller, args),
            ops::SESSION_REPLY => self.reply(caller, args),
            ops::SESSION_HELD_DISCARD => self.held_discard(args),
            ops::SESSION_PERMISSION => self.permission(caller, args),
            ops::SESSION_ANSWER => self.answer(caller, args),
            ops::SESSION_INTERRUPT | ops::SESSION_TAKE_BACK => self.controlled(caller, op, args),
            op if CONTROL_OPS.contains(&op) => self.controlled(caller, op, args),
            _ => Err(ApiError::internal(format!("{op} has no handler"))),
        }
    }

    fn set_acting(&self, args: &Value) -> Result<Value, ApiError> {
        let on = args
            .get("on")
            .and_then(Value::as_bool)
            .ok_or_else(|| bad("settings.set_acting takes {\"on\": true|false}"))?;
        self.acting.set(on);
        self.note_acting(on, args);
        if !on {
            for prompt in self.prompts.drain() {
                self.resolved(&prompt, "pass", "acting_off");
            }
            if let Some(agy) = self.agy.get() {
                agy.acting_off();
            }
            if let Some(codex) = self.codex.get() {
                codex.acting_off();
            }
            if let Some(agents) = self.agents.get() {
                agents.acting_off();
            }
        }
        let data = json!({"acting": on});
        self.room
            .publish(topics::SETTINGS, topics::ACTING_CHANGED, &data);
        self.room.publish(
            topics::SETTINGS,
            topics::SWITCH_CHANGED,
            &crate::switches::changed("acting", on, args),
        );
        Ok(data)
    }

    pub fn agents_now(&self) -> Vec<Agent> {
        let list = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        list.as_array()
            .map(|rows| {
                rows.iter()
                    .filter_map(|r| serde_json::from_value(r.clone()).ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn agents_fresh(&self) -> Vec<Agent> {
        let listed = self.agents_now();
        let mut rows = agents_on_disk(&self.roots, &crate::process_facts::process);
        rows.retain_mut(|row| match listed.iter().find(|a| a.id == row.id) {
            Some(known) => {
                row.name.clone_from(&known.name);
                true
            }
            None => row.group != AgentGroup::Completed || row.at_prompt,
        });
        let ended = listed.into_iter().filter(|a| {
            matches!(a.target, AgentTarget::Resume { .. }) && !rows.iter().any(|r| r.id == a.id)
        });
        let ended: Vec<Agent> = ended.collect();
        rows.extend(ended);
        rows
    }

    pub(crate) fn job_runs(&self, job: &str) -> bool {
        fresh::job_runs(&self.roots, &crate::process_facts::process, job)
    }

    pub(crate) fn runs_already(&self, job: &JobMove) -> bool {
        self.job_runs(&job.job_id)
            || self.conversation_runs(&job.agent_id)
            || self.conversation_runs(&job.conversation)
    }

    pub(crate) fn conversation_runs(&self, id: &str) -> bool {
        fresh::conversation_runs(&self.roots, &crate::process_facts::process, id)
    }

    pub fn set_exit_wait(&self, wait: Duration) {
        self.exit_wait_ms
            .store(wait.as_millis() as u64, Ordering::SeqCst);
    }

    pub(crate) fn still_exiting(&self, mut jobs: Vec<String>, most: Duration) -> Vec<String> {
        let wait = Duration::from_millis(self.exit_wait_ms.load(Ordering::SeqCst));
        let until = Instant::now() + wait.min(most);
        loop {
            jobs.retain(|job| self.job_runs(job));
            if jobs.is_empty() || Instant::now() >= until {
                return jobs;
            }
            (self.pause)(EXIT_POLL_MS);
        }
    }

    pub(crate) fn typing_locks(&self) -> &TypingLocks {
        &self.typing
    }

    pub(crate) fn attach(&self, agent: &Agent) -> Result<Box<dyn Pty + Send>, ApiError> {
        let AgentTarget::Job(job) = &agent.target else {
            return Err(bad("this session takes no replies"));
        };
        let config_dir = config_dir_for_job(&self.roots, job).or_else(|| agent.config_dir.clone());
        self.attacher.attach(job, config_dir.as_deref())
    }

    fn typing_lock(&self, agent: &Agent) -> Arc<Mutex<()>> {
        self.typing_locks().for_job(&typing_key(agent))
    }

    fn fresh_of(&self, current: &Agent) -> Agent {
        self.agents_now()
            .into_iter()
            .find(|a| a.id == current.id)
            .unwrap_or_else(|| current.clone())
    }

    fn try_locked<R>(&self, agent: &Agent, then: impl FnOnce(&Agent) -> R) -> Option<R> {
        let lock = self.typing_lock(agent);
        let one = match lock.try_lock() {
            Ok(one) => one,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return None,
        };
        let fresh = self.fresh_of(agent);
        if typing_key(&fresh) != typing_key(agent) {
            return None;
        }
        let result = then(&fresh);
        drop(one);
        Some(result)
    }

    pub(crate) fn locked<R>(&self, agent: &Agent, then: impl FnOnce(&Agent) -> R) -> R {
        let mut current = agent.clone();
        loop {
            let lock = self.typing_lock(&current);
            let one = lock.lock().unwrap_or_else(|e| e.into_inner());
            let fresh = self.fresh_of(&current);
            if typing_key(&fresh) == typing_key(&current) {
                let result = then(&fresh);
                drop(one);
                return result;
            }
            drop(one);
            current = fresh;
        }
    }

    pub fn agent(&self, args: &Value) -> Result<Agent, ApiError> {
        let id = text_arg(args, "id")?;
        let list = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let row = list
            .as_array()
            .and_then(|rows| rows.iter().find(|r| r.get("id") == Some(&json!(id))))
            .ok_or_else(|| bad(format!("no session {id}")))?;
        serde_json::from_value(row.clone()).map_err(|e| ApiError::internal(e.to_string()))
    }

    pub(crate) fn play(
        &self,
        agent: &Agent,
        plan: &Plan,
        log: &mut dyn QueueLog,
    ) -> Result<Outcome, PlayError> {
        self.locked(agent, |agent| self.play_locked(agent, plan, log, None))
    }

    pub(crate) fn play_locked(
        &self,
        agent: &Agent,
        plan: &Plan,
        log: &mut dyn QueueLog,
        keep: Option<&Expected>,
    ) -> Result<Outcome, PlayError> {
        self.play_inner(agent, plan, log, keep, None)
    }

    fn play_inner(
        &self,
        agent: &Agent,
        plan: &Plan,
        log: &mut dyn QueueLog,
        keep: Option<&Expected>,
        at_prompt: Option<&dyn Fn() -> bool>,
    ) -> Result<Outcome, PlayError> {
        if plan.is_empty() {
            return Ok(Outcome::default());
        }
        let job = match &agent.target {
            AgentTarget::Job(job) if agent.can_reply() => job.clone(),
            _ => return Err(bad("this session takes no replies").into()),
        };
        let config_dir = config_dir_for_job(&self.roots, &job).or_else(|| agent.config_dir.clone());
        let pty = self
            .attacher
            .attach(&job, config_dir.as_deref())
            .map_err(|err| PlayError { err })?;
        let mut trail = Vec::new();
        let began = now_ms();
        let clearing = Clearing {
            earlier: match plan.reply_text() {
                Some(_) => self.attempts.recent(&agent.id, began),
                None => Vec::new(),
            },
            any: false,
        };
        let base = self.attacher.screen_check();
        let guarded = at_prompt.map(|still| screen::AtPrompt { inner: base, still });
        let check: &dyn ScreenCheck = match &guarded {
            Some(guarded) => guarded,
            None => base,
        };
        let mut pty = pty;
        let played = execute_suggesting(
            plan,
            pty.as_mut(),
            check,
            log,
            &mut trail,
            &clearing,
            agent.suggested_reply.as_deref(),
        );
        if let (Err(failure), Some(expect), Some(file)) = (&played, keep, &self.screen_file) {
            if failure.is_permission_refusal() {
                let head = [
                    format!("request: {}: {}", expect.tool, expect.summary),
                    format!("refused: {failure}"),
                ];
                keep_screen(file, &head, &pty.screen());
            }
        }
        let reply = plan.reply_chars().zip(self.reply_screen_file.as_ref());
        if let (Err(failure), Some((chars, file))) = (&played, reply) {
            if !matches!(failure, Failure::Pty(_)) {
                let head = crate::reply_screen::head(&job, failure, chars, pty.cursor(), &trail);
                crate::reply_screen::keep(file, &job, failure, &head, &pty.screen(), now_ms());
            }
        }
        if let Some(text) = plan.reply_text() {
            match &played {
                Ok(_) => self.attempts.forget(&agent.id),
                Err(Failure::NotCleared | Failure::Pty(_)) => {}
                Err(_) => self.attempts.note(&agent.id, text, began),
            }
        }
        let in_box = match (&played, plan.reply_text()) {
            (Err(Failure::NotCleared), Some(_)) => {
                input_box::typed_text_shaded(&pty.screen(), pty.cursor(), &pty.shades())
            }
            _ => None,
        };
        played.map_err(|f| {
            let f = f.or_login_in(agent.transcript_path.as_deref());
            let mut err = ApiError::new(ErrorCode::Failed, f.to_string());
            if f == Failure::NotCleared && plan.reply_text().is_some() {
                let mut data = json!({"why": "not_cleared"});
                if let Some(text) = in_box {
                    data["box"] = json!(shown_box(&text));
                }
                err = err.with_data(data);
            }
            PlayError { err }
        })
    }

    fn controlled(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        if op == ops::SESSION_COMMAND
            && args
                .get("command")
                .and_then(Value::as_str)
                .is_some_and(notchling_engine::chrome::command::is_chrome)
        {
            app_only(caller)?;
        }
        let target = self.target_of(op, args);
        let by_agent = caller.tier == Tier::Agent;
        if let (true, Some(target)) = (by_agent, &target) {
            if !self.note_control(target, DoneOrFailed::Done, true) {
                return Err(log_down());
            }
        }
        let result = match op {
            ops::SESSION_INTERRUPT => self.interrupt(args),
            ops::SESSION_TAKE_BACK => self.take_back(args),
            _ => self.control(caller, op, args),
        };
        if let Some(target) = &target {
            match (&result, by_agent) {
                (Ok(_), false) => {
                    self.note_control(target, DoneOrFailed::Done, false);
                }
                (Err(_), _) => {
                    self.note_control(target, DoneOrFailed::Failed, false);
                }
                _ => {}
            }
        }
        result
    }

    fn interrupt(&self, args: &Value) -> Result<Value, ApiError> {
        let id = text_arg(args, "id")?.to_string();
        if crate::outbox_ops::is_hosted_row(&id) {
            return self.hosts()?.interrupt(&id);
        }
        let first = self.agent(args)?;
        self.locked(&first, |agent| {
            let working = agent.group == AgentGroup::Working;
            {
                let mut marks = self.stopping.lock().unwrap_or_else(|e| e.into_inner());
                marks.retain(|_, at| at.elapsed() < STOPPING_FOR);
                if working && marks.contains_key(&id) {
                    return Ok(json!({"sent": false, "stopping": true}));
                }
            }
            let plan = plan::interrupt(working).map_err(|e| match e {
                PlanError::NotWorking => bad(
                    "the session isn't working, so there's nothing to stop (Esc on an idle session opens rewind)",
                ),
            })?;
            self.play_locked(agent, &plan, &mut NoLog, None)?;
            self.stopping
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, Instant::now());
            Ok(json!({"sent": true}))
        })
    }

    fn take_back(&self, args: &Value) -> Result<Value, ApiError> {
        let id = text_arg(args, "id").unwrap_or_default();
        if let Some(taken) = crate::outbox_ops::take_back_held(self.outbox(), id)? {
            return Ok(taken);
        }
        let agent = self.agent(args)?;
        if self.has_ended(&agent) {
            return Err(bad("nothing is queued"));
        }
        let transcript = agent
            .transcript_path
            .clone()
            .ok_or_else(|| bad("this session has no transcript to read its queue from"))?;
        let mut queued = notchling_engine::transcript::conversation::read(&transcript).queued;
        let latest = queued.pop().ok_or_else(|| bad("nothing is queued"))?;
        let mut log = TranscriptLog::new(&transcript);
        let outcome = self.play(&agent, &plan::take_back(&latest, &queued), &mut log)?;
        Ok(json!({"taken": outcome.taken}))
    }

    pub(crate) fn held(&self, args: &Value) -> Result<Option<Prompt>, ApiError> {
        Ok(self.prompts.get(text_arg(args, "id")?))
    }

    pub(crate) fn held_for_reading(&self, args: &Value) -> Result<Option<Prompt>, ApiError> {
        if let Some(prompt) = self.held(args)? {
            return Ok(Some(prompt));
        }
        let Ok(agent) = self.agent(args) else {
            return Ok(None);
        };
        Ok(agent
            .session_id()
            .and_then(|s| self.prompts.for_session(&s, Kind::Question)))
    }
}

#[path = "screen.rs"]
mod screen;

pub(crate) fn answer_of(decision: &str) -> AnswerKind {
    match decision {
        "always" => AnswerKind::AllowAlways,
        "deny" => AnswerKind::Deny,
        _ => AnswerKind::AllowOnce,
    }
}

pub(crate) fn typed_or_picked(answers: &Value) -> AnswerKind {
    if answers
        .as_array()
        .is_some_and(|list| list.iter().any(Value::is_string))
    {
        AnswerKind::Typed
    } else {
        AnswerKind::Picked
    }
}

pub(crate) struct NoLog;

impl QueueLog for NoLog {
    fn mark(&mut self) {}
    fn popped_all(&mut self, _text: &str) -> bool {
        false
    }
}

pub use notchling_engine::outbox::BOX_SHOWN_MAX;

pub(crate) fn shown_box(text: &str) -> String {
    match text.char_indices().nth(BOX_SHOWN_MAX) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

pub(crate) fn text_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, ApiError> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| bad(format!("{key} is needed")))
}

pub(crate) fn expect_arg(args: &Value) -> Result<Expected, ApiError> {
    let expect = args
        .get("expect")
        .filter(|e| e.is_object())
        .ok_or_else(|| bad("expect is {\"tool\", \"summary\"}"))?;
    let tool = expect
        .get("tool")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .ok_or_else(|| bad("expect.tool is needed"))?;
    let summary = match expect.get("summary") {
        None | Some(Value::Null) => "",
        Some(Value::String(s)) => s.as_str(),
        Some(_) => return Err(bad("expect.summary is a text")),
    };
    Ok(Expected {
        tool: tool.to_string(),
        summary: summary.to_string(),
    })
}

pub(crate) fn question_arg(args: &Value) -> Result<PendingQuestion, ApiError> {
    let items = args
        .get("question")
        .and_then(|q| q.get("items"))
        .and_then(Value::as_array)
        .ok_or_else(|| bad("no question is held for this session; pass the question read with session.question"))?;
    let strings = |v: Option<&Value>| -> Vec<String> {
        v.and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default()
    };
    let items = items
        .iter()
        .map(|i| QuestionItem {
            header: i.get("header").and_then(Value::as_str).unwrap_or("").into(),
            question: i
                .get("question")
                .and_then(Value::as_str)
                .unwrap_or("")
                .into(),
            options: strings(i.get("options")),
            details: strings(i.get("details")),
            multi_select: i
                .get("multiSelect")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
        .collect();
    Ok(PendingQuestion {
        tool_use_id: "screen".into(),
        items,
    })
}

#[cfg(any(test, feature = "testkit"))]
pub fn age<K>(marks: &Mutex<HashMap<K, Instant>>, by: Duration) {
    for at in marks.lock().unwrap_or_else(|e| e.into_inner()).values_mut() {
        *at = at.checked_sub(by).unwrap_or(*at);
    }
}

#[cfg(test)]
pub use crate::outbox_testkit::now_ms;
#[cfg(not(test))]
pub use notchling_engine::reply::popall::now_ms;

fn typing_key(agent: &Agent) -> String {
    match &agent.target {
        AgentTarget::Job(job) => job.clone(),
        _ => agent.id.clone(),
    }
}

fn app_only(caller: &Caller) -> Result<(), ApiError> {
    if caller.tier == Tier::App && caller.client == ClientKind::App {
        Ok(())
    } else {
        Err(forbidden("Chrome is changed from the app only"))
    }
}
