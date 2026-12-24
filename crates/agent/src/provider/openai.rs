use super::busy::gone_for_good;
use super::openai_content::{messages_json, user_content};
use super::textform::{calls_from, Piece, Splitter};
use super::too_long::too_long;
use super::CUT;
use super::{BusyWaits, Waited};

const ASSEMBLY_MAX: usize = 8 * 1024 * 1024;
use super::{
    ChatRequest, Completion, Delta, Message, ModelEntry, OllamaContext, Provider, ProviderError,
    Role, Served, ToolCall, Usage,
};
use crate::endpoint::Endpoint;
use crate::secrets::Masker;
use notchling_engine::providers::http::Trust;
use notchling_engine::providers::http_stream::{
    is_cancelled, is_cut, is_unreachable, HttpStream, StreamRequest, StreamResponse,
};
use notchling_engine::providers::sse::SseReader;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

const ERROR_BODY: u64 = 64 * 1024;
const MAX_RETRY_AFTER: u64 = 30;

pub struct OpenAi {
    endpoint: Endpoint,
    http: Arc<dyn HttpStream>,
    masker: Masker,
    retry: Vec<Duration>,
    busy: BusyWaits,
    idle: Duration,
}

impl OpenAi {
    pub fn new(endpoint: Endpoint, http: Arc<dyn HttpStream>) -> OpenAi {
        let masker = Masker::of(&endpoint.secrets());
        let http = endpoint.via.as_ref().map_or(http, |via| via.0.clone());
        OpenAi {
            endpoint,
            http,
            masker,
            retry: vec![
                Duration::from_secs(1),
                Duration::from_secs(2),
                Duration::from_secs(4),
            ],
            busy: BusyWaits::default(),
            idle: Duration::from_secs(120),
        }
    }

    pub fn with_retry(mut self, delays: Vec<Duration>) -> OpenAi {
        self.retry = delays;
        self
    }

    pub fn with_busy(mut self, waits: BusyWaits) -> OpenAi {
        self.busy = waits;
        self
    }

    pub fn with_idle(mut self, idle: Duration) -> OpenAi {
        self.idle = idle;
        self
    }

