use crate::acting_ops::Room;
use crate::cost_ops;
use crate::delegate_agent_view::{self as agent_view, Names};
use crate::delegate_claude_ops::{ClaudeDelegate, Done};
use crate::delegate_pool_ops as pool_ops;
use crate::delegate_quota_ops::QuotaOps;
use crate::inbox_ops::InboxOps;
use crate::layout::Layout;
use crate::limits_usage::{ClaudeUsage, LIMITS_USAGE};
use crate::op_group::OpGroup;
use crate::switches::SwitchFlag;
use notchling_engine::cost::CostService;
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::pool::HeldLogins;
use notchling_engine::delegate::role_models::NEW_CHOICE;
use notchling_engine::inbox::{Action, ActionId, Item, Kind, Source, State};
use notchling_engine::limits::claude::Announce;
use notchling_engine::limits::mode::{LimitConfig, LimitMode, CLAUDE, PROVIDERS};
use notchling_engine::limits::provider::Setup;
use notchling_engine::limits::sources::{ClaudeSource, ProviderSource, StoppedJobs};
use notchling_engine::limits::{ClaudeWatcher, Observed, ProviderLimitWatcher};
use notchling_local_api::wire::ops::{
    DELEGATE_AGY_ACCOUNT, DELEGATE_AGY_DONE, DELEGATE_CLAUDE_ACCOUNT, DELEGATE_CLAUDE_DONE,
    DELEGATE_CLAUDE_STARTED, DELEGATE_QUOTA, DELEGATE_QUOTA_STATUS,
};
use notchling_local_api::{ApiError, Caller, ErrorCode, OpSpec, Tier};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

pub const LIMITS_STATUS: &str = "limits.status";
pub const LIMITS_SET_MODE: &str = "limits.set_mode";
pub const COST_SUMMARY: &str = "cost.summary";
pub const COST_REPORT: &str = "cost.report";
pub const TOPIC_LIMITS: &str = "limits";
pub const EVENT_NOTICE: &str = "limits.notice";

pub const TICK_EVERY: Duration = Duration::from_secs(10);
pub const SYNC_EVERY: f64 = 5.0 * 60.0;
const NOTICES: usize = 20;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

enum Slot {
    Claude {
        source: Arc<dyn ClaudeSource>,
        watcher: Box<ClaudeWatcher>,
    },
    Provider {
        source: Arc<dyn ProviderSource>,
        watcher: Box<ProviderLimitWatcher>,
    },
}

impl Slot {
    fn id(&self) -> &'static str {
        match self {
            Slot::Claude { .. } => CLAUDE.id,
            Slot::Provider { watcher, .. } => watcher.setup().provider.id,
        }
    }

    fn sync(&self) {
        match self {
            Slot::Claude { source, .. } => source.sync_usage(),
            Slot::Provider { source, .. } => source.sync_usage(),
        }
    }

    fn follow_source(&self) -> Option<Arc<dyn ProviderSource>> {
        match self {
            Slot::Provider { source, .. } => Some(source.clone()),
            Slot::Claude { .. } => None,
        }
    }

    fn check(&mut self, now: f64) {
        match self {
            Slot::Claude { source, watcher } => {
                source.recheck_logins();
                watcher.check(now);
            }
            Slot::Provider { watcher, .. } => watcher.check(now),
        }
    }

    fn observed(&self) -> Observed {
        match self {
            Slot::Claude { watcher, .. } => watcher.observed(),
            Slot::Provider { watcher, .. } => watcher.observed(),
        }
    }
}

#[derive(Default)]
struct Watchers {
    slots: Vec<Slot>,
    last_sync: Option<f64>,
}

#[derive(Default)]
struct Board {
    registered: Vec<&'static str>,
    seen: HashMap<&'static str, Observed>,
}

