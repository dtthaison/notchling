use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use notchling_engine::catalog::{ModelInfo, Tool as CatalogTool};
use notchling_engine::sessions::Agent;
use notchling_engine::transcript::model::Conversation;
use notchling_local_api::{
    ensure_daemon, ensure_daemon_after, ops, topics, Client, ClientError, Started, SOCKET_NAME,
};
use serde_json::Value;

#[cfg(test)]
use notchling_local_api::Event;

use crate::chat::asks::{self, AskFeed};
use crate::chat::data::DataRoot;
use crate::chat::gate_feed::GateFeed;
use crate::chat::outbox::{Bubble, OutboxFeed, OutboxRow, Wait};
use crate::chat::reload_feed::ReloadFeed;
use crate::chat::running::{self, Running};
use crate::leftover::{replace_at, Holder, Replaced};
use crate::tools::live::ToolLive;

mod apply;
mod connect;
mod follow;
mod others;
mod recovery;

use apply::held_change;
use connect::{connect, Connected};
pub use others::{JobMarks, Others};
use recovery::Recovery;

pub type Starter = Arc<dyn Fn(&Path) -> Result<Started, ClientError> + Send + Sync>;

pub type Stopper = Arc<dyn Fn(&Path, bool) -> Replaced + Send + Sync>;

pub type Successor = Arc<dyn Fn(&Path, u32) -> Result<Started, ClientError> + Send + Sync>;

#[derive(Clone)]
pub struct Replacement {
    pub stop: Stopper,
    pub start: Successor,
}

pub fn replacement_for(exe: &Path) -> Option<Replacement> {
    let binary = notchling_binary(exe)?;
    Some(Replacement {
        stop: Arc::new(replace_at),
        start: Arc::new(move |socket, pid| ensure_daemon_after(&binary, socket, pid)),
    })
}

const CLOSED_FOR: u32 = 15;
const CLOSED_AGAIN_WITHIN: u32 = 10;
const START_AGAIN_AFTER: u32 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Backoff {
    pub first: Duration,
    pub max: Duration,
}

impl Default for Backoff {
    fn default() -> Self {
        Backoff {
            first: Duration::from_secs(1),
            max: Duration::from_secs(10),
        }
    }
}

impl Backoff {
    fn closed_again(&self, before: Instant) -> bool {
        before.elapsed() < self.first * CLOSED_AGAIN_WITHIN
    }

    fn closed_long(&self, since: Instant) -> bool {
        since.elapsed() >= self.first * CLOSED_FOR
    }

    fn may_start(&self, last: Option<Instant>) -> bool {
        last.is_none_or(|at| at.elapsed() >= self.first * START_AGAIN_AFTER)
    }

    pub fn delay(&self, attempt: u32) -> Duration {
        self.first
            .checked_mul(1u32.checked_shl(attempt).unwrap_or(u32::MAX))
            .unwrap_or(self.max)
            .min(self.max)
    }
}

#[derive(Clone)]
pub struct SourceConfig {
    pub socket: PathBuf,
    pub start: Option<Starter>,
    pub backoff: Backoff,
    pub version: String,
    pub check_server: bool,
}

pub fn notchling_binary(exe: &Path) -> Option<PathBuf> {
    exe.parent()
        .map(|dir| dir.join(format!("notchling{}", std::env::consts::EXE_SUFFIX)))
}