    fn can_be_cut(&self) -> bool {
        self.endpoint.via.is_some() || !self.endpoint.is_loopback()
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    pub(crate) fn failed_exit(&self) -> i32 {
        self.http.refused_exit().unwrap_or(crate::cli::FAILED)
    }

    fn open(
        &self,
        method: &'static str,
        path: &str,
        body: Option<Vec<u8>>,
        cancel: &Arc<AtomicBool>,
        patient: Option<(&mut dyn FnMut(Delta), &mut Waited)>,
    ) -> Result<StreamResponse, ProviderError> {
        let url = self.endpoint.url_for(path);
        let mut headers = self
            .endpoint
            .auth_for(&url)
            .map_err(ProviderError::Network)?;
        headers.push((
            "Accept".into(),
            if body.is_some() {
                "text/event-stream"
            } else {
                "application/json"
            }
            .into(),
        ));
        if body.is_some() {
            headers.push(("Content-Type".into(), "application/json".into()));
        }
        let request = StreamRequest {
            method,
            url,
            headers,
            body,
            connect_timeout: Duration::from_secs(20),
            idle_timeout: self.idle,
            allow_plain: !self.endpoint.is_https(),
            trust: Trust::System,
        };
        let mut own = Waited::default();
        let (waits, most, mut tell, waited) = match patient {
            Some((tell, waited)) => (self.busy.clone(), usize::MAX, Some(tell), waited),
            None => {
                let waits = BusyWaits::short(&self.retry);
                (waits, self.retry.len(), None, &mut own)
            }
        };
        let (mut attempt, mut tries) = (0, 0);
        loop {
            let mut response = match self.http.open(&request, cancel.clone()) {
                Ok(r) => r,
                Err(m) if m == "cancelled" => return Err(ProviderError::Cancelled),
                Err(m) if is_unreachable(&m) && !self.endpoint.is_loopback() => {
                    return Err(ProviderError::Unreachable(self.masker.mask(&m)))
                }
                Err(m) if is_cut(&m) && self.can_be_cut() => {
                    return Err(ProviderError::Cut(self.masker.mask(&m)))
                }
                Err(m) => return Err(ProviderError::Network(self.masker.mask(&m))),
            };
            let retry_after = response.header("retry-after");
            let told_when = retry_after.is_some();
            let asked = retry_after.and_then(|v| v.trim().parse::<u64>().ok());
            let wait = match response.status {
                429 => {
                    let mut said_why = Vec::new();
                    let _ = response
                        .body
                        .by_ref()
                        .take(ERROR_BODY)
                        .read_to_end(&mut said_why);
                    let again = tries < most
                        && !gone_for_good(&String::from_utf8_lossy(&said_why), told_when);
                    let asked = asked.map(Duration::from_secs);
                    let next = again.then(|| waits.next(*waited, asked)).flatten();
                    let Some(wait) = next else {
                        response.body = Box::new(Cursor::new(said_why));
                        return Ok(response);
                    };
                    tries += 1;
                    let say = !waited.said && waited.total.saturating_add(wait) > waits.say_after;
                    waited.tabled += usize::from(asked.is_none());
                    waited.total = waited.total.saturating_add(wait);
                    if let Some(tell) = tell.as_mut() {
                        waited.said |= say;
                        tell(Delta::Busy {
                            wait,
                            say,
                            so_far: *waited,
                        });
                    }
                    wait
                }
                500.. if attempt < self.retry.len() => {
                    attempt += 1;
                    asked
                        .map(|s| Duration::from_secs(s.min(MAX_RETRY_AFTER)))
                        .unwrap_or(self.retry[attempt - 1])
                }
                _ => return Ok(response),
            };
            drop(response);
            sleep(wait, cancel)?;
        }
    }

    fn failure(&self, mut response: StreamResponse) -> ProviderError {
        let mut text = String::new();
        let _ = response
            .body
            .by_ref()
            .take(ERROR_BODY)
            .read_to_string(&mut text);
        let message = self.masker.mask(&error_message(&text));
        let code = response.status;
        if let Some(limit) = too_long(code, &text) {
            let message = format!("The endpoint answered {code}: {message}");
            return ProviderError::TooLong { limit, message };
        }
        if matches!(code, 400 | 422) {
            let lower = message.to_lowercase();
            if lower.contains("tool") || lower.contains("function") {
                return ProviderError::Tools(message);
            }
        }
        let message = match code {
            401 | 403 => format!("The endpoint refused the key ({code}): {message}"),
            404 => format!("The endpoint doesn't know this address or model (404): {message}"),
            429 => format!("The endpoint is busy (429): {message}"),
            _ => format!("The endpoint answered {code}: {message}"),
        };
        ProviderError::Status { code, message }
    }
}

fn sleep(wait: Duration, cancel: &AtomicBool) -> Result<(), ProviderError> {
    let end = std::time::Instant::now() + wait;
    while std::time::Instant::now() < end {
        if cancel.load(Ordering::SeqCst) {
            return Err(ProviderError::Cancelled);
        }
        std::thread::sleep(Duration::from_millis(20).min(wait));
    }
    Ok(())
}

pub fn error_message(body: &str) -> String {
    let short = |s: &str| s.trim().chars().take(300).collect::<String>();
    let Ok(v) = serde_json::from_str::<Value>(body) else {
        return short(body);
    };
    let found = v
        .pointer("/error/message")
        .or_else(|| v.get("error").filter(|e| e.is_string()))
        .or_else(|| v.get("message"))
        .or_else(|| v.get("detail"))
        .and_then(Value::as_str);
    short(found.unwrap_or(body))
}

pub fn build_body(request: &ChatRequest) -> Value {
    let messages = messages_json(&request.messages, message_json);
    let mut body = json!({
        "model": request.model,
        "messages": messages,
        "stream": true,
        "stream_options": {"include_usage": true},
    });
    if !request.tools.is_empty() {
        let tools: Vec<Value> = request
            .tools
            .iter()
            .map(|t| {
                json!({"type": "function", "function": {
                    "name": t.name, "description": t.description, "parameters": t.parameters}})
            })
            .collect();
        body["tools"] = Value::Array(tools);
    }
    if let Some(n) = request.max_tokens {
        body["max_tokens"] = json!(n);
    }
    if let Some(t) = request.temperature {
        body["temperature"] = json!(t);
    }
    crate::model_options::apply(&request.model, request.effort, &mut body);
    body
}

pub(crate) fn message_json(m: &Message) -> Value {
    match m.role {
        Role::Tool => json!({
            "role": "tool",
            "tool_call_id": m.tool_call_id,
            "content": m.content,
        }),
        Role::Assistant => {
            let mut v = json!({"role": "assistant", "content": m.content});
            if !m.tool_calls.is_empty() {
                if m.content.is_empty() {
                    v["content"] = Value::Null;
                }
                v["tool_calls"] = m
                    .tool_calls
                    .iter()
                    .map(|c| {
                        json!({"id": c.id, "type": "function",
                            "function": {"name": c.name, "arguments": c.sent_arguments()}})
                    })
                    .collect();
            }
            v
        }
        Role::System => json!({"role": "system", "content": m.content}),
        Role::User => json!({"role": "user", "content": user_content(m)}),
    }
}

#[derive(Default)]
struct Partial {
    id: String,
    name: String,
    args: String,
}

struct Assembly {
    parse_text: bool,
    splitter: Splitter,
    text: String,
    reasoning: String,
    calls: BTreeMap<u64, Partial>,
    usage: Option<Usage>,
    finish: String,
    marks_end: bool,
    tool_events: usize,
}

impl Assembly {
    fn new(parse_text: bool) -> Assembly {
        Assembly {
            parse_text,
            splitter: Splitter::new(),
            text: String::new(),
            reasoning: String::new(),
            calls: BTreeMap::new(),
            usage: None,
            finish: String::new(),
            marks_end: false,
            tool_events: 0,
        }
    }

