use crate::acting_ops::{now_ms, ActingOps};
use crate::agent_launch::Listed;
use crate::agent_runner::AgentHosts;
use crate::agy_ops::AgyOps;
use crate::catalog_ops::CatalogService;
use crate::codex_ops::CodexOps;
use crate::every_session::{tool_of, EverySession};
use crate::op_group::OpGroup;
use crate::outbox_ops::OutboxOps;
use crate::outbox_over::JobsOver;
use crate::reads_ops::ReadsOps;
use crate::session_asks::{Directory, Fit, Offered, Runner, Target, TargetState};
use notchling_agent::defaults::Defaults;
use notchling_engine::contract::commands::{Command, Ground, NotLoaded};
use notchling_engine::delegate::agy_trust::claude_trusts;
use notchling_engine::sessions::continue_on::{self, Gist, Tool};
use notchling_engine::sessions::fresh::{self, Later, Over};
use notchling_engine::sessions::history::{self, History};
use notchling_engine::sessions::lanes::read_lanes;
use notchling_engine::sessions::{Agent, AgentTarget, Roots};
use notchling_engine::tools::notchling_agent::{list as agent_list, remove as agent_remove};
use notchling_engine::tools::past;
use notchling_engine::transcript::agent as agent_transcript;
use notchling_local_api::{ops, Caller, ClientKind, Tier};
use serde_json::Value;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

const STOP_WAIT: Duration = Duration::from_secs(2);
const STOP_LOOK: Duration = Duration::from_millis(100);

pub struct LiveDirectory {
    sessions: Arc<Mutex<Value>>,
    every: Arc<EverySession>,
    reads: Arc<ReadsOps>,
    roots: Roots,
    history: History,
    catalog: Option<Arc<CatalogService>>,
    endpoints: Option<std::path::PathBuf>,
    hosts: Option<Arc<AgentHosts>>,
    agent_home: Option<std::path::PathBuf>,
    codex_home: Option<std::path::PathBuf>,
    codex: Option<Arc<CodexOps>>,
    over: JobsOver,
    acting: Option<Arc<ActingOps>>,
}

impl LiveDirectory {
    pub fn new(
        sessions: Arc<Mutex<Value>>,
        every: Arc<EverySession>,
        reads: Arc<ReadsOps>,
        roots: Roots,
    ) -> LiveDirectory {
        let over = JobsOver::new(roots.clone());
        LiveDirectory {
            sessions,
            every,
            reads,
            roots,
            over,
            history: History::new(),
            catalog: None,
            endpoints: None,
            hosts: None,
            agent_home: None,
            codex_home: None,
            codex: None,
            acting: None,
        }
    }

    pub fn with_codex_home(mut self, home: std::path::PathBuf) -> LiveDirectory {
        self.codex_home = Some(home);
        self
    }

    pub fn with_codex(mut self, codex: Arc<CodexOps>) -> LiveDirectory {
        self.codex = Some(codex);
        self
    }

    pub fn with_acting(mut self, acting: Arc<ActingOps>) -> LiveDirectory {
        self.acting = Some(acting);
        self
    }

    pub fn with_catalog(mut self, catalog: Arc<CatalogService>) -> LiveDirectory {
        self.catalog = Some(catalog);
        self
    }

    pub fn with_endpoints(mut self, file: std::path::PathBuf) -> LiveDirectory {
        self.endpoints = Some(file);
        self
    }

    pub fn with_hosts(mut self, hosts: Arc<AgentHosts>) -> LiveDirectory {
        self.hosts = Some(hosts);
        self
    }

    fn hosted_target(&self, id: &str, removing: bool) -> Option<Target> {
        let home = self.every.agent_home();
        if home.as_os_str().is_empty() {
            return None;
        }
        let mut target = agent_target(
            home,
            id,
            now_ms(),
            &notchling_engine::delegate::record::pid_alive,
        )?;
        if let Some(state) = hosted_override(
            self.hosts.as_deref(),
            home,
            id,
            removing,
            &notchling_engine::delegate::record::pid_alive,
        ) {
            target.state = state;
        }
        Some(target)
    }

    pub fn with_agent_home(mut self, home: std::path::PathBuf) -> LiveDirectory {
        self.agent_home = Some(home);
        self
    }

    fn job_of(&self, target: &Target) -> Option<String> {
        if target.remote {
            return None;
        }
        match self.agent(&target.id)?.target {
            AgentTarget::Job(job) => Some(job),
            _ => None,
        }
    }

    fn stop_text(&self, job: &str) -> Option<String> {
        fresh::job_stop(&self.roots, job)?.text()
    }

