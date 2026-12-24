use super::cache;
use super::client::{CallResult, Client, McpError, ToolDef};
use super::config::{Origin, Server, Wire};
use super::convert;
use super::headers_helper;
use super::http::HttpWire;
use super::launch;
use super::names::tool_name;
use super::stdio::{Notes, StdioWire};
use super::tool::McpTool;
use super::vault::Vault;
use crate::provider::ToolSpec;
use crate::secrets::Masker;
use crate::session_facts::ServerState;
use crate::tools::{Tool, ToolContext, ToolOutput, ToolSource};
use notchling_engine::providers::http_stream::HttpStream;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

pub struct Options {
    pub home: PathBuf,
    pub cwd: PathBuf,
    pub roots: Vec<PathBuf>,
    pub http: Arc<dyn HttpStream>,
    pub secret_program: PathBuf,
    pub base_env: BTreeMap<String, String>,
    pub cancel: Arc<AtomicBool>,
    pub vault: Option<Arc<dyn Vault>>,
}

#[derive(Default)]
struct State {
    client: Option<Client>,
    tools: Vec<ToolDef>,
    listed: bool,
    failure: Option<String>,
    started_before: bool,
    given: BTreeSet<String>,
    hide: Masker,
}

const SHORTEST_HIDDEN: usize = 8;

impl State {
    fn remember(&mut self, headers: &[(String, String)]) {
        for (_, value) in headers {
            let token = ["Bearer ", "Basic ", "Token "].iter().find_map(|prefix| {
                value
                    .get(..prefix.len())
                    .filter(|start| start.eq_ignore_ascii_case(prefix))
                    .map(|_| value[prefix.len()..].trim())
            });
            for secret in std::iter::once(value.as_str()).chain(token) {
                if secret.len() >= SHORTEST_HIDDEN {
                    self.given.insert(secret.to_string());
                }
            }
        }
        let all: Vec<&str> = self.given.iter().map(String::as_str).collect();
        self.hide = Masker::of(&all);
    }
}

struct Failed {
    message: String,
    cause: Option<String>,
}

impl From<String> for Failed {
    fn from(message: String) -> Failed {
        Failed {
            message,
            cause: None,
        }
    }
}

