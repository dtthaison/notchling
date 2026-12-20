use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::conformance::Checked;
use super::{Capability, Tool};
use crate::control::{self, FakeLauncher, LaunchOutput, Launcher, PlanError, CONFIG_DIR_VAR};
use crate::reply::exec::{self as reply_exec, Markers, NoQueueLog, Outcome as ReplyOutcome};
use crate::reply::fake::FakePrompt;
use crate::reply::plan as reply_plan;
use crate::sessions::{Agent, AgentGroup, AgentTarget, Lane, Roots};
use crate::tools::acp::fake::{
    FakeHandle as AcpFakeHandle, FakeSpawner as AcpFakeSpawner, Responder,
};
use crate::tools::agy::runner::{
    Change as AgyChange, Runner as AgyRunner, Sink as AgySink, Timing as AgyTiming,
};
use crate::tools::agy::{session_actions as agy_actions, summaries as agy_summaries};
use crate::tools::codex::commands::{self as codex_commands, Route as CodexRoute};
use crate::tools::codex::fake::{FakeRun as CodexFakeRun, FakeSpawner as CodexFakeSpawner};
use crate::tools::codex::list as codex_list;
use crate::tools::codex::plan::{self as codex_plan, ExitInfo, Pick as CodexPick};
use crate::tools::codex::runs::{CodexRuns, Request as CodexRequest, Sent, TurnEvent, TurnSink};
use crate::transcript::codex as codex_transcript;

const ANTIGRAVITY_PARENT: &str = "b0000000-0000-4000-8000-00000000000a";
const CODEX_PARENT: &str = "01a1d5da-0000-7000-8000-00000000000a";
const CODEX_DONE: &str = r#"{"type":"turn.completed","usage":{}}"#;
const CLAUDE_JOB: &str = "ab12";
const WAIT: Duration = Duration::from_secs(10);

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(tag: &str) -> Scratch {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "nl-conformance-actions-{tag}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    Scratch(dir)
}

fn until(done: impl Fn() -> bool) -> bool {
    let end = Instant::now() + WAIT;
    while !done() {
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}

#[derive(Default)]
struct AgySeen(Mutex<Vec<AgyChange>>);

impl AgySink for AgySeen {
    fn changed(&self, _session: &str, change: AgyChange) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(change);
    }
}

impl AgySeen {
    fn contains(&self, wanted: &AgyChange) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(wanted)
    }
}

struct AgyDrive {
    runner: AgyRunner,
    spawner: Arc<AcpFakeSpawner>,
    seen: Arc<AgySeen>,
}

impl Drop for AgyDrive {
    fn drop(&mut self) {
        self.runner.close_all();
    }
}

fn agy_responder() -> Responder {
    Arc::new(|message: &serde_json::Value, host: &AcpFakeHandle| {
        let (Some(method), Some(id)) = (message["method"].as_str(), message.get("id")) else {
            return;
        };
        let result = match method {
            "initialize" => serde_json::json!({}),
            "session/load" => serde_json::json!({"configOptions": []}),
            _ => return,
        };
        host.push(&serde_json::json!({"jsonrpc": "2.0", "id": id, "result": result}));
    })
}

fn agy_drive() -> AgyDrive {
    let spawner = Arc::new(AcpFakeSpawner::with_responder(agy_responder()));
    let seen = Arc::new(AgySeen::default());
    let runner = AgyRunner::new(
        spawner.clone(),
        Some("/fake/agy".to_string()),
        seen.clone(),
        Arc::new(|| 1_000.0),
        AgyTiming::default(),
    );
    AgyDrive {
        runner,
        spawner,
        seen,
    }
}

