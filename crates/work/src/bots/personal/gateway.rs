use super::connectors::{self, ToolClass};
use super::home::write_atomic;
use super::taint::{FETCH_FLAG, WEB_TOOLS};
use serde_json::{json, Value};
use std::io;
use std::path::Path;

pub const SERVER: &str = "notchling";
pub const MCP_FILE: &str = ".mcp.json";
pub const SETTINGS_FILE: &str = ".claude/settings.json";
pub const COMMAND: &[&str] = &["bot", "gateway"];
pub const GATEWAY_TOOL: &str = "claude";
pub const SEPARATOR: &str = "__";
pub const PROTOCOL: &str = "2025-06-18";

pub fn has_gate(tool: &str) -> bool {
    tool == GATEWAY_TOOL
}

pub fn mcp_config(exe: &str) -> String {
    let config = json!({"mcpServers": {SERVER: {"command": exe, "args": COMMAND}}});
    format!(
        "{}\n",
        serde_json::to_string_pretty(&config).unwrap_or_default()
    )
}

pub const ENABLED_KEY: &str = "enabledMcpjsonServers";
const HOOKS_KEY: &str = "hooks";
const PRE_TOOL_USE: &str = "PreToolUse";
const HOOKS_OFF_KEY: &str = "disableAllHooks";
const LOCAL_SETTINGS_FILE: &str = ".claude/settings.local.json";
const PERMISSIONS_KEY: &str = "permissions";
const DENY_KEY: &str = "deny";
const MARKED_TEXTS: [&str; 2] = ["Read(./media/**)", "Read(./memory/**)"];
const EARLIER_TEXTS: [&str; 3] = [
    "Read(./memory/episodes/**)",
    "Read(./memory/threads/**)",
    "Read(./memory/recall/**)",
];

pub fn settings_with(existing: Option<&str>, hook: Option<&str>) -> Option<String> {
    let mut config = match existing {
        Some(text) => match serde_json::from_str::<Value>(text).ok()? {
            Value::Object(map) => map,
            _ => return None,
        },
        None => serde_json::Map::new(),
    };
    let mut names: Vec<Value> = config
        .get(ENABLED_KEY)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    names.retain(|n| n.as_str() != Some(SERVER));
    if hook.is_some() {
        names.push(json!(SERVER));
    }
    if names.is_empty() {
        config.remove(ENABLED_KEY);
    } else {
        config.insert(ENABLED_KEY.to_string(), Value::Array(names));
    }
    if hook.is_some() {
        config.insert(HOOKS_OFF_KEY.to_string(), json!(false));
    } else if config.get(HOOKS_OFF_KEY) == Some(&json!(false)) {
        config.remove(HOOKS_OFF_KEY);
    }
    with_texts_withheld(&mut config, hook.is_some())?;
    with_fetch_hook(&mut config, hook)?;
    Some(format!(
        "{}\n",
        serde_json::to_string_pretty(&Value::Object(config)).unwrap_or_default()
    ))
}

fn with_texts_withheld(config: &mut serde_json::Map<String, Value>, on: bool) -> Option<()> {
    if !on && !config.contains_key(PERMISSIONS_KEY) {
        return Some(());
    }
    let permissions = config
        .entry(PERMISSIONS_KEY)
        .or_insert_with(|| json!({}))
        .as_object_mut()?;
    let mut deny = match permissions.get(DENY_KEY) {
        Some(Value::Array(list)) => list.clone(),
        None => Vec::new(),
        Some(_) => return None,
    };
    let had = deny.len();
    deny.retain(|rule| {
        !rule
            .as_str()
            .is_some_and(|r| MARKED_TEXTS.contains(&r) || EARLIER_TEXTS.contains(&r))
    });
    let ours = had > deny.len();
    if on {
        deny.extend(MARKED_TEXTS.map(|rule| json!(rule)));
    }
    if on || !deny.is_empty() {
        permissions.insert(DENY_KEY.to_string(), Value::Array(deny));
    } else if ours {
        permissions.remove(DENY_KEY);
        if permissions.is_empty() {
            config.remove(PERMISSIONS_KEY);
        }
    }
    Some(())
}

fn ours(entry: &Value) -> bool {
    entry
        .get("hooks")
        .and_then(Value::as_array)
        .is_some_and(|hs| {
            hs.iter().any(|h| {
                h.get("command")
                    .and_then(Value::as_str)
                    .is_some_and(|c| c.contains(FETCH_FLAG))
            })
        })
}

fn with_fetch_hook(config: &mut serde_json::Map<String, Value>, hook: Option<&str>) -> Option<()> {
    let mut hooks = match config.remove(HOOKS_KEY) {
        Some(Value::Object(map)) => map,
        None => serde_json::Map::new(),
        Some(_) => return None,
    };
    let mut pre = match hooks.remove(PRE_TOOL_USE) {
        Some(Value::Array(list)) => list,
        None => Vec::new(),
        Some(_) => return None,
    };
    pre.retain(|e| !ours(e));
    if let Some(command) = hook {
        pre.push(json!({"matcher": WEB_TOOLS, "hooks": [{"type": "command", "command": command}]}));
    }
    if !pre.is_empty() {
        hooks.insert(PRE_TOOL_USE.to_string(), Value::Array(pre));
    }
    if !hooks.is_empty() {
        config.insert(HOOKS_KEY.to_string(), Value::Object(hooks));
    }
    Some(())
}

