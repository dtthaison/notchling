use crate::late_emit::Events;
use notchling_engine::vault::redact::wipe_string;
use notchling_events::kinds::bots::{BotGuard, GuardStep};
use notchling_events::spec::Outcome as LogOutcome;
use notchling_events::Event;
use notchling_work::bots::channels::telegram;
use notchling_work::bots::personal::connectors::{self, Connector};
use notchling_work::bots::personal::home::write_atomic;
use notchling_work::bots::personal::masks::MaskSet;
use notchling_work::bots::personal::secrets::{
    Initiator, Refusal, SecretBook, UseAsk, UseRule, THIS_MAC,
};
use notchling_work::bots::personal::taint::{FetchGate, Gate, RunMarks, GUARD_UNSAVED};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const CALL_DEADLINE: Duration = Duration::from_secs(60);
pub const STOP_POLL: Duration = Duration::from_millis(100);
pub const MAX_LINE: usize = 4 * 1024 * 1024;
pub const MCP_VERSION: &str = "2025-06-18";

pub trait SecretSource: Send + Sync {
    fn value(&self, entry: &str) -> Option<String>;
    fn names(&self) -> Vec<String> {
        Vec::new()
    }
    fn available(&self) -> bool {
        true
    }
    fn exists(&self, entry: &str) -> bool {
        self.value(entry).map(wipe_string).is_some()
    }
    fn ask_form(
        &self,
        _caller: &notchling_local_api::Caller,
        _args: &Value,
    ) -> Option<Result<Value, notchling_local_api::ApiError>> {
        None
    }
}

pub struct VaultSource(pub Arc<crate::vault_ops::VaultOps>);

impl SecretSource for VaultSource {
    fn available(&self) -> bool {
        self.0.is_on()
    }

    fn value(&self, entry: &str) -> Option<String> {
        if !self.0.is_on() {
            return None;
        }
        let store = self.0.store();
        let found = store.entry(entry).ok()??;
        store.value(&found).ok()?.map(|v| v.secret)
    }

    fn names(&self) -> Vec<String> {
        if !self.0.is_on() {
            return Vec::new();
        }
        self.0
            .store()
            .entries()
            .unwrap_or_default()
            .into_iter()
            .map(|e| e.name)
            .collect()
    }

    fn exists(&self, entry: &str) -> bool {
        matches!(self.0.store().entry(entry), Ok(Some(_)))
    }

