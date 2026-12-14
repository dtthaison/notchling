use crate::agent_endpoints::{bad, failed, text};
use crate::cited::Cited;
use crate::consent_ops::{options, retry_of, ConsentOps, Handler, Opening};
use crate::op_group::OpGroup;
use crate::setup_cards::{dry_run, fact, forbidden, session_of, shown};
use crate::vault_ops::VaultOps;
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::claude_mcp::{
    self as cm, add_argv, login, parse_get, parse_list, preset, remove_argv, run_claude, show_argv,
    LoginEnd, LoginRun, Row, Scope, Spec, State, LIST_ARGV, PRESETS,
};
use notchling_engine::consent::{Consent, CLAUDE_MCP};
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

pub const USAGE: &str = "claude.mcp.request takes {\"action\": \"add\" | \"remove\" | \"login\", \"name\"?, \"spec\"?: {\"name\", \"kind\": \"stdio\" | \"http\" | \"sse\", \"command\"?, \"args\"?, \"url\"?, \"env\"?: [{\"key\", \"value\"? | \"vault\"?}], \"headers\"?, \"scope\"?}, \"preset\"?, \"scope\"?, \"project\"?}";
const KEY_REUSED: &str = "That key was used for a different request. Use a new key.";
const NO_CLAUDE: &str = "Claude Code isn't installed on this Mac.";
const NO_PROJECT: &str = "Give the project folder: this scope belongs to one project.";
const ADD_WAIT: Duration = Duration::from_secs(60);
const LIST_WAIT: Duration = Duration::from_secs(90);
pub const LOGIN_LIMIT: Duration = Duration::from_secs(300);

pub trait Secrets: Send + Sync {
    fn exists(&self, entry: &str) -> bool;
    fn value(
        &self,
        caller: &Caller,
        entry: &str,
        folder: &str,
        command: &str,
    ) -> Result<String, ApiError>;
}

pub struct VaultSecrets(pub Arc<VaultOps>);

impl Secrets for VaultSecrets {
    fn exists(&self, entry: &str) -> bool {
        matches!(self.0.store().entry(entry), Ok(Some(_)))
    }

    fn value(
        &self,
        caller: &Caller,
        entry: &str,
        folder: &str,
        command: &str,
    ) -> Result<String, ApiError> {
        if !self.0.is_on() {
            return Err(self.0.off_refusal());
        }
        let item = self
            .0
            .store()
            .entry(entry)
            .map_err(|e| failed(e.to_string()))?
            .ok_or_else(|| bad(format!("{entry} isn't in the Vault.")))?;
        let pairs = self
            .0
            .release_inside(caller, &[entry.to_string()], (folder, command))?;
        pairs
            .into_iter()
            .find(|(e, _)| e.id() == item.id())
            .map(|(_, value)| value.secret.clone())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| failed(format!("{entry} has no value saved.")))
    }
}

pub trait Opener: Send + Sync {
    fn open(&self, url: &str);
}

pub struct SystemOpen;

impl Opener for SystemOpen {
    fn open(&self, url: &str) {
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("/usr/bin/open")
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        #[cfg(not(target_os = "macos"))]
        let _ = url;
    }
}

#[derive(Clone, Debug)]
struct Login {
    state: &'static str,
    url: Option<String>,
    reason: Option<String>,
}

impl Login {
    fn json(&self, name: &str) -> Value {
        let mut row = Map::new();
        row.insert("name".into(), json!(name));
        row.insert("state".into(), json!(self.state));
        if let Some(url) = &self.url {
            row.insert("url".into(), json!(url));
        }
        if let Some(reason) = &self.reason {
            row.insert("reason".into(), json!(reason));
        }
        Value::Object(row)
    }
}

pub struct ClaudeMcp {
    me: Weak<ClaudeMcp>,
    consent: Arc<ConsentOps>,
    secrets: Arc<dyn Secrets>,
    opener: Arc<dyn Opener>,
    home: PathBuf,
    binary: Option<PathBuf>,
    login_limit: Duration,
    logins: Arc<Mutex<BTreeMap<String, Login>>>,
    cancel: Arc<AtomicBool>,
}

pub fn cites(op: &str, args: &Value) -> bool {
    matches!(
        op,
        ops::CLAUDE_MCP_ADD | ops::CLAUDE_MCP_REMOVE | ops::CLAUDE_MCP_LOGIN
    ) && args.get("consentId").is_some()
}