pub struct LimitsOps {
    accounts: Arc<SwitchFlag>,
    resync: Arc<AtomicBool>,
    config: Arc<LimitConfig>,
    watchers: Mutex<Watchers>,
    board: Arc<Mutex<Board>>,
    notices: Arc<Mutex<VecDeque<(f64, String)>>>,
    room: Arc<dyn Room>,
    cost: Arc<CostService>,
    unpriced: cost_ops::UnpricedLog,
    claude_usage: ClaudeUsage,
    delegate_quota: QuotaOps,
    delegate_claude: ClaudeDelegate,
    delegate_agy: Mutex<Option<Arc<dyn crate::delegate_agy_ops::AgyClaims>>>,
    held_logins: Mutex<Vec<(Tool, Arc<dyn HeldLogins>)>>,
    now: Arc<dyn Fn() -> f64 + Send + Sync>,
    inbox: Option<Arc<InboxOps>>,
    raised: Arc<AtomicU64>,
    tick: Duration,
    stop: Mutex<Option<Sender<()>>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

fn limit_item(id: String, text: &str, created_ms: i64) -> Item {
    Item {
        id,
        kind: Kind::LimitNotice,
        title: text.to_string(),
        detail: String::new(),
        source: Source::default(),
        created_ms,
        expires_ms: None,
        actions: vec![Action {
            id: ActionId::Done,
            label: "Done".to_string(),
            primary: false,
        }],
        state: State::Open,
        answer: None,
        answered_by: None,
        seen: false,
        open: None,
        closed_ms: None,
        switch: None,
        ..Default::default()
    }
}

fn system_now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

impl LimitsOps {
    pub fn new(
        accounts: Arc<SwitchFlag>,
        config: Arc<LimitConfig>,
        cost: Arc<CostService>,
        room: Arc<dyn Room>,
    ) -> LimitsOps {
        let resync = Arc::new(AtomicBool::new(false));
        let board = Arc::new(Mutex::new(Board::default()));
        let (flag, seen) = (resync.clone(), Arc::downgrade(&board));
        accounts.subscribe(move |on| {
            if on {
                return;
            }
            flag.store(true, Ordering::SeqCst);
            if let Some(board) = seen.upgrade() {
                lock(&board).seen.clear();
            }
        });
        LimitsOps {
            accounts,
            resync,
            config,
            watchers: Mutex::new(Watchers::default()),
            board,
            notices: Arc::new(Mutex::new(VecDeque::new())),
            room,
            cost,
            unpriced: cost_ops::UnpricedLog::new(),
            claude_usage: ClaudeUsage::default(),
            delegate_quota: QuotaOps::default(),
            delegate_claude: ClaudeDelegate::default(),
            delegate_agy: Mutex::new(None),
            held_logins: Mutex::new(Vec::new()),
            now: Arc::new(system_now),
            inbox: None,
            raised: Arc::new(AtomicU64::new(0)),
            tick: TICK_EVERY,
            stop: Mutex::new(None),
            thread: Mutex::new(None),
        }
    }

    pub fn for_daemon(
        layout: &Layout,
        accounts: Arc<SwitchFlag>,
        room: Arc<dyn Room>,
        cost: Arc<CostService>,
        inbox: Arc<InboxOps>,
    ) -> Arc<LimitsOps> {
        let config = if layout.socket_given {
            LimitConfig::in_memory()
        } else {
            LimitConfig::open(&layout.data_dir)
        };
        let mut ops = LimitsOps::new(accounts, Arc::new(config), cost, room).with_inbox(inbox);
        if !layout.socket_given {
            ops.delegate_quota = QuotaOps::open(layout.data_dir.clone(), &layout.codex_dir());
            ops.delegate_claude = ClaudeDelegate::open(layout.data_dir.clone());
        }
        Arc::new(ops)
    }

    pub fn agy_store(
        &self,
        store: &Arc<notchling_engine::accounts::antigravity::AntigravityStore>,
    ) -> Arc<notchling_engine::accounts::antigravity::AntigravityStore> {
        self.set_agy_claims(store.clone());
        store.clone()
    }