pub fn config_for(root: &DataRoot, exe: Option<&Path>) -> Option<SourceConfig> {
    if root.fixture.is_some() {
        return None;
    }
    let start = exe.and_then(notchling_binary).map(|binary| {
        let starter: Starter = Arc::new(move |socket| ensure_daemon(&binary, socket));
        starter
    });
    Some(SourceConfig {
        socket: root.data_dir.join(SOCKET_NAME),
        start,
        backoff: Backoff::default(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        check_server: true,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Files,
    Connecting,
    Daemon,
    Slow,
    Down,
    Reconnecting,
    Restarting,
    Untrusted,
}

impl Link {
    pub fn attached(self) -> bool {
        matches!(self, Link::Daemon | Link::Slow)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub agents: Option<Vec<Agent>>,
    pub shells: Vec<Agent>,
    pub remote_codex: Vec<Agent>,
    pub others: Option<Others>,
    pub kept: Option<Others>,
    pub job_marks: Arc<JobMarks>,
    pub prompts: Option<Vec<Value>>,
    pub tools: ToolLive,
    pub outbox: OutboxFeed,
    pub asks: AskFeed,
    pub reloads: ReloadFeed,
    pub gates: GateFeed,
    pub answered: HashSet<String>,
    pub link: Link,
    pub holder: Option<Holder>,
    pub generation: u64,
}

impl View {
    pub fn daemon_down(&self) -> bool {
        self.link == Link::Down
    }

    pub fn holder_words(&self) -> Option<String> {
        let held = self
            .holder
            .as_ref()
            .filter(|_| self.link == Link::Untrusted);
        held.map(Holder::words)
    }

    pub fn note(&self) -> Option<&'static str> {
        match self.link {
            Link::Down => Some(DAEMON_DOWN_NOTE),
            Link::Slow => Some(notchling_locale::chat::daemon_slow()),
            Link::Reconnecting => Some(notchling_locale::chat::daemon_reconnecting()),
            Link::Restarting => Some(notchling_locale::chat::daemon_restarting()),
            Link::Untrusted => Some(DAEMON_UNTRUSTED_NOTE),
            Link::Files | Link::Connecting | Link::Daemon => None,
        }
    }
}

pub const DAEMON_DOWN_NOTE: &str = "Daemon not running";

pub const DAEMON_UNTRUSTED_NOTE: &str = "Daemon not trusted";

struct State {
    agents: Option<Vec<Agent>>,
    shells: Vec<Agent>,
    remote_codex: Vec<Agent>,
    others: Option<Others>,
    kept: Option<Others>,
    job_marks: Arc<JobMarks>,
    prompts: Option<Vec<Value>>,
    tools: ToolLive,
    outbox: OutboxFeed,
    asks: AskFeed,
    reloads: ReloadFeed,
    gates: GateFeed,
    opens: Vec<PathBuf>,
    settings_opens: Vec<String>,
    inbox_asked: bool,
    catalog: HashMap<CatalogTool, Vec<ModelInfo>>,
    catalog_generation: u64,
    answered: HashSet<String>,
    link: Link,
    holder: Option<Holder>,
    daemon: Option<(u32, Instant)>,
    connection: u64,
    generation: u64,
}

struct Shared {
    state: Mutex<State>,
    stop: AtomicBool,
    catalog_ask: AtomicBool,
}

impl Shared {
    fn set(&self, link: Link, agents: Option<Vec<Agent>>) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.link != link || state.agents != agents {
            state.link = link;
            state.agents = agents;
            state.generation += 1;
        }
    }

    fn set_shells(&self, shells: Vec<Agent>) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.shells != shells {
            state.shells = shells;
            state.generation += 1;
        }
    }

    fn set_remote_codex(&self, rows: Vec<Agent>) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.remote_codex != rows {
            state.remote_codex = rows;
            state.generation += 1;
        }
    }

    fn set_catalog(&self, tool: CatalogTool, models: Vec<ModelInfo>) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.catalog.get(&tool) != Some(&models) {
            state.catalog.insert(tool, models);
            state.catalog_generation += 1;
        }
    }

    fn set_prompts(&self, prompts: Option<Vec<Value>>) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.prompts != prompts {
            state.prompts = prompts;
            state.generation += 1;
        }
    }

    fn reseed_outbox(&self, fresh: OutboxFeed) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = state.outbox.clone();
        next.reseed_rows(fresh);
        if state.outbox != next {
            state.outbox = next;
            state.generation += 1;
        }
    }

    fn set_holder(&self, holder: Option<Holder>) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let stuck = matches!(&state.holder, Some(Holder::Stuck { pid }) if holder.as_ref().is_some_and(|h| h.pid() == *pid));
        if state.holder != holder && !stuck {
            state.holder = holder;
            state.generation += 1;
        }
    }

    fn slow_link(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.link != Link::Slow {
            state.link = Link::Slow;
            state.generation += 1;
        }
    }

    fn lose_link(&self, link: Link) {
        if link != Link::Untrusted {
            self.set_holder(None);
        }
        self.set_prompts(None);
        self.set_shells(Vec::new());
        self.set_remote_codex(Vec::new());
        self.keep_accounts();
        self.set_others(None);
        self.clear_outbox_rows();
        self.reseed_asks(AskFeed::default());
        self.reset_tools();
        self.set(link, None);
    }

    fn set_daemon(&self, pid: Option<u32>) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.daemon = pid.map(|pid| (pid, Instant::now())).or(state.daemon);
        state.connection += 1;
    }

    fn reseed_reloads(&self, fresh: ReloadFeed) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.reloads != fresh {
            state.reloads = fresh;
            state.generation += 1;
        }
    }

    fn reseed_asks(&self, fresh: AskFeed) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.asks != fresh {
            state.asks = fresh;
            state.generation += 1;
        }
    }

    fn clear_outbox_rows(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = state.outbox.clone();
        next.clear_rows();
        if state.outbox != next {
            state.outbox = next;
            state.generation += 1;
        }
    }

    fn reset_tools(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.tools != ToolLive::default() {
            state.tools = ToolLive::default();
            state.generation += 1;
        }
    }

    fn link(&self) -> Link {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).link
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }
}