    fn pieces(&mut self, pieces: Vec<Piece>, on_delta: &mut dyn FnMut(Delta)) {
        for piece in pieces {
            match piece {
                Piece::Text(t) => {
                    self.text.push_str(&t);
                    on_delta(Delta::Text(t));
                }
                Piece::Reasoning(t) => {
                    self.reasoning.push_str(&t);
                    on_delta(Delta::Reasoning(t));
                }
            }
        }
    }

    fn take(&mut self, chunk: &Value, on_delta: &mut dyn FnMut(Delta)) -> Result<(), String> {
        if let Some(err) = chunk.get("error").filter(|e| !e.is_null()) {
            let text = serde_json::to_string(err).unwrap_or_default();
            return Err(error_message(&json!({"error": err}).to_string()).if_empty(text));
        }
        if let Some(usage) = chunk.get("usage").filter(|u| u.is_object()) {
            self.usage = Some(read_usage(usage));
        }
        let Some(choice) = chunk.pointer("/choices/0") else {
            return Ok(());
        };
        if let Some(reason) = choice.get("finish_reason") {
            self.marks_end = true;
            if let Some(reason) = reason.as_str() {
                self.finish = reason.to_string();
            }
        }
        let Some(delta) = choice.get("delta") else {
            return Ok(());
        };
        if let Some(t) = delta.get("content").and_then(Value::as_str) {
            if !t.is_empty() {
                let mut pieces = Vec::new();
                self.splitter.push(t, &mut pieces);
                self.pieces(pieces, on_delta);
            }
        }
        for key in ["reasoning_content", "reasoning"] {
            if let Some(t) = delta.get(key).and_then(Value::as_str) {
                if !t.is_empty() {
                    self.reasoning.push_str(t);
                    on_delta(Delta::Reasoning(t.to_string()));
                }
                break;
            }
        }
        if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
            self.tool_events += 1;
            for (position, call) in calls.iter().enumerate() {
                let id = call.get("id").and_then(Value::as_str).unwrap_or("");
                let next = self.calls.keys().next_back().map_or(0, |k| k + 1);
                let index = match call.get("index").and_then(Value::as_u64) {
                    Some(i) => i,
                    None if !id.is_empty() => self
                        .calls
                        .iter()
                        .find(|(_, c)| c.id == id)
                        .map_or(next, |(k, _)| *k),
                    None if position > 0 => position as u64,
                    None => self.calls.keys().next_back().copied().unwrap_or(0),
                };
                let slot = self.calls.entry(index).or_default();
                if let Some(id) = call.get("id").and_then(Value::as_str) {
                    if slot.id.is_empty() {
                        slot.id = id.to_string();
                    }
                }
                if let Some(f) = call.get("function") {
                    if let Some(name) = f.get("name").and_then(Value::as_str) {
                        if slot.name.is_empty() {
                            slot.name = name.to_string();
                        }
                    }
                    match f.get("arguments") {
                        Some(Value::String(s)) => slot.args.push_str(s),
                        Some(Value::Object(o)) => {
                            slot.args = Value::Object(o.clone()).to_string();
                        }
                        _ => {}
                    }
                }
            }
        }
        let args_cap = self.calls.values().any(|c| c.args.len() > ASSEMBLY_MAX);
        if self.text.len() + self.reasoning.len() > ASSEMBLY_MAX || args_cap {
            return Err("The answer is too large.".to_string());
        }
        Ok(())
    }