fn named(args: &Value) -> Result<String, ApiError> {
    let name = text(args, "name").ok_or_else(|| bad("name is the MCP server's name"))?;
    if cm::valid_name(&name) {
        Ok(name)
    } else {
        Err(bad(cm::BAD_NAME))
    }
}

fn refused(message: String) -> ApiError {
    if message == cm::SECRET {
        bad(message).with_reason("secret")
    } else {
        bad(message)
    }
}

fn scope_of(args: &Value) -> Result<Option<Scope>, ApiError> {
    match args.get("scope") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(word)) => Scope::from_word(word)
            .map(Some)
            .ok_or_else(|| bad("scope is local, user or project.")),
        Some(_) => Err(bad("scope is local, user or project.")),
    }
}

fn spec_of(args: &Value) -> Result<Spec, ApiError> {
    let spec = if let Some(id) = text(args, "preset") {
        let found = preset(&id).ok_or_else(|| bad(format!("There is no preset named {id}.")))?;
        found.spec(scope_of(args)?.unwrap_or_default())
    } else {
        let body = args
            .get("spec")
            .filter(|v| v.is_object())
            .ok_or_else(|| bad(USAGE))?;
        let mut spec: Spec = serde_json::from_value(body.clone())
            .map_err(|e| bad(format!("That server isn't well formed: {e}")))?;
        if let Some(scope) = scope_of(args)? {
            spec.scope = scope;
        }
        spec
    };
    spec.check().map_err(refused)?;
    Ok(spec)
}

fn summary_of(spec: &Spec) -> String {
    match (&spec.url, &spec.command) {
        (Some(url), _) => {
            let rest = url.split_once("://").map_or(url.as_str(), |(_, r)| r);
            let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
            format!("https://{host}").replace("https://http", "http")
        }
        (None, Some(command)) => {
            let program = Path::new(command)
                .file_name()
                .map_or(command.clone(), |n| n.to_string_lossy().into_owned());
            let line = std::iter::once(program)
                .chain(spec.args.iter().cloned())
                .collect::<Vec<_>>()
                .join(" ");
            line.chars().take(120).collect()
        }
        _ => String::new(),
    }
}

fn target_summary(row: &Row) -> String {
    match row.kind {
        cm::Kind::Stdio => row
            .target
            .split_whitespace()
            .next()
            .map(|p| {
                Path::new(p)
                    .file_name()
                    .map_or(p.to_string(), |n| n.to_string_lossy().into_owned())
            })
            .unwrap_or_default(),
        _ => {
            let rest = row
                .target
                .split_once("://")
                .map_or(row.target.as_str(), |(_, r)| r);
            rest.split(['/', '?', '#'])
                .next()
                .unwrap_or_default()
                .to_string()
        }
    }
}

fn row_json(row: &Row) -> Value {
    json!({
        "name": row.name,
        "scope": row.scope.map(Scope::word),
        "kind": row.kind.word(),
        "summary": target_summary(row),
        "state": row.state,
        "reason": if row.reason.is_empty() { None } else { Some(row.reason.clone()) },
    })
}

fn scrub(text: &str, secrets: &BTreeMap<String, String>) -> String {
    let mut out = text.to_string();
    for value in secrets.values().filter(|v| !v.is_empty()) {
        out = out.replace(value.as_str(), "***");
    }
    out
}

fn first_line(ran: &cm::Ran, secrets: &BTreeMap<String, String>) -> String {
    let text = if ran.stderr.trim().is_empty() {
        &ran.stdout
    } else {
        &ran.stderr
    };
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("Claude Code refused.");
    scrub(line, secrets).chars().take(200).collect()
}

impl ClaudeMcp {
    pub fn new(
        consent: Arc<ConsentOps>,
        secrets: Arc<dyn Secrets>,
        opener: Arc<dyn Opener>,
        home: PathBuf,
        binary: Option<PathBuf>,
    ) -> Arc<ClaudeMcp> {
        ClaudeMcp::with_limit(consent, secrets, opener, home, binary, LOGIN_LIMIT)
    }

    pub fn with_limit(
        consent: Arc<ConsentOps>,
        secrets: Arc<dyn Secrets>,
        opener: Arc<dyn Opener>,
        home: PathBuf,
        binary: Option<PathBuf>,
        login_limit: Duration,
    ) -> Arc<ClaudeMcp> {
        let mcp = Arc::new_cyclic(|me| ClaudeMcp {
            me: me.clone(),
            consent: consent.clone(),
            secrets,
            opener,
            home,
            binary,
            login_limit,
            logins: Arc::new(Mutex::new(BTreeMap::new())),
            cancel: Arc::new(AtomicBool::new(false)),
        });
        consent.register(CLAUDE_MCP, Arc::new(Apply(mcp.me.clone())));
        mcp
    }

