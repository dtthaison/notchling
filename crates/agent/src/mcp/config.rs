use super::mask;
use super::names::valid_server;
use super::vault_refs;
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::bridge::net::files::{lock_path, write_private, FileLock};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};

pub const EXISTS: &str = "already exists";

fn literal_secret(value: &str) -> bool {
    match vault_refs::parse(value) {
        Ok(parts) => parts.iter().any(|part| match part {
            vault_refs::Part::Text(text) => mask::text(text) != *text,
            vault_refs::Part::Secret { .. } => false,
        }),
        Err(_) => mask::text(value) != value,
    }
}

pub const START_SECS: u64 = 30;
pub const CALL_SECS: u64 = 120;
const MAX_SECS: u64 = 3600;
const MAX_FILE: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Home,
    Folder,
    Flag,
}

impl Origin {
    pub fn name(self) -> &'static str {
        match self {
            Origin::Home => "agent home",
            Origin::Folder => ".mcp.json",
            Origin::Flag => "--mcp-config",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wire {
    Stdio {
        command: String,
        args: Vec<String>,
        env: BTreeMap<String, String>,
    },
    Http {
        url: String,
        headers: BTreeMap<String, String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub name: String,
    pub wire: Wire,
    pub allow_tools: Vec<String>,
    pub deny_tools: Vec<String>,
    pub start_secs: u64,
    pub call_secs: u64,
    pub allow_http: bool,
    pub origin: Origin,
}

#[derive(Debug, Default)]
pub struct Loaded {
    pub servers: Vec<Server>,
    pub warnings: Vec<String>,
}

impl Server {
    pub fn stdio(name: &str, command: &str, args: &[String]) -> Server {
        Server::of(
            name,
            Wire::Stdio {
                command: command.into(),
                args: args.to_vec(),
                env: BTreeMap::new(),
            },
        )
    }

    pub fn http(name: &str, url: &str) -> Server {
        Server::of(
            name,
            Wire::Http {
                url: url.into(),
                headers: BTreeMap::new(),
            },
        )
    }

    fn of(name: &str, wire: Wire) -> Server {
        Server {
            name: name.into(),
            wire,
            allow_tools: Vec::new(),
            deny_tools: Vec::new(),
            start_secs: START_SECS,
            call_secs: CALL_SECS,
            allow_http: false,
            origin: Origin::Home,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self.wire {
            Wire::Stdio { .. } => "stdio",
            Wire::Http { .. } => "http",
        }
    }

    pub fn summary(&self) -> String {
        match &self.wire {
            Wire::Stdio { command, args, .. } => {
                let mut text = command.clone();
                for arg in mask::args(args) {
                    text.push(' ');
                    text.push_str(&arg);
                }
                text
            }
            Wire::Http { url, .. } => mask::url(url),
        }
    }

    pub fn describe(&self) -> String {
        let mut text = self.summary();
        match &self.wire {
            Wire::Stdio { env, .. } if !env.is_empty() => {
                let keys: Vec<&str> = env.keys().map(String::as_str).collect();
                text.push_str(&format!("\nenvironment: {}", keys.join(", ")));
            }
            Wire::Http { headers, .. } if !headers.is_empty() => {
                let keys: Vec<&str> = headers.keys().map(String::as_str).collect();
                text.push_str(&format!("\nheaders: {}", keys.join(", ")));
            }
            _ => {}
        }
        let entries: Vec<String> = self.vault_entries().into_iter().collect();
        if !entries.is_empty() {
            text.push_str(&format!("\nVault entries: {}", entries.join(", ")));
        }
        if let Some(warning) = self.credential_warning() {
            text.push_str(&format!("\n{warning}"));
        }
        text
    }

    pub fn credential_warning(&self) -> Option<String> {
        let plain_secret = |map: &BTreeMap<String, String>| {
            map.iter().any(|(key, value)| {
                !value.is_empty()
                    && ((mask::name_is_credential(key) && !vault_refs::has_refs(value))
                        || literal_secret(value))
            })
        };
        let exposed = match &self.wire {
            Wire::Stdio { args, env, .. } => mask::args(args) != *args || plain_secret(env),
            Wire::Http { url, headers } => mask::url(url) != *url || plain_secret(headers),
        };
        let place = match self.wire {
            Wire::Stdio { .. } => "an env value",
            Wire::Http { .. } => "a header value",
        };
        exposed.then(|| {
            format!(
                "MCP server {} has what looks like a credential in its settings. Keep it in the Vault: use ${{vault:<entry>}} in {place}.",
                self.name
            )
        })
    }

    pub fn vault_entries(&self) -> BTreeSet<String> {
        let values: Vec<&String> = match &self.wire {
            Wire::Stdio { env, .. } => env.values().collect(),
            Wire::Http { headers, .. } => headers.values().collect(),
        };
        values
            .into_iter()
            .flat_map(|value| vault_refs::entries(value))
            .collect()
    }

    pub fn hash(&self) -> String {
        let mut text = String::from("notchling-mcp-server-2");
        let mut put = |label: &str, value: &str| {
            text.push('\0');
            text.push_str(label);
            text.push(':');
            text.push_str(&value.len().to_string());
            text.push(':');
            text.push_str(value);
        };
        put("name", &self.name);
        put("origin", self.origin.name());
        put("allowHttp", if self.allow_http { "1" } else { "0" });
        match &self.wire {
            Wire::Stdio { command, args, env } => {
                put("kind", "stdio");
                put("command", command);
                put("args", &args.len().to_string());
                for arg in args {
                    put("arg", arg);
                }
                put("env", &env.len().to_string());
                for (key, value) in env {
                    put("key", key);
                    put("value", value);
                }
            }
            Wire::Http { url, headers } => {
                put("kind", "http");
                put("url", url);
                put("headers", &headers.len().to_string());
                for (key, value) in headers {
                    put("key", key);
                    put("value", value);
                }
            }
        }
        sha256_hex(text.as_bytes())
    }

    pub fn tool_allowed(&self, tool: &str) -> bool {
        let hit = |list: &[String]| list.iter().any(|p| super::names::glob(p, tool));
        !hit(&self.deny_tools) && (self.allow_tools.is_empty() || hit(&self.allow_tools))
    }

    pub fn masked_json(&self) -> Value {
        let hide = |map: &BTreeMap<String, String>| -> BTreeMap<String, String> {
            map.iter()
                .map(|(key, value)| {
                    let shown = if mask::name_is_credential(key) && !vault_refs::has_refs(value) {
                        "***".to_string()
                    } else {
                        value.clone()
                    };
                    (key.clone(), shown)
                })
                .collect()
        };
        let mut shown = self.clone();
        match &mut shown.wire {
            Wire::Stdio { args, env, .. } => {
                *args = mask::args(args);
                *env = hide(env);
            }
            Wire::Http { url, headers } => {
                *url = mask::url(url);
                *headers = hide(headers);
            }
        }
        shown.to_json()
    }

    pub fn to_json(&self) -> Value {
        let mut out = Map::new();
        match &self.wire {
            Wire::Stdio { command, args, env } => {
                out.insert("command".into(), json!(command));
                if !args.is_empty() {
                    out.insert("args".into(), json!(args));
                }
                if !env.is_empty() {
                    out.insert("env".into(), json!(env));
                }
            }
            Wire::Http { url, headers } => {
                out.insert("type".into(), json!("http"));
                out.insert("url".into(), json!(url));
                if !headers.is_empty() {
                    out.insert("headers".into(), json!(headers));
                }
            }
        }
        if !self.allow_tools.is_empty() {
            out.insert("allowTools".into(), json!(self.allow_tools));
        }
        if !self.deny_tools.is_empty() {
            out.insert("denyTools".into(), json!(self.deny_tools));
        }
        if self.start_secs != START_SECS {
            out.insert("startTimeoutSecs".into(), json!(self.start_secs));
        }
        if self.call_secs != CALL_SECS {
            out.insert("callTimeoutSecs".into(), json!(self.call_secs));
        }
        if self.allow_http {
            out.insert("allowHttp".into(), json!(true));
        }
        Value::Object(out)
    }
}

pub fn config_path(home: &Path) -> PathBuf {
    home.join("config.json")
}

fn strings(value: Option<&Value>, key: &str) -> Result<Vec<String>, String> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(list)) => list
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| format!("{key} must be a list of text"))
            })
            .collect(),
        Some(_) => Err(format!("{key} must be a list of text")),
    }
}