    fn is_active(&self, target: &Target) -> bool {
        self.every.runs(&target.id)
            || self
                .acting
                .as_ref()
                .is_some_and(|acting| acting.is_session_running(&target.id))
    }

    fn saved_stop_record(
        &self,
        id: &str,
    ) -> Result<Option<notchling_engine::outbox::StopRecord>, String> {
        let Some(acting) = self.acting.as_ref() else {
            return Ok(None);
        };
        let Some(outbox) = acting.outbox() else {
            return Ok(None);
        };
        outbox.store().stop_record(id)
    }

    fn with_saved_stop(&self, mut target: Target) -> Target {
        if self.job_of(&target).is_none()
            && !self.is_active(&target)
            && !matches!(self.saved_stop_record(&target.id), Ok(None))
        {
            target.state = TargetState::Stopped;
        }
        target
    }

    fn past(&self, id: &str) -> Option<Agent> {
        if self.every.delegated_ids().contains(id) {
            return None;
        }
        self.history
            .find(self.every.past_sources(), id)
            .map(past::agent)
    }

    fn agent(&self, id: &str) -> Option<Agent> {
        let tool = tool_of(id)?;
        if matches!(tool, "codex" | "antigravity" | "notchling") {
            let rows = self.every.agents_now(tool, now_ms());
            return rows
                .into_iter()
                .find(|a| a.id == id)
                .or_else(|| self.every.removed(id))
                .or_else(|| self.past(id));
        }
        let found = {
            let list = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
            list.as_array()
                .and_then(|rows| rows.iter().find(|row| row["id"].as_str() == Some(id)))
                .and_then(|row| serde_json::from_value::<Agent>(row.clone()).ok())
        };
        if found.is_some() {
            return found;
        }
        let sources = history::sources(&self.roots);
        self.history.find(&sources, id).map(past::agent)
    }
}

pub(crate) fn commands_are_here(remote: bool, config_dir: Option<&str>) -> bool {
    !remote && config_dir.is_none()
}

pub(crate) fn commands_of(
    target: &Target,
    config_dir: Option<&str>,
    home: &std::path::Path,
    codex_home: Option<&std::path::Path>,
    state: Option<&Value>,
) -> Option<Result<Vec<Command>, NotLoaded>> {
    if target.remote {
        return None;
    }
    let ground = Ground {
        claude_dir: config_dir.map(Path::new),
        codex_home,
        state,
        ..Ground::at(home, &target.folder)
    };
    use notchling_engine::contract::ToolCommands;
    Some(notchling_engine::contract::Tool::parse(target.tool)?.commands(&ground))
}

fn target_of(agent: Agent) -> Option<Target> {
    let tool = tool_of(&agent.id)?;
    let state = if agent.can_resume() {
        TargetState::Resumable
    } else if !agent.headless
        && agent.node.is_none()
        && (agent.can_reply() || matches!(agent.target, AgentTarget::Process(_)))
    {
        TargetState::Running
    } else {
        TargetState::Ended
    };
    let mut also: Vec<String> = agent.resume_session_id.iter().cloned().collect();
    if let AgentTarget::Job(job) = &agent.target {
        also.push(job.clone());
    }
    if let Some(stem) = agent
        .transcript_path
        .as_deref()
        .and_then(|p| Path::new(p).file_stem())
        .and_then(|s| s.to_str())
    {
        also.push(stem.to_string());
    }
    let name = if agent.name.is_empty() {
        agent.project.clone()
    } else {
        agent.name.clone()
    };
    Some(Target {
        tool,
        id: agent.id,
        folder: agent.cwd,
        name,
        remote: agent.node.is_some(),
        state,
        also,
    })
}

pub(crate) fn hosted_override(
    hosts: Option<&AgentHosts>,
    home: &Path,
    id: &str,
    removing: bool,
    is_alive: &dyn Fn(u32) -> bool,
) -> Option<TargetState> {
    let hosts = hosts?;
    if let Some(state) = hosted_state(Some(hosts), id, removing) {
        return Some(state);
    }
    let held = agent_remove::is_running_by_lock(home, id, is_alive)?;
    Some(if held {
        TargetState::Running
    } else {
        TargetState::Ended
    })
}

pub(crate) fn hosted_state(
    hosts: Option<&AgentHosts>,
    id: &str,
    removing: bool,
) -> Option<TargetState> {
    let hosts = hosts.filter(|h| h.is_open(id))?;
    Some(if removing && !hosts.is_working(id) {
        TargetState::Ended
    } else {
        TargetState::Running
    })
}

