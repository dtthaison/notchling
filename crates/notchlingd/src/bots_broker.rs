use notchling_engine::bots::personal::connectors::{self, Connector};
use notchling_engine::bots::personal::masks::MaskSet;
use notchling_engine::bots::personal::secrets::{
    Initiator, Refusal, SecretBook, UseAsk, UseRule, THIS_MAC,
};
use notchling_engine::bots::personal::taint::{Gate, RunMarks};
use notchling_engine::vault::redact::wipe_string;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const CALL_DEADLINE: Duration = Duration::from_secs(60);
pub const MAX_LINE: usize = 4 * 1024 * 1024;
pub const MCP_VERSION: &str = "2025-06-18";

pub trait SecretSource: Send + Sync {
    fn value(&self, entry: &str) -> Option<String>;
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
    fn value(&self, entry: &str) -> Option<String> {
        if !self.0.is_on() {
            return None;
        }
        let store = self.0.store();
        let found = store.entry(entry).ok()??;
        store.value(&found).ok()?.map(|v| v.secret)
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
    fn of(code: &'static str) -> BrokerError {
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

struct Live {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    entry: String,
    next: u64,
}

impl Live {
    fn stop(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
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
    pub(crate) runs: Mutex<HashMap<u32, RunCtx>>,
    pub(crate) turns: Mutex<HashMap<(String, String), crate::bots_gateway::TurnMark>>,
    pub(crate) notices: std::sync::OnceLock<crate::bots_secret_notices::NoticeSink>,
    now: Arc<dyn Fn() -> i64 + Send + Sync>,
}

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
            notices: std::sync::OnceLock::new(),
            now,
        }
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
            now_ms: (self.now)(),
        }
    }

    pub fn open_run(
        &self,
        run: &str,
        organization: &str,
        bot: &str,
        initiator: Initiator,
        granted: Vec<String>,
    ) -> RunCtx {
        let book = self.read_book();
        let mut ctx = RunCtx {
            run: run.to_string(),
            organization: organization.to_string(),
            bot: bot.to_string(),
            initiator,
            granted,
            marks: RunMarks::default(),
            hits: BTreeSet::new(),
            masks: MaskSet::new(&[]),
        };
        let entries: BTreeSet<(String, String)> = book
            .rules
            .iter()
            .filter(|r| r.organization == organization && r.bot == bot)
            .map(|r| (r.entry.clone(), r.connector.clone()))
            .collect();
        let mut values = Vec::new();
        for (entry, connector) in &entries {
            let reach = book.check(&self.ask(&ctx, entry, connector, None)).is_ok();
            if let Some(v) = reach.then(|| self.source.value(entry)).flatten() {
                values.push((entry.clone(), v));
            }
        }
        ctx.masks = MaskSet::new(&values);
        for (_, v) in values {
            wipe_string(v);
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
        let c =
            connectors::find(connector).ok_or(BrokerError::of(Refusal::UnknownConnector.code()))?;
        if contains_vault_ref(&arguments) {
            return Err(BrokerError::of("vault_reference_refused"));
        }
        match ctx.marks.tool_call(c, tool, ctx.granted(connector, tool)) {
            Gate::Allow => {}
            Gate::Deny(code) => return Err(BrokerError::of(code)),
            Gate::Card => return Err(BrokerError::of("needs_card")),
        }
        let book = self.read_book();
        let rule = self.rule_for(&book, ctx, connector, tool)?;
        let key = (
            ctx.organization.clone(),
            ctx.bot.clone(),
            connector.to_string(),
        );
        let mut live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        if live.get(&key).is_some_and(|l| l.entry != rule.entry) {
            if let Some(old) = live.remove(&key) {
                old.stop();
            }
        }
        if !live.contains_key(&key) {
            let started = self.start(c, &rule.entry)?;
            live.insert(key.clone(), started);
        }
        let answer = match live.get_mut(&key) {
            Some(l) => self.request(
                l,
                "tools/call",
                json!({"name": tool, "arguments": arguments}),
            ),
            None => Err(BrokerError::of("connector_not_running")),
        };
        if answer.is_err() {
            if let Some(dead) = live.remove(&key) {
                dead.stop();
            }
        }
        drop(live);
        let result = answer?;
        let (masked, hits) = ctx.masks.mask_json(&result);
        ctx.hits.extend(hits);
        ctx.marks.after(c, c.class(tool));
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
        let mut live = Live {
            child,
            stdin,
            lines: rx,
            entry: entry.to_string(),
            next: 0,
        };
        let init = self.request(
            &mut live,
            "initialize",
            json!({
                "protocolVersion": MCP_VERSION,
                "capabilities": {},
                "clientInfo": {"name": "notchling-broker", "version": env!("CARGO_PKG_VERSION")},
            }),
        );
        if let Err(e) = init {
            live.stop();
            return Err(e);
        }
        let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        if writeln!(live.stdin, "{note}").is_err() {
            live.stop();
            return Err(BrokerError::of("connector_closed"));
        }
        Ok(live)
    }

    fn request(&self, live: &mut Live, method: &str, params: Value) -> Result<Value, BrokerError> {
        live.next += 1;
        let id = live.next;
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(live.stdin, "{msg}")
            .and_then(|_| live.stdin.flush())
            .map_err(|_| BrokerError::of("connector_closed"))?;
        let end = Instant::now() + self.deadline;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let line = match live.lines.recv_timeout(left) {
                Ok(l) => l,
                Err(RecvTimeoutError::Timeout) => return Err(BrokerError::of("connector_timeout")),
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
        .map(|l| l.child.id())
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
        for k in &keys {
            if let Some(l) = live.remove(k) {
                l.stop();
            }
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
