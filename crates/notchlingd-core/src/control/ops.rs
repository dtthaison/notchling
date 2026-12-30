use crate::acting::ACTING_OFF;
use crate::acting_ops::{bad, now_ms, switch_off, text_arg, ActingOps, ONE_EXIT_WAIT};
use crate::catalog_ops::CatalogService;
use crate::outbox_ops::{SendArgs, NO_SESSION};
use crate::outbox_respawn::{Respawned, Start};
use notchling_engine::control::grant_value::GrantValue;
use notchling_engine::control::run::is_untrusted;
use notchling_engine::control::session::home_of;
use notchling_engine::control::{
    claude_json_for, plan_move, plan_move_with, plan_new_session, plan_remove, plan_respawn,
    plan_resume_on, plan_stop, plan_trust_folder, restart_service, ControlError, Kept, NewSession,
    Outcome, Plan, PlanError, ResumeError, Step, LOGIN_TOKEN_VAR,
};
use notchling_engine::delegate::agy_trust::claude_trusts;
use notchling_engine::lanes::{take_turn, Turn, TURN_WAIT};
use notchling_engine::limits::renew::renew_command;
use notchling_engine::outbox::Via;
use notchling_engine::sessions::fresh::{self, Later, Over};
use notchling_engine::sessions::history;
use notchling_engine::sessions::lanes::{lane_at_path, read_lanes};
use notchling_engine::sessions::{config_dir_for_job, Agent, AgentTarget, Lane};
use notchling_engine::tools::notchling_agent::remove::{self as agent_remove, Refusal};
use notchling_engine::tools::past;
use notchling_local_api::{ops, topics, ApiError, Caller, ClientKind, ErrorCode};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const TRUST_WINDOW: Duration = Duration::from_secs(10 * 60);
pub const SIGNED_OUT: &str = "worker_claude_signed_out";
pub const DAEMON_AUTH: &str = "daemon_auth";
const SIGNED_OUT_TEXT: &str =
    "Claude Code isn't signed in on this machine. Sign in there, then dispatch again.";
const STATUS_WAIT: Duration = Duration::from_secs(15);
const FIRST_MESSAGE_TRIES: u32 = 20;
const FIRST_MESSAGE_GAP_MS: u64 = 250;

#[cfg(any(test, feature = "testkit"))]
const _: () = assert!(
    notchling_cluster::core::START_CALL_MS
        > notchling_engine::control::session::START_STOP_TIMEOUT_SECS * 1000
            + STATUS_WAIT.as_millis() as u64
            + FIRST_MESSAGE_TRIES as u64 * FIRST_MESSAGE_GAP_MS
);

const LOGIN_FOLDER: &str = "login-sessions";
const LOGIN_NEXT: &str = "The session is open. /login opens a menu, which a background session cannot show: open the session in a terminal and run /login there.";
const LOGIN_NO_FOLDER: &str = "There is no folder to sign in from.";
const FIRST_MESSAGE_LOST: &str =
    "The session started but its first message wasn't queued. Send it with notchling session reply.";

fn first_message<'a>(caller: &Caller, args: &'a Value) -> Option<&'a str> {
    if caller.client != ClientKind::Node {
        return None;
    }
    args.get("text")
        .and_then(Value::as_str)
        .filter(|t| !t.trim().is_empty())
}

pub(crate) fn kept_refusal(kept: &Kept) -> ApiError {
    let message = match &kept.worktree {
        Some(worktree) => notchling_locale::chat::remove_kept(worktree, &kept.why),
        None => notchling_locale::chat::remove_kept_no_worktree(&kept.why),
    };
    let refusal = ApiError::new(ErrorCode::Failed, message)
        .with_reason("kept")
        .with_field("why", json!(kept.why));
    match &kept.worktree {
        Some(worktree) => refusal.with_field("worktree", json!(worktree)),
        None => refusal,
    }
}

pub const MOVING: &str = "moving";

pub(crate) fn still_moving() -> ApiError {
    ApiError::new(
        ErrorCode::Failed,
        notchling_locale::accounts::sessions_moving(),
    )
    .with_reason(MOVING)
}

pub(crate) fn starting() -> ApiError {
    ApiError::new(
        ErrorCode::Failed,
        notchling_locale::chat::session_resume_slow(),
    )
    .with_reason(MOVING)
}

