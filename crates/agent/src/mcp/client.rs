use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const OFFERED: &str = "2025-06-18";
const ACCEPTED: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];
const MAX_PAGES: usize = 50;
const MAX_TOOLS: usize = 2000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpError {
    Timeout,
    Cancelled,
    Closed(String),
    Exited(i32),
    Expired,
    Rpc { code: i64, message: String },
    Protocol(String),
}

impl std::fmt::Display for McpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            McpError::Timeout => f.write_str("the server didn't answer in time"),
            McpError::Cancelled => f.write_str("cancelled"),
            McpError::Closed(detail) if detail.is_empty() => f.write_str("the server stopped"),
            McpError::Closed(detail) => write!(f, "the server stopped: {detail}"),
            McpError::Exited(_) => f.write_str("the server stopped"),
            McpError::Expired => f.write_str("the server's session ended"),
            McpError::Rpc { code, message } => write!(f, "the server answered {code}: {message}"),
            McpError::Protocol(detail) => {
                write!(f, "the server sent something unexpected: {detail}")
            }
        }
    }
}

impl McpError {
    pub(super) fn refused(&self) -> bool {
        matches!(self, McpError::Closed(detail)
            if detail.starts_with("HTTP 401") || detail.starts_with("HTTP 403"))
    }

    pub(super) fn cause(&self) -> Option<String> {
        match self {
            McpError::Timeout => Some("no answer in time".into()),
            McpError::Exited(code) => Some(format!("exit {code}")),
            McpError::Closed(detail) => {
                let status: String = detail
                    .strip_prefix("HTTP ")?
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .take(3)
                    .collect();
                (!status.is_empty()).then(|| format!("HTTP {status}"))
            }
            _ => None,
        }
    }
}

pub type Handler<'a> = &'a mut dyn FnMut(&Value) -> Option<Value>;

pub trait Wire: Send {
    fn request(
        &mut self,
        id: u64,
        body: &Value,
        limit: Instant,
        cancel: &Arc<AtomicBool>,
        on: Handler,
    ) -> Result<Value, McpError>;

    fn notify(
        &mut self,
        body: &Value,
        limit: Instant,
        cancel: &Arc<AtomicBool>,
    ) -> Result<(), McpError>;

    fn poll(&mut self, on: Handler);

    fn negotiated(&mut self, _version: &str) {}

    fn dead(&mut self) -> bool {
        false
    }

    fn close(&mut self);
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    pub schema: Value,
    pub read_only: bool,
}

impl ToolDef {
    pub fn from_server(value: &Value) -> Option<ToolDef> {
        let name = value.get("name")?.as_str()?.to_string();
        if name.is_empty() {
            return None;
        }
        let description = value
            .get("description")
            .and_then(Value::as_str)
            .or_else(|| value.get("title").and_then(Value::as_str))
            .unwrap_or("")
            .to_string();
        let hint = |name: &str| {
            value
                .pointer(&format!("/annotations/{name}"))
                .and_then(Value::as_bool)
        };
        let read_only = hint("readOnlyHint") == Some(true) && hint("destructiveHint") != Some(true);
        Some(ToolDef {
            name,
            description,
            schema: value.get("inputSchema").cloned().unwrap_or(Value::Null),
            read_only,
        })
    }

    pub fn from_cache(value: &Value) -> Option<ToolDef> {
        Some(ToolDef {
            name: value.get("name")?.as_str()?.to_string(),
            description: value.get("description")?.as_str()?.to_string(),
            schema: value.get("schema")?.clone(),
            read_only: value.get("readOnly")?.as_bool()?,
        })
    }