pub struct Slot {
    pub server: Server,
    pub hash: String,
    opts: Arc<Options>,
    notes: Notes,
    headers: Mutex<Option<Result<launch::Headers, String>>>,
    state: Mutex<State>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Slot {
    fn new(server: Server, opts: Arc<Options>, notes: Notes) -> Arc<Slot> {
        let hash = server.hash();
        let tools = cache::read(&opts.home, &hash);
        let state = State {
            listed: tools.is_some(),
            tools: tools.unwrap_or_default(),
            ..State::default()
        };
        Arc::new(Slot {
            server,
            hash,
            opts,
            notes,
            headers: Mutex::new(None),
            state: Mutex::new(state),
        })
    }

    fn resolve_headers(&self) -> Result<launch::Headers, String> {
        if let Some(done) = lock(&self.headers).clone() {
            return done;
        }
        let done = launch::http_headers(
            &self.server,
            self.opts.vault.as_deref(),
            &self.opts.cwd,
            &self.opts.cancel,
        );
        if !self.opts.cancel.load(Ordering::SeqCst) {
            *lock(&self.headers) = Some(done.clone());
        }
        done
    }

    fn helper_headers(&self, command: &str, url: &str) -> Result<Vec<(String, String)>, Failed> {
        let folder = match self.server.origin {
            Origin::Home => &self.opts.home,
            Origin::Folder | Origin::Flag => &self.opts.cwd,
        };
        headers_helper::run(&headers_helper::Ask {
            command,
            name: &self.server.name,
            url,
            folder,
            env: &self.opts.base_env,
            limit: headers_helper::LIMIT,
            cancel: &self.opts.cancel,
        })
        .map_err(|why| {
            let cause = format!("its headers command {why}");
            Failed {
                message: format!("MCP server {} didn't start: {cause}", self.server.name),
                cause: Some(cause),
            }
        })
    }

    fn connect(&self, state: &mut State) -> Result<Client, Failed> {
        let mut limit = Duration::from_secs(self.server.start_secs);
        let wire: Box<dyn super::client::Wire> = match &self.server.wire {
            Wire::Stdio { env, .. } => {
                let launch = launch::stdio_launch(
                    &self.server,
                    &self.opts.base_env,
                    &self.opts.secret_program,
                    self.opts.vault.as_deref(),
                )?;
                let mut wire = StdioWire::spawn(&launch, &self.opts.cwd)?
                    .with_log(Arc::clone(&self.notes), &self.server.name);
                if launch::uses_vault(env) {
                    wire = wire.start_within(limit);
                    limit += notchling_engine::vault::USE_TIMEOUT;
                }
                Box::new(wire)
            }
            Wire::Http { url, helper, .. } => {
                if launch::plain_url(url) && !launch::loopback(url) && !self.server.allow_http {
                    return Err(Failed::from(format!(
                        "MCP server {} uses plain http://. Use https, or set allowHttp for it.",
                        self.server.name
                    )));
                }
                let resolved = self.resolve_headers()?;
                if resolved.via.is_some() {
                    limit += notchling_engine::vault::USE_TIMEOUT;
                }
                let mut list = resolved.list;
                if let Some(command) = helper {
                    let given = self.helper_headers(command, url)?;
                    state.remember(&given);
                    list.retain(|(name, _)| {
                        !given.iter().any(|(new, _)| new.eq_ignore_ascii_case(name))
                    });
                    list.extend(given);
                }
                let wire = HttpWire::new(
                    resolved.via.unwrap_or_else(|| Arc::clone(&self.opts.http)),
                    url,
                    list,
                    launch::plain_url(url),
                );
                Box::new(wire.hiding(state.hide.clone()))
            }
        };
        Client::connect(wire, self.opts.roots.clone(), limit, &self.opts.cancel).map_err(|e| {
            let message = format!("MCP server {} didn't start: {e}", self.server.name);
            Failed {
                message: state.hide.mask(&message),
                cause: e.cause(),
            }
        })
    }

    fn ensure(&self, state: &mut State) -> Result<(), Failed> {
        if state.client.is_some() {
            return Ok(());
        }
        match self.connect(state) {
            Ok(client) => {
                state.client = Some(client);
                state.started_before = true;
                state.failure = None;
                Ok(())
            }
            Err(failed) => {
                state.failure = Some(failed.message.clone());
                Err(failed)
            }
        }
    }

    fn relist(&self, state: &mut State) -> Result<(), Failed> {
        let limit = Duration::from_secs(self.server.start_secs);
        let Some(client) = state.client.as_mut() else {
            return Ok(());
        };
        match client.list_tools(limit, &self.opts.cancel) {
            Ok(mut tools) => {
                for tool in &mut tools {
                    tool.description = state.hide.mask(&tool.description);
                    hide_in(&mut tool.schema, &state.hide);
                }
                cache::write(&self.opts.home, &self.hash, &tools);
                state.tools = tools;
                state.listed = true;
                Ok(())
            }
            Err(e) => {
                state.client = None;
                let message = format!(
                    "MCP server {} couldn't list its tools: {e}",
                    self.server.name
                );
                Err(Failed {
                    message: state.hide.mask(&message),
                    cause: e.cause(),
                })
            }
        }
    }

    fn start_listing(&self) -> Result<(), Failed> {
        let mut state = lock(&self.state);
        if state.listed {
            return Ok(());
        }
        self.ensure(&mut state)?;
        self.relist(&mut state)
    }

    fn refresh(&self) {
        let mut state = lock(&self.state);
        let Some(client) = state.client.as_mut() else {
            return;
        };
        client.poll();
        if client.take_stale() {
            let _ = self.relist(&mut state);
        }
    }

    fn tools(&self) -> Vec<ToolDef> {
        lock(&self.state)
            .tools
            .iter()
            .filter(|t| self.server.tool_allowed(&t.name))
            .cloned()
            .collect()
    }

    fn failure(&self) -> Option<String> {
        lock(&self.state).failure.clone()
    }

    fn shutdown(&self) {
        if let Some(mut client) = lock(&self.state).client.take() {
            client.close();
        }
    }

    fn attempt(
        &self,
        state: &mut State,
        name: &str,
        args: &Value,
        cancel: &Arc<AtomicBool>,
    ) -> Result<CallResult, McpError> {
        let limit = Duration::from_secs(self.server.call_secs);
        let Some(client) = state.client.as_mut() else {
            return Err(McpError::Closed(String::new()));
        };
        let result = client.call(name, args.clone(), limit, cancel);
        if client.take_stale() {
            let _ = self.relist(state);
        }
        result
    }

    pub fn call(&self, name: &str, args: &Value, ctx: &ToolContext) -> ToolOutput {
        let mut state = lock(&self.state);
        if state.client.as_mut().is_some_and(Client::dead) {
            state.client = None;
        }
        let fail = |message: String| {
            ToolOutput::error(&format!(
                "[from MCP server {}]\n{message}",
                self.server.name
            ))
        };
        if let Err(failed) = self.ensure(&mut state) {
            return fail(failed.message);
        }
        let mut result = self.attempt(&mut state, name, args, &ctx.cancel);
        if matches!(result, Err(McpError::Expired)) {
            state.client = None;
            if self.ensure(&mut state).is_ok() {
                result = self.attempt(&mut state, name, args, &ctx.cancel);
            }
        }
        if self.server.helper().is_some() && result.as_ref().is_err_and(McpError::refused) {
            state.client = None;
            if let Err(failed) = self.ensure(&mut state) {
                return fail(failed.message);
            }
            result = self.attempt(&mut state, name, args, &ctx.cancel);
        }
        let hide = state.hide.clone();
        let fail = |message: String| fail(hide.mask(&message));
        match result {
            Ok(done) => {
                let mut out = convert::render(&self.server.name, &done, ctx.images);
                out.content = hide.mask(&out.content);
                out
            }
            Err(
                error @ (McpError::Timeout
                | McpError::Closed(_)
                | McpError::Exited(_)
                | McpError::Expired),
            ) => {
                state.client = None;
                fail(format!("The call to {name} failed: {error}."))
            }
            Err(McpError::Cancelled) => fail("The call was cancelled.".into()),
            Err(error) => fail(format!("The call to {name} failed: {error}.")),
        }
    }
}

fn hide_in(value: &mut Value, hide: &Masker) {
    match value {
        Value::String(text) => *text = hide.mask(text),
        Value::Array(list) => list.iter_mut().for_each(|item| hide_in(item, hide)),
        Value::Object(map) => map.values_mut().for_each(|item| hide_in(item, hide)),
        _ => {}
    }
}

pub struct Host {
    slots: Vec<Arc<Slot>>,
    notes: Notes,
    states: Vec<(String, ServerState)>,
}

impl Host {
    pub fn open(servers: Vec<Server>, opts: Options) -> Arc<Host> {
        let opts = Arc::new(opts);
        let notes: Notes = Arc::new(Mutex::new(Vec::new()));
        let slots: Vec<Arc<Slot>> = servers
            .into_iter()
            .map(|s| Slot::new(s, Arc::clone(&opts), Arc::clone(&notes)))
            .collect();
        let mut states = Vec::new();
        for slot in &slots {
            let state = match slot.start_listing() {
                Ok(()) => ServerState::Started,
                Err(failed) => {
                    lock(&notes).push(failed.message);
                    ServerState::Failed(failed.cause)
                }
            };
            states.push((slot.server.shown_name(), state));
        }
        Arc::new(Host {
            slots,
            notes,
            states,
        })
    }