fn not_starting(turn: &Turn, agent: &Agent) -> Result<(), ApiError> {
    match &agent.target {
        AgentTarget::Job(job) if turn.claimed(job) => Err(starting()),
        _ => Ok(()),
    }
}

impl ActingOps {
    fn not_being_resumed(&self, agent: &Agent) -> Result<(), ApiError> {
        match &agent.target {
            AgentTarget::Job(job) if !self.job_runs(job) => {
                not_starting(&self.moves_turn()?, agent)?;
                if self.job_starting(job) {
                    return Err(starting());
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

fn failed(e: ControlError) -> ApiError {
    match e {
        ControlError::Kept(kept) => kept_refusal(&kept),
        other => ApiError::new(ErrorCode::Failed, other.to_string()),
    }
}

fn auth_lost(
    roots: &notchling_engine::sessions::Roots,
    dir: Option<&str>,
    e: ControlError,
) -> ApiError {
    match (&e, dir.and_then(|d| lane_at_path(roots, d))) {
        (ControlError::DaemonAuth(_), Some(lane)) => ApiError::new(
            ErrorCode::Failed,
            notchling_locale::chat::lane_service_lost(),
        )
        .with_reason(DAEMON_AUTH)
        .with_field("lane", json!(lane.name)),
        _ => failed(e),
    }
}

pub(crate) fn went_on(later: &Later) -> ApiError {
    bad(notchling_locale::chat::session_resume_continued(
        &later.name,
    ))
    .with_reason("usage")
    .with_field("continuedIn", json!({"id": later.id, "name": later.name}))
}

fn not_over(over: Option<Over>) -> ApiError {
    if let Some(Over::Continued(later)) = &over {
        return went_on(later);
    }
    bad(match over {
        None => ResumeError::NotResumable.message(),
        Some(Over::Unread | Over::Unsure) => notchling_locale::chat::session_resume_unsure(),
        Some(_) => ResumeError::Running.message(),
    })
    .with_reason("usage")
}

fn refused(e: PlanError) -> ApiError {
    bad(e.to_string())
}

impl ActingOps {
    fn moves_turn(&self) -> Result<Turn, ApiError> {
        take_turn(&self.roots.lanes_file, TURN_WAIT).ok_or_else(still_moving)
    }

    pub fn resume_session(&self, args: &Value) -> Result<Value, ApiError> {
        if !self.acting.is_on() {
            return Err(switch_off("acting", ACTING_OFF));
        }
        let id = text_arg(args, "id")?;
        if crate::outbox_ops::is_hosted_row(id) {
            self.hosts()?.open(id)?;
            return Ok(json!({"resumed": true, "id": id}));
        }
        let given = |key: &str| args.get(key).is_some_and(|v| !v.is_null());
        let moves = args.get("config_dir").is_some() || given("model");
        let mut turn = moves.then(|| self.moves_turn()).transpose()?;
        let mut agent = self.resumed_row(args, id)?;
        if turn.is_none() && matches!(agent.target, AgentTarget::Job(_)) {
            turn = Some(self.moves_turn()?);
            agent = self.resumed_row(args, id)?;
        }
        if let Some(turn) = &turn {
            not_starting(turn, &agent)?;
        }
        let model = match args.get("model") {
            None | Some(Value::Null) => None,
            Some(Value::String(m)) if !m.is_empty() => Some(m.as_str()),
            Some(_) => return Err(bad("model is a name")),
        };
        let elsewhere = match args.get("config_dir") {
            None => None,
            Some(_) => Some(self.config_dir_arg(args, "config_dir")?),
        };
        if let (AgentTarget::Job(_), true) = (&agent.target, model.is_some() || elsewhere.is_some())
        {
            let over = self.over.of(&agent);
            if matches!(over, Some(Over::Continued(_))) {
                return Err(not_over(over));
            }
            let to = match &elsewhere {
                Some(dir) => dir.clone(),
                None => agent.config_dir.clone(),
            };
            self.onboard_lane(to.as_deref());
            let trust = self.needs_trust(&agent.cwd, to.as_deref());
            let plan = plan_move_with(&agent, to.as_deref(), &self.roots, trust, model)
                .map_err(refused)?;
            return Ok(json!({"jobId": self.run_move(&agent, plan)?}));
        }
        let here = !agent.headless && agent.node.is_none();
        let _turn = match (&agent.target, turn) {
            (AgentTarget::Job(job), Some(turn)) if here => {
                return self.restart_job(&agent, job, turn);
            }
            (_, turn) => turn,
        };
        let plan = plan_resume_on(
            &agent,
            &self.roots,
            elsewhere.as_ref().map(Option::as_deref),
            model,
        )
        .map_err(|e| bad(e.message()).with_reason("usage"))?;
        self.onboard_lane(
            elsewhere
                .as_ref()
                .map_or(agent.config_dir.as_deref(), Option::as_deref),
        );
        match self.run_raw(&plan) {
            Ok(job) => Ok(json!({"jobId": job})),
            Err(e) => {
                let login = elsewhere
                    .as_ref()
                    .map_or(agent.config_dir.as_deref(), Option::as_deref);
                if matches!(e, ControlError::Untrusted(_)) {
                    self.claude_refused(&e.to_string(), &agent, login);
                }
                Err(auth_lost(&self.roots, login, e))
            }
        }
    }

    fn resumed_row(&self, args: &Value, id: &str) -> Result<Agent, ApiError> {
        self.agent(args).or_else(|_| {
            let sources = history::sources(&self.roots);
            history::History::new()
                .find(&sources, id)
                .map(past::agent)
                .ok_or_else(|| bad(NO_SESSION).with_reason("no_session"))
        })
    }

    fn restart_job(&self, agent: &Agent, job: &str, turn: Turn) -> Result<Value, ApiError> {
        let over = self.over.of(agent);
        if !over.as_ref().is_some_and(Over::ended) {
            return Err(self.not_restarted(job, over));
        }
        let lane = config_dir_for_job(&self.roots, job);
        let _claim = turn.claim(job, lane.as_deref()).ok_or_else(starting)?;
        drop(turn);
        self.locked(agent, |agent| self.restart_locked(agent, job))
    }

    fn restart_locked(&self, agent: &Agent, job: &str) -> Result<Value, ApiError> {
        if !self.acting.is_on() {
            return Err(switch_off("acting", ACTING_OFF));
        }
        if !matches!(&agent.target, AgentTarget::Job(now) if now == job) {
            return Err(not_over(Some(Over::Runs)));
        }
        let mut over = None;
        let before = self.saved_stop(job);
        let tried = self.respawn_if(job, &now_ms, || {
            over = self.over.of(agent);
            over.as_ref().is_some_and(Over::ended)
        });
        match tried {
            Ok(Respawned::Now | Respawned::JustBefore) => Ok(json!({"jobId": job})),
            _ if self.job_runs(job) => {
                self.forget_stop(job, before);
                self.respawns.came_up(job);
                Ok(json!({"jobId": job}))
            }
            Ok(Respawned::NotEnded) => Err(self.not_restarted(job, over)),
            Err(e) => Err(self.restart_refused(agent, e)),
        }
    }

    fn not_restarted(&self, job: &str, over: Option<Over>) -> ApiError {
        match over {
            Some(Over::Unsure) if self.job_starting(job) => starting(),
            over => not_over(over),
        }
    }

    fn restart_refused(&self, agent: &Agent, e: ControlError) -> ApiError {
        let dir = agent.config_dir.as_deref();
        let lane = dir.and_then(|d| lane_at_path(&self.roots, d));
        let why = e.to_string();
        if is_untrusted(&why) && self.claude_refused(&why, agent, dir).is_some() {
            return ApiError::new(ErrorCode::Failed, why);
        }
        match e {
            ControlError::TimedOut(_) => ApiError::new(
                ErrorCode::Failed,
                notchling_locale::chat::session_resume_slow(),
            ),
            ControlError::DaemonAuth(_) if lane.is_some() => auth_lost(&self.roots, dir, e),
            other => ApiError::new(
                ErrorCode::Failed,
                crate::outbox_respawn::shown(&other.to_string(), None),
            ),
        }
    }

    pub(crate) fn control(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
    ) -> Result<Value, ApiError> {
        match op {
            ops::SESSION_STOP => self.stop_session(caller, args),
            ops::SESSION_REMOVE => self.remove_session(args),
            ops::SESSION_NEW => self.new_session(caller, args),
            ops::FOLDER_TRUST => {
                let folder = folder_arg(args)?;
                let dir = self.config_dir_arg(args, "config_dir")?;
                let real = self.trustable(folder)?;
                self.onboard_lane(dir.as_deref());
                let plan = Plan {
                    steps: vec![Step::Pty(plan_trust_folder(folder, dir.as_deref()))],
                    outcome: Outcome::Done,
                };
                let ran = self.run_raw(&plan);
                if matches!(ran, Err(ControlError::NoTrustPrompt)) {
                    if let Some(outbox) = self.outbox() {
                        outbox.no_trust_prompt(&real);
                    }
                }
                ran.map_err(failed)?;
                self.refusals().remove(&real);
                Ok(json!({"trusted": true}))
            }
            ops::SESSION_MOVE => {
                if caller.tier != notchling_local_api::Tier::App {
                    return Err(ApiError::new(
                        ErrorCode::Forbidden,
                        "Only the Notchling app may call this.",
                    )
                    .with_reason("app_only"));
                }
                if args.get("tool").is_some_and(|v| !v.is_null())
                    || args.get("account").is_some_and(|v| !v.is_null())
                {
                    return self.move_by_account(args);
                }
                let turn = self.moves_turn()?;
                let agent = self.agent(args)?;
                not_starting(&turn, &agent)?;
                if args.get("to_config_dir").is_none() {
                    return Err(bad(
                        "to_config_dir is needed (the main login's folder or a lane's)",
                    ));
                }
                let to = self.config_dir_arg(args, "to_config_dir")?;
                self.onboard_lane(to.as_deref());
                let trust = self.needs_trust(&agent.cwd, to.as_deref());
                let plan = plan_move(&agent, to.as_deref(), &self.roots, trust).map_err(refused)?;
                Ok(json!({"jobId": self.run_move(&agent, plan)?}))
            }
            ops::SESSION_COMMAND => self.command(args),
            ops::LANES_RESTART_SERVICE => self.restart_lane_service(args),
            ops::ACCOUNTS_LOGIN => self.login_session(caller, args),
            _ => Err(ApiError::internal(format!("{op} has no handler"))),
        }
    }

    fn move_by_account(&self, args: &Value) -> Result<Value, ApiError> {
        if let Some(result) = self.codex()?.move_session_if_codex(args) {
            return result;
        }
        Err(bad("Moving that tool's sessions this way isn't supported.").with_reason("bad_value"))
    }

    fn login_session(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let account = text_arg(args, "account")?;
        let lane = read_lanes(&self.roots.lanes_file)
            .into_iter()
            .find(|lane| lane.account_id == account);
        if lane.is_none() && !self.main_holds(account) {
            return Err(bad(crate::account_asks::LOGIN_NOT_IN_USE).with_reason("not_in_use"));
        }
        let config_dir = lane.as_ref().map(|lane| lane.path.clone());
        let folder = self.login_folder(lane.as_ref(), config_dir.as_deref())?;
        let start = match &config_dir {
            Some(dir) => json!({"folder": folder, "config_dir": dir}),
            None => json!({"folder": folder}),
        };
        let trust = self.needs_trust(&folder, config_dir.as_deref());
        let mut reply = self.start_claude(caller, &start, trust)?;
        reply["lane"] = json!(lane.map(|l| l.name));
        reply["folder"] = json!(folder);
        reply["next"] = json!(LOGIN_NEXT);
        Ok(reply)
    }

    fn login_folder(
        &self,
        lane: Option<&Lane>,
        config_dir: Option<&str>,
    ) -> Result<String, ApiError> {
        let usable = |folder: &str| {
            std::fs::canonicalize(folder)
                .map(|real| real.is_dir() && !self.never_trusted(&real))
                .unwrap_or(false)
        };
        if let Some(folder) = lane.and_then(|lane| lane.folder.as_deref()) {
            if usable(folder) {
                return Ok(folder.to_string());
            }
        }
        let json =
            std::fs::read_to_string(claude_json_for(&self.roots, config_dir)).unwrap_or_default();
        let trusted = serde_json::from_str::<Value>(&json)
            .ok()
            .and_then(|root| root.get("projects").and_then(Value::as_object).cloned())
            .unwrap_or_default();
        for (folder, entry) in &trusted {
            if entry["hasTrustDialogAccepted"] == json!(true) && usable(folder) {
                return Ok(folder.clone());
            }
        }
        let data = self
            .agent_data
            .clone()
            .or_else(|| self.roots.lanes_file.parent().map(Path::to_path_buf))
            .ok_or_else(|| bad(LOGIN_NO_FOLDER))?;
        let name = lane.map(|lane| lane.name.as_str()).unwrap_or("main");
        let own = data.join(LOGIN_FOLDER).join(name);
        std::fs::create_dir_all(&own).map_err(|_| bad(LOGIN_NO_FOLDER))?;
        Ok(own.to_string_lossy().into_owned())
    }

    fn restart_lane_service(&self, args: &Value) -> Result<Value, ApiError> {
        let name = text_arg(args, "name")?;
        let lane = read_lanes(&self.roots.lanes_file)
            .into_iter()
            .find(|lane| lane.name == name)
            .ok_or_else(|| bad("No lane has that name.").with_reason("no_lane"))?;
        let no_folder = || bad("That lane has no folder.").with_reason("no_lane");
        let raw = Path::new(&lane.path);
        if !raw.is_absolute() {
            return Err(no_folder());
        }
        let dir = std::fs::canonicalize(raw).map_err(|_| no_folder())?;
        if !dir.is_dir() {
            return Err(no_folder());
        }
        let is_dir = |path: &Path| std::fs::canonicalize(path).is_ok_and(|c| c == dir);
        if is_dir(&self.roots.main_dir) || self.roots.main_dir == dir {
            return Err(no_folder());
        }
        let shared = read_lanes(&self.roots.lanes_file)
            .iter()
            .any(|other| other.name != lane.name && is_dir(Path::new(&other.path)));
        if shared {
            return Err(bad("Another lane uses that folder.").with_reason("lane_folder_shared"));
        }
        restart_service(&dir, self.launcher.as_ref(), self.supervisors.as_ref()).map_err(failed)?;
        Ok(json!({"restarted": true, "lane": lane.name}))
    }

    fn stop_session(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let id = text_arg(args, "id")?;
        let by = crate::control_stops::current_stopper(Some(caller));
        crate::control_stops::with_stopper(by.clone(), || match crate::every_session::tool_of(id) {
            None => Err(crate::every_session::unknown_tool()),
            Some("codex") => self.codex()?.stop_session(args),
            Some("antigravity") => self.agy()?.stop_session(args),
            Some("notchling") => crate::control_stops::record_stop_with(
                self.outbox().map(Arc::as_ref),
                id,
                by,
                || self.hosts()?.stop(id),
            ),
            Some(_) => {
                let agent = self.agent(args)?;
                let AgentTarget::Job(job) = &agent.target else {
                    return Err(refused(PlanError::NotAJob));
                };
                self.about_to_stop(job);
                let plan = plan_stop(&agent, &self.roots).map_err(refused)?;
                self.run_raw(&plan).map_err(|e| {
                    if !matches!(e, ControlError::TimedOut(_)) {
                        self.not_stopped(job);
                    }
                    failed(e)
                })?;
                Ok(json!({"stopped": true}))
            }
        })
    }

    fn remove_session(&self, args: &Value) -> Result<Value, ApiError> {
        let id = text_arg(args, "id")?;
        match crate::every_session::tool_of(id) {
            None => Err(crate::every_session::unknown_tool()),
            Some("codex") => self.codex()?.remove_session(args),
            Some("antigravity") => self.agy()?.remove_session(args),
            Some("notchling") => self.remove_agent_session(id),
            Some(_) => {
                let agent = self.agent(args)?;
                let plan = plan_remove(&agent, &self.roots).map_err(refused)?;
                self.run(&plan)?;
                if let Some(outbox) = self.outbox() {
                    outbox.remove_session(&agent.outbox_key());
                }
                self.room.publish(
                    topics::TOOLS,
                    topics::SESSION_CHANGED,
                    &json!({"id": agent.id, "session": agent.session_id(),
                            "row": Value::Null, "deleted": true}),
                );
                Ok(json!({"removed": true}))
            }
        }
    }

    fn codex(&self) -> Result<&crate::codex_ops::CodexOps, ApiError> {
        self.codex
            .get()
            .map(Arc::as_ref)
            .ok_or_else(|| bad(NO_SESSION).with_reason("no_session"))
    }

    fn agy(&self) -> Result<&crate::agy_ops::AgyOps, ApiError> {
        self.agy
            .get()
            .map(Arc::as_ref)
            .ok_or_else(|| bad(NO_SESSION).with_reason("no_session"))
    }

    fn remove_agent_session(&self, id: &str) -> Result<Value, ApiError> {
        let Some((home, trash)) = &self.agent_home else {
            return Err(bad(NO_SESSION).with_reason("no_session"));
        };
        let alive = |pid| notchling_engine::delegate::record::pid_alive(pid);
        let removed = match self.agents.get() {
            Some(hosts) => {
                hosts.removing(id, || agent_remove::remove_by_lock(home, trash, id, &alive))?
            }
            None => agent_remove::remove(home, trash, id, now_ms(), &alive),
        };
        match removed {
            Ok(()) => Ok(json!({"removed": true})),
            Err(Refusal::NoSession) => Err(bad(NO_SESSION).with_reason("no_session")),
            Err(Refusal::Running) => {
                Err(bad("That session is still running.").with_reason("usage"))
            }
            Err(Refusal::Failed(why)) => Err(ApiError::new(ErrorCode::Failed, why)),
        }
    }

    fn run(&self, plan: &Plan) -> Result<Option<String>, ApiError> {
        self.run_raw(plan).map_err(failed)
    }

    fn run_move(&self, agent: &Agent, plan: Plan) -> Result<Option<String>, ApiError> {
        let AgentTarget::Job(job) = &agent.target else {
            return self.run(&plan);
        };
        let moved = self.respawns.alone(job, || {
            if self.settling(job, now_ms()) {
                return Err(starting());
            }
            let new = self.move_alone(job, plan)?;
            if let Some(new) = new.as_deref().filter(|new| new != job) {
                self.respawns.renamed(job, now_ms(), new);
            }
            Ok(new)
        });
        moved.unwrap_or_else(|| Err(starting()))
    }

    fn move_alone(&self, job: &str, mut plan: Plan) -> Result<Option<String>, ApiError> {
        let start = plan.steps.pop();
        self.run(&plan)?;
        if !self
            .still_exiting(vec![job.to_string()], ONE_EXIT_WAIT)
            .is_empty()
        {
            return Err(ApiError::new(
                ErrorCode::Failed,
                notchling_locale::accounts::session_still_stopping(),
            ));
        }
        plan.steps = start.into_iter().collect();
        self.run(&plan)
    }

    pub(crate) fn respawn_guarded<R>(&self, job: &str, then: impl FnOnce() -> R) -> R {
        let lock = self.respawns.for_job(job);
        let _one = lock.lock().unwrap_or_else(|e| e.into_inner());
        then()
    }

    pub(crate) fn respawn(&self, job: &str) -> Result<Option<String>, ControlError> {
        self.respawn_guarded(job, || self.run_raw(&plan_respawn(job, &self.roots)))
    }

    pub(crate) fn respawn_if(
        &self,
        job: &str,
        now: &dyn Fn() -> i64,
        still_ended: impl FnOnce() -> bool,
    ) -> Result<Respawned, ControlError> {
        self.respawn_guarded(job, || {
            let before = self.saved_stop(job);
            if !still_ended() {
                return Ok(Respawned::NotEnded);
            }
            let stop = fresh::job_stop(&self.roots, job);
            match self.respawns.still_starting(job, now(), stop.as_ref()) {
                Some(Start::Slow(why)) => return Err(ControlError::TimedOut(why)),
                Some(Start::Ran { .. } | Start::Moved { .. }) => return Ok(Respawned::JustBefore),
                None => {}
            }
            let tried = self.run_unnoted(&plan_respawn(job, &self.roots));
            match &tried {
                Ok(_) => {
                    self.forget_stop(job, before);
                    self.respawns.ran(job, now(), stop);
                }
                Err(ControlError::TimedOut(why)) => self.respawns.out_of_time(job, now(), why),
                Err(_) => {}
            }
            tried.map(|_| Respawned::Now)
        })
    }

    pub fn job_starting(&self, job: &str) -> bool {
        self.job_starting_at(job, now_ms())
    }

    pub(crate) fn job_starting_at(&self, job: &str, now_ms: i64) -> bool {
        self.respawns.in_flight(job) || self.settling(job, now_ms)
    }

    fn start_of(&self, job: &str, now_ms: i64) -> Option<Start> {
        let stop = fresh::job_stop(&self.roots, job);
        self.respawns.still_starting(job, now_ms, stop.as_ref())
    }

    fn settling(&self, job: &str, now_ms: i64) -> bool {
        match self.start_of(job, now_ms) {
            Some(Start::Moved { .. }) => !self.job_runs(job),
            start => start.is_some(),
        }
    }

    pub(crate) fn just_moved(&self, job: &str, now_ms: i64) -> bool {
        let moved = matches!(self.start_of(job, now_ms), Some(Start::Moved { .. }));
        moved && !self.job_runs(job)
    }

    pub(crate) fn refuse_trust(&self, folder: &str) {
        if let Ok(real) = std::fs::canonicalize(folder) {
            let mut refusals = self.refusals();
            refusals.retain(|_, at| at.elapsed() < TRUST_WINDOW);
            refusals.insert(real, Instant::now());
        }
    }

    #[cfg(test)]
    pub(crate) fn forget_refusals(&self) {
        self.refusals().clear();
    }

    #[cfg(test)]
    pub(crate) fn refused_at(&self, folder: &str) -> Option<Instant> {
        let real = std::fs::canonicalize(folder).ok()?;
        self.refusals().get(&real).copied()
    }

    fn refusals(&self) -> std::sync::MutexGuard<'_, std::collections::HashMap<PathBuf, Instant>> {
        self.refused.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn onboard_lane(&self, dir: Option<&str>) {
        let Some(lane) = dir.and_then(|d| lane_at_path(&self.roots, d)) else {
            return;
        };
        let home = PathBuf::from(home_of(&self.roots));
        let store = notchling_engine::lanes::LaneStore {
            main_dir: self.roots.main_dir.clone(),
            main_config: home.join(".claude.json"),
            lanes_dir: Path::new(&lane.path)
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_default(),
            lanes_file: self.roots.lanes_file.clone(),
        };
        let _ = store.finish_onboarding(&lane);
    }

    fn new_session(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        if matches!(
            args.get("tool").and_then(Value::as_str),
            Some("agent" | "notchling")
        ) {
            return self.new_agent_session(args);
        }
        self.start_claude(caller, args, false)
    }

    fn start_claude(&self, caller: &Caller, args: &Value, trust: bool) -> Result<Value, ApiError> {
        let folder = folder_arg(args)?;
        let dir = self.config_dir_arg(args, "config_dir")?;
        self.onboard_lane(dir.as_deref());
        let flags = flags_arg(args, self.catalog())?;
        let plan = plan_new_session(&NewSession {
            folder,
            config_dir: dir.as_deref(),
            flags: &flags,
            trust,
        })
        .map_err(refused)?;
        let (plan, token) = self.with_login(caller, plan);
        match self.run_raw(&plan) {
            Ok(job) => {
                if let (Some(token), Some(job), Some(login)) = (&token, &job, self.login.get()) {
                    let _ = login.launched(job, token);
                }
                let mut reply = json!({"jobId": job});
                if let (Some(text), Some(job)) = (first_message(caller, args), &job) {
                    let queued = self.queue_first_message(job, text);
                    reply["messageQueued"] = json!(queued);
                    if !queued {
                        reply["warning"] = json!(FIRST_MESSAGE_LOST);
                    }
                }
                Ok(reply)
            }
            Err(e) => {
                if matches!(e, ControlError::Untrusted(_)) {
                    self.refuse_trust(folder);
                }
                if caller.client == ClientKind::Node
                    && token.is_none()
                    && matches!(e, ControlError::Failed(_) | ControlError::TimedOut(_))
                    && self.claude_signed_out(dir.as_deref())
                {
                    return Err(ApiError::new(ErrorCode::Failed, SIGNED_OUT_TEXT)
                        .with_reason(SIGNED_OUT)
                        .with_field("wire", json!(SIGNED_OUT)));
                }
                Err(auth_lost(&self.roots, dir.as_deref(), e))
            }
        }
    }

    fn queue_first_message(&self, job: &str, text: &str) -> bool {
        let Some(outbox) = self.outbox() else {
            return false;
        };
        let send = SendArgs {
            id: job.to_string(),
            text: text.to_string(),
            clear_box: false,
            options: None,
            via: Via::Agent,
        };
        for _ in 0..FIRST_MESSAGE_TRIES {
            match outbox.send(&send) {
                Ok(_) => return true,
                Err(e) if e.message == NO_SESSION => (self.pause)(FIRST_MESSAGE_GAP_MS),
                Err(_) => return false,
            }
        }
        false
    }

    fn claude_signed_out(&self, config_dir: Option<&str>) -> bool {
        let Ok(out) = self.launcher.run(&renew_command(config_dir), STATUS_WAIT) else {
            return false;
        };
        serde_json::from_str::<Value>(out.output.trim())
            .ok()
            .is_some_and(|status| status["loggedIn"] == json!(false))
    }

    fn with_login(&self, caller: &Caller, plan: Plan) -> (Plan, Option<GrantValue>) {
        if caller.client != ClientKind::Node {
            return (plan, None);
        }
        match self.login.get().and_then(|login| login.token()) {
            Some(token) => (
                plan.with_claude_secret_env(LOGIN_TOKEN_VAR, &token),
                Some(token),
            ),
            None => (plan, None),
        }
    }

    fn trustable(&self, folder: &str) -> Result<PathBuf, ApiError> {
        let path = Path::new(folder);
        if !path.is_absolute() {
            return Err(bad("folder is an absolute path"));
        }
        let real =
            std::fs::canonicalize(path).map_err(|_| bad(format!("{folder} doesn't exist")))?;
        if !real.is_dir() {
            return Err(bad(format!("{folder} isn't a folder")));
        }
        if self.never_trusted(&real) {
            return Err(bad(
                "the root and the home folder are never trusted from here",
            ));
        }
        let fresh = self
            .refusals()
            .get(&real)
            .is_some_and(|at| at.elapsed() < TRUST_WINDOW);
        let held = || {
            self.outbox()
                .is_some_and(|outbox| outbox.holds_untrusted(&real))
        };
        if !fresh && !held() {
            return Err(bad(
                "only a folder a new session was just refused in (\"Workspace not trusted\") can be trusted",
            ));
        }
        Ok(real)
    }

    fn never_trusted(&self, real: &Path) -> bool {
        let home = Path::new(&home_of(&self.roots)).to_path_buf();
        let home = std::fs::canonicalize(&home).unwrap_or(home);
        real.parent().is_none() || real == home
    }

    pub(crate) fn needs_trust(&self, folder: &str, config_dir: Option<&str>) -> bool {
        let Ok(real) = std::fs::canonicalize(folder) else {
            return false;
        };
        if !real.is_dir() || self.never_trusted(&real) {
            return false;
        }
        let login =
            std::fs::read_to_string(claude_json_for(&self.roots, config_dir)).unwrap_or_default();
        !claude_trusts(&login, Path::new(folder)) && !claude_trusts(&login, &real)
    }

    fn config_dir_arg(&self, args: &Value, key: &str) -> Result<Option<String>, ApiError> {
        let path = match args.get(key) {
            None | Some(Value::Null) => return Ok(None),
            Some(Value::String(path)) => path,
            Some(_) => return Err(bad(format!("{key} is a folder"))),
        };
        if Path::new(path)
            .components()
            .eq(self.roots.main_dir.components())
        {
            return Ok(None);
        }
        lane_at_path(&self.roots, path)
            .map(|lane| Some(lane.path))
            .ok_or_else(|| {
                bad(format!(
                    "{path} is neither the main login's folder nor a lane's"
                ))
            })
    }
}

#[path = "command.rs"]
mod command;
#[path = "refused.rs"]
mod refused;

fn flags_arg(args: &Value, catalog: &CatalogService) -> Result<Vec<String>, ApiError> {
    let list = match args.get("flags") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(list)) => list
            .iter()
            .map(|f| f.as_str().map(String::from))
            .collect::<Option<Vec<String>>>()
            .ok_or_else(|| bad("flags is a list of strings"))?,
        Some(_) => return Err(bad("flags is a list of strings")),
    };
    let (model, rest) = match list.as_slice() {
        [flag, model, rest @ ..] if flag == "--model" => (Some(model), rest),
        rest => (None, rest),
    };
    let model_ok = model.is_none_or(|m| catalog.starts(m));
    let rest_ok =
        matches!(rest, [] | [_]) && rest.iter().all(|f| CHROME_FLAGS.contains(&f.as_str()));
    if model_ok && rest_ok {
        return Ok(list);
    }
    Err(bad(format!(
        "flags may only be --model with one of {}, then --chrome or --no-chrome",
        catalog.start_names().join(", ")
    )))
}

const CHROME_FLAGS: [&str; 2] = ["--chrome", "--no-chrome"];

fn folder_arg(args: &Value) -> Result<&str, ApiError> {
    let folder = text_arg(args, "folder")?;
    if folder.is_empty() {
        return Err(bad("folder is needed"));
    }
    Ok(folder)
}