    fn finish(mut self, on_delta: &mut dyn FnMut(Delta)) -> Completion {
        let mut pieces = Vec::new();
        let segments = self.splitter.finish(&mut pieces);
        self.pieces(pieces, on_delta);
        let mut tool_calls: Vec<ToolCall> = self
            .calls
            .into_iter()
            .filter(|(_, c)| !c.name.is_empty())
            .map(|(i, c)| ToolCall {
                id: if c.id.is_empty() {
                    format!("call_{i}")
                } else {
                    c.id
                },
                name: c.name,
                raw_arguments: c.args,
            })
            .collect();
        let mut text_calls = false;
        if !segments.is_empty() {
            if self.parse_text && tool_calls.is_empty() {
                let (parsed, rejected) = calls_from(&segments, 0);
                text_calls = !parsed.is_empty();
                tool_calls = parsed;
                for r in rejected {
                    self.text.push_str(&r);
                }
            } else {
                for s in &segments {
                    self.text.push_str(s);
                }
            }
        }
        Completion {
            text_calls,
            text: self.text,
            reasoning: self.reasoning,
            tool_calls,
            usage: self.usage,
            finish: self.finish,
            marks_end: self.marks_end,
            tool_delta_events: self.tool_events,
        }
    }
}

trait IfEmpty {
    fn if_empty(self, other: String) -> String;
}

impl IfEmpty for String {
    fn if_empty(self, other: String) -> String {
        if self.is_empty() {
            other
        } else {
            self
        }
    }
}

fn read_usage(usage: &Value) -> Usage {
    let n = |p: &str| usage.pointer(p).and_then(Value::as_u64).unwrap_or(0);
    Usage {
        input: n("/prompt_tokens"),
        cached: n("/prompt_tokens_details/cached_tokens"),
        output: n("/completion_tokens"),
        reasoning: n("/completion_tokens_details/reasoning_tokens"),
        cost: usage.get("cost").and_then(Value::as_f64),
    }
}

impl Provider for OpenAi {
    fn ollama_context(&self, cancel: &Arc<AtomicBool>) -> Option<OllamaContext> {
        super::ollama::context(&self.endpoint, self.http.as_ref(), cancel)
    }

    fn served_context(&self, model: &str, cancel: &Arc<AtomicBool>) -> Option<Served> {
        super::ollama::served(&self.endpoint, self.http.as_ref(), model, cancel)
    }