fn agy_fixture(root: &Path) -> Option<(Scratch, PathBuf, agy_summaries::Row)> {
    if !root.join("brain").join(ANTIGRAVITY_PARENT).is_dir() {
        return None;
    }
    let sql = std::fs::read_to_string(root.join("summaries.sql")).ok()?;
    let keep = scratch("agy");
    let home = keep.0.join("agy");
    let copy_dir = keep.0.join("copy");
    std::fs::create_dir_all(&home).ok()?;
    let db = rusqlite::Connection::open(home.join(agy_summaries::DB_NAME)).ok()?;
    db.execute_batch(&sql).ok()?;
    drop(db);
    let now = agy_summaries::date("2026-11-13 09:10:00").unwrap_or(0.0) + 5.0;
    let row = agy_summaries::rows(&home, &copy_dir, now)
        .into_iter()
        .find(|r| r.id == ANTIGRAVITY_PARENT)?;
    Some((keep, home, row))
}

fn antigravity_stop(root: &Path) -> bool {
    let Some((_keep, _home, row)) = agy_fixture(root) else {
        return false;
    };
    let d = agy_drive();
    if d.runner.open(&row.id, &row.folder, false).is_err() {
        return false;
    }
    if !until(|| d.seen.contains(&AgyChange::Loaded) && d.runner.is_open(&row.id)) {
        return false;
    }
    let Some(host) = d.spawner.spawned().pop() else {
        return false;
    };
    d.runner.close(&row.id);
    until(|| !d.runner.is_open(&row.id))
        && until(|| host.killed())
        && until(|| d.seen.contains(&AgyChange::Closed))
}

fn antigravity_interrupt(root: &Path) -> bool {
    let Some((_keep, _home, row)) = agy_fixture(root) else {
        return false;
    };
    let d = agy_drive();
    if d.runner.open(&row.id, &row.folder, false).is_err() {
        return false;
    }
    if !until(|| d.seen.contains(&AgyChange::Loaded)) {
        return false;
    }
    let Some(host) = d.spawner.spawned().pop() else {
        return false;
    };
    if d.runner.prompt(&row.id, "go", &row.folder).is_err() {
        return false;
    }
    if !until(|| d.runner.is_working(&row.id) && !host.requests("session/prompt").is_empty()) {
        return false;
    }
    d.runner.cancel(&row.id);
    until(|| {
        host.written().iter().any(|m| {
            m["method"] == "session/cancel" && m["params"]["sessionId"].as_str() == Some(&row.id)
        })
    })
}

fn antigravity_remove(root: &Path) -> bool {
    let Some((_keep, home, row)) = agy_fixture(root) else {
        return false;
    };
    for invalid in ["", "--older-than", "../another-session", "some name"] {
        if agy_actions::remove_command("/fake/agy", &home, invalid).is_some() {
            return false;
        }
    }
    let Some(command) = agy_actions::remove_command("/fake/agy", &home, &row.id) else {
        return false;
    };
    let launcher = FakeLauncher::new();
    launcher.push_output(Ok(LaunchOutput::ok("")));
    let Ok(done) = launcher.run(&command, Duration::from_secs(3)) else {
        return false;
    };
    let home_text = home.to_string_lossy().into_owned();
    let commands = launcher.commands();
    done.code == 0
        && commands.len() == 1
        && commands[0].argv
            == [
                "/fake/agy",
                "conversations",
                "clean",
                "--yes",
                row.id.as_str(),
            ]
        && commands[0].cwd.as_deref() == Some(home_text.as_str())
        && commands[0].env.get("HOME") == Some(&Some(home_text))
}

struct ClaudeWorld {
    _keep: Scratch,
    roots: Roots,
    lane_dir: PathBuf,
    transcript: String,
}