    pub(crate) fn states(&self) -> &[(String, ServerState)] {
        &self.states
    }

    pub fn take_notes(&self) -> Vec<String> {
        std::mem::take(&mut lock(&self.notes))
    }

    pub fn shutdown(&self) {
        for slot in &self.slots {
            slot.shutdown();
        }
    }

    pub fn failures(&self) -> Vec<String> {
        self.slots.iter().filter_map(|s| s.failure()).collect()
    }

    fn entries(&self) -> Vec<McpTool> {
        let mut seen: Vec<String> = Vec::new();
        let mut out = Vec::new();
        for slot in &self.slots {
            for def in slot.tools() {
                let full = tool_name(&slot.server.name, &def.name);
                if seen.contains(&full) {
                    continue;
                }
                seen.push(full);
                out.push(McpTool::new(slot, &def));
            }
        }
        out
    }
}

impl ToolSource for Host {
    fn specs(&self) -> Vec<ToolSpec> {
        for slot in &self.slots {
            slot.refresh();
        }
        self.entries().iter().map(Tool::spec).collect()
    }

    fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        let entries = self.entries();
        let at = entries.iter().position(|t| t.full == name).or_else(|| {
            let mut hits = entries
                .iter()
                .enumerate()
                .filter(|(_, t)| t.full.eq_ignore_ascii_case(name))
                .map(|(i, _)| i);
            match (hits.next(), hits.next()) {
                (Some(i), None) => Some(i),
                _ => None,
            }
        })?;
        entries
            .into_iter()
            .nth(at)
            .map(|t| Arc::new(t) as Arc<dyn Tool>)
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.shutdown();
    }
}
