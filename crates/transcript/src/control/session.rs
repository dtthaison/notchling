use super::plan::{Command, Expect, Outcome, Plan, PlanError, RunStep, Step};
use super::trust::plan_trust_folder;
use crate::sessions::jobs::read_json;
use crate::sessions::lanes::lane_at_path;
use crate::sessions::{
    config_dir_for_job, job_dirs, launch_flags, resume_arguments, Agent, AgentTarget, Roots,
};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub const START_STOP_TIMEOUT_SECS: u64 = 60;
const REMOVE_TIMEOUT_SECS: u64 = 120;
pub const STOP_SETTLE_MS: u64 = 1500;

pub fn home_of(roots: &Roots) -> String {
    roots
        .main_dir
        .parent()
        .unwrap_or(&roots.main_dir)
        .to_string_lossy()
        .into_owned()
}

fn job_id(agent: &Agent) -> Result<&str, PlanError> {
    match &agent.target {
        AgentTarget::Job(id) => Ok(id),
        _ => Err(PlanError::NotAJob),
    }
}

fn run(command: Command, timeout_secs: u64, expect: Expect) -> RunStep {
    RunStep {
        command,
        timeout_secs,
        expect,
        required: true,
        keep_going: false,
        pause_after_ms: 0,
    }
}

fn stop_step(id: &str, config_dir: Option<&str>) -> RunStep {
    RunStep {
        pause_after_ms: STOP_SETTLE_MS,
        ..run(
            Command::new(&["claude", "stop", id]).for_config_dir(config_dir),
            START_STOP_TIMEOUT_SECS,
            Expect::ExitZero,
        )
    }
}

fn start_step(cwd: &str, config_dir: Option<&str>, args: &[String]) -> RunStep {
    run(
        Command::from_args("claude", args)
            .in_dir(cwd)
            .for_config_dir(config_dir),
        START_STOP_TIMEOUT_SECS,
        Expect::JobId,
    )
}

#[derive(Clone, Debug, Default)]
pub struct NewSession<'a> {
    pub folder: &'a str,
    pub config_dir: Option<&'a str>,
    pub flags: &'a [String],
    pub trust: bool,
}

pub fn plan_new_session(request: &NewSession) -> Result<Plan, PlanError> {
    if request.folder.is_empty() {
        return Err(PlanError::NoFolder);
    }
    let mut steps = Vec::new();
    if request.trust {
        steps.push(Step::Pty(plan_trust_folder(
            request.folder,
            request.config_dir,
        )));
    }
    let mut args = request.flags.to_vec();
    args.push("--bg".to_string());
    steps.push(Step::Run(start_step(
        request.folder,
        request.config_dir,
        &args,
    )));
    Ok(Plan {
        steps,
        outcome: Outcome::NewJob,
    })
}

pub fn plan_stop(agent: &Agent, roots: &Roots) -> Result<Plan, PlanError> {
    let id = job_id(agent)?;
    Ok(Plan {
        steps: vec![Step::Run(stop_step(
            id,
            config_dir_for_job(roots, id).as_deref(),
        ))],
        outcome: Outcome::Done,
    })
}

pub fn plan_respawn(id: &str, roots: &Roots) -> Plan {
    Plan {
        steps: vec![Step::Run(run(
            Command::new(&["claude", "respawn", id])
                .for_config_dir(config_dir_for_job(roots, id).as_deref()),
            START_STOP_TIMEOUT_SECS,
            Expect::ExitZero,
        ))],
        outcome: Outcome::Done,
    }
}

pub fn job_state_path(roots: &Roots, id: &str) -> PathBuf {
    job_dir(roots, config_dir_for_job(roots, id).as_deref())
        .join("jobs")
        .join(id)
        .join("state.json")
}

pub fn plan_remove(agent: &Agent, roots: &Roots) -> Result<Plan, PlanError> {
    let id = job_id(agent)?;
    let mut dirs = job_dirs(roots, id);
    if dirs.is_empty() {
        dirs.push(None);
    }
    let steps = dirs
        .iter()
        .enumerate()
        .map(|(index, dir)| {
            Step::Run(RunStep {
                required: index == 0,
                keep_going: index == 0,
                ..run(
                    Command::new(&["claude", "rm", id]).for_config_dir(dir.as_deref()),
                    REMOVE_TIMEOUT_SECS,
                    Expect::ExitZero,
                )
            })
        })
        .collect();
    Ok(Plan {
        steps,
        outcome: Outcome::Done,
    })
}

fn job_dir(roots: &Roots, config_dir: Option<&str>) -> PathBuf {
    config_dir.map_or_else(|| roots.main_dir.clone(), PathBuf::from)
}

fn state_of(dir: &Path, id: &str) -> Option<Value> {
    read_json(&dir.join("jobs").join(id).join("state.json"))
}