fn claude_world(root: &Path) -> Option<ClaudeWorld> {
    let source = root.join("projects/-work-app/sess-1.jsonl");
    if !source.is_file() {
        return None;
    }
    let keep = scratch("claude");
    let main_dir = keep.0.join("home/.claude");
    let lane_dir = keep.0.join("lane-b");
    let data_dir = keep.0.join("data");
    let transcript_file = lane_dir.join("projects/-work-app/sess-1.jsonl");
    let transcript_parent = transcript_file.parent()?;
    std::fs::create_dir_all(transcript_parent).ok()?;
    std::fs::create_dir_all(&main_dir).ok()?;
    std::fs::create_dir_all(&data_dir).ok()?;
    std::fs::copy(&source, &transcript_file).ok()?;
    let lanes = [Lane {
        name: "b".to_string(),
        path: lane_dir.to_string_lossy().into_owned(),
        account_id: "acct-b".to_string(),
        email: "b@example.com".to_string(),
        folder: None,
        temporary: false,
    }];
    let lanes_file = data_dir.join("lanes.json");
    let lanes_json = serde_json::to_vec(&lanes).ok()?;
    std::fs::write(&lanes_file, lanes_json).ok()?;
    Some(ClaudeWorld {
        _keep: keep,
        roots: Roots {
            main_dir,
            lanes_file,
        },
        lane_dir,
        transcript: transcript_file.to_string_lossy().into_owned(),
    })
}

fn claude_agent(target: AgentTarget, transcript: Option<String>) -> Agent {
    Agent {
        id: "row-1".to_string(),
        name: "worker".to_string(),
        project: "app".to_string(),
        cwd: "/work/app".to_string(),
        group: AgentGroup::Working,
        label: "Working".to_string(),
        detail: None,
        since_ms: 1_000,
        target,
        suggested_reply: None,
        transcript_path: transcript,
        host: String::new(),
        headless: true,
        config_dir: None,
        command: None,
        resume_session_id: None,
        at_prompt: false,
        node: None,
        worktree_path: None,
        blocker: None,
    }
}

fn write_job_state(dir: &Path, id: &str, state: &str, updated: &str) -> bool {
    let file = dir.join("jobs").join(id).join("state.json");
    let Some(parent) = file.parent() else {
        return false;
    };
    std::fs::create_dir_all(parent).is_ok()
        && std::fs::write(
            &file,
            format!(r#"{{"state":"{state}","updatedAt":"{updated}"}}"#),
        )
        .is_ok()
}

fn claude_stop(root: &Path) -> bool {
    let Some(world) = claude_world(root) else {
        return false;
    };
    if !write_job_state(
        &world.lane_dir,
        CLAUDE_JOB,
        "working",
        "2026-11-13T09:05:00.000Z",
    ) {
        return false;
    }
    let terminal = claude_agent(AgentTarget::Process(7), None);
    if control::plan_stop(&terminal, &world.roots) != Err(PlanError::NotAJob) {
        return false;
    }
    let job = claude_agent(
        AgentTarget::Job(CLAUDE_JOB.to_string()),
        Some(world.transcript),
    );
    let Ok(plan) = control::plan_stop(&job, &world.roots) else {
        return false;
    };
    let launcher = FakeLauncher::new();
    launcher.push_output(Ok(LaunchOutput::ok("")));
    if control::execute(&plan, &launcher, &|_| {}).is_err() {
        return false;
    }
    let lane_text = world.lane_dir.to_string_lossy().into_owned();
    let commands = launcher.commands();
    commands.len() == 1
        && commands[0].argv == ["claude", "stop", CLAUDE_JOB]
        && commands[0].env.get(CONFIG_DIR_VAR) == Some(&Some(lane_text))
}

fn claude_remove(root: &Path) -> bool {
    let Some(world) = claude_world(root) else {
        return false;
    };
    if !write_job_state(
        &world.roots.main_dir,
        CLAUDE_JOB,
        "stopped",
        "2026-11-12T08:00:00.000Z",
    ) || !write_job_state(
        &world.lane_dir,
        CLAUDE_JOB,
        "working",
        "2026-11-13T09:05:00.000Z",
    ) {
        return false;
    }
    let terminal = claude_agent(AgentTarget::Process(7), None);
    if control::plan_remove(&terminal, &world.roots) != Err(PlanError::NotAJob) {
        return false;
    }
    let job = claude_agent(
        AgentTarget::Job(CLAUDE_JOB.to_string()),
        Some(world.transcript),
    );
    let Ok(plan) = control::plan_remove(&job, &world.roots) else {
        return false;
    };
    let launcher = FakeLauncher::new();
    launcher.push_output(Ok(LaunchOutput::ok("")));
    launcher.push_output(Ok(LaunchOutput::failed(1, "already gone")));
    let Ok(report) = control::execute(&plan, &launcher, &|_| {}) else {
        return false;
    };
    let lane_text = world.lane_dir.to_string_lossy().into_owned();
    let commands = launcher.commands();
    commands.len() == 2
        && commands[0].argv == ["claude", "rm", CLAUDE_JOB]
        && commands[0].env.get(CONFIG_DIR_VAR) == Some(&Some(lane_text))
        && commands[1].argv == ["claude", "rm", CLAUDE_JOB]
        && commands[1].env.get(CONFIG_DIR_VAR) == Some(&None)
        && report.ignored_failures == ["already gone"]
}

fn claude_interrupt(root: &Path) -> bool {
    if !root.join("projects/-work-app/sess-1.jsonl").is_file() {
        return false;
    }
    if reply_plan::interrupt(false) != Err(reply_plan::PlanError::NotWorking) {
        return false;
    }
    let Ok(plan) = reply_plan::interrupt(true) else {
        return false;
    };
    let mut pty = FakePrompt::new(&["✻ Thinking… (esc to interrupt)"]);
    let outcome = reply_exec::execute(&plan, &mut pty, &Markers, &mut NoQueueLog);
    outcome == Ok(ReplyOutcome::default()) && pty.writes == ["\x1b"]
}

#[derive(Default)]
struct CodexEvents(Mutex<Vec<TurnEvent>>);

impl TurnSink for CodexEvents {
    fn event(&self, event: TurnEvent) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).push(event);
    }
}