    pub(crate) fn set_agy_claims(&self, claims: Arc<dyn crate::delegate_agy_ops::AgyClaims>) {
        self.set_held_logins(
            Tool::Agy,
            Arc::new(crate::delegate_agy_ops::ClaimedLogins(claims.clone())),
        );
        *lock(&self.delegate_agy) = Some(claims);
    }

    fn agy_call(&self, op: &str, args: &Value, agent: bool) -> Result<Value, ApiError> {
        let store = lock(&self.delegate_agy).clone();
        let now = (self.now)();
        if op == DELEGATE_AGY_DONE {
            let mut args = args.clone();
            let claimed = store.as_ref().map(|s| s.claimed()).unwrap_or_default();
            let raw = claimed.into_iter().find(|raw| {
                let public = self.delegate_quota.account_ref(Tool::Agy, raw);
                public.is_some() && public.as_deref() == args["id"].as_str()
            });
            if let Some(raw) = raw {
                args["id"] = json!(raw);
            }
            return crate::delegate_agy_ops::done(store.as_deref(), &args, now);
        }
        let rows = self
            .delegate_quota
            .seat_rows(Tool::Agy, &self.accounts, &self.config, now);
        let quota = &self.delegate_quota;
        let file = quota
            .catalog_file()
            .filter(|_| args.get("choice").and_then(Value::as_str) == Some(NEW_CHOICE));
        let rule = file.as_deref().map(|file| {
            let own = quota.codex_scope();
            let codex = quota.pool(Tool::Codex, &self.accounts, &self.config, own, now);
            let claude = self.delegate_claude.pool(now);
            let others = vec![(Tool::Codex, codex), (Tool::Claude, claude)];
            crate::delegate_claude_ops::claim_of(args, file, others)
        });
        let asked = (args, rule.as_ref());
        if agent {
            return crate::delegate_agy_ops::account_for_agent(store.as_deref(), &rows, asked, now);
        }
        crate::delegate_agy_ops::account_by(store.as_deref(), &rows, asked, now)
    }

    pub fn with_inbox(mut self, inbox: Arc<InboxOps>) -> LimitsOps {
        self.inbox = Some(inbox);
        self
    }

    pub fn with_clock(mut self, now: Arc<dyn Fn() -> f64 + Send + Sync>) -> LimitsOps {
        self.now = now;
        self
    }

    pub fn with_unpriced_sink(mut self, sink: Box<dyn Fn(&str) + Send + Sync>) -> LimitsOps {
        self.unpriced = cost_ops::UnpricedLog::with_sink(sink);
        self
    }

    pub fn with_tick(mut self, tick: Duration) -> LimitsOps {
        self.tick = tick;
        self
    }

    pub fn config(&self) -> &Arc<LimitConfig> {
        &self.config
    }

    pub fn cost(&self) -> &Arc<CostService> {
        &self.cost
    }

    #[cfg(any(test, feature = "testkit"))]
    pub fn with_delegate_in(mut self, data: &std::path::Path) -> LimitsOps {
        self.delegate_claude = ClaudeDelegate::open(data.to_path_buf());
        self
    }

    #[cfg(any(test, feature = "testkit"))]
    pub fn set_claude_delegate(&self, source: Arc<dyn ClaudeSource>) {
        self.delegate_claude.set_source(source);
    }

    #[cfg(test)]
    pub(crate) fn with_quota_in(mut self, data: &std::path::Path) -> LimitsOps {
        self.delegate_quota = QuotaOps::open(data.to_path_buf(), &data.join("codex"));
        self
    }

    #[cfg(test)]
    pub(crate) fn claude_quota(
        &self,
    ) -> Arc<notchling_engine::limits::delegate_quota::DelegateQuota> {
        self.delegate_claude.quota()
    }