    fn complete(
        &self,
        request: &ChatRequest,
        cancel: &Arc<AtomicBool>,
        on_delta: &mut dyn FnMut(Delta),
    ) -> Result<Completion, ProviderError> {
        let body = build_body(request).to_string().into_bytes();
        let mut retried_cut = false;
        let mut waited = request.waited;
        loop {
            let patient = request
                .patient
                .then_some((&mut *on_delta as &mut dyn FnMut(Delta), &mut waited));
            let response = self.open(
                "POST",
                "/chat/completions",
                Some(body.clone()),
                cancel,
                patient,
            )?;
            if !(200..300).contains(&response.status) {
                return Err(self.failure(response));
            }
            let mut shown = false;
            let mut done = false;
            let mut assembly = Assembly::new(!request.tools.is_empty());
            let mut sse = SseReader::new(response.body);
            let outcome = loop {
                match sse.next_event() {
                    Ok(Some(event)) => {
                        if event.data.trim() == "[DONE]" {
                            done = true;
                            break Ok(());
                        }
                        let Ok(chunk) = serde_json::from_str::<Value>(&event.data) else {
                            continue;
                        };
                        if let Err(m) = assembly.take(&chunk, &mut |d| {
                            shown = true;
                            on_delta(d);
                        }) {
                            break Err(ProviderError::Network(self.masker.mask(&m)));
                        }
                    }
                    Ok(None) => break Ok(()),
                    Err(e) if is_cancelled(&e) => break Err(ProviderError::Cancelled),
                    Err(e) => {
                        let text = self.masker.mask(&format!("The answer was cut: {e}"));
                        break Err(match self.can_be_cut() {
                            false => ProviderError::Network(text),
                            true => ProviderError::Cut(text),
                        });
                    }
                }
            };
            match outcome {
                Ok(()) => {
                    if !done && assembly.finish.is_empty() {
                        assembly.finish = CUT.to_string();
                    }
                    return Ok(assembly.finish(on_delta));
                }
                Err(ProviderError::Network(_) | ProviderError::Cut(_))
                    if !shown && !retried_cut =>
                {
                    retried_cut = true
                }
                Err(e) => return Err(e),
            }
        }
    }

    fn models(&self, cancel: &Arc<AtomicBool>) -> Result<Vec<ModelEntry>, ProviderError> {
        let mut response = self.open("GET", "/models", None, cancel, None)?;
        if !(200..300).contains(&response.status) {
            return Err(self.failure(response));
        }
        let mut text = String::new();
        response
            .body
            .by_ref()
            .take(4 * 1024 * 1024)
            .read_to_string(&mut text)
            .map_err(|e| ProviderError::Network(format!("The model list was cut: {e}")))?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|_| ProviderError::Network("The model list isn't JSON.".into()))?;
        let empty = Vec::new();
        let list = value
            .get("data")
            .and_then(Value::as_array)
            .unwrap_or(&empty);
        Ok(list
            .iter()
            .filter_map(|m| {
                let id = m.get("id").and_then(Value::as_str)?.to_string();
                let context = ["max_model_len", "context_length"]
                    .iter()
                    .find_map(|k| m.get(*k).and_then(Value::as_u64));
                Some(ModelEntry { id, context })
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::endpoint::Via;
    use notchling_engine::providers::http_stream::{
        closed_message, not_connected_message, ScriptedStream,
    };

    struct Says(&'static str);

    impl HttpStream for Says {
        fn open(&self, _: &StreamRequest, _: Arc<AtomicBool>) -> Result<StreamResponse, String> {
            Err(self.0.into())
        }
    }

    fn failure(said: &'static str) -> ProviderError {
        let mut endpoint = Endpoint::keyless("http://127.0.0.1:9/v1").unwrap();
        endpoint.via = Some(Via(Arc::new(Says(said))));
        let provider = OpenAi::new(endpoint, Arc::new(ScriptedStream::new()));
        let cancel = Arc::default();
        provider
            .open("GET", "models", None, &cancel, None)
            .err()
            .unwrap()
    }

    #[test]
    fn a_local_server_that_is_not_running_is_not_waited_for_behind_a_relay() {
        let down = failure(not_connected_message());
        assert!(matches!(down, ProviderError::Network(_)), "{down}");
        let cut = failure(closed_message());
        assert!(matches!(cut, ProviderError::Cut(_)), "{cut}");
    }
}
