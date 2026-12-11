use super::connectors::{self, ToolClass};
use super::home::write_atomic;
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

pub fn mcp_config(exe: &str) -> String {
    let config = json!({"mcpServers": {SERVER: {"command": exe, "args": COMMAND}}});
    format!(
        "{}\n",
        serde_json::to_string_pretty(&config).unwrap_or_default()
    )
}

pub fn settings() -> String {
    let config = json!({"enabledMcpjsonServers": [SERVER]});
    format!(
        "{}\n",
        serde_json::to_string_pretty(&config).unwrap_or_default()
    )
}

pub fn write_mcp(home: &Path, exe: &str) -> io::Result<bool> {
    let mut wrote = false;
    for (name, want) in [(MCP_FILE, mcp_config(exe)), (SETTINGS_FILE, settings())] {
        let path = home.join(name);
        let same = std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file())
            && std::fs::read_to_string(&path).is_ok_and(|t| t == want);
        if !same {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let _ = std::fs::remove_file(&path);
            write_atomic(&path, want.as_bytes())?;
            wrote = true;
        }
    }
    Ok(wrote)
}

pub fn remove_mcp(home: &Path) {
    for name in [MCP_FILE, SETTINGS_FILE] {
        let _ = std::fs::remove_file(home.join(name));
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
