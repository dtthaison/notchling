use crate::left_turns::LeftTurns;
use crate::turn_failures::{LastTurn, TurnFailures};
use notchling_engine::removed_sessions::{Removals, Removed};
use notchling_engine::sessions::{Agent, AgentGroup};
use notchling_platform::watch::Batch;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

pub const CACHE_MS: i64 = 2_000;
pub const LIVE_MS: i64 = 5_000;
pub const UNWATCHED_MS: i64 = 5_000;
pub const SAFETY_MS: i64 = 30_000;
pub const SINCE_SLACK_MS: i64 = 60_000;
pub const DELEGATED_ROWS: usize = 30;

pub(crate) type ReadRows = Box<dyn Fn(&HashSet<String>, i64) -> Option<Vec<Agent>> + Send + Sync>;
pub(crate) type ReadHidden = Box<dyn Fn() -> HashSet<String> + Send + Sync>;

pub(crate) struct Source {
    pub tool: &'static str,
    pub folders: Vec<PathBuf>,
    pub read: ReadRows,
}

pub(crate) struct Jobs {
    pub folder: PathBuf,
    pub read: ReadHidden,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Rule {
    OnDemand,
    Events,
    Polled,
}

const NOT_KEPT: u8 = 0;
const WATCHED: u8 = 1;
const UNWATCHED: u8 = 2;

#[derive(Default)]
struct Door {
    changes: AtomicU64,
    reading: Mutex<()>,
}

impl Door {
    fn changes(&self) -> u64 {
        self.changes.load(Ordering::SeqCst)
    }

    fn change(&self) {
        self.changes.fetch_add(1, Ordering::SeqCst);
    }
}

#[derive(Clone, Copy)]
struct Failed {
    since: i64,
    tried: i64,
    seen: u64,
}

impl Failed {
    fn due(&self, ask: &Ask) -> bool {
        let hopeful = self.tried - self.since < SAFETY_MS;
        let news = ask.rule == Rule::OnDemand || self.seen != ask.changes;
        let wait = if hopeful || news { CACHE_MS } else { SAFETY_MS };
        ask.now < self.tried || ask.now - self.tried >= wait
    }
}

struct Slot<T> {
    value: Option<T>,
    read_at: i64,
    seen: u64,
    reads: u64,
    failed: Option<Failed>,
}

struct Ask {
    now: i64,
    rule: Rule,
    changes: u64,
    gap: i64,
    live: bool,
    moved: bool,
}

impl<T: Default> Slot<T> {
    fn new() -> Slot<T> {
        Slot {
            value: None,
            read_at: 0,
            seen: 0,
            reads: 0,
            failed: None,
        }
    }

    fn due(&self, ask: Ask) -> bool {
        if self.value.is_none() {
            return true;
        }
        if let Some(failed) = self.failed {
            return failed.due(&ask);
        }
        let age = ask.now - self.read_at;
        if age < 0 || ask.moved || (self.seen != ask.changes && age >= ask.gap) {
            return true;
        }
        match ask.rule {
            Rule::OnDemand => age >= CACHE_MS,
            Rule::Events => age >= SAFETY_MS || (ask.live && age >= LIVE_MS),
            Rule::Polled => age >= UNWATCHED_MS,
        }
    }

    fn store(&mut self, value: Option<T>, now: i64, seen: u64) {
        self.reads += 1;
        match value {
            Some(value) => {
                self.value = Some(value);
                self.read_at = now;
                self.seen = seen;
                self.failed = None;
            }
            None => {
                let in_a_row = |f: &Failed| now - f.tried <= 2 * SAFETY_MS;
                let since = self
                    .failed
                    .filter(in_a_row)
                    .map_or(now, |f| f.since.min(now));
                self.failed = Some(Failed {
                    since,
                    tried: now,
                    seen,
                });
                if self.value.is_none() || now - since >= SAFETY_MS {
                    self.value = Some(T::default());
                    self.read_at = now;
                }
            }
        }
    }
}

struct ToolSlot {
    rows: Slot<Vec<Agent>>,
    hidden: Arc<HashSet<String>>,
}

struct State {
    jobs: Slot<()>,
    hidden: Arc<HashSet<String>>,
    ours: HashSet<String>,
    left: BTreeSet<String>,
    gone: Arc<Removed>,
    tools: Vec<ToolSlot>,
    sent: Lists,
    out: VecDeque<Lists>,
}

impl State {
    fn shown(&self, agent: &Agent) -> Agent {
        let mut agent = agent.clone();
        if agent.group == AgentGroup::Completed && self.ours.contains(&agent.id) {
            agent.group = AgentGroup::Working;
            agent.label = "Working".to_owned();
        }
        agent
    }