pub(crate) fn agent_target(
    home: &Path,
    id: &str,
    now_ms: i64,
    is_alive: &dyn Fn(u32) -> bool,
) -> Option<Target> {
    let running = agent_remove::is_running(home, id, now_ms, is_alive)?;
    let bare = id.strip_prefix(agent_list::ROW_PREFIX).unwrap_or(id);
    let path = agent_list::find(home, bare)?.to_string_lossy().into_owned();
    let meta = agent_transcript::meta(&path)?;
    let name = agent_transcript::tail(&path)
        .title
        .or(meta.first_prompt.clone())
        .unwrap_or_else(|| {
            format!(
                "{} {}",
                agent_list::HOST,
                bare.chars().take(8).collect::<String>()
            )
        });
    Some(Target {
        id: format!("{}{}", agent_list::ROW_PREFIX, meta.id),
        tool: "notchling",
        folder: meta.cwd,
        name,
        remote: false,
        state: if running {
            TargetState::Running
        } else {
            TargetState::Ended
        },
        also: Vec::new(),
    })
}

fn resolved(folder: &str) -> Option<String> {
    let real = std::fs::canonicalize(folder).ok()?;
    real.to_str().filter(|_| real.is_dir()).map(str::to_string)
}

impl Directory for LiveDirectory {
    fn find(&self, id: &str) -> Option<Target> {
        if tool_of(id) == Some("notchling") {
            return self
                .hosted_target(id, false)
                .map(|target| self.with_saved_stop(target));
        }
        let agent = self.agent(id)?;
        let over = self.over.of(&agent);
        let mut target = target_of(agent)?;
        target.state = match over {
            Some(Over::Stopped) => TargetState::Stopped,
            Some(Over::Done) => TargetState::Resumable,
            Some(Over::Unread | Over::Unsure) => TargetState::Unsure,
            Some(Over::Continued(_)) => TargetState::Continued,
            Some(Over::Runs) | None => target.state,
        };
        Some(self.with_saved_stop(target))
    }

    fn find_removable(&self, id: &str) -> Option<Target> {
        if tool_of(id) != Some("notchling") {
            return self.find(id).filter(|_| self.every.removed(id).is_none());
        }
        self.hosted_target(id, true)
            .map(|target| self.with_saved_stop(target))
    }

    fn runs(&self, target: &Target) -> bool {
        self.every.runs(&target.id)
    }

    fn keeps_stops(&self, target: &Target) -> bool {
        self.job_of(target).is_some()
    }

    fn saved_stop(
        &self,
        target: &Target,
    ) -> Option<Result<Option<notchling_engine::outbox::StopRecord>, String>> {
        if self.job_of(target).is_some() {
            return None;
        }
        Some(self.saved_stop_record(&target.id))
    }

    fn starting(&self, target: &Target) -> bool {
        let job = self.job_of(target);
        let acting = self.acting.as_ref();
        job.zip(acting)
            .is_some_and(|(job, acting)| acting.job_starting(&job))
    }

    fn stop_of(&self, target: &Target) -> Option<String> {
        self.stop_text(&self.job_of(target)?)
    }

    fn stop_made(&self, target: &Target) -> Option<String> {
        let job = self.job_of(target)?;
        let until = Instant::now() + STOP_WAIT;
        loop {
            let stop = self.stop_text(&job);
            let runs = fresh::job_runs(&self.roots, &crate::process_facts::process, &job);
            if (stop.is_some() && !runs) || Instant::now() >= until {
                return stop;
            }
            std::thread::sleep(STOP_LOOK);
        }
    }

    fn continued_in(&self, target: &Target) -> Option<Later> {
        match self.over.of(&self.agent(&target.id)?)? {
            Over::Continued(later) => Some(later),
            _ => None,
        }
    }

    fn organization(&self, folder: &str) -> String {
        self.reads.folder_org(folder)
    }

    fn trusted(&self, tool: &str, folder: &str) -> bool {
        if tool == "notchling" {
            return self
                .agent_home
                .as_deref()
                .is_some_and(|home| notchling_agent::trust::is_trusted(home, Path::new(folder)));
        }
        if tool != "claude" {
            return true;
        }
        let login = std::fs::read_to_string(notchling_engine::control::session::claude_json_for(
            &self.roots,
            None,
        ))
        .unwrap_or_default();
        let real = std::fs::canonicalize(folder).ok();
        claude_trusts(&login, Path::new(folder))
            || real.is_some_and(|real| claude_trusts(&login, &real))
    }

    fn real_folder(&self, folder: &str) -> Option<String> {
        resolved(folder)
    }

    fn endpoint(&self, name: &str) -> Option<Listed> {
        crate::agent_launch::listed(self.endpoints.as_deref()?, name)
    }

