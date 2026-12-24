use super::client::{Handler, McpError, Wire};
use crate::secrets::Masker;
use notchling_engine::providers::http_stream::{HttpStream, StreamRequest, StreamResponse};
use notchling_engine::providers::sse::SseReader;
use notchling_engine::providers::Trust;
use serde_json::Value;
use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAX_BODY: u64 = 16 * 1024 * 1024;
const MAX_REFUSAL: u64 = 16 * 1024;
const CONNECT: Duration = Duration::from_secs(15);

pub(crate) struct Bounded {
    inner: Box<dyn Read + Send>,
    limit: Instant,
    cancel: Arc<AtomicBool>,
}

impl Read for Bounded {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.cancel.load(Ordering::SeqCst) {
            return Err(io::Error::other("cancelled"));
        }
        if Instant::now() >= self.limit {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the call ran out of time",
            ));
        }
        self.inner.read(buf)
    }
}

pub(crate) fn bounded(
    body: Box<dyn Read + Send>,
    limit: Instant,
    cancel: &Arc<AtomicBool>,
) -> Bounded {
    Bounded {
        inner: body,
        limit,
        cancel: Arc::clone(cancel),
    }
}

pub struct HttpWire {
    stream: Arc<dyn HttpStream>,
    url: String,
    headers: Vec<(String, String)>,
    allow_plain: bool,
    hide: Masker,
    session: Option<String>,
    protocol: Option<String>,
}

impl HttpWire {
    pub fn new(
        stream: Arc<dyn HttpStream>,
        url: &str,
        headers: Vec<(String, String)>,
        allow_plain: bool,
    ) -> HttpWire {
        HttpWire {
            stream,
            url: url.to_string(),
            headers,
            allow_plain,
            hide: Masker::none(),
            session: None,
            protocol: None,
        }
    }

    pub(super) fn hiding(mut self, hide: Masker) -> HttpWire {
        self.hide = hide;
        self
    }

    fn open(
        &mut self,
        body: &Value,
        limit: Instant,
        cancel: &Arc<AtomicBool>,
    ) -> Result<StreamResponse, McpError> {
        let left = limit.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(McpError::Timeout);
        }
        let mut headers = vec![
            ("Content-Type".to_string(), "application/json".to_string()),
            (
                "Accept".to_string(),
                "application/json, text/event-stream".to_string(),
            ),
            ("Accept-Encoding".to_string(), "identity".to_string()),
            ("User-Agent".to_string(), "notchling-agent".to_string()),
        ];
        if let Some(session) = &self.session {
            headers.push(("Mcp-Session-Id".into(), session.clone()));
        }
        if let Some(version) = &self.protocol {
            headers.push(("MCP-Protocol-Version".into(), version.clone()));
        }
        headers.extend(self.headers.iter().cloned());
        let request = StreamRequest {
            method: "POST",
            url: self.url.clone(),
            headers,
            body: Some(body.to_string().into_bytes()),
            connect_timeout: left.min(CONNECT),
            idle_timeout: left,
            allow_plain: self.allow_plain,
            trust: Trust::System,
        };
        let response = self
            .stream
            .open_by(&request, Arc::clone(cancel), limit)
            .map_err(|e| {
                if cancel.load(Ordering::SeqCst) {
                    McpError::Cancelled
                } else if e.contains("timed out") {
                    McpError::Timeout
                } else {
                    McpError::Closed(e)
                }
            })?;
        if let Some(id) = response.header("Mcp-Session-Id") {
            self.session = Some(id.to_string());
        }
        match response.status {
            200..=299 => Ok(response),
            404 if self.session.is_some() => Err(McpError::Expired),
            status => {
                let mut text = String::new();
                let _ = bounded(response.body, limit, cancel)
                    .take(MAX_REFUSAL)
                    .read_to_string(&mut text);
                let text = self.hide.mask(&text);
                Err(McpError::Closed(format!(
                    "HTTP {status} {}",
                    text.trim().chars().take(300).collect::<String>()
                )))
            }
        }
    }

    fn reply_to(&mut self, message: &Value, on: Handler, limit: Instant, cancel: &Arc<AtomicBool>) {
        if let Some(reply) = on(message) {
            if let Ok(response) = self.open(&reply, limit, cancel) {
                let mut sink = Vec::new();
                let _ = bounded(response.body, limit, cancel)
                    .take(4096)
                    .read_to_end(&mut sink);
            }
        }
    }
}