fn texts(value: Option<&Value>, key: &str) -> Result<BTreeMap<String, String>, String> {
    match value {
        None | Some(Value::Null) => Ok(BTreeMap::new()),
        Some(Value::Object(map)) => map
            .iter()
            .map(|(k, v)| match v.as_str() {
                Some(text) => Ok((k.clone(), text.to_string())),
                None => Err(format!("{key} {k} must be text")),
            })
            .collect(),
        Some(_) => Err(format!("{key} must be an object")),
    }
}

fn seconds(value: Option<&Value>, key: &str, default: u64) -> Result<u64, String> {
    match value {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_u64()
            .filter(|n| (1..=MAX_SECS).contains(n))
            .ok_or_else(|| format!("{key} must be a whole number of seconds up to {MAX_SECS}")),
    }
}

pub fn valid_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub fn valid_header_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

pub fn parse_server(name: &str, value: &Value, origin: Origin) -> Result<Server, String> {
    if !valid_server(name) {
        return Err(format!(
            "{name} isn't a usable server name: use letters, digits, - and _ (no double underscore), up to 32"
        ));
    }
    let object = value.as_object().ok_or("the entry must be an object")?;
    let kind = object.get("type").and_then(Value::as_str).unwrap_or("");
    let command = object.get("command").and_then(Value::as_str);
    let url = ["url", "serverUrl", "httpUrl"]
        .iter()
        .find_map(|k| object.get(*k).and_then(Value::as_str));
    let wire = match (kind, command, url) {
        ("sse", _, _) => {
            return Err("it uses the legacy SSE transport, which Notchling Agent doesn't support; use a Streamable HTTP URL".into())
        }
        ("" | "stdio", Some(command), _) if !command.trim().is_empty() => {
            let env = texts(object.get("env"), "env")?;
            if let Some(bad) = env.keys().find(|k| !valid_env_name(k)) {
                return Err(format!("{bad} isn't a usable variable name"));
            }
            Wire::Stdio {
                command: command.to_string(),
                args: strings(object.get("args"), "args")?,
                env,
            }
        }
        ("" | "http" | "streamable-http" | "streamableHttp", None, Some(url)) => {
            let headers = texts(object.get("headers"), "headers")?;
            if let Some(bad) = headers.keys().find(|k| !valid_header_name(k)) {
                return Err(format!("{bad} isn't a usable header name"));
            }
            Wire::Http {
                url: url.to_string(),
                headers,
            }
        }
        ("" | "stdio" | "http" | "streamable-http" | "streamableHttp", _, _) => {
            return Err("it needs a command, or a url for an HTTP server".into())
        }
        (other, _, _) => return Err(format!("the type {other} isn't supported")),
    };
    let values: Vec<&String> = match &wire {
        Wire::Stdio { env, .. } => env.values().collect(),
        Wire::Http { headers, .. } => headers.values().collect(),
    };
    for value in values {
        vault_refs::parse(value)?;
    }
    Ok(Server {
        name: name.to_string(),
        wire,
        allow_tools: strings(object.get("allowTools"), "allowTools")?,
        deny_tools: strings(object.get("denyTools"), "denyTools")?,
        start_secs: seconds(
            object.get("startTimeoutSecs"),
            "startTimeoutSecs",
            START_SECS,
        )?,
        call_secs: seconds(object.get("callTimeoutSecs"), "callTimeoutSecs", CALL_SECS)?,
        allow_http: object
            .get("allowHttp")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        origin,
    })
}