    pub fn claude_hits(&self, now: f64) -> Vec<notchling_engine::limits::delegate_quota::Entry> {
        self.delegate_claude
            .quota()
            .hits(now)
            .into_iter()
            .filter(|entry| entry.quota.applies(Tool::Claude, "", now))
            .collect()
    }

    pub fn record_hit(
        &self,
        tool: Tool,
        report: notchling_engine::delegate::quota_switch::Report,
        now: f64,
    ) {
        match tool {
            Tool::Claude => {
                self.delegate_claude.quota().record(tool, report, now);
            }
            _ => self.delegate_quota.record_hit(tool, report, now),
        }
    }

    pub fn delegate_hits(
        &self,
        tool: Tool,
        now: f64,
    ) -> Vec<notchling_engine::limits::delegate_quota::Entry> {
        self.delegate_quota.hits(tool, now)
    }

    pub(crate) fn display_hits(
        &self,
        tool: Tool,
    ) -> (f64, Vec<notchling_engine::limits::delegate_quota::Entry>) {
        let now = (self.now)();
        (now, self.delegate_hits(tool, now))
    }

    fn claude_for(&self, tool: Tool) -> Option<&ClaudeDelegate> {
        (tool == Tool::Claude).then_some(&self.delegate_claude)
    }

    pub(crate) fn delegate_reports(
        &self,
        tool: Tool,
        scope: Option<&str>,
    ) -> Vec<crate::delegate_quota_ops::AccountReport> {
        let (now, mut reports, hits) = match self.claude_for(tool) {
            Some(claude) => {
                let now = (self.now)();
                (now, claude.reports(), self.claude_hits(now))
            }
            None => {
                let reports = self.delegate_quota.reports(tool, &self.config, scope);
                let (now, hits) = self.display_hits(tool);
                (now, reports, hits)
            }
        };
        for row in &mut reports {
            notchling_engine::limits::delegate_quota::show_hits(
                &mut row.report,
                &hits,
                &row.id,
                tool,
                now,
            );
        }
        reports
    }

    pub(crate) fn seat_rows(
        &self,
        tool: Tool,
        now: f64,
    ) -> Vec<(String, notchling_engine::delegate::pool::PoolAccount)> {
        self.delegate_quota
            .seat_rows(tool, &self.accounts, &self.config, now)
    }

    pub(crate) fn set_held_logins(&self, tool: Tool, held: Arc<dyn HeldLogins>) {
        let mut all = lock(&self.held_logins);
        all.retain(|(t, _)| *t != tool);
        all.push((tool, held));
    }

    pub(crate) fn held_logins(&self, tool: Tool) -> Vec<String> {
        lock(&self.held_logins)
            .iter()
            .filter(|(t, _)| *t == tool)
            .flat_map(|(_, held)| held.held())
            .collect()
    }

    pub fn delegate_active(&self, tool: Tool) -> Option<String> {
        self.delegate_quota.active(tool)
    }

    pub(crate) fn delegate_recheck(
        &self,
        tool: Tool,
        now: f64,
    ) -> Option<(
        Option<f64>,
        notchling_engine::limits::delegate_recheck::Rechecked,
    )> {
        self.delegate_quota.recheck(tool, now)
    }

    pub(crate) fn announcer(&self) -> Announce {
        let notices = self.notices.clone();
        let room = self.room.clone();
        let now = self.now.clone();
        let inbox = self.inbox.clone();
        let raised = self.raised.clone();
        Arc::new(move |text: &str| {
            let at = now();
            let mut list = lock(&notices);
            list.push_back((at, text.to_string()));
            while list.len() > NOTICES {
                list.pop_front();
            }
            drop(list);
            room.publish(TOPIC_LIMITS, EVENT_NOTICE, &json!({"at": at, "text": text}));
            if let Some(inbox) = &inbox {
                let created_ms = (at * 1000.0) as i64;
                let seq = raised.fetch_add(1, Ordering::SeqCst);
                inbox.raise(
                    limit_item(format!("limit:{created_ms}:{seq}"), text, created_ms),
                    None,
                );
            }
        })
    }