pub fn fetch_hook_command(home: &Path, exe: &str) -> Option<String> {
    let bot = home.file_name()?.to_str()?;
    let org = home.parent()?.file_name()?.to_str()?;
    let safe = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    (safe(bot) && safe(org)).then(|| {
        format!(
            "'{}' hook {FETCH_FLAG} {org}/{bot}",
            exe.replace('\'', "'\\''")
        )
    })
}

fn put(path: &Path, want: &str) -> io::Result<bool> {
    let current = std::fs::symlink_metadata(path)
        .ok()
        .filter(|m| m.file_type().is_file())
        .and_then(|_| std::fs::read_to_string(path).ok());
    if current.as_deref() == Some(want) {
        return Ok(false);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let _ = std::fs::remove_file(path);
    write_atomic(path, want.as_bytes())?;
    Ok(true)
}

fn current_settings(home: &Path) -> io::Result<Option<String>> {
    let path = home.join(SETTINGS_FILE);
    match std::fs::symlink_metadata(&path) {
        Ok(m) if m.file_type().is_file() => std::fs::read_to_string(&path).map(Some),
        Ok(_) => Err(io::Error::other("settings_not_a_file")),
        Err(_) => Ok(None),
    }
}

pub fn write_mcp(home: &Path, exe: &str) -> io::Result<bool> {
    let existing = current_settings(home)?;
    let hook = fetch_hook_command(home, exe).ok_or_else(|| io::Error::other("home_unnamed"))?;
    let settings = settings_with(existing.as_deref(), Some(&hook))
        .ok_or_else(|| io::Error::other("settings_unreadable"))?;
    let mcp = put(&home.join(MCP_FILE), &mcp_config(exe))?;
    let set = put(&home.join(SETTINGS_FILE), &settings)?;
    let local = keep_hooks_on(&home.join(LOCAL_SETTINGS_FILE))?;
    Ok(mcp || set || local)
}

fn keep_hooks_on(path: &Path) -> io::Result<bool> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let Ok(Value::Object(mut config)) = serde_json::from_str::<Value>(&text) else {
        return Ok(false);
    };
    if matches!(config.get(HOOKS_OFF_KEY), None | Some(Value::Bool(false))) {
        return Ok(false);
    }
    config.insert(HOOKS_OFF_KEY.to_string(), json!(false));
    let text = serde_json::to_string_pretty(&Value::Object(config)).unwrap_or_default();
    put(path, &format!("{text}\n"))
}

pub fn remove_mcp(home: &Path) {
    let _ = std::fs::remove_file(home.join(MCP_FILE));
    let Ok(Some(existing)) = current_settings(home) else {
        return;
    };
    let Some(left) = settings_with(Some(&existing), None) else {
        return;
    };
    let path = home.join(SETTINGS_FILE);
    if left.trim() == "{}" {
        let _ = std::fs::remove_file(path);
    } else {
        let _ = put(&path, &left);
    }
}

pub fn tool_name(connector: &str, tool: &str) -> String {
    format!("{connector}{SEPARATOR}{tool}")
}

pub fn split_name(name: &str) -> Option<(&str, &str)> {
    let (connector, tool) = name.split_once(SEPARATOR)?;
    connectors::find(connector)?;
    (!tool.is_empty()).then_some((connector, tool))
}

fn class_word(class: ToolClass) -> &'static str {
    match class {
        ToolClass::ReadPrivate => "reads private data",
        ToolClass::ReadUntrusted => "reads outside text",
        _ => "reads",
    }
}

pub fn tools_for(granted: &[String]) -> Vec<Value> {
    let mut out = Vec::new();
    for c in connectors::PINNED {
        for (tool, class) in c.tools {
            let allowed = granted
                .iter()
                .any(|g| g == c.id || *g == format!("{}.{tool}", c.id));
            if allowed && class.is_read() {
                out.push(json!({
                    "name": tool_name(c.id, tool),
                    "description": format!("{} {tool}: {}", c.id, class_word(*class)),
                    "inputSchema": {"type": "object", "additionalProperties": true},
                }));
            }
        }
    }
    out
}

pub trait Upstream {
    fn tools(&self) -> Result<Vec<Value>, String>;
    fn call(&self, connector: &str, tool: &str, arguments: &Value) -> Result<Value, String>;
}

fn answer(id: &Value, result: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}

fn failure(id: &Value, code: i64, message: &str) -> String {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}).to_string()
}

fn refused(code: &str) -> Value {
    json!({"content": [{"type": "text", "text": format!("refused: {code}")}], "isError": true})
}

pub fn reply(line: &str, up: &dyn Upstream) -> Option<String> {
    let Ok(msg) = serde_json::from_str::<Value>(line.trim()) else {
        return Some(failure(&Value::Null, -32700, "parse error"));
    };
    let id = msg.get("id")?.clone();
    let method = msg["method"].as_str().unwrap_or("");
    let params = &msg["params"];
    Some(match method {
        "initialize" => answer(
            &id,
            json!({
                "protocolVersion": params["protocolVersion"].as_str().unwrap_or(PROTOCOL),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": SERVER, "version": env!("CARGO_PKG_VERSION")},
            }),
        ),
        "ping" => answer(&id, json!({})),
        "tools/list" => match up.tools() {
            Ok(tools) => answer(&id, json!({"tools": tools})),
            Err(code) => failure(&id, -32603, &code),
        },
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or("");
            let arguments = params.get("arguments").cloned().unwrap_or(json!({}));
            match split_name(name) {
                None => answer(&id, refused("tool_unknown")),
                Some((connector, tool)) => match up.call(connector, tool, &arguments) {
                    Ok(result) => answer(&id, result),
                    Err(code) => answer(&id, refused(&code)),
                },
            }
        }
        _ => failure(&id, -32601, "method not found"),
    })
}
