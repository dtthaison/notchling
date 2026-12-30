use crate::acting_ops::Room;
use crate::agy_ops::AgyOps;
use crate::agy_programs::{without_ended, Held, Programs};
use crate::layout::Layout;
use crate::left_turns::LeftTurns;
use crate::turn_failures::{LastTurn, Seen, TurnFailures};
use notchling_bridge::live::ForeignLive;
use notchling_cluster::Qualified;
use notchling_engine::accounts::codex::store::lane_away::rows_with_away;
use notchling_engine::bridge::foreign::{self, ForeignRow, Tool};
use notchling_engine::contract::flows::delegate_jobs;
use notchling_engine::contract::Tool as RowTool;
use notchling_engine::removed_sessions::Removals;
use notchling_engine::sessions::history;
use notchling_engine::sessions::own_runs::is_own_run;
use notchling_engine::sessions::{Agent, AgentGroup, AgentTarget};
use notchling_engine::tools::agy::app_store;
use notchling_engine::tools::agy::summaries::{self, Row};
use notchling_engine::tools::codex::list as codex_list;
use notchling_engine::tools::notchling_agent::list as notchling_list;
use notchling_local_api::ApiError;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashSet};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

mod keeper;
mod kept;

pub use keeper::Clock;
pub use kept::{CACHE_MS, LIVE_MS, SAFETY_MS, SINCE_SLACK_MS, UNWATCHED_MS};

use keeper::{Keeper, Watch};
use kept::{Jobs, Kept, Rule, Source};

pub const LIST_WITHIN_MS: f64 = 6.0 * 3_600_000.0;
pub const CODEX_ROWS: usize = 30;
pub const CODEX_DAYS: i64 = 14;
const CODEX_SCAN: usize = 3 * CODEX_ROWS;
const HEAD_BYTES: u64 = 65_536;

pub const CLAUDE: &str = "claude";
pub const CODEX: &str = "codex";
pub const ANTIGRAVITY: &str = "antigravity";
pub const NOTCHLING: &str = "notchling";

pub type Running = Box<dyn Fn() -> HashSet<String> + Send + Sync>;
use crate::codex_ops::StoreLanes;
pub use crate::codex_ops::{CodexAccountsLookup, PinnedRows};

pub struct EverySession {
    agent_home: PathBuf,
    data_dir: PathBuf,
    past: Vec<history::Source>,
    kept: Arc<Kept>,
    keeper: Mutex<Option<Keeper>>,
    agy: OnceLock<Arc<AgyOps>>,
    removals: SharedRemovals,
    left: OnceLock<Arc<LeftTurns>>,
}

type SharedRemovals = Arc<OnceLock<Arc<Removals>>>;
pub(crate) type SharedAway = Arc<OnceLock<Arc<StoreLanes>>>;
pub(crate) type SharedFailures = Arc<OnceLock<Arc<TurnFailures>>>;

#[derive(Clone, Default)]
struct Counting {
    removals: SharedRemovals,
    failures: SharedFailures,
}

struct Roots {
    codex_sessions: PathBuf,
    agent_home: PathBuf,
    within_days: Option<i64>,
    agy_root: PathBuf,
    agy_copy_dir: PathBuf,
    agy_programs: Programs,
    data_dir: PathBuf,
}

impl EverySession {
    pub fn new(layout: &Layout) -> EverySession {
        EverySession::with_programs(layout, Programs::for_layout(layout))
    }

    pub fn with_programs(layout: &Layout, agy_programs: Programs) -> EverySession {
        EverySession::over(Roots {
            codex_sessions: layout.codex_dir().join("sessions"),
            agent_home: layout.agent_dir(),
            within_days: (!layout.fixture).then_some(CODEX_DAYS),
            agy_root: layout.antigravity_dir(),
            agy_copy_dir: layout.antigravity_copy_dir(),
            agy_programs,
            data_dir: layout.data_dir.clone(),
        })
    }