    fn claude(&self) -> Result<PathBuf, ApiError> {
        self.binary
            .clone()
            .or_else(|| cm::binary(&self.home))
            .ok_or_else(|| failed(NO_CLAUDE).with_reason("no_claude"))
    }

    fn folder(&self, args: &Value, own: Option<&str>) -> Result<Option<PathBuf>, ApiError> {
        let given = text(args, "project").or_else(|| own.map(str::to_string));
        match given {
            None => Ok(None),
            Some(dir) => {
                let path = PathBuf::from(&dir);
                if path.is_absolute() && path.is_dir() {
                    Ok(Some(path))
                } else {
                    Err(bad(format!("{dir} isn't a folder.")))
                }
            }
        }
    }

    fn logins(&self) -> Vec<Value> {
        self.logins
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(name, login)| login.json(name))
            .collect()
    }

    fn list(&self, args: &Value) -> Result<Value, ApiError> {
        let binary = self.claude()?;
        let folder = self.folder(args, None)?;
        let dir = folder.as_deref().unwrap_or(&self.home);
        if let Some(name) = text(args, "name") {
            if !cm::valid_name(&name) {
                return Err(bad(cm::BAD_NAME));
            }
            let ran =
                run_claude(&binary, &show_argv(&name), Some(dir), ADD_WAIT).map_err(failed)?;
            return match parse_get(&ran.stdout) {
                Some(row) if ran.code == 0 => Ok(json!({
                    "server": row_json(&row),
                    "logins": self.logins(),
                })),
                _ => Err(failed(first_line(&ran, &BTreeMap::new())).with_reason("not_found")),
            };
        }
        let ran = run_claude(&binary, &LIST_ARGV.map(String::from), Some(dir), LIST_WAIT)
            .map_err(failed)?;
        let rows = parse_list(&ran.stdout);
        if ran.code != 0 && rows.is_empty() {
            return Err(failed(first_line(&ran, &BTreeMap::new())));
        }
        let presets: Vec<Value> = PRESETS
            .iter()
            .map(|p| json!({"id": p.id, "name": p.name, "url": p.url, "signIn": p.sign_in}))
            .collect();
        Ok(json!({
            "servers": rows.iter().map(row_json).collect::<Vec<_>>(),
            "logins": self.logins(),
            "presets": presets,
        }))
    }

    fn add(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let spec = spec_of(args)?;
        let folder = self.folder(args, None)?;
        if spec.scope != Scope::User && folder.is_none() {
            return Err(bad(NO_PROJECT).with_reason("no_project"));
        }
        let binary = self.claude()?;
        let shown_folder = folder
            .as_ref()
            .map(|f| f.display().to_string())
            .unwrap_or_default();
        let mut secrets = BTreeMap::new();
        for entry in spec.vault_entries() {
            let value = self
                .secrets
                .value(caller, &entry, &shown_folder, "claude mcp add")?;
            secrets.insert(entry, value);
        }
        let argv = add_argv(&spec, &secrets).map_err(refused)?;
        let dir = folder.as_deref().unwrap_or(&self.home);
        let ran = run_claude(&binary, &argv, Some(dir), ADD_WAIT).map_err(failed)?;
        drop(argv);
        if ran.code != 0 {
            return Err(failed(first_line(&ran, &secrets)).with_reason("claude_failed"));
        }
        let state = run_claude(&binary, &show_argv(&spec.name), Some(dir), ADD_WAIT)
            .ok()
            .and_then(|r| parse_get(&r.stdout))
            .map(|row| row.state);
        Ok(json!({
            "added": true,
            "name": spec.name,
            "scope": spec.scope.word(),
            "kind": spec.kind.word(),
            "state": state,
            "signIn": matches!(state, Some(State::NeedsSignIn)),
        }))
    }

    fn remove(&self, args: &Value) -> Result<Value, ApiError> {
        let name = named(args)?;
        let scope = scope_of(args)?;
        let folder = self.folder(args, None)?;
        let binary = self.claude()?;
        let dir = folder.as_deref().unwrap_or(&self.home);
        let ran =
            run_claude(&binary, &remove_argv(&name, scope), Some(dir), ADD_WAIT).map_err(failed)?;
        if ran.code != 0 {
            return Err(failed(first_line(&ran, &BTreeMap::new())).with_reason("claude_failed"));
        }
        self.logins
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&name);
        Ok(json!({"removed": true, "name": name}))
    }

    fn login(&self, args: &Value) -> Result<Value, ApiError> {
        let name = named(args)?;
        let folder = self.folder(args, None)?;
        let binary = self.claude()?;
        {
            let mut held = self.logins.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(now) = held.get(&name).filter(|l| l.state == "waiting") {
                return Ok(now.json(&name));
            }
            held.insert(
                name.clone(),
                Login {
                    state: "waiting",
                    url: None,
                    reason: None,
                },
            );
        }
        let (logins, cancel, opener) = (
            self.logins.clone(),
            self.cancel.clone(),
            self.opener.clone(),
        );
        let limit = self.login_limit;
        let dir = folder.or_else(|| Some(self.home.clone()));
        let spawned = std::thread::Builder::new()
            .name("claude-mcp-login".into())
            .spawn({
                let name = name.clone();
                move || {
                    let set = |change: &dyn Fn(&mut Login)| {
                        let mut held = logins.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(login) = held.get_mut(&name) {
                            change(login);
                        }
                    };
                    let on_url = |url: &str| {
                        set(&|l| l.url = Some(url.to_string()));
                        opener.open(url);
                    };
                    let end = login(&LoginRun {
                        binary: &binary,
                        name: &name,
                        folder: dir.as_deref(),
                        limit,
                        cancel: &cancel,
                        on_url: &on_url,
                    });
                    match end {
                        LoginEnd::SignedIn => set(&|l| {
                            l.state = "signed_in";
                            l.url = None;
                        }),
                        LoginEnd::Failed(reason) => set(&|l| {
                            l.state = "failed";
                            l.url = None;
                            l.reason = Some(reason.clone());
                        }),
                    }
                }
            });
        if let Err(e) = spawned {
            self.logins
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&name);
            return Err(failed(format!("Sign-in didn't start: {e}")));
        }
        Ok(json!({"name": name, "state": "waiting"}))
    }

    fn request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let who = self.consent.who(caller);
        session_of(&who)?;
        let action = match args.get("action").and_then(Value::as_str) {
            Some(a @ ("add" | "remove" | "login")) => a,
            _ => return Err(bad(USAGE)),
        };
        let folder = self.folder(args, who.folder.as_deref())?;
        let project = folder.as_ref().map(|f| f.display().to_string());
        let (op, name, inner, line, vars) = match action {
            "add" => {
                let spec = spec_of(args)?;
                if spec.scope != Scope::User && project.is_none() {
                    return Err(bad(NO_PROJECT).with_reason("no_project"));
                }
                for entry in spec.vault_entries() {
                    if !self.secrets.exists(&entry) {
                        return Err(bad(format!("{entry} isn't in the Vault.")));
                    }
                }
                let entries = spec.vault_entries();
                let vars = json!({
                    "name": spec.name,
                    "kind": spec.kind.word(),
                    "summary": summary_of(&spec),
                    "where": spec.scope.word(),
                    "secrets": if entries.is_empty() { "none".to_string() } else { entries.join(", ") },
                });
                let inner = json!({"spec": serde_json::to_value(&spec).map_err(|e| failed(e.to_string()))?, "project": project});
                (
                    ops::CLAUDE_MCP_ADD,
                    spec.name.clone(),
                    inner,
                    "consent-endpoint-claude-mcp-add",
                    vars,
                )
            }
            "remove" => {
                let name = named(args)?;
                let mut inner = json!({"name": name, "project": project});
                if let Some(scope) = scope_of(args)? {
                    inner["scope"] = json!(scope.word());
                }
                (
                    ops::CLAUDE_MCP_REMOVE,
                    name.clone(),
                    inner,
                    "consent-endpoint-claude-mcp-remove",
                    json!({"name": name}),
                )
            }
            _ => {
                let name = named(args)?;
                let inner = json!({"name": name, "project": project});
                (
                    ops::CLAUDE_MCP_LOGIN,
                    name.clone(),
                    inner,
                    "consent-endpoint-claude-mcp-login",
                    json!({"name": name}),
                )
            }
        };
        let inner = if inner["project"].is_null() {
            let mut map = inner.as_object().cloned().unwrap_or_default();
            map.remove("project");
            Value::Object(map)
        } else {
            inner
        };
        let (reason, expires_in_ms, key) = options(args);
        let digest = sha256_hex(inner.to_string().as_bytes());
        let request = json!({"op": ops::CLAUDE_MCP_REQUEST, "action": action, "digest": digest});
        if !dry_run(args) {
            if let Some(key) = key.as_deref().filter(|k| !k.is_empty()) {
                match self.consent.earlier(caller, CLAUDE_MCP, key)? {
                    Some(first) if first.request == request => {
                        return Ok(shown(&self.consent, &first))
                    }
                    Some(_) => return Err(bad(KEY_REUSED).with_reason("key_reused")),
                    None => {}
                }
            }
        }
        let opening = Opening {
            parts: None,
            kind: CLAUDE_MCP,
            target: name.clone(),
            request,
            change: json!({
                "action": action,
                "name": name,
                "apply": {"op": op, "args": inner},
            }),
            facts: json!([fact(line, vars)]),
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if dry_run(args) {
            let would = self.consent.would(&opening)?;
            return Ok(json!({"dryRun": true, "op": ops::CLAUDE_MCP_REQUEST,
                "would": "ask", "change": opening.change, "request": would, "error": null}));
        }
        let opened = self.consent.open(caller, opening)?;
        Ok(shown(&self.consent, opened.row()))
    }

    fn apply(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
        run: &dyn Fn(&Value) -> Result<Value, ApiError>,
    ) -> Result<Value, ApiError> {
        ConsentOps::app_only(caller)?;
        let id = args
            .get("consentId")
            .and_then(Value::as_str)
            .ok_or_else(|| bad(USAGE))?;
        let mut given = args.clone();
        if let Some(map) = given.as_object_mut() {
            map.remove("consentId");
        }
        let stored = self
            .consent
            .get_row(id)
            .map_err(|_| forbidden("That request is gone.", "needs_consent"))?;
        if stored.change["apply"] != json!({"op": op, "args": given}) {
            return Err(forbidden(
                "That request is for something else.",
                "needs_consent",
            ));
        }
        let row = self
            .consent
            .take_for_app(caller, id, CLAUDE_MCP, Some(&stored.target))?;
        match run(&given) {
            Ok(result) => {
                self.consent.finish_use(
                    &row,
                    Ok(json!({"action": row.change["action"], "name": row.change["name"], "done": true})),
                );
                Ok(result)
            }
            Err(e) => {
                self.consent.finish_use(&row, Err(e.message.clone()));
                Err(e)
            }
        }
    }
}