pub struct SessionSource {
    shared: Arc<Shared>,
}

impl SessionSource {
    pub fn files() -> SessionSource {
        SessionSource::with_link(Link::Files)
    }

    #[cfg(test)]
    pub fn attached() -> SessionSource {
        SessionSource::with_link(Link::Daemon)
    }

    #[cfg(test)]
    pub fn seed_event(&self, event: Event) {
        self.shared.apply(event);
    }

    #[cfg(test)]
    pub fn seed_loss(&self) {
        self.shared.lose_link(Link::Reconnecting);
    }

    #[cfg(test)]
    pub fn seed_daemon(&self, pid: u32) {
        self.shared.set_daemon(Some(pid));
        self.shared.set(Link::Daemon, Some(Vec::new()));
    }

    #[cfg(test)]
    pub fn seed_agents(&self, agents: Vec<Agent>) {
        self.shared.set(Link::Daemon, Some(agents));
    }

    #[cfg(test)]
    pub fn take_event(&self, name: &str, data: Value) {
        let event = notchling_local_api::Event {
            event: name.into(),
            data,
        };
        self.shared.apply(event);
    }

    #[cfg(test)]
    pub fn seed_outbox(&self, rows: &[Value]) {
        let mut state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        state.outbox.seed(rows);
        state.generation += 1;
    }

    pub fn set_session_account(
        &self,
        id: &str,
        account: Option<crate::tools::live::SessionAccount>,
        revision: u64,
    ) -> bool {
        let mut state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        let newest = state.tools.set_account(id, account, revision);
        state.generation += 1;
        newest
    }