    fn elsewhere(&self, agents: &[Agent]) -> HashSet<String> {
        agents
            .iter()
            .filter(|agent| agent.group == AgentGroup::Working)
            .map(|agent| &agent.id)
            .filter(|id| !self.ours.contains(*id) && !self.left.contains(*id))
            .cloned()
            .collect()
    }
}

#[derive(Clone, Default)]
pub(crate) struct Lists {
    pub elsewhere: HashSet<String>,
    pub rows: Vec<Agent>,
    pub delegated: Vec<Agent>,
    pub accounts: super::PinnedRows,
}

pub(crate) struct Kept {
    jobs: Jobs,
    jobs_door: Door,
    sources: Vec<(Source, Door)>,
    running: OnceLock<super::Running>,
    left: OnceLock<Arc<LeftTurns>>,
    failures: super::SharedFailures,
    removals: OnceLock<Arc<Removals>>,
    codex_account: OnceLock<super::CodexAccountsLookup>,
    away: super::SharedAway,
    state: Mutex<State>,
    mode: AtomicU8,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Kept {
    pub fn new(jobs: Jobs, sources: Vec<Source>, failures: super::SharedFailures) -> Kept {
        let hidden: Arc<HashSet<String>> = Arc::default();
        let tools = sources
            .iter()
            .map(|_| ToolSlot {
                rows: Slot::new(),
                hidden: hidden.clone(),
            })
            .collect();
        Kept {
            jobs,
            jobs_door: Door::default(),
            sources: sources.into_iter().map(|s| (s, Door::default())).collect(),
            running: OnceLock::new(),
            left: OnceLock::new(),
            failures,
            removals: OnceLock::new(),
            codex_account: OnceLock::new(),
            away: super::SharedAway::default(),
            state: Mutex::new(State {
                jobs: Slot::new(),
                hidden,
                ours: HashSet::new(),
                left: BTreeSet::new(),
                gone: Arc::default(),
                tools,
                sent: Lists::default(),
                out: VecDeque::new(),
            }),
            mode: AtomicU8::new(NOT_KEPT),
        }
    }

    pub fn with_away(mut self, away: super::SharedAway) -> Kept {
        self.away = away;
        self
    }

    pub fn attach_away(&self, lanes: Arc<crate::codex_ops::StoreLanes>) {
        let _ = self.away.set(lanes);
        self.look_again(super::CODEX);
    }

    pub fn away_lanes(&self) -> Option<&Arc<crate::codex_ops::StoreLanes>> {
        self.away.get()
    }

    fn away_folders(&self) -> Vec<PathBuf> {
        let away = self.away_lanes();
        away.map(|lanes| lanes.away_folders()).unwrap_or_default()
    }

    pub fn look_again(&self, tool: &str) {
        for (index, (source, door)) in self.sources.iter().enumerate() {
            if source.tool == tool {
                door.change();
                lock(&self.state).tools[index].rows.read_at = 0;
            }
        }
    }

    pub fn attach_running(&self, running: super::Running) {
        let _ = self.running.set(running);
    }

    pub fn attach_codex_account(&self, lookup: super::CodexAccountsLookup) {
        let _ = self.codex_account.set(lookup);
    }

    pub fn codex_accounts(&self) -> super::PinnedRows {
        self.codex_account
            .get()
            .map(|lookup| lookup())
            .unwrap_or_default()
    }

    pub fn attach_left(&self, left: Arc<LeftTurns>) {
        let _ = self.left.set(left);
    }

    pub fn attach_failures(&self, failures: Arc<TurnFailures>) {
        let _ = self.failures.set(failures);
    }

    pub fn last_turn(&self, agent: &Agent) -> Option<LastTurn> {
        self.failures.get()?.last_turn(agent)
    }

    pub fn unread_failures(&self, now_ms: i64) -> Vec<String> {
        let settled = now_ms.saturating_sub(CACHE_MS);
        let failures = self.failures.get();
        failures.map_or_else(Vec::new, |failures| failures.unread(settled))
    }

    pub fn turn_failed(&self, agent: &Agent) -> Option<String> {
        self.failures.get()?.of(agent)
    }

    pub fn attach_removals(&self, removals: Arc<Removals>) {
        let _ = self.removals.set(removals);
    }

    pub fn elsewhere(&self, agents: &[Agent]) -> HashSet<String> {
        self.elsewhere_in(&lock(&self.state), agents)
    }

    fn elsewhere_in(&self, state: &State, agents: &[Agent]) -> HashSet<String> {
        if self.running.get().is_none() {
            return HashSet::new();
        }
        state.elsewhere(agents)
    }

    pub fn folders(&self) -> Vec<PathBuf> {
        std::iter::once(&self.jobs.folder)
            .chain(self.sources.iter().flat_map(|(s, _)| &s.folders))
            .filter(|f| !f.as_os_str().is_empty())
            .cloned()
            .chain(self.away_folders())
            .collect()
    }

    pub fn watched(&self, events: bool) {
        let mode = if events { WATCHED } else { UNWATCHED };
        self.mode.store(mode, Ordering::SeqCst);
    }

    pub fn not_kept(&self) {
        self.mode.store(NOT_KEPT, Ordering::SeqCst);
        lock(&self.state).out.clear();
    }

    pub fn caller_rule(&self) -> Rule {
        match self.mode.load(Ordering::SeqCst) {
            WATCHED => Rule::Events,
            _ => Rule::OnDemand,
        }
    }

    pub fn keeper_rule(&self) -> Rule {
        match self.mode.load(Ordering::SeqCst) {
            UNWATCHED => Rule::Polled,
            _ => Rule::Events,
        }
    }

    pub fn mark(&self, batch: &Batch) {
        if batch.rescan {
            self.mark_all();
            return;
        }
        let under = |folder: &Path| {
            !folder.as_os_str().is_empty() && batch.paths.iter().any(|p| p.starts_with(folder))
        };
        if under(&self.jobs.folder) {
            self.jobs_door.change();
        }
        let away = self.away_folders();
        for (source, door) in &self.sources {
            let lanes = away.iter().filter(|_| source.tool == super::CODEX);
            if source.folders.iter().chain(lanes).any(|f| under(f)) {
                door.change();
            }
        }
    }

    pub fn mark_all(&self) {
        self.jobs_door.change();
        for (_, door) in &self.sources {
            door.change();
        }
    }

    #[cfg(test)]
    pub(super) fn held_state(&self) -> impl Sized + '_ {
        lock(&self.state)
    }