    pub fn set_claude(&self, source: Arc<dyn ClaudeSource>, jobs: Arc<dyn StoppedJobs>) {
        self.claude_usage.set_source(source.clone());
        self.delegate_claude.set_source(source.clone());
        let watcher =
            ClaudeWatcher::new(source.clone(), jobs, self.config.clone(), self.announcer());
        self.put(Slot::Claude {
            source,
            watcher: Box::new(watcher),
        });
    }

    pub fn set_codex_store(&self, store: Arc<notchling_engine::accounts::codex::CodexStore>) {
        let _ = self.delegate_quota.codex_store.set(store);
    }

    pub fn set_codex(
        &self,
        source: Arc<dyn ProviderSource>,
        idle: Box<dyn Fn() -> bool + Send + Sync>,
    ) {
        let config = self.config.clone();
        let (quota, gate) = self.delegate_quota.register(Tool::Codex, source.clone());
        let watcher = ProviderLimitWatcher::new(
            source.clone(),
            Setup::codex(),
            self.config.clone(),
            Box::new(move || config.switch_at()),
            idle,
            self.announcer(),
        )
        .with_delegate_quota(Tool::Codex, quota, gate);
        self.put(Slot::Provider {
            source,
            watcher: Box::new(watcher),
        });
    }

    pub fn set_antigravity(
        &self,
        source: Arc<dyn ProviderSource>,
        idle: Box<dyn Fn() -> bool + Send + Sync>,
    ) {
        let config = self.config.clone();
        let (quota, gate) = self.delegate_quota.register(Tool::Agy, source.clone());
        let watcher = ProviderLimitWatcher::new(
            source.clone(),
            Setup::antigravity(),
            self.config.clone(),
            Box::new(move || config.switch_at()),
            idle,
            self.announcer(),
        )
        .with_delegate_quota(Tool::Agy, quota, gate);
        self.put(Slot::Provider {
            source,
            watcher: Box::new(watcher),
        });
    }

    fn put(&self, slot: Slot) {
        let id = slot.id();
        let mut w = lock(&self.watchers);
        w.slots.retain(|s| s.id() != id);
        w.slots.push(slot);
        drop(w);
        let mut board = lock(&self.board);
        if !board.registered.contains(&id) {
            board.registered.push(id);
        }
        board.seen.remove(id);
    }

    pub fn tick_at(&self, now: f64) -> bool {
        self.cost.keep(now);
        self.cost.release_idle(now);
        self.unpriced.note_unread(self.cost.unread().as_deref());
        self.late_claude_jobs(now);
        self.delegate_claude.sweep(now);
        if !self.accounts.is_on() {
            return false;
        }
        let mut w = lock(&self.watchers);
        if self.resync.swap(false, Ordering::SeqCst) {
            w.last_sync = None;
        }
        if w.slots.is_empty() {
            return true;
        }
        if w.last_sync.is_none_or(|t| now - t >= SYNC_EVERY) {
            for slot in &w.slots {
                slot.sync();
            }
            w.last_sync = Some(now);
        } else {
            let sources: Vec<_> = w.slots.iter().filter_map(Slot::follow_source).collect();
            drop(w);
            for source in sources {
                source.follow_up();
            }
            w = lock(&self.watchers);
        }
        for slot in &mut w.slots {
            if !self.accounts.is_on() {
                break;
            }
            slot.check(now);
            let seen = slot.observed();
            lock(&self.board).seen.insert(slot.id(), seen);
        }
        true
    }