pub fn parse_servers(doc: &Value, origin: Origin, label: &str) -> Loaded {
    let mut loaded = Loaded::default();
    let Some(map) = doc.get("mcpServers") else {
        return loaded;
    };
    let Some(map) = map.as_object() else {
        loaded
            .warnings
            .push(format!("{label}: mcpServers must be an object."));
        return loaded;
    };
    for (name, value) in map {
        match parse_server(name, value, origin) {
            Ok(server) => loaded.servers.push(server),
            Err(message) => loaded
                .warnings
                .push(format!("{label}: MCP server {name}: {message}.")),
        }
    }
    loaded
}

pub fn read_file(path: &Path) -> Result<Option<Value>, String> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("Couldn't read {}: {e}", path.display())),
    };
    if !meta.is_file() || meta.len() > MAX_FILE {
        return Err(format!(
            "{} must be a regular file under 1 MiB.",
            path.display()
        ));
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(MAX_FILE).read_to_end(&mut bytes))
        .map_err(|e| format!("Couldn't read {}: {e}", path.display()))?;
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|e| format!("{} isn't valid JSON: {e}", path.display()))
}

pub fn load(home: &Path, folder: Option<&Path>, flag: Option<&Path>) -> Loaded {
    let mut all = Loaded::default();
    let mut sources: Vec<(PathBuf, Origin)> = vec![(config_path(home), Origin::Home)];
    if let Some(folder) = folder {
        sources.push((folder.join(".mcp.json"), Origin::Folder));
    }
    if let Some(flag) = flag {
        sources.push((flag.to_path_buf(), Origin::Flag));
    }
    for (path, origin) in sources {
        let label = path.display().to_string();
        let doc = match read_file(&path) {
            Ok(Some(doc)) => doc,
            Ok(None) => {
                if origin == Origin::Flag {
                    all.warnings.push(format!("{label} doesn't exist."));
                }
                continue;
            }
            Err(message) => {
                all.warnings.push(message);
                continue;
            }
        };
        let found = parse_servers(&doc, origin, &label);
        all.warnings.extend(found.warnings);
        for server in found.servers {
            match all.servers.iter().position(|s| s.name == server.name) {
                Some(at) if origin == Origin::Flag => all.servers[at] = server,
                Some(_) => all.warnings.push(format!(
                    "{label}: MCP server {} is already set up in another place; ignored.",
                    server.name
                )),
                None => all.servers.push(server),
            }
        }
    }
    all
}