    fn with_link(link: Link) -> SessionSource {
        SessionSource {
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    agents: None,
                    shells: Vec::new(),
                    remote_codex: Vec::new(),
                    others: None,
                    kept: None,
                    job_marks: Arc::default(),
                    prompts: None,
                    tools: ToolLive::default(),
                    outbox: OutboxFeed::default(),
                    asks: AskFeed::default(),
                    reloads: ReloadFeed::default(),
                    gates: GateFeed::default(),
                    opens: Vec::new(),
                    settings_opens: Vec::new(),
                    inbox_asked: false,
                    catalog: HashMap::new(),
                    catalog_generation: 0,
                    answered: HashSet::new(),
                    link,
                    holder: None,
                    daemon: None,
                    connection: 0,
                    generation: 0,
                }),
                stop: AtomicBool::new(false),
                catalog_ask: AtomicBool::new(false),
            }),
        }
    }

    pub fn start(config: SourceConfig) -> SessionSource {
        SessionSource::start_replacing(config, None)
    }

    pub fn start_replacing(
        config: SourceConfig,
        replacement: Option<Replacement>,
    ) -> SessionSource {
        let source = SessionSource::with_link(Link::Connecting);
        let shared = source.shared.clone();
        let spawned = std::thread::Builder::new()
            .name("notchling-sessions".into())
            .spawn(move || run(config, replacement, &shared));
        if spawned.is_err() {
            source.shared.set(Link::Down, None);
        }
        source
    }

    pub fn for_run(root: Option<&DataRoot>, exe: Option<&Path>) -> SessionSource {
        match root.and_then(|root| config_for(root, exe)) {
            Some(config) => SessionSource::start_replacing(config, exe.and_then(replacement_for)),
            None => SessionSource::files(),
        }
    }

    pub fn working(&self) -> bool {
        let state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        state
            .agents
            .iter()
            .flatten()
            .any(|agent| agent.group == notchling_engine::sessions::AgentGroup::Working)
    }

    pub fn view(&self) -> View {
        let state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        View {
            agents: state.agents.clone(),
            shells: state.shells.clone(),
            remote_codex: state.remote_codex.clone(),
            others: state.others.clone(),
            kept: state.kept.clone(),
            job_marks: state.job_marks.clone(),
            prompts: state.prompts.clone(),
            tools: state.tools.clone(),
            outbox: state.outbox.clone(),
            asks: state.asks.clone(),
            reloads: state.reloads.clone(),
            gates: state.gates.clone(),
            answered: state.answered.clone(),
            link: state.link,
            holder: state.holder.clone(),
            generation: state.generation,
        }
    }

    pub fn catalog(&self, tool: CatalogTool) -> Vec<ModelInfo> {
        let state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        state.catalog.get(&tool).cloned().unwrap_or_default()
    }

    pub fn connection(&self) -> u64 {
        let state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        state.connection
    }

    pub fn catalog_generation(&self) -> u64 {
        let state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        state.catalog_generation
    }

    pub fn ask_catalog(&self) {
        self.shared.catalog_ask.store(true, Ordering::SeqCst);
    }

    pub fn held(&self) -> (Option<Vec<Value>>, HashSet<String>) {
        let state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        (state.prompts.clone(), state.answered.clone())
    }

    pub fn outbox_bubbles(&self, agent: &Agent, conversation: &Conversation) -> Vec<Bubble> {
        let state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        state
            .outbox
            .bubbles_for_in_at(agent, conversation, now_ms())
    }

    pub fn running_command(&self, agent: &Agent, conversation: &Conversation) -> Option<Running> {
        let state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        let rows = state.outbox.rows_for(agent);
        running::command(rows, conversation, agent.at_prompt, now_ms())
    }

    pub fn ask_rows(&self, agent: &Agent) -> Vec<asks::AskRow> {
        let state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        state.asks.rows_for(agent).into_iter().cloned().collect()
    }

    pub fn ask_ids(&self) -> Vec<String> {
        let state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        state.asks.ids()
    }

    pub fn asks(&self) -> AskFeed {
        let state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        state.asks.clone()
    }

    pub fn take_open(&self) -> Option<PathBuf> {
        let mut state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        match state.opens.is_empty() {
            true => None,
            false => Some(state.opens.remove(0)),
        }
    }

    pub fn take_inbox_asked(&self) -> bool {
        let mut state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut state.inbox_asked)
    }

    pub fn take_settings_open(&self) -> Option<String> {
        let mut state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        match state.settings_opens.is_empty() {
            true => None,
            false => Some(state.settings_opens.remove(0)),
        }
    }

    pub fn reloads(&self) -> ReloadFeed {
        let state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        state.reloads.clone()
    }

    pub fn gate(&self, agent: &Agent) -> Option<crate::chat::gate_feed::GateRow> {
        let state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        state.gates.of(agent).cloned()
    }

    pub fn absorb_reload(&self, id: &str, reply: &Value) {
        let mut state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.reloads.absorb(id, reply) {
            state.generation += 1;
        }
    }

    pub fn starts_over(&self, draft: &str) {
        let mut state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        state.tools.starts_over(draft);
    }

    pub fn link(&self) -> Link {
        self.shared.link()
    }

    pub fn daemon(&self) -> Option<(u32, Instant)> {
        let state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        state.daemon
    }

    pub fn turn_began(&self, row: &str) {
        let mut state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.link.attached() && state.tools.began(row) {
            state.generation += 1;
        }
    }

    pub fn outbox_covers(&self, id: &str) -> bool {
        let state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        state.outbox.covers(id)
    }

    pub fn outbox_wait(&self, id: &str, text: &str) -> Wait {
        let state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        state.outbox.wait(id, text)
    }

    pub fn outbox_holding_until(&self, agent: &Agent) -> Option<i64> {
        let state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        state.outbox.holding_until(agent)
    }

    pub fn outbox_removed(&self, id: &str) -> Option<String> {
        let state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        state.outbox.removed(id).map(str::to_owned)
    }

    pub fn outbox_known(&self) -> bool {
        let state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        state.outbox.known()
    }

    pub fn outbox_rows(&self, agent: &Agent) -> Vec<OutboxRow> {
        let state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        state.outbox.rows_for(agent).to_vec()
    }

    pub fn settle_outbox_for(&self, agent: &Agent, conversation: &Conversation) {
        let mut state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.outbox.settle_for(agent, conversation, now_ms()) {
            state.generation += 1;
        }
    }

    pub fn settle_outbox_expired(&self, agent: &Agent, conversation: &Conversation) {
        let mut state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = now_ms();
        if state.outbox.sent_expired(agent, now)
            && state.outbox.settle_for(agent, conversation, now)
        {
            state.generation += 1;
        }
    }

    pub fn settle_outbox(&self, session: &str, conversation: &Conversation) {
        let mut state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.outbox.settle(session, conversation, now_ms()) {
            state.generation += 1;
        }
    }

    pub fn was_deleted(&self, id: &str) -> bool {
        let state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        state.tools.deleted.contains(id)
    }

    pub fn mark_answered(&self, key: &str) {
        let mut state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.answered.insert(key.to_owned()) {
            state.generation += 1;
        }
    }

    pub fn unmark_answered(&self, key: &str) {
        let mut state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.answered.remove(key) {
            state.generation += 1;
        }
    }

    pub fn generation(&self) -> u64 {
        self.shared
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .generation
    }
}