    pub fn none() -> EverySession {
        EverySession::over(Roots {
            codex_sessions: PathBuf::new(),
            agent_home: PathBuf::new(),
            within_days: None,
            agy_root: PathBuf::new(),
            agy_copy_dir: PathBuf::new(),
            agy_programs: Programs::unknown(),
            data_dir: PathBuf::new(),
        })
    }

    fn over(roots: Roots) -> EverySession {
        let agent_home = roots.agent_home.clone();
        let data_dir = roots.data_dir.clone();
        let jobs = Jobs {
            folder: delegate_jobs::folder(&roots.data_dir),
            read: Box::new(move || delegate_jobs::hidden_in(&data_dir)),
        };
        let counting = Counting::default();
        let away = SharedAway::default();
        let sources = vec![
            codex_source(&roots, away.clone()),
            antigravity_cli_source(&roots, counting.clone()),
            antigravity_app_source(&roots, counting.clone()),
            notchling_source(&roots),
        ];
        let mut past = Vec::new();
        if !roots.codex_sessions.as_os_str().is_empty() {
            past.push(history::Source::codex(roots.codex_sessions.clone()));
        }
        if !agent_home.as_os_str().is_empty() {
            past.push(history::Source::notchling(notchling_list::sessions_dir(
                &agent_home,
            )));
        }
        let kept = Kept::new(jobs, sources, counting.failures).with_away(away);
        let mut every = EverySession::of(agent_home, kept);
        every.data_dir = roots.data_dir;
        every.past = past;
        every.removals = counting.removals;
        every
    }

    fn of(agent_home: PathBuf, kept: Kept) -> EverySession {
        EverySession {
            agent_home,
            data_dir: PathBuf::new(),
            past: Vec::new(),
            kept: Arc::new(kept),
            keeper: Mutex::new(None),
            agy: OnceLock::new(),
            removals: SharedRemovals::default(),
            left: OnceLock::new(),
        }
    }

    pub fn keep(&self, room: Arc<dyn Room>, clock: Clock) {
        self.keep_watching(room, clock, keeper::native());
    }

    fn keep_watching(&self, room: Arc<dyn Room>, clock: Clock, watch: Watch) {
        let mut keeper = lock(&self.keeper);
        if keeper.is_none() {
            *keeper = Keeper::start(self.kept.clone(), room, clock, watch);
        }
    }

    pub fn close(&self) {
        let keeper = lock(&self.keeper).take();
        if let Some(keeper) = keeper {
            keeper.close();
        }
    }

    pub fn agent_home(&self) -> &Path {
        &self.agent_home
    }

    pub fn past_sources(&self) -> &[history::Source] {
        &self.past
    }

    pub fn delegated_ids(&self) -> HashSet<String> {
        if self.data_dir.as_os_str().is_empty() {
            return HashSet::new();
        }
        delegate_jobs::hidden_in(&self.data_dir)
    }

    pub fn attach_agy(&self, agy: Arc<AgyOps>) {
        if let Some(removals) = agy.removals() {
            let _ = self.removals.set(removals.clone());
            self.kept.attach_removals(removals);
        }
        let _ = self.agy.set(agy);
    }

    pub fn removed(&self, id: &str) -> Option<Agent> {
        self.kept.removed(id)
    }

    pub fn removed_row(&self, id: &str) -> Option<ForeignRow> {
        self.removed(id).as_ref().map(foreign_row)
    }

    pub fn runs(&self, row: &str) -> bool {
        self.agy.get().is_some_and(|agy| agy.runs(row))
    }

    pub fn attach_left(&self, left: Arc<LeftTurns>) {
        self.kept.attach_left(left.clone());
        let _ = self.left.set(left);
    }

    pub fn attach_failures(&self, failures: Arc<TurnFailures>) {
        self.kept.attach_failures(failures);
    }

    pub fn settle_failures(&self, now_ms: i64) {
        let unread = self.kept.unread_failures(now_ms);
        let tools: BTreeSet<&str> = unread.iter().filter_map(|row| tool_of(row)).collect();
        for tool in tools {
            self.kept.refresh(now_ms, Rule::OnDemand, Some(tool));
        }
    }