    pub fn refresh(&self, now: i64, rule: Rule, only: Option<&str>) {
        let mut read = self.refresh_jobs(now, rule);
        for (index, (source, _)) in self.sources.iter().enumerate() {
            if only.is_none_or(|tool| tool == source.tool) {
                read |= self.refresh_tool(index, now, rule);
            }
        }
        let mut ours = self.runs();
        for index in self.just_ended(&ours) {
            read |= self.refresh_tool(index, now, rule);
            ours = self.runs();
        }
        let left = self.left.get().map(|left| left.held()).unwrap_or_default();
        let mut state = lock(&self.state);
        let gone = self.removals.get().map(|r| r.current()).unwrap_or_default();
        let moved = state.ours != ours || state.left != left || state.gone != gone;
        state.ours = ours;
        state.left = left;
        state.gone = gone;
        if read || moved {
            self.note(&mut state);
        }
    }

    fn runs(&self) -> HashSet<String> {
        self.running.get().map(|runs| runs()).unwrap_or_default()
    }

    fn just_ended(&self, ours: &HashSet<String>) -> Vec<usize> {
        let mut state = lock(&self.state);
        let State {
            ours: before,
            tools,
            ..
        } = &mut *state;
        let ended = |agent: &Agent| {
            agent.group == AgentGroup::Working
                && before.contains(&agent.id)
                && !ours.contains(&agent.id)
        };
        let mut again = Vec::new();
        for (index, tool) in tools.iter_mut().enumerate() {
            if tool.rows.value.iter().flatten().any(ended) {
                tool.rows.read_at = 0;
                again.push(index);
            }
        }
        again
    }

    fn jobs_due(&self, state: &State, now: i64, rule: Rule) -> bool {
        state.jobs.due(Ask {
            now,
            rule,
            changes: self.jobs_door.changes(),
            gap: 0,
            live: false,
            moved: false,
        })
    }

    fn refresh_jobs(&self, now: i64, rule: Rule) -> bool {
        let before = {
            let state = lock(&self.state);
            if !self.jobs_due(&state, now, rule) {
                return false;
            }
            state.jobs.reads
        };
        let _one = lock(&self.jobs_door.reading);
        if lock(&self.state).jobs.reads != before {
            return false;
        }
        let seen = self.jobs_door.changes();
        let hidden = (self.jobs.read)();
        let mut state = lock(&self.state);
        if *state.hidden != hidden {
            state.hidden = Arc::new(hidden);
        }
        state.jobs.store(Some(()), now, seen);
        true
    }