impl Drop for SessionSource {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
    }
}

fn run(config: SourceConfig, replacement: Option<Replacement>, shared: &Shared) {
    let mut recovery = Recovery::default();
    let mut successor = Takeover {
        replacement,
        tried: false,
        late: None,
    };
    let mut failures = 0u32;
    while !shared.stopped() {
        successor.before_connect(&config.socket);
        let mut made = connect(&config, &mut recovery);
        if matches!(made, Err(ClientError::UntrustedServer(_)))
            && successor.untrusted(&config.socket, shared)
        {
            made = connect(&config, &mut recovery);
        }
        let link = match made {
            Ok(Connected {
                client,
                pid,
                rows,
                listed,
                others,
                first_others,
                prompts,
                outbox,
                asks,
                reloads,
            }) => {
                successor.connected();
                recovery.reached();
                if shared.link().attached() {
                    shared.keep_accounts();
                    shared.reset_tools();
                }
                shared.set_daemon(pid);
                shared.set_holder(None);
                shared.set_prompts(prompts);
                shared.reseed_reloads(reloads);
                shared.set_others(others);
                shared.reseed_outbox(outbox);
                shared.reseed_asks(asks);
                shared.set_rows(rows);
                failures = 0;
                match follow::follow(client, first_others, listed, config.backoff, shared) {
                    Ok(()) => return,
                    Err(e) => recovery.left(&e, &config),
                }
            }
            Err(e) => {
                failures = failures.saturating_add(1);
                recovery.failed(&e, &config)
            }
        };
        if shared.stopped() {
            return;
        }
        match link {
            Some(Link::Slow) => shared.slow_link(),
            Some(link) => shared.lose_link(link),
            None => failures = failures.min(1),
        }
        let wait = config.backoff.delay(failures.saturating_sub(1));
        recovery.rest(wait, &config.socket, shared);
    }
}

struct Takeover {
    replacement: Option<Replacement>,
    tried: bool,
    late: Option<u32>,
}

impl Takeover {
    fn before_connect(&mut self, socket: &Path) {
        let (Some(replacement), Some(pid)) = (&self.replacement, self.late) else {
            return;
        };
        if matches!((replacement.stop)(socket, false), Replaced::Nobody) {
            self.late = None;
            let _ = (replacement.start)(socket, pid);
        }
    }

    fn connected(&mut self) {
        self.late = None;
    }