    pub fn attach_running(&self, running: Running) {
        self.kept.attach_running(running);
    }

    pub fn attach_codex_lanes(&self, lanes: Arc<StoreLanes>) {
        self.attach_codex_account(lanes.session_accounts_lookup());
        let kept = Arc::downgrade(&self.kept);
        lanes.on_away_changed(Arc::new(move || {
            if let Some(kept) = kept.upgrade() {
                kept.look_again(CODEX);
            }
        }));
        self.kept.attach_away(lanes);
    }

    pub fn attach_codex_account(&self, lookup: CodexAccountsLookup) {
        self.kept.attach_codex_account(lookup);
    }

    fn marked(&self, mut rows: Vec<Agent>) -> Vec<Agent> {
        if let Some(lanes) = self.kept.away_lanes() {
            for row in &mut rows {
                let home = row.transcript_path.as_deref();
                if let Some(home) = home.and_then(|file| lanes.came_home(file)) {
                    row.transcript_path = Some(home);
                }
            }
        }
        match self.left.get() {
            Some(left) => left.mark(rows),
            None => rows,
        }
    }

    pub fn live(&self, rows: &[ForeignRow], now_ms: i64) -> ForeignLive {
        let mut live = ForeignLive::default();
        let Some(agy) = self.agy.get() else {
            return live;
        };
        let one = rows.len() == 1;
        for row in rows {
            let Some((Tool::Agy, id)) = foreign::parse(&row.id) else {
                continue;
            };
            let recent = (now_ms as f64) - row.since_ms < LIST_WITHIN_MS;
            if !one && !recent {
                if row.working {
                    live.agy_working.insert(id);
                }
                continue;
            }
            let read = agy.phone_read(&id, row.working);
            if read.working {
                live.agy_working.insert(id);
            }
            live.conversations.insert(row.id.clone(), read.conversation);
        }
        live
    }

    pub fn agents(&self, now_ms: i64) -> Vec<Agent> {
        self.kept.refresh(now_ms, self.kept.caller_rule(), None);
        self.marked(self.kept.rows(None))
    }

    pub fn agents_now(&self, tool: &str, now_ms: i64) -> Vec<Agent> {
        self.kept.refresh(now_ms, Rule::OnDemand, Some(tool));
        self.marked(self.kept.rows(Some(tool)))
    }

    pub fn rows(&self, now_ms: i64) -> Vec<ForeignRow> {
        self.agents(now_ms)
            .iter()
            .map(|a| self.told_row(a))
            .collect()
    }

    pub fn rows_now(&self, now_ms: i64) -> Vec<ForeignRow> {
        self.kept.refresh(now_ms, Rule::OnDemand, None);
        let rows = self.marked(self.kept.rows(None));
        rows.iter().map(|a| self.told_row(a)).collect()
    }

    fn told_row(&self, agent: &Agent) -> ForeignRow {
        ForeignRow {
            turn_failed: self.kept.turn_failed(agent),
            ..foreign_row(agent)
        }
    }

    pub fn folders(&self, now_ms: i64) -> Vec<PathBuf> {
        self.agents(now_ms)
            .into_iter()
            .filter(|agent| !agent.cwd.is_empty())
            .map(|agent| PathBuf::from(agent.cwd))
            .collect()
    }

    pub fn values(&self, now_ms: i64) -> Vec<Value> {
        let agents = self.agents(now_ms);
        let accounts = self.kept.codex_accounts();
        as_values(
            &agents,
            &self.kept.elsewhere(&agents),
            &self.kept,
            &accounts,
        )
    }

    pub fn delegated_values(&self, now_ms: i64) -> Vec<Value> {
        self.kept.refresh(now_ms, self.kept.caller_rule(), None);
        let delegated = self.kept.delegated();
        let elsewhere = self.kept.elsewhere(&delegated);
        let accounts = self.kept.codex_accounts();
        let mut values = as_values(&delegated, &elsewhere, &self.kept, &accounts);
        for value in &mut values {
            value["delegated"] = json!(true);
        }
        values
    }