    fn refresh_tool(&self, index: usize, now: i64, rule: Rule) -> bool {
        let (source, door) = &self.sources[index];
        let before = {
            let state = lock(&self.state);
            let tool = &state.tools[index];
            let live = tool
                .rows
                .value
                .iter()
                .flatten()
                .any(|a| matches!(a.group, AgentGroup::Working | AgentGroup::NeedsInput));
            let due = tool.rows.due(Ask {
                now,
                rule,
                changes: door.changes(),
                gap: CACHE_MS,
                live,
                moved: !Arc::ptr_eq(&tool.hidden, &state.hidden),
            });
            if !due {
                return false;
            }
            tool.rows.reads
        };
        let _one = lock(&door.reading);
        let hidden = {
            let state = lock(&self.state);
            if state.tools[index].rows.reads != before {
                return false;
            }
            state.hidden.clone()
        };
        let seen = door.changes();
        let read = AssertUnwindSafe(|| (source.read)(&hidden, now));
        let rows = catch_unwind(read).unwrap_or_default();
        let mut state = lock(&self.state);
        let tool = &mut state.tools[index];
        if rows.is_some() {
            tool.hidden = hidden;
        }
        tool.rows.store(rows, now, seen);
        true
    }

    fn composed(&self, state: &State, only: Option<&str>) -> Vec<Agent> {
        let mut listed: HashSet<&str> = HashSet::new();
        self.sources
            .iter()
            .zip(&state.tools)
            .filter(|((source, _), _)| only.is_none_or(|tool| tool == source.tool))
            .flat_map(|(_, tool)| tool.rows.value.iter().flatten())
            .filter(|agent| !state.hidden.contains(&agent.id) && listed.insert(&agent.id))
            .filter(|agent| !state.gone.hides(&agent.id))
            .map(|agent| state.shown(agent))
            .collect()
    }

    fn delegated_in(&self, state: &State) -> Vec<Agent> {
        let mut listed: HashSet<&str> = HashSet::new();
        let mut jobs: Vec<(&str, &Agent)> = self
            .sources
            .iter()
            .zip(&state.tools)
            .flat_map(|((source, _), tool)| {
                let rows = tool.rows.value.iter().flatten();
                rows.map(move |agent| (source.tool, agent))
            })
            .filter(|(_, agent)| state.hidden.contains(&agent.id) && listed.insert(&agent.id))
            .filter(|(_, agent)| !state.gone.hides(&agent.id))
            .collect();
        jobs.sort_by(|(_, a), (_, b)| b.since_ms.cmp(&a.since_ms).then(a.id.cmp(&b.id)));
        let mut taken: HashMap<&str, usize> = HashMap::new();
        jobs.into_iter()
            .filter(|(tool, _)| {
                let count = taken.entry(tool).or_default();
                *count += 1;
                *count <= DELEGATED_ROWS
            })
            .map(|(_, agent)| state.shown(agent))
            .collect()
    }

    pub fn rows(&self, only: Option<&str>) -> Vec<Agent> {
        self.composed(&lock(&self.state), only)
    }

    pub fn removed(&self, id: &str) -> Option<Agent> {
        let state = lock(&self.state);
        if state.hidden.contains(id) || !state.gone.hides(id) {
            return None;
        }
        let mut rows = state
            .tools
            .iter()
            .flat_map(|t| t.rows.value.iter().flatten());
        rows.find(|agent| agent.id == id)
            .map(|agent| state.shown(agent))
    }

    pub fn delegated(&self) -> Vec<Agent> {
        self.delegated_in(&lock(&self.state))
    }

    fn note(&self, state: &mut State) {
        if self.mode.load(Ordering::SeqCst) == NOT_KEPT
            || state.jobs.value.is_none()
            || state.tools.iter().any(|t| t.rows.value.is_none())
        {
            return;
        }
        let rows = self.composed(state, None);
        let delegated = self.delegated_in(state);
        let mut elsewhere = self.elsewhere_in(state, &rows);
        elsewhere.extend(self.elsewhere_in(state, &delegated));
        let lists = Lists {
            elsewhere,
            rows,
            delegated,
            accounts: self.codex_accounts(),
        };
        if !same(&state.sent.rows, &lists.rows)
            || !same(&state.sent.delegated, &lists.delegated)
            || state.sent.elsewhere != lists.elsewhere
            || state.sent.accounts != lists.accounts
        {
            state.sent = lists.clone();
            state.out.push_back(lists);
        }
    }

    pub fn take_out(&self) -> VecDeque<Lists> {
        std::mem::take(&mut lock(&self.state).out)
    }
}

pub(crate) fn same(sent: &[Agent], rows: &[Agent]) -> bool {
    sent.len() == rows.len()
        && rows
            .iter()
            .all(|row| sent.iter().any(|old| alike(old, row)))
}

fn alike(old: &Agent, new: &Agent) -> bool {
    let writing = old.group == AgentGroup::Working
        && new.group == AgentGroup::Working
        && old.since_ms.abs_diff(new.since_ms) < SINCE_SLACK_MS.unsigned_abs();
    if !writing {
        return old == new;
    }
    let mut unmoved = new.clone();
    unmoved.since_ms = old.since_ms;
    *old == unmoved
}