impl Drop for ClaudeMcp {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

struct Apply(Weak<ClaudeMcp>);

impl Handler for Apply {
    fn recheck(&self, row: &Consent) -> Result<(), String> {
        match (self.0.upgrade(), row.change["action"].as_str()) {
            (None, _) => Err("stopping".to_string()),
            (Some(_), Some("add" | "remove" | "login")) => Ok(()),
            _ => Err("that is not a Claude Code MCP server change".to_string()),
        }
    }
}

impl OpGroup for ClaudeMcp {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::CLAUDE_MCP_LIST => Some(OpSpec::AGENT_READ),
            ops::CLAUDE_MCP_REQUEST => Some(OpSpec::AGENT_ACTS),
            ops::CLAUDE_MCP_ADD | ops::CLAUDE_MCP_REMOVE | ops::CLAUDE_MCP_LOGIN => {
                Some(OpSpec::APP)
            }
            _ => None,
        }
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::CLAUDE_MCP_LIST => self.list(args),
            ops::CLAUDE_MCP_REQUEST => self.request(caller, args),
            ops::CLAUDE_MCP_ADD => self.add(caller, args),
            ops::CLAUDE_MCP_REMOVE => self.remove(args),
            ops::CLAUDE_MCP_LOGIN => self.login(args),
            _ => Err(ApiError::internal(format!("{op} has no handler"))),
        }
    }
}

impl Cited for ClaudeMcp {
    fn claims(&self, op: &str, args: &Value) -> bool {
        cites(op, args)
    }

    fn apply(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
        run: &dyn Fn(&Value) -> Result<Value, ApiError>,
    ) -> Result<Value, ApiError> {
        ClaudeMcp::apply(self, caller, op, args, run)
    }
}

#[cfg(all(test, unix))]
#[path = "claude_mcp_ops_tests.rs"]
mod tests;