    pub fn spawn_loop(self: &Arc<Self>) {
        let mut thread = lock(&self.thread);
        if thread.is_some() {
            return;
        }
        let (stop_tx, stop_rx) = channel::<()>();
        *lock(&self.stop) = Some(stop_tx);
        let ops = self.clone();
        *thread = std::thread::Builder::new()
            .name("notchling-limits".into())
            .spawn(move || {
                while let Err(RecvTimeoutError::Timeout) = stop_rx.recv_timeout(ops.tick) {
                    ops.tick_at((ops.now)());
                }
            })
            .ok();
    }

    pub fn close(&self) {
        let stop = lock(&self.stop).take();
        drop(stop);
        let thread = lock(&self.thread).take();
        if let Some(handle) = thread {
            let _ = handle.join();
        }
        self.cost.save((self.now)());
    }

    pub fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            LIMITS_STATUS | LIMITS_SET_MODE | LIMITS_USAGE => Some(OpSpec::APP),
            COST_SUMMARY => Some(OpSpec::AGENT_READ),
            DELEGATE_QUOTA => Some(OpSpec::AGENT_ACTS),
            DELEGATE_QUOTA_STATUS => Some(OpSpec::AGENT_READ),
            DELEGATE_CLAUDE_ACCOUNT
            | DELEGATE_CLAUDE_DONE
            | DELEGATE_CLAUDE_STARTED
            | DELEGATE_AGY_ACCOUNT
            | DELEGATE_AGY_DONE => Some(OpSpec::AGENT_ACTS),
            _ => None,
        }
    }

    pub fn call(&self, op: &str, args: &Value) -> Result<Value, ApiError> {
        self.call_as(false, None, op, args)
    }

    fn call_as(
        &self,
        agent: bool,
        pid: Option<u32>,
        op: &str,
        args: &Value,
    ) -> Result<Value, ApiError> {
        match op {
            LIMITS_STATUS => Ok(self.status()),
            LIMITS_SET_MODE => self.set_mode(args),
            LIMITS_USAGE => self.claude_usage.call(self.accounts.is_on(), args),
            COST_SUMMARY => cost_ops::call(&self.cost, &self.unpriced, args, (self.now)()),
            DELEGATE_CLAUDE_ACCOUNT | DELEGATE_CLAUDE_DONE | DELEGATE_CLAUDE_STARTED => {
                self.claude_call_as(agent, pid, op, args)
            }
            DELEGATE_AGY_ACCOUNT | DELEGATE_AGY_DONE => self.agy_call(op, args, agent),
            DELEGATE_QUOTA_STATUS if pool_ops::wants(args) => self.pool(args, agent),
            DELEGATE_QUOTA | DELEGATE_QUOTA_STATUS => {
                let mut reply = self.delegate_quota.call(
                    op,
                    args,
                    &self.accounts,
                    &self.config,
                    (self.now)(),
                )?;
                if let (true, Some(tool)) = (agent, pool_ops::tool_of(args)) {
                    agent_view::quota(&mut reply, &self.delegate_quota.hidden(tool));
                }
                Ok(reply)
            }
            _ => Err(ApiError::internal(format!("{op} has no handler"))),
        }
    }

    fn pool(&self, args: &Value, agent: bool) -> Result<Value, ApiError> {
        let now = (self.now)();
        let tool = pool_ops::tool_of(args).ok_or_else(|| {
            ApiError::bad_request(notchling_locale::delegate::QUOTA_INVALID.get())
        })?;
        let accounts = match self.claude_for(tool) {
            Some(claude) => {
                claude.pool_asked_from(args.get("config_dir").and_then(Value::as_str), now)
            }
            None => self.delegate_quota.pool(
                tool,
                &self.accounts,
                &self.config,
                args.get("scope").and_then(Value::as_str),
                now,
            ),
        };
        if !agent {
            return Ok(json!(accounts));
        }
        let shown = match self.claude_for(tool).map(ClaudeDelegate::turned_on) {
            Some(on) => agent_view::pool(accounts, &|row| on.contains(&row.id), &|raw| {
                self.delegate_quota.account_ref(tool, raw)
            }),
            None => agent_view::pool(accounts, &|row| !row.off, &|id| Some(id.to_string())),
        };
        Ok(json!(shown))
    }

    pub fn claude_named(&self, name: &str) -> Option<String> {
        self.delegate_claude.named(
            &Names {
                agent: true,
                public: &|raw| self.delegate_quota.account_ref(Tool::Claude, raw),
            },
            name,
        )
    }

    pub fn claude_job_pool(&self) -> Vec<notchling_engine::delegate::pool::PoolAccount> {
        self.delegate_claude.job_pool((self.now)())
    }

    pub fn claude_observed(&self) -> Option<notchling_engine::limits::claude::Observed> {
        lock(&self.board).seen.get(CLAUDE.id).cloned()
    }

    pub(crate) fn claude_seen(
        &self,
        id: &str,
        now: f64,
    ) -> notchling_engine::limits::claude::Observed {
        use notchling_engine::limits::claude::{shown_windows, windows_of, Observed};
        if self.config.mode(&CLAUDE) != LimitMode::Off {
            return self
                .claude_observed()
                .filter(|o| o.active_id.as_deref() == Some(id))
                .unwrap_or_default();
        }
        let Some(usage) = self.claude_usage.held(id) else {
            return Observed::default();
        };
        Observed {
            active_id: Some(id.to_string()),
            windows: shown_windows(&windows_of(Some(&usage), now)),
            checked: Some(now),
            usage: Some(usage),
            ..Observed::default()
        }
    }

    pub fn claude_paused(&self, id: &str) -> Option<notchling_engine::limits::paused::Paused> {
        if !self.accounts.is_on() {
            return None;
        }
        self.claude_usage.paused(id)
    }

    pub fn claude_call(
        &self,
        caller: Option<u32>,
        op: &str,
        args: &Value,
    ) -> Result<Value, ApiError> {
        self.claude_call_as(false, caller, op, args)
    }

    pub fn claude_call_masked(
        &self,
        caller: Option<u32>,
        op: &str,
        args: &Value,
    ) -> Result<Value, ApiError> {
        self.claude_call_as(true, caller, op, args)
    }

    fn claude_call_as(
        &self,
        agent: bool,
        caller: Option<u32>,
        op: &str,
        args: &Value,
    ) -> Result<Value, ApiError> {
        let names = Names {
            agent,
            public: &|raw| self.delegate_quota.account_ref(Tool::Claude, raw),
        };
        match op {
            DELEGATE_CLAUDE_ACCOUNT => {
                let now = (self.now)();
                let others = || {
                    [Tool::Codex, Tool::Agy]
                        .map(|tool| {
                            let quota = &self.delegate_quota;
                            let own = quota.codex_scope();
                            let rows = quota.pool(tool, &self.accounts, &self.config, own, now);
                            (tool, rows)
                        })
                        .to_vec()
                };
                self.delegate_claude
                    .account_beside(&names, args, caller, now, &others)
            }
            DELEGATE_CLAUDE_STARTED => self.delegate_claude.started(args, caller),
            _ => self.claude_done(caller, args),
        }
    }

    fn claude_done(&self, caller: Option<u32>, args: &Value) -> Result<Value, ApiError> {
        let now = (self.now)();
        let done = self.delegate_claude.done(args, caller, now)?;
        Ok(json!({"notice": self.say_delegated(&done, now)}))
    }

    fn late_claude_jobs(&self, now: f64) {
        for done in self.delegate_claude.late(now) {
            self.say_delegated(&done, now);
        }
    }

    fn say_delegated(&self, done: &Done, now: f64) -> bool {
        let account = done.account.as_str();
        match (&done.notice, &self.inbox) {
            (Some(text), Some(inbox)) => {
                let created_ms = (now * 1000.0) as i64;
                let day = notchling_engine::delegate::claude_log::day_of(done.at);
                let mut item =
                    limit_item(format!("delegate-claude:{account}:{day}"), text, created_ms);
                item.kind = Kind::Notice;
                inbox.raise(item, None);
                true
            }
            _ => false,
        }
    }

    fn status(&self) -> Value {
        let on = self.accounts.is_on();
        let board = lock(&self.board);
        let providers: Vec<Value> = PROVIDERS
            .iter()
            .map(|p| {
                let registered = board.registered.contains(&p.id);
                let seen = board.seen.get(p.id).cloned().unwrap_or_default();
                json!({
                    "id": p.id,
                    "label": p.label,
                    "mode": self.config.mode(p).as_str(),
                    "modes": p.modes.iter().map(|m| m.as_str()).collect::<Vec<_>>(),
                    "default": p.default.as_str(),
                    "registered": registered,
                    "active": seen.active_email,
                    "active_id": seen.active_id,
                    "windows": seen.windows.iter().map(|(name, percent, resets_at)| {
                        json!({"name": name, "percent": percent, "resets_at": resets_at})
                    }).collect::<Vec<_>>(),
                    "last_switch": seen.last_switch,
                    "checked": seen.checked,
                })
            })
            .collect();
        let notices: Vec<Value> = lock(&self.notices)
            .iter()
            .map(|(at, text)| json!({"at": at, "text": text}))
            .collect();
        json!({
            "accounts_on": on,
            "watching": on && !board.registered.is_empty(),
            "switch_at": self.config.switch_at(),
            "providers": providers,
            "notices": notices,
        })
    }

    fn set_mode(&self, args: &Value) -> Result<Value, ApiError> {
        let provider = args
            .get("provider")
            .and_then(Value::as_str)
            .and_then(|id| PROVIDERS.iter().find(|p| p.id == id))
            .ok_or_else(|| {
                ApiError::bad_request("provider is \"claude\", \"codex\" or \"antigravity\"")
            })?;
        let mode = match args.get("mode") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(LimitMode::parse(s).ok_or_else(|| {
                ApiError::bad_request("mode is \"off\", \"notify\" or \"notifyAndSwitch\"")
            })?),
            Some(_) => return Err(ApiError::bad_request("mode is a string")),
        };
        let switch_at = match args.get("switch_at") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_i64()
                    .ok_or_else(|| ApiError::bad_request("switch_at is a whole number"))?,
            ),
        };
        if mode.is_none() && switch_at.is_none() {
            return Err(ApiError::bad_request(
                "limits.set_mode takes a mode or a switch_at",
            ));
        }
        if let Some(m) = mode.filter(|m| !provider.modes.contains(m)) {
            return Err(ApiError::bad_request(format!(
                "{} can't be set to {}",
                provider.label,
                m.title()
            )));
        }
        if let Some(n) = switch_at {
            let (low, high) = notchling_engine::limits::logic::SWITCH_RANGE;
            if !(low..=high).contains(&n) {
                return Err(ApiError::bad_request(format!(
                    "switch_at is {low} to {high}"
                )));
            }
            self.config
                .set_switch_at(n)
                .map_err(|e| ApiError::new(ErrorCode::Failed, e))?;
        }
        if let Some(m) = mode {
            self.config
                .set_mode(provider, m)
                .map_err(|e| ApiError::new(ErrorCode::Failed, e))?;
        }
        Ok(json!({
            "provider": provider.id,
            "mode": self.config.mode(provider).as_str(),
            "switch_at": self.config.switch_at(),
        }))
    }
}

impl OpGroup for LimitsOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        LimitsOps::spec(self, op)
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        let agent = op.starts_with("delegate.") && agent_view::agent_asks(caller, args);
        self.call_as(agent, caller.pid, op, args)
    }

    fn topics(&self) -> &[&'static str] {
        &[TOPIC_LIMITS]
    }

    fn topic_tier(&self, topic: &str) -> Option<Tier> {
        (topic == TOPIC_LIMITS).then_some(Tier::App)
    }
}