fn is_reply(message: &Value, id: u64) -> bool {
    message.get("method").is_none() && message.get("id").and_then(Value::as_u64) == Some(id)
}

fn is_sse(response: &StreamResponse) -> bool {
    response
        .header("Content-Type")
        .is_some_and(|t| t.to_ascii_lowercase().contains("text/event-stream"))
}

impl Wire for HttpWire {
    fn request(
        &mut self,
        id: u64,
        body: &Value,
        limit: Instant,
        cancel: &Arc<AtomicBool>,
        on: Handler,
    ) -> Result<Value, McpError> {
        let response = self.open(body, limit, cancel)?;
        if !is_sse(&response) {
            let mut bytes = Vec::new();
            bounded(response.body, limit, cancel)
                .take(MAX_BODY)
                .read_to_end(&mut bytes)
                .map_err(|e| {
                    if cancel.load(Ordering::SeqCst) {
                        McpError::Cancelled
                    } else if e.kind() == io::ErrorKind::TimedOut {
                        McpError::Timeout
                    } else {
                        McpError::Closed(e.to_string())
                    }
                })?;
            let value: Value = serde_json::from_slice(&bytes)
                .map_err(|e| McpError::Protocol(format!("the answer wasn't JSON: {e}")))?;
            let mut found = None;
            let list = match value {
                Value::Array(list) => list,
                other => vec![other],
            };
            for message in list {
                if is_reply(&message, id) {
                    found = Some(message);
                } else if message.get("method").is_some() {
                    self.reply_to(&message, on, limit, cancel);
                }
            }
            return found.ok_or_else(|| McpError::Protocol("no answer to the request".into()));
        }
        let mut events = SseReader::new(bounded(response.body, limit, cancel));
        let mut found = None;
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(McpError::Cancelled);
            }
            if Instant::now() >= limit {
                return Err(McpError::Timeout);
            }
            match events.next_event() {
                Ok(Some(event)) => {
                    if event.event.as_deref().is_some_and(|e| e != "message") {
                        continue;
                    }
                    let Ok(message) = serde_json::from_str::<Value>(&event.data) else {
                        continue;
                    };
                    if is_reply(&message, id) {
                        found = Some(message);
                        break;
                    }
                    if message.get("method").is_some() {
                        self.reply_to(&message, on, limit, cancel);
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    if cancel.load(Ordering::SeqCst) {
                        return Err(McpError::Cancelled);
                    }
                    if e.kind() == std::io::ErrorKind::TimedOut
                        || e.kind() == std::io::ErrorKind::WouldBlock
                    {
                        return Err(McpError::Timeout);
                    }
                    return Err(McpError::Closed(e.to_string()));
                }
            }
        }
        drop(events);
        found.ok_or_else(|| McpError::Closed("the stream ended without an answer".into()))
    }

    fn notify(
        &mut self,
        body: &Value,
        limit: Instant,
        cancel: &Arc<AtomicBool>,
    ) -> Result<(), McpError> {
        let response = self.open(body, limit, cancel)?;
        let mut sink = Vec::new();
        let _ = bounded(response.body, limit, cancel)
            .take(4096)
            .read_to_end(&mut sink);
        Ok(())
    }

    fn poll(&mut self, _on: Handler) {}

    fn negotiated(&mut self, version: &str) {
        self.protocol = Some(version.to_string());
    }

    fn close(&mut self) {
        self.session = None;
    }
}