    fn session_endpoint(&self, id: &str) -> Option<String> {
        let home = self.every.agent_home();
        let bare = id.strip_prefix(agent_list::ROW_PREFIX).unwrap_or(id);
        let path = agent_list::find(home, bare)?;
        let meta = agent_transcript::meta(&path.to_string_lossy())?;
        Some(meta.endpoint).filter(|e| !e.is_empty())
    }

    fn session_models(&self, id: &str) -> Offered {
        self.hosts
            .as_deref()
            .map_or(Offered::Closed, |hosts| hosts.models(id))
    }

    fn agent_defaults(&self) -> Defaults {
        defaults_beside(self.endpoints.as_deref())
    }

    fn offered_instead(
        &self,
        tool: notchling_engine::contract::Tool,
        model: &str,
    ) -> Option<Vec<String>> {
        self.catalog.as_ref()?.offered_instead(tool, model)
    }

    fn fit(
        &self,
        tool: notchling_engine::contract::Tool,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Fit {
        let catalog = self.catalog.as_ref();
        catalog.map_or(Fit::Unknown, |c| c.fit(tool, model, effort))
    }

    fn judges_unknown(&self, target: &Target) -> bool {
        let own = self.agent(&target.id).and_then(|a| a.config_dir);
        commands_are_here(target.remote, own.as_deref())
    }

    fn commands(
        &self,
        target: &Target,
        state: Option<&Value>,
    ) -> Option<Result<Vec<Command>, NotLoaded>> {
        let own = self.agent(&target.id).and_then(|a| a.config_dir);
        commands_of(
            target,
            own.as_deref(),
            self.roots.main_dir.parent()?,
            self.codex_home.as_deref(),
            state,
        )
    }

    fn commands_in(
        &self,
        tool: notchling_engine::contract::Tool,
        folder: &str,
    ) -> Option<Result<Vec<Command>, NotLoaded>> {
        let target = Target {
            id: String::new(),
            tool: tool.name(),
            folder: folder.to_string(),
            name: String::new(),
            remote: false,
            state: TargetState::Ended,
            also: Vec::new(),
        };
        commands_of(
            &target,
            None,
            self.roots.main_dir.parent()?,
            self.codex_home.as_deref(),
            None,
        )
    }

    fn account_dir(&self, account: &str) -> Option<Option<String>> {
        if account.eq_ignore_ascii_case("main") {
            return Some(None);
        }
        read_lanes(&self.roots.lanes_file)
            .into_iter()
            .find(|lane| {
                [&lane.name, &lane.account_id, &lane.email]
                    .iter()
                    .any(|own| !own.is_empty() && own.eq_ignore_ascii_case(account))
            })
            .map(|lane| Some(lane.path))
    }

    fn start_account(
        &self,
        tool: notchling_engine::contract::Tool,
        account: &str,
    ) -> Option<crate::session_directory::StartAccountInfo> {
        let (label, organization) = self.codex.as_deref()?.start_account_info(tool, account)?;
        Some(crate::session_directory::StartAccountInfo {
            label,
            organization,
        })
    }

    fn gist(&self, id: &str) -> Gist {
        let Some(agent) = self.agent(id) else {
            return Gist::default();
        };
        let (Some(tool), Some(path)) = (
            tool_of(id).and_then(Tool::of_row),
            agent.transcript_path.as_deref(),
        ) else {
            return Gist::default();
        };
        continue_on::gist(tool, Path::new(path))
    }
}

pub(crate) fn defaults_beside(endpoints: Option<&Path>) -> Defaults {
    endpoints
        .and_then(Path::parent)
        .map(Defaults::read)
        .unwrap_or_default()
}

fn the_app() -> Caller {
    Caller {
        tier: Tier::App,
        client: ClientKind::App,
        peer: None,
        pid: None,
    }
}

pub fn runner(
    acting: Arc<ActingOps>,
    codex: Arc<CodexOps>,
    agy: Arc<AgyOps>,
    outbox: Arc<OutboxOps>,
) -> Runner {
    Arc::new(move |op: &str, args: &Value| {
        if op.starts_with("codex.") {
            codex.call(op, args)
        } else if op.starts_with("agy.") {
            agy.call(op, args)
        } else if op == ops::SESSION_SEND {
            let mut sent = args.clone();
            let hosted = sent
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(crate::outbox_ops::is_hosted_row);
            if hosted
                && sent.get("via").is_none()
                && matches!(
                    crate::control_stops::current_stopper(None),
                    crate::control_stops::StopBy::Agent { .. }
                )
            {
                if let Some(obj) = sent.as_object_mut() {
                    obj.insert("via".to_string(), serde_json::json!("agent"));
                }
            }
            outbox.call(&the_app(), op, &sent)
        } else if op == ops::SESSION_RESUME {
            acting.resume_session(args)
        } else {
            acting.call(&the_app(), op, args)
        }
    })
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