    fn ask_form(
        &self,
        caller: &notchling_local_api::Caller,
        args: &Value,
    ) -> Option<Result<Value, notchling_local_api::ApiError>> {
        Some(
            self.0
                .call(caller, notchling_local_api::ops::VAULT_REQUEST, args),
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub path: String,
}

pub trait Launcher: Send + Sync {
    fn launch(&self, connector: &Connector) -> Launch;
}

pub struct PinnedLauncher;

impl Launcher for PinnedLauncher {
    fn launch(&self, connector: &Connector) -> Launch {
        if connector.id == telegram::ID {
            return Launch {
                program: crate::launch_spawn::own_exe().unwrap_or_default(),
                args: vec![telegram::CHILD.into()],
                path: String::new(),
            };
        }
        Launch {
            program: PathBuf::from(connector.program),
            args: connector.argv(),
            path: std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrokerError {
    pub code: &'static str,
}

impl BrokerError {
    pub(crate) fn of(code: &'static str) -> BrokerError {
        BrokerError { code }
    }
}

impl From<Refusal> for BrokerError {
    fn from(r: Refusal) -> BrokerError {
        BrokerError::of(r.code())
    }
}

pub struct RunCtx {
    pub run: String,
    pub organization: String,
    pub bot: String,
    pub initiator: Initiator,
    pub granted: Vec<String>,
    pub marks: RunMarks,
    pub hits: BTreeSet<String>,
    pub opened: u64,
    pub approved: bool,
    masks: MaskSet,
}

impl RunCtx {
    pub fn mask_text(&mut self, text: &str) -> String {
        let out = self.masks.mask(text);
        self.hits.extend(out.hits);
        out.text
    }

    pub fn may_fetch(&self, host: &str, listed: &[String]) -> Gate {
        self.marks.web_fetch(host, listed)
    }

    fn granted(&self, connector: &str, tool: &str) -> bool {
        self.granted
            .iter()
            .any(|g| g == connector || *g == format!("{connector}.{tool}"))
    }
}

struct Chan {
    stdin: ChildStdin,
    lines: Receiver<String>,
    next: u64,
    stopped: Arc<AtomicBool>,
}

#[derive(Clone)]
struct Live {
    child: Arc<Mutex<Child>>,
    chan: Arc<Mutex<Chan>>,
    stopped: Arc<AtomicBool>,
    entry: String,
}

impl Live {
    fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        let mut child = self.child.lock().unwrap_or_else(|e| e.into_inner());
        let _ = child.kill();
        let _ = child.wait();
    }

    fn pid(&self) -> u32 {
        self.child.lock().unwrap_or_else(|e| e.into_inner()).id()
    }
}

type Key = (String, String, String);

pub struct Broker {
    book: PathBuf,
    source: Arc<dyn SecretSource>,
    launcher: Arc<dyn Launcher>,
    deadline: Duration,
    book_lock: Mutex<()>,
    live: Mutex<HashMap<Key, Live>>,
    pub(crate) runs: Mutex<HashMap<u32, Arc<crate::bots_gateway::GatewayRun>>>,
    pub(crate) turns: Mutex<HashMap<(String, String), crate::bots_gateway::TurnMark>>,
    opened: std::sync::atomic::AtomicU64,
    pub(crate) notices: std::sync::OnceLock<crate::bots_secret_notices::NoticeSink>,
    tainted: std::sync::OnceLock<TaintSink>,
    events: std::sync::OnceLock<Events>,
    now: Arc<dyn Fn() -> i64 + Send + Sync>,
    extra: Vec<&'static Connector>,
}

pub type TaintSink = Arc<dyn Fn(&str, &str, RunMarks) -> bool + Send + Sync>;

impl Broker {
    pub fn new(
        book: PathBuf,
        source: Arc<dyn SecretSource>,
        launcher: Arc<dyn Launcher>,
        now: Arc<dyn Fn() -> i64 + Send + Sync>,
    ) -> Broker {
        Broker {
            book,
            source,
            launcher,
            deadline: CALL_DEADLINE,
            book_lock: Mutex::new(()),
            live: Mutex::new(HashMap::new()),
            runs: Mutex::new(HashMap::new()),
            turns: Mutex::new(HashMap::new()),
            opened: std::sync::atomic::AtomicU64::new(0),
            notices: std::sync::OnceLock::new(),
            tainted: std::sync::OnceLock::new(),
            events: std::sync::OnceLock::new(),
            now,
            extra: Vec::new(),
        }
    }

    pub fn bind_tainted(&self, sink: TaintSink) {
        let _ = self.tainted.set(sink);
    }

    pub fn bind_events(&self, events: Events) {
        let _ = self.events.set(events);
    }

    pub(crate) fn guard_unsaved(&self, step: GuardStep) -> BrokerError {
        if let Some(events) = self.events.get() {
            let event = Event::new(&BotGuard { step }, LogOutcome::Failed, self.now_ms());
            events.push(event);
        }
        BrokerError::of(GUARD_UNSAVED)
    }

    fn gate_path(&self, organization: &str, bot: &str) -> Option<PathBuf> {
        let bots = self.book.parent()?;
        Some(crate::hook_bots::fetch_gate_path(bots, organization, bot))
    }

    pub(crate) fn write_gate(
        &self,
        organization: &str,
        bot: &str,
        (turn, marks): (&crate::bots_gateway::TurnMark, RunMarks),
    ) -> std::io::Result<()> {
        let path = self
            .gate_path(organization, bot)
            .ok_or(std::io::ErrorKind::NotFound)?;
        let book = self.read_book();
        let mut listed: Vec<String> = book
            .rules
            .iter()
            .filter(|r| r.organization == organization && r.bot == bot)
            .filter_map(|r| self.connector(&r.connector))
            .flat_map(|c| c.hosts.iter().map(|h| h.to_string()))
            .collect();
        listed.sort();
        listed.dedup();
        let gate = FetchGate {
            private: marks.private,
            tainted: marks.tainted,
            listed,
            turn: turn.turn.clone(),
            resume: turn.resume.clone(),
        };
        write_atomic(&path, &serde_json::to_vec(&gate)?)
    }

    pub(crate) fn drop_gate(&self, organization: &str, bot: &str) {
        if let Some(path) = self.gate_path(organization, bot) {
            let _ = std::fs::remove_file(path);
        }
        let _ = self.forget_web(organization, bot);
    }

    pub(crate) fn forget_web(&self, organization: &str, bot: &str) -> std::io::Result<()> {
        let bots = self.book.parent().ok_or(std::io::ErrorKind::NotFound)?;
        match std::fs::remove_file(crate::hook_bots::web_flag_path(bots, organization, bot)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    pub(crate) fn web_marks(&self, organization: &str, bot: &str) -> RunMarks {
        let read = |bots| crate::hook_bots::web_read(bots, organization, bot);
        RunMarks {
            private: false,
            tainted: self.book.parent().is_none_or(read),
        }
    }

    fn tell_tainted(&self, ctx: &RunCtx) -> bool {
        self.tainted
            .get()
            .is_none_or(|sink| sink(&ctx.organization, &ctx.bot, ctx.marks))
    }

    pub fn with_connectors(mut self, extra: Vec<&'static Connector>) -> Broker {
        self.extra = extra;
        self
    }

    pub fn connector(&self, id: &str) -> Option<&'static Connector> {
        connectors::find(id).or_else(|| self.extra.iter().copied().find(|c| c.id == id))
    }

    pub fn with_deadline(mut self, deadline: Duration) -> Broker {
        self.deadline = deadline;
        self
    }

    pub fn now_ms(&self) -> i64 {
        (self.now)()
    }

    pub fn source(&self) -> &Arc<dyn SecretSource> {
        &self.source
    }

    pub fn book_path(&self) -> &Path {
        &self.book
    }

    pub fn read_book(&self) -> SecretBook {
        let _g = self.book_lock.lock().unwrap_or_else(|e| e.into_inner());
        SecretBook::load(&self.book).unwrap_or_default()
    }

    pub fn change_book<T>(&self, f: impl FnOnce(&mut SecretBook) -> T) -> std::io::Result<T> {
        let _g = self.book_lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut book = SecretBook::load(&self.book)?;
        let out = f(&mut book);
        book.save(&self.book)?;
        Ok(out)
    }

    fn ask<'a>(
        &self,
        ctx: &'a RunCtx,
        entry: &'a str,
        connector: &'a str,
        tool: Option<&'a str>,
    ) -> UseAsk<'a> {
        UseAsk {
            entry,
            organization: &ctx.organization,
            bot: &ctx.bot,
            connector,
            tool,
            machine: THIS_MAC,
            initiator: ctx.initiator,
            tainted: ctx.marks.tainted,
            now_ms: (self.now)(),
        }
    }

    fn entry_masks(&self, entry: &str) -> MaskSet {
        let Some(value) = self.source.value(entry) else {
            return MaskSet::new(&[]);
        };
        let pair = [(entry.to_string(), value)];
        let masks = MaskSet::new(&pair);
        let [(_, value)] = pair;
        wipe_string(value);
        masks
    }

    fn entries_for(&self, organization: &str, bot: &str) -> BTreeSet<String> {
        let book = self.read_book();
        book.rules
            .iter()
            .filter(|r| r.organization == organization && r.bot == bot)
            .map(|r| r.entry.clone())
            .chain(book.owned_by(organization, bot))
            .collect()
    }

    pub(crate) fn masks_for(&self, organization: &str, bot: &str) -> MaskSet {
        self.masks_of(self.entries_for(organization, bot))
    }

    pub(crate) fn masks_of_every_entry(&self, organization: &str, bot: &str) -> MaskSet {
        let mut entries = self.entries_for(organization, bot);
        entries.extend(self.source.names());
        self.masks_of(entries)
    }

    fn masks_of(&self, entries: BTreeSet<String>) -> MaskSet {
        let values: Vec<(String, String)> = entries
            .into_iter()
            .filter_map(|e| self.source.value(&e).map(|v| (e, v)))
            .collect();
        let masks = MaskSet::new(&values);
        for (_, v) in values {
            wipe_string(v);
        }
        masks
    }

    fn checkout(
        &self,
        c: &Connector,
        ctx: &RunCtx,
        connector: &str,
        tool: &str,
        key: &Key,
    ) -> Result<(UseRule, Live), BrokerError> {
        let rule = {
            let mut live = self.live.lock().unwrap_or_else(|e| e.into_inner());
            let rule = self.rule_for(&self.read_book(), ctx, connector, tool)?;
            if let Some(l) = live.get(key) {
                if l.entry == rule.entry {
                    return Ok((rule, l.clone()));
                }
                if let Some(old) = live.remove(key) {
                    old.stop();
                }
            }
            rule
        };
        let started = self.start(c, &rule.entry)?;
        let mut live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        match self.rule_for(&self.read_book(), ctx, connector, tool) {
            Ok(now) if now.entry == rule.entry => {}
            Ok(_) => {
                started.stop();
                return Err(BrokerError::of("secret_rule_changed"));
            }
            Err(e) => {
                started.stop();
                return Err(e);
            }
        }
        if let Some(l) = live.get(key).filter(|l| l.entry == rule.entry) {
            let running = l.clone();
            started.stop();
            return Ok((rule, running));
        }
        if let Some(old) = live.insert(key.clone(), started.clone()) {
            old.stop();
        }
        Ok((rule, started))
    }

    fn retire(&self, key: &Key, dead: &Live) {
        let mut live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        if live
            .get(key)
            .is_some_and(|l| Arc::ptr_eq(&l.child, &dead.child))
        {
            live.remove(key);
        }
        drop(live);
        dead.stop();
    }

    pub fn open_run(
        &self,
        run: &str,
        organization: &str,
        bot: &str,
        initiator: Initiator,
        granted: Vec<String>,
    ) -> RunCtx {
        let mut ctx = RunCtx {
            run: run.to_string(),
            organization: organization.to_string(),
            bot: bot.to_string(),
            initiator,
            granted,
            marks: self.turn_marks(organization, bot),
            hits: BTreeSet::new(),
            opened: self
                .opened
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            approved: false,
            masks: MaskSet::new(&[]),
        };
        ctx.masks = self.masks_for(organization, bot);
        if !ctx.marks.is_clean() {
            let _ = self.tell_tainted(&ctx);
        }
        ctx
    }

    fn rule_for(
        &self,
        book: &SecretBook,
        ctx: &RunCtx,
        connector: &str,
        tool: &str,
    ) -> Result<UseRule, BrokerError> {
        let mut refusal = Refusal::NoRule;
        for rule in book.rules.iter().filter(|r| {
            r.organization == ctx.organization && r.bot == ctx.bot && r.connector == connector
        }) {
            match book.check(&self.ask(ctx, &rule.entry, connector, Some(tool))) {
                Ok(r) => return Ok(r.clone()),
                Err(e) => refusal = e,
            }
        }
        Err(refusal.into())
    }

    pub fn call(
        &self,
        ctx: &mut RunCtx,
        connector: &str,
        tool: &str,
        arguments: Value,
    ) -> Result<Value, BrokerError> {
        let c = self
            .connector(connector)
            .ok_or(BrokerError::of(Refusal::UnknownConnector.code()))?;
        if contains_vault_ref(&arguments) {
            return Err(BrokerError::of("vault_reference_refused"));
        }
        match ctx.marks.tool_call(c, tool, ctx.granted(connector, tool)) {
            Gate::Allow => {}
            Gate::Deny(code) => return Err(BrokerError::of(code)),
            Gate::Card if ctx.approved => {}
            Gate::Card => return Err(BrokerError::of("needs_card")),
        }
        let key = (
            ctx.organization.clone(),
            ctx.bot.clone(),
            connector.to_string(),
        );
        let (rule, live) = self.checkout(c, ctx, connector, tool, &key)?;
        let held = self.entry_masks(&rule.entry);
        let answer = {
            let mut chan = live.chan.lock().unwrap_or_else(|e| e.into_inner());
            self.request(
                &mut chan,
                "tools/call",
                json!({"name": tool, "arguments": arguments}),
            )
        };
        if answer.is_err() {
            self.retire(&key, &live);
        }
        let result = answer?;
        ctx.masks = ctx
            .masks
            .union(&self.masks_for(&ctx.organization, &ctx.bot))
            .union(&held);
        let (masked, hits) = ctx.masks.mask_json(&result);
        ctx.hits.extend(hits);
        let was = ctx.marks;
        ctx.marks.after(c, c.class(tool));
        if ctx.marks != was && !self.tell_tainted(ctx) {
            return Err(self.guard_unsaved(GuardStep::TextWithheld));
        }
        let tainted = ctx.marks.tainted.then_some(ctx.run.as_str());
        let now = (self.now)();
        let _ = self.change_book(|b| b.record_use(&rule.id, now, tainted));
        Ok(masked)
    }

    fn start(&self, c: &Connector, entry: &str) -> Result<Live, BrokerError> {
        let value = self
            .source
            .value(entry)
            .ok_or(BrokerError::of("secret_missing"))?;
        let launch = self.launcher.launch(c);
        let mut cmd = Command::new(&launch.program);
        cmd.args(&launch.args)
            .env_clear()
            .env("PATH", &launch.path)
            .env(c.secret_var, &value)
            .current_dir(std::env::temp_dir())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let spawned = cmd.spawn();
        drop(cmd);
        wipe_string(value);
        let mut child = spawned.map_err(|_| BrokerError::of("connector_start_failed"))?;
        let (stdin, stdout) = match (child.stdin.take(), child.stdout.take()) {
            (Some(i), Some(o)) => (i, o),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(BrokerError::of("connector_start_failed"));
            }
        };
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.by_ref().take(MAX_LINE as u64).read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if tx.send(line.trim_end().to_string()).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        let stopped = Arc::new(AtomicBool::new(false));
        let mut chan = Chan {
            stdin,
            lines: rx,
            next: 0,
            stopped: Arc::clone(&stopped),
        };
        let init = self.request(
            &mut chan,
            "initialize",
            json!({
                "protocolVersion": MCP_VERSION,
                "capabilities": {},
                "clientInfo": {"name": "notchling-broker", "version": env!("CARGO_PKG_VERSION")},
            }),
        );
        let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        let ready = init.and_then(|_| {
            writeln!(chan.stdin, "{note}").map_err(|_| BrokerError::of("connector_closed"))
        });
        let live = Live {
            child: Arc::new(Mutex::new(child)),
            chan: Arc::new(Mutex::new(chan)),
            stopped,
            entry: entry.to_string(),
        };
        if let Err(e) = ready {
            live.stop();
            return Err(e);
        }
        Ok(live)
    }

    fn request(&self, live: &mut Chan, method: &str, params: Value) -> Result<Value, BrokerError> {
        live.next += 1;
        let id = live.next;
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(live.stdin, "{msg}")
            .and_then(|_| live.stdin.flush())
            .map_err(|_| BrokerError::of("connector_closed"))?;
        let end = Instant::now() + self.deadline;
        loop {
            if live.stopped.load(Ordering::SeqCst) {
                return Err(BrokerError::of("connector_closed"));
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(BrokerError::of("connector_timeout"));
            }
            let line = match live.lines.recv_timeout(left.min(STOP_POLL)) {
                Ok(l) => l,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(BrokerError::of("connector_closed"))
                }
            };
            let Ok(reply) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if reply.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if reply.get("error").is_some() {
                return Err(BrokerError::of("connector_error"));
            }
            return reply
                .get("result")
                .cloned()
                .ok_or(BrokerError::of("connector_unreadable"));
        }
    }

    pub fn pid_of(&self, organization: &str, bot: &str, connector: &str) -> Option<u32> {
        let live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        live.get(&(
            organization.to_string(),
            bot.to_string(),
            connector.to_string(),
        ))
        .map(Live::pid)
    }

    pub fn stop_entry(&self, organization: Option<&str>, bot: Option<&str>, entry: &str) -> usize {
        let mut live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        let keys: Vec<Key> = live
            .iter()
            .filter(|((o, b, _), l)| {
                l.entry == entry
                    && organization.is_none_or(|x| x == o)
                    && bot.is_none_or(|x| x == b)
            })
            .map(|(k, _)| k.clone())
            .collect();
        let gone: Vec<Live> = keys.iter().filter_map(|k| live.remove(k)).collect();
        drop(live);
        for l in &gone {
            l.stop();
        }
        keys.len()
    }

    pub fn stop_bot(&self, organization: &str, bot: &str) -> usize {
        let mut live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        let keys: Vec<Key> = live
            .keys()
            .filter(|(o, b, _)| o == organization && b == bot)
            .cloned()
            .collect();
        for k in &keys {
            if let Some(l) = live.remove(k) {
                l.stop();
            }
        }
        keys.len()
    }

    pub fn revoke(
        &self,
        organization: &str,
        bot: &str,
        entry: Option<&str>,
        machine: Option<&str>,
    ) -> std::io::Result<Vec<UseRule>> {
        let gone = self.change_book(|b| b.revoke(organization, bot, entry, machine))?;
        for rule in &gone {
            if rule.machines.iter().any(|m| m == THIS_MAC) {
                self.stop_entry(Some(organization), Some(bot), &rule.entry);
            }
        }
        Ok(gone)
    }

    pub fn revoke_all(&self, entry: &str) -> std::io::Result<Vec<UseRule>> {
        let gone = self.change_book(|b| b.revoke_entry(entry))?;
        self.stop_entry(None, None, entry);
        Ok(gone)
    }
}

impl Drop for Broker {
    fn drop(&mut self) {
        let mut live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        for (_, l) in live.drain() {
            l.stop();
        }
    }
}

pub fn contains_vault_ref(value: &Value) -> bool {
    match value {
        Value::String(s) => s.contains("vault:"),
        Value::Array(items) => items.iter().any(contains_vault_ref),
        Value::Object(map) => map
            .iter()
            .any(|(k, v)| k.contains("vault:") || contains_vault_ref(v)),
        _ => false,
    }
}

#[cfg(all(test, unix))]
#[path = "broker_tests.rs"]
pub(crate) mod tests;

#[path = "telegram.rs"]
pub mod channel;