pub fn flags_for_job(roots: &Roots, id: &str, name: &str) -> Vec<String> {
    let dir = job_dir(roots, config_dir_for_job(roots, id).as_deref());
    launch_flags(&state_of(&dir, id).unwrap_or(Value::Null), name)
}

pub fn conversation_of(transcript: &str) -> Option<String> {
    let stem = Path::new(transcript).file_stem()?.to_str()?;
    (!stem.is_empty()).then(|| stem.to_string())
}

pub fn resume_plan_step(
    roots: &Roots,
    id: &str,
    conversation: &str,
    cwd: &str,
    to: Option<&str>,
    flags: &[String],
) -> RunStep {
    resume_plan_step_with(roots, id, conversation, cwd, to, flags, None)
}

fn resume_plan_step_with(
    roots: &Roots,
    id: &str,
    conversation: &str,
    cwd: &str,
    to: Option<&str>,
    flags: &[String],
    model: Option<&str>,
) -> RunStep {
    let existing = state_of(&job_dir(roots, to), id).is_some();
    let cwd = if cwd.is_empty() {
        home_of(roots)
    } else {
        cwd.to_string()
    };
    let mut args: Vec<String> = model
        .into_iter()
        .flat_map(|m| ["--model".to_string(), m.to_string()])
        .collect();
    args.extend(resume_arguments(conversation, existing, flags));
    start_step(&cwd, to, &args)
}

pub fn claude_json_for(roots: &Roots, config_dir: Option<&str>) -> PathBuf {
    match config_dir {
        Some(dir) => Path::new(dir).join(".claude.json"),
        None => Path::new(&home_of(roots)).join(".claude.json"),
    }
}

pub fn plan_move(
    agent: &Agent,
    to: Option<&str>,
    roots: &Roots,
    trust: bool,
) -> Result<Plan, PlanError> {
    plan_move_with(agent, to, roots, trust, None)
}

pub fn plan_move_with(
    agent: &Agent,
    to: Option<&str>,
    roots: &Roots,
    trust: bool,
    model: Option<&str>,
) -> Result<Plan, PlanError> {
    let id = job_id(agent)?;
    let transcript = agent
        .transcript_path
        .as_deref()
        .ok_or(PlanError::NoTranscript)?;
    let conversation = conversation_of(transcript).ok_or(PlanError::NoTranscript)?;
    let flags = flags_for_job(roots, id, &agent.name);
    let trust_step = trust.then(|| Step::Pty(plan_trust_folder(&agent.cwd, to)));
    Ok(Plan {
        steps: trust_step
            .into_iter()
            .chain([
                Step::Run(stop_step(id, config_dir_for_job(roots, id).as_deref())),
                Step::Run(resume_plan_step_with(
                    roots,
                    id,
                    &conversation,
                    &agent.cwd,
                    to,
                    &flags,
                    model,
                )),
            ])
            .collect(),
        outcome: Outcome::NewJob,
    })
}

pub(crate) fn stop_for(id: &str, config_dir: Option<&str>) -> Plan {
    Plan {
        steps: vec![Step::Run(stop_step(id, config_dir))],
        outcome: Outcome::Done,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResumeError {
    Running,
    NotResumable,
}

impl ResumeError {
    pub fn message(self) -> &'static str {
        match self {
            ResumeError::Running => "That session is still running.",
            ResumeError::NotResumable => "Only an ended Claude Code session can be resumed.",
        }
    }
}

impl std::fmt::Display for ResumeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for ResumeError {}

fn resume_config_dir(roots: &Roots, config_dir: Option<&str>) -> Option<String> {
    let dir = config_dir.filter(|d| !d.is_empty())?;
    if Path::new(dir) == roots.main_dir {
        return None;
    }
    if let Some(lane) = lane_at_path(roots, dir) {
        return Some(lane.path);
    }
    Some(dir.to_string())
}

pub fn plan_resume(agent: &Agent, roots: &Roots) -> Result<Plan, ResumeError> {
    plan_resume_on(agent, roots, None, None)
}

pub fn plan_resume_on(
    agent: &Agent,
    roots: &Roots,
    elsewhere: Option<Option<&str>>,
    model: Option<&str>,
) -> Result<Plan, ResumeError> {
    if !agent.headless
        && agent.node.is_none()
        && matches!(agent.target, AgentTarget::Job(_) | AgentTarget::Process(_))
    {
        return Err(ResumeError::Running);
    }
    if !agent.can_resume() {
        return Err(ResumeError::NotResumable);
    }
    let AgentTarget::Resume { session_id, cwd } = &agent.target else {
        return Err(ResumeError::NotResumable);
    };
    let to = match elsewhere {
        Some(dir) => dir.map(str::to_string),
        None => resume_config_dir(roots, agent.config_dir.as_deref()),
    };
    Ok(Plan {
        steps: vec![Step::Run(resume_plan_step_with(
            roots,
            session_id,
            session_id,
            cwd,
            to.as_deref(),
            &[],
            model,
        ))],
        outcome: Outcome::NewJob,
    })
}