fn locked<T>(
    path: &Path,
    change: impl FnOnce(&mut Map<String, Value>) -> Result<T, String>,
) -> Result<T, String> {
    let work = || -> Result<Result<T, String>, Box<dyn std::error::Error>> {
        match fs::symlink_metadata(lock_path(path)) {
            Ok(m) if !m.is_file() => {
                return Err(io::Error::new(ErrorKind::InvalidInput, "bad lock file").into())
            }
            _ => {}
        }
        let _lock = FileLock::acquire(path)?;
        let mut doc = match read_file(path)? {
            Some(Value::Object(map)) => map,
            Some(_) => return Err(format!("{} must hold a JSON object.", path.display()).into()),
            None => Map::new(),
        };
        let result = change(&mut doc);
        if result.is_ok() {
            write_private(path, &serde_json::to_vec_pretty(&Value::Object(doc))?)?;
        }
        Ok(result)
    };
    work().map_err(|e| e.to_string())?
}

pub fn save(home: &Path, server: &Server, replace: bool) -> Result<(), String> {
    locked(&config_path(home), |doc| {
        let entry = doc
            .entry("mcpServers")
            .or_insert_with(|| Value::Object(Map::new()));
        let map = entry
            .as_object_mut()
            .ok_or("mcpServers must be an object.")?;
        if map.contains_key(&server.name) && !replace {
            return Err(format!(
                "MCP server {} {EXISTS}. Remove it first, or pass --replace.",
                server.name
            ));
        }
        map.insert(server.name.clone(), server.to_json());
        Ok(())
    })
}

pub fn remove(home: &Path, name: &str) -> Result<bool, String> {
    if !config_path(home).exists() {
        return Ok(false);
    }
    locked(&config_path(home), |doc| {
        let Some(map) = doc.get_mut("mcpServers").and_then(Value::as_object_mut) else {
            return Ok(false);
        };
        Ok(map.remove(name).is_some())
    })
}