    pub fn values_with_delegated(&self, now_ms: i64, delegated: bool) -> Vec<Value> {
        let agents = self.agents(now_ms);
        let accounts = self.kept.codex_accounts();
        let mut values = as_values(
            &agents,
            &self.kept.elsewhere(&agents),
            &self.kept,
            &accounts,
        );
        if delegated {
            let extra = self.kept.delegated();
            let elsewhere = self.kept.elsewhere(&extra);
            let mut extra_values = as_values(&extra, &elsewhere, &self.kept, &accounts);
            for value in &mut extra_values {
                value["delegated"] = json!(true);
            }
            values.extend(extra_values);
        }
        values
    }
}

impl Drop for EverySession {
    fn drop(&mut self) {
        self.close();
    }
}

fn as_values(
    agents: &[Agent],
    elsewhere: &HashSet<String>,
    kept: &Kept,
    pinned: &PinnedRows,
) -> Vec<Value> {
    agents
        .iter()
        .filter_map(|agent| {
            let mut value = serde_json::to_value(agent).ok()?;
            value["tool"] = json!(tool_of(&agent.id));
            pinned.mark(&agent.id, &mut value);
            if elsewhere.contains(&agent.id) {
                value["elsewhere"] = json!(true);
            }
            match kept.last_turn(agent) {
                Some(LastTurn::Failed(why)) => value["turnFailed"] = json!(why),
                Some(LastTurn::WentOn) => value["wentOn"] = json!(true),
                None => {}
            }
            Some(value)
        })
        .collect()
}

fn listable(dir: &Path) -> bool {
    !matches!(std::fs::read_dir(dir), Err(error) if error.kind() != ErrorKind::NotFound)
}

fn away_row(file: &Path) -> Option<Agent> {
    let own = !is_inner(file);
    own.then(|| codex_list::session(file)).flatten()
}

fn codex_source(roots: &Roots, away: SharedAway) -> Source {
    let sessions = roots.codex_sessions.clone();
    let within_days = roots.within_days;
    Source {
        tool: CODEX,
        folders: vec![sessions.clone()],
        read: Box::new(move |hidden: &HashSet<String>, now_ms| {
            let away = away.get().map(|lanes| lanes.away()).unwrap_or_default();
            if !listable(&sessions) {
                return None;
            }
            let found =
                codex_list::rollouts_skipping(&sessions, within_days, now_ms, CODEX_SCAN, hidden);
            let rows: Vec<Agent> = [found.shown, found.skipped]
                .iter()
                .flat_map(|paths| {
                    paths
                        .iter()
                        .filter(|path| !is_inner(path))
                        .take(CODEX_ROWS)
                        .filter_map(|path| codex_list::session(path))
                })
                .collect();
            Some(rows_with_away(&away, rows, away_row))
        }),
    }
}

type ReadStore = fn(&Path, &Path, f64, Duration) -> Option<Vec<Row>>;

fn antigravity_cli_source(roots: &Roots, counting: Counting) -> Source {
    let held = roots.agy_programs.cli.clone();
    let folder = roots.agy_root.clone();
    antigravity_source(roots, folder, summaries::rows_checked, held, counting)
}

fn antigravity_app_source(roots: &Roots, counting: Counting) -> Source {
    let folder = app_store::root_beside(&roots.agy_root);
    let held = roots.agy_programs.app.clone();
    antigravity_source(roots, folder, app_store::rows_checked, held, counting)
}

fn antigravity_source(
    roots: &Roots,
    folder: PathBuf,
    read: ReadStore,
    held: Held,
    counting: Counting,
) -> Source {
    let root = roots.agy_root.clone();
    let copy_dir = roots.agy_copy_dir.clone();
    Source {
        tool: ANTIGRAVITY,
        folders: vec![folder],
        read: Box::new(move |_, now_ms| {
            let now_secs = now_ms as f64 / 1000.0;
            let rows = read(&root, &copy_dir, now_secs, Duration::ZERO)?;
            if let Some(failures) = counting.failures.get() {
                failures.seen(rows.iter().map(|row| Seen {
                    row: row.row_id(),
                    count: row.steps,
                    written_ms: written_ms(row),
                }));
            }
            if let Some(removals) = counting.removals.get() {
                let counted = rows.iter().map(|row| (row.row_id(), row.steps));
                removals.seen(counted, now_ms);
            }
            Some(without_ended(rows, &held).iter().map(agy_agent).collect())
        }),
    }
}