    fn untrusted(&mut self, socket: &Path, shared: &Shared) -> bool {
        let Some(replacement) = &self.replacement else {
            return false;
        };
        match (replacement.stop)(socket, !self.tried) {
            Replaced::Stopped(pid) => {
                self.tried = true;
                shared.set_holder(None);
                let _ = (replacement.start)(socket, pid);
                true
            }
            Replaced::Stuck(holder) => {
                self.tried = true;
                self.late = Some(holder.pid());
                shared.set_holder(Some(holder));
                false
            }
            Replaced::Left(holder) => {
                shared.set_holder(Some(holder));
                false
            }
            Replaced::Nobody => false,
        }
    }
}

pub fn remote_shells(rows: Vec<Agent>) -> Vec<Agent> {
    rows.into_iter()
        .filter(|a| crate::chat::remote::is_remote(a) && crate::chat::remote::is_shell(a))
        .collect()
}

pub fn remote_codex(rows: Vec<Agent>) -> Vec<Agent> {
    rows.into_iter()
        .filter(|a| crate::chat::remote::is_remote(a) && crate::chat::remote::is_codex(a))
        .collect()
}

pub fn split_remote(rows: Vec<Agent>) -> (Vec<Agent>, Vec<Agent>, Vec<Agent>) {
    let mut claude = Vec::new();
    let (mut shells, mut codex) = (Vec::new(), Vec::new());
    for row in rows {
        let remote = crate::chat::remote::is_remote(&row);
        if remote && crate::chat::remote::is_shell(&row) {
            shells.push(row);
        } else if remote && crate::chat::remote::is_codex(&row) {
            codex.push(row);
        } else {
            claude.push(row);
        }
    }
    (claude, shells, codex)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

const CATALOG_EVERY: Duration = Duration::from_secs(3600);

fn catalog_due(last: Instant, now: Instant, asked: bool) -> bool {
    asked || now.saturating_duration_since(last) >= CATALOG_EVERY
}

fn changed_tool(event: &str, data: &Value) -> Option<CatalogTool> {
    if event != topics::CATALOG_CHANGED {
        return None;
    }
    data.get("tool")
        .and_then(Value::as_str)
        .and_then(CatalogTool::parse)
}

fn read_catalog(client: &mut Client, shared: &Shared) -> Result<(), ClientError> {
    for tool in CatalogTool::PROVIDERS {
        read_tool_catalog(client, shared, tool)?;
    }
    Ok(())
}

fn read_tool_catalog(
    client: &mut Client,
    shared: &Shared,
    tool: CatalogTool,
) -> Result<(), ClientError> {
    match client.call(ops::CATALOG_GET, serde_json::json!({ "tool": tool.name() })) {
        Ok(reply) => {
            if let Some(models) = parse_catalog(&reply) {
                shared.set_catalog(tool, models);
            }
            Ok(())
        }
        Err(ClientError::Api(_) | ClientError::Protocol(_) | ClientError::Timeout) => Ok(()),
        Err(e) => Err(e),
    }
}

pub fn parse_catalog(reply: &Value) -> Option<Vec<ModelInfo>> {
    let models: Vec<ModelInfo> = serde_json::from_value(reply.get("models")?.clone()).ok()?;
    (!models.is_empty()).then_some(models)
}

#[cfg(test)]
#[path = "session_source_tests.rs"]
mod tests;

#[cfg(all(test, unix))]
#[path = "session_source_prompts_tests.rs"]
mod prompts_tests;

#[cfg(all(test, unix))]
#[path = "session_source_outbox_tests.rs"]
mod outbox_tests;

#[cfg(all(test, unix))]
#[path = "session_source_asks_tests.rs"]
mod asks_tests;

#[cfg(all(test, unix))]
#[path = "session_source_closed_tests.rs"]
mod closed_tests;

#[cfg(all(test, unix))]
#[path = "session_source_slips_tests.rs"]
mod slips_tests;

#[cfg(all(test, unix))]
#[path = "session_source_first_list_tests.rs"]
mod first_list_tests;

#[cfg(all(test, unix))]
#[path = "session_source_others_tests.rs"]
mod others_tests;

#[cfg(test)]
#[path = "session_source_expiry_tests.rs"]
mod expiry_tests;