impl CodexEvents {
    fn all(&self) -> Vec<TurnEvent> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

struct CodexDrive {
    runs: CodexRuns,
    spawner: Arc<CodexFakeSpawner>,
    events: Arc<CodexEvents>,
    folder: String,
}

impl Drop for CodexDrive {
    fn drop(&mut self) {
        self.runs.stop_all();
    }
}

fn codex_drive(root: &Path) -> Option<CodexDrive> {
    let sessions = root.join("sessions");
    let rollout = codex_list::find_rollout(&sessions, CODEX_PARENT)?;
    let meta = codex_transcript::meta(&rollout.to_string_lossy())?;
    if meta.cwd.is_empty() {
        return None;
    }
    let spawner = Arc::new(CodexFakeSpawner::new());
    let events = Arc::new(CodexEvents::default());
    let runs = CodexRuns::new(
        spawner.clone(),
        PathBuf::from("/fake/codex"),
        Some("/usr/bin".to_string()),
        events.clone(),
    );
    runs.set_codex_home(root.to_path_buf());
    Some(CodexDrive {
        runs,
        spawner,
        events,
        folder: meta.cwd,
    })
}

fn codex_request(folder: &str, text: &str) -> CodexRequest {
    CodexRequest {
        text: text.to_string(),
        session: Some(CODEX_PARENT.to_string()),
        folder: folder.to_string(),
        pick: CodexPick::default(),
        chrome: false,
    }
}

fn codex_stop(root: &Path) -> bool {
    let Some(d) = codex_drive(root) else {
        return false;
    };
    d.spawner.push(CodexFakeRun::held(&[]));
    if d.runs.send(codex_request(&d.folder, "go"))
        != Ok(Sent::Started {
            session: CODEX_PARENT.to_string(),
        })
    {
        return false;
    }
    if !d.runs.is_running(CODEX_PARENT) || !d.runs.stop(CODEX_PARENT) {
        return false;
    }
    let settled = until(|| d.runs.active() == 0 && !d.runs.is_running(CODEX_PARENT));
    let interrupted = d
        .spawner
        .processes()
        .first()
        .is_some_and(|p| p.interrupts() == 1);
    let ended_clean = d.events.all().contains(&TurnEvent::Ended {
        session: Some(CODEX_PARENT.to_string()),
        failure: None,
    });
    settled && interrupted && ended_clean && !d.runs.stop(CODEX_PARENT)
}

fn codex_interrupt(root: &Path) -> bool {
    let Some(d) = codex_drive(root) else {
        return false;
    };
    let sigint = ExitInfo {
        code: Some(130),
        signaled: true,
    };
    if codex_plan::failure_of(&sigint, "").is_some() {
        return false;
    }
    d.spawner.push(CodexFakeRun::held(&[]));
    d.spawner.push(CodexFakeRun::ok(&[CODEX_DONE]));
    if d.runs.send(codex_request(&d.folder, "first")).is_err() {
        return false;
    }
    if d.runs.send(codex_request(&d.folder, "second"))
        != Ok(Sent::Queued {
            session: CODEX_PARENT.to_string(),
            waiting: 1,
        })
    {
        return false;
    }
    if !d.runs.stop(CODEX_PARENT) {
        return false;
    }
    let finished = until(|| d.runs.active() == 0 && d.events.all().len() >= 5);
    let interrupted = d
        .spawner
        .processes()
        .first()
        .is_some_and(|p| p.interrupts() == 1);
    finished && interrupted && d.spawner.specs().len() == 2 && d.runs.waiting(CODEX_PARENT) == 0
}

fn codex_remove(root: &Path) -> bool {
    let sessions = root.join("sessions");
    if !codex_plan::valid_session_id(CODEX_PARENT)
        || codex_plan::valid_session_id("--force")
        || codex_plan::valid_session_id("../other")
        || codex_list::find_rollout(&sessions, "00000000-0000-7000-8000-000000000000").is_some()
        || codex_commands::route("delete") != CodexRoute::Delete
    {
        return false;
    }
    let Some(d) = codex_drive(root) else {
        return false;
    };
    d.spawner.push(CodexFakeRun::held(&[]));
    d.spawner.push(CodexFakeRun::ok(&[CODEX_DONE]));
    if d.runs.send(codex_request(&d.folder, "first")).is_err()
        || d.runs.send(codex_request(&d.folder, "second")).is_err()
    {
        return false;
    }
    if !d.runs.forget(CODEX_PARENT) || d.runs.waiting(CODEX_PARENT) != 0 {
        return false;
    }
    let settled = until(|| d.runs.active() == 0 && !d.runs.is_running(CODEX_PARENT));
    let interrupted = d
        .spawner
        .processes()
        .first()
        .is_some_and(|p| p.interrupts() == 1);
    settled && interrupted && d.spawner.specs().len() == 1 && !d.runs.forget(CODEX_PARENT)
}

pub fn check(tool: Tool, c: Capability, root: &Path) -> Checked {
    let passed = match (tool, c) {
        (Tool::Antigravity, Capability::SessionStop) => antigravity_stop(root),
        (Tool::Antigravity, Capability::SessionRemove) => antigravity_remove(root),
        (Tool::Antigravity, Capability::TurnInterrupt) => antigravity_interrupt(root),
        (Tool::Claude, Capability::SessionStop) => claude_stop(root),
        (Tool::Claude, Capability::SessionRemove) => claude_remove(root),
        (Tool::Claude, Capability::TurnInterrupt) => claude_interrupt(root),
        (Tool::Codex, Capability::SessionStop) => codex_stop(root),
        (Tool::Codex, Capability::SessionRemove) => codex_remove(root),
        (Tool::Codex, Capability::TurnInterrupt) => codex_interrupt(root),
        _ => return Checked::NotWritten,
    };
    assert!(
        passed,
        "{} {} failed its conformance check",
        tool.name(),
        c.id()
    );
    Checked::Passed
}

#[cfg(test)]
#[path = "conformance_session_actions_tests.rs"]
mod tests;