    pub fn to_cache(&self) -> Value {
        json!({"name": self.name, "description": self.description,
            "schema": self.schema, "readOnly": self.read_only})
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CallResult {
    pub content: Vec<Value>,
    pub structured: Option<Value>,
    pub is_error: bool,
}

pub struct Client {
    wire: Box<dyn Wire>,
    next: u64,
    roots: Vec<PathBuf>,
    stale: bool,
    pub protocol: String,
}

fn file_uri(path: &std::path::Path) -> String {
    let mut out = String::from("file://");
    for byte in path.to_string_lossy().bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn answer(roots: &[PathBuf], stale: &mut bool, message: &Value) -> Option<Value> {
    let method = message.get("method")?.as_str()?;
    let Some(id) = message.get("id").filter(|id| !id.is_null()) else {
        if method == "notifications/tools/list_changed" {
            *stale = true;
        }
        return None;
    };
    let reply = |body: Value| Some(json!({"jsonrpc": "2.0", "id": id, "result": body}));
    match method {
        "ping" => reply(json!({})),
        "roots/list" => reply(json!({"roots": roots.iter().map(|r| json!({
            "uri": file_uri(r),
            "name": r.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        })).collect::<Vec<_>>()})),
        _ => Some(json!({"jsonrpc": "2.0", "id": id,
            "error": {"code": -32601, "message": "Method not found"}})),
    }
}

impl Client {
    pub fn connect(
        wire: Box<dyn Wire>,
        roots: Vec<PathBuf>,
        limit: Duration,
        cancel: &Arc<AtomicBool>,
    ) -> Result<Client, McpError> {
        let mut client = Client {
            wire,
            next: 0,
            roots,
            stale: false,
            protocol: String::new(),
        };
        let params = json!({
            "protocolVersion": OFFERED,
            "capabilities": {"roots": {"listChanged": false}},
            "clientInfo": {"name": "notchling-agent", "version": env!("CARGO_PKG_VERSION")},
        });
        let started = Instant::now() + limit;
        let result = client.call_method("initialize", params, started, cancel)?;
        let version = result
            .get("protocolVersion")
            .and_then(Value::as_str)
            .ok_or_else(|| McpError::Protocol("no protocol version".into()))?;
        if !ACCEPTED.contains(&version) {
            return Err(McpError::Protocol(format!(
                "it speaks protocol {version}, which this client doesn't"
            )));
        }
        client.protocol = version.to_string();
        client.wire.negotiated(version);
        client.wire.notify(
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            started,
            cancel,
        )?;
        Ok(client)
    }

    fn call_method(
        &mut self,
        method: &str,
        params: Value,
        limit: Instant,
        cancel: &Arc<AtomicBool>,
    ) -> Result<Value, McpError> {
        self.next += 1;
        let id = self.next;
        let body = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let Client {
            wire, roots, stale, ..
        } = self;
        let outcome = wire.request(id, &body, limit, cancel, &mut |m| answer(roots, stale, m));
        let message = match outcome {
            Ok(message) => message,
            Err(error) => {
                if matches!(error, McpError::Timeout | McpError::Cancelled) {
                    let _ = self.wire.notify(
                        &json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
                            "params": {"requestId": id, "reason": error.to_string()}}),
                        Instant::now() + Duration::from_secs(2),
                        &Arc::new(AtomicBool::new(false)),
                    );
                }
                return Err(error);
            }
        };
        if let Some(error) = message.get("error") {
            return Err(McpError::Rpc {
                code: error.get("code").and_then(Value::as_i64).unwrap_or(0),
                message: error
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            });
        }
        Ok(message.get("result").cloned().unwrap_or(Value::Null))
    }

    pub fn ping(&mut self, limit: Duration, cancel: &Arc<AtomicBool>) -> Result<(), McpError> {
        self.call_method("ping", json!({}), Instant::now() + limit, cancel)
            .map(|_| ())
    }

    pub fn list_tools(
        &mut self,
        limit: Duration,
        cancel: &Arc<AtomicBool>,
    ) -> Result<Vec<ToolDef>, McpError> {
        let end = Instant::now() + limit;
        self.stale = false;
        let mut tools: Vec<ToolDef> = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let result = self.call_method("tools/list", params, end, cancel)?;
            let page = result
                .get("tools")
                .and_then(Value::as_array)
                .ok_or_else(|| McpError::Protocol("no tool list".into()))?;
            for def in page.iter().filter_map(ToolDef::from_server) {
                if !tools.iter().any(|t| t.name == def.name) {
                    tools.push(def);
                }
            }
            if tools.len() > MAX_TOOLS {
                tools.truncate(MAX_TOOLS);
                break;
            }
            cursor = result
                .get("nextCursor")
                .and_then(Value::as_str)
                .filter(|c| !c.is_empty())
                .map(str::to_string);
            if cursor.is_none() {
                break;
            }
        }
        Ok(tools)
    }

    pub fn call(
        &mut self,
        name: &str,
        arguments: Value,
        limit: Duration,
        cancel: &Arc<AtomicBool>,
    ) -> Result<CallResult, McpError> {
        let result = self.call_method(
            "tools/call",
            json!({"name": name, "arguments": arguments}),
            Instant::now() + limit,
            cancel,
        )?;
        Ok(CallResult {
            content: result
                .get("content")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
            structured: result.get("structuredContent").cloned(),
            is_error: result
                .get("isError")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }

    pub fn poll(&mut self) {
        let Client {
            wire, roots, stale, ..
        } = self;
        wire.poll(&mut |m| answer(roots, stale, m));
    }

    pub fn dead(&mut self) -> bool {
        self.wire.dead()
    }

    pub fn take_stale(&mut self) -> bool {
        std::mem::take(&mut self.stale)
    }

    pub fn close(&mut self) {
        self.wire.close();
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.wire.close();
    }
}

pub fn cancelled(cancel: &Arc<AtomicBool>) -> bool {
    cancel.load(Ordering::SeqCst)
}