fn notchling_source(roots: &Roots) -> Source {
    let home = roots.agent_home.clone();
    let within_days = roots.within_days;
    Source {
        tool: NOTCHLING,
        folders: vec![home.clone()],
        read: Box::new(move |_, now_ms| {
            if home.as_os_str().is_empty() {
                return Some(Vec::new());
            }
            if !listable(&notchling_list::sessions_dir(&home)) {
                return None;
            }
            Some(notchling_list::sessions(
                &home,
                within_days,
                now_ms,
                CODEX_ROWS,
                &pid_alive,
            ))
        }),
    }
}

pub const UNKNOWN_TOOL: &str = "Notchling doesn't know which tool runs that session.";

pub fn row_tool(row_id: &str) -> Option<RowTool> {
    if let Some(q) = Qualified::parse(row_id) {
        return row_tool(&q.id);
    }
    RowTool::of_session(row_id)
}

pub fn tool_of(row_id: &str) -> Option<&'static str> {
    row_tool(row_id).map(RowTool::name)
}

pub fn unknown_tool() -> ApiError {
    ApiError::bad_request(UNKNOWN_TOOL).with_reason("unknown_tool")
}

fn pid_alive(pid: u32) -> bool {
    notchling_engine::delegate::record::pid_alive(pid)
}

fn foreign_row(agent: &Agent) -> ForeignRow {
    ForeignRow {
        id: agent.id.clone(),
        name: agent.name.clone(),
        project: agent.project.clone(),
        cwd: agent.cwd.clone(),
        since_ms: agent.since_ms as f64,
        working: agent.group == AgentGroup::Working,
        needs_input: agent.group == AgentGroup::NeedsInput,
        transcript_path: agent.transcript_path.clone(),
        turn_failed: None,
    }
}

fn written_ms(row: &Row) -> i64 {
    (row.modified * 1000.0) as i64
}

pub fn agy_agent(row: &Row) -> Agent {
    Agent {
        id: row.row_id(),
        name: if row.title.trim().is_empty() {
            "Antigravity Session".to_owned()
        } else {
            row.title.clone()
        },
        project: Path::new(&row.folder)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        cwd: row.folder.clone(),
        group: if row.running {
            AgentGroup::Working
        } else {
            AgentGroup::Completed
        },
        label: if row.running {
            "Working"
        } else {
            "Antigravity"
        }
        .to_owned(),
        detail: None,
        since_ms: written_ms(row),
        target: AgentTarget::Resume {
            session_id: row.id.clone(),
            cwd: row.folder.clone(),
        },
        suggested_reply: None,
        transcript_path: None,
        host: "Antigravity".to_owned(),
        headless: false,
        config_dir: None,
        command: None,
        resume_session_id: None,
        at_prompt: false,
        node: None,
        worktree_path: None,
        blocker: None,
    }
}

fn is_inner(path: &Path) -> bool {
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let mut head = Vec::new();
    if file.take(HEAD_BYTES).read_to_end(&mut head).is_err() {
        return false;
    }
    let line = head.split(|&b| b == b'\n').next().unwrap_or_default();
    let Ok(first) = serde_json::from_slice::<Value>(line) else {
        return false;
    };
    let payload = &first["payload"];
    let named = |key: &str| payload[key].as_str().is_some_and(|s| !s.is_empty());
    named("parent_thread_id")
        || payload["thread_source"].as_str() == Some("subagent")
        || payload["cwd"].as_str().is_some_and(is_own_run)
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod failing_tests;

#[cfg(test)]
mod removing_tests;

#[cfg(test)]
mod codex_account_tests;
