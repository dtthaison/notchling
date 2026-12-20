#![cfg(unix)]

use notchling_agent::mcp::client::{Client, McpError};
use notchling_agent::mcp::http::HttpWire;
use notchling_engine::providers::http_stream::{
    HttpStream, ScriptedAnswer, ScriptedStream, StreamRequest, StreamResponse, TlsStream,
};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn answer(status: u16, headers: &[(&str, &str)], body: &str) -> ScriptedAnswer {
    let mut a = ScriptedAnswer::new(status, body);
    a.headers = headers
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    a
}

fn json_answer(headers: &[(&str, &str)], body: Value) -> ScriptedAnswer {
    let mut all = vec![("Content-Type", "application/json")];
    all.extend_from_slice(headers);
    answer(200, &all, &body.to_string())
}

fn rpc(id: u64, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn connect(stream: Arc<dyn HttpStream>, url: &str, plain: bool) -> Result<Client, McpError> {
    let wire = HttpWire::new(
        stream,
        url,
        vec![("X-Api".into(), "configured".into())],
        plain,
    );
    Client::connect(
        Box::new(wire),
        vec!["/work".into()],
        Duration::from_secs(5),
        &Arc::new(AtomicBool::new(false)),
    )
}

fn init_answers(fake: &ScriptedStream) {
    fake.push(Ok(json_answer(
        &[("Mcp-Session-Id", "abc")],
        rpc(
            1,
            json!({"protocolVersion": "2025-06-18", "capabilities": {}}),
        ),
    )));
    fake.push(Ok(answer(202, &[], "")));
}

fn header<'a>(
    request: &'a notchling_engine::providers::http_stream::StreamRequest,
    name: &str,
) -> Option<&'a str> {
    request
        .headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

#[test]
fn json_and_sse_answers_carry_the_session_and_protocol_headers() {
    let fake = Arc::new(ScriptedStream::new());
    init_answers(&fake);
    fake.push(Ok(json_answer(
        &[],
        rpc(
            2,
            json!({"tools": [{"name": "look", "description": "d",
            "inputSchema": {"type": "object"}, "annotations": {"readOnlyHint": true}}]}),
        ),
    )));
    let sse = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/tools/list_changed\"}\n\nevent: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{\"content\":[{\"type\":\"text\",\"text\":\"done\"}]}}\n\n";
    fake.push(Ok(answer(
        200,
        &[("Content-Type", "text/event-stream")],
        sse,
    )));
    let mut client = connect(fake.clone(), "https://mcp.test/rpc", false).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let tools = client.list_tools(Duration::from_secs(5), &cancel).unwrap();
    assert_eq!(tools.len(), 1);
    assert!(tools[0].read_only);
    assert!(!client.take_stale());
    let result = client
        .call("look", json!({}), Duration::from_secs(5), &cancel)
        .unwrap();
    assert_eq!(result.content[0]["text"], "done");
    assert!(client.take_stale());
    let seen = fake.requests();
    assert_eq!(seen.len(), 4);
    assert_eq!(header(&seen[0], "Mcp-Session-Id"), None);
    for later in &seen[1..] {
        assert_eq!(header(later, "Mcp-Session-Id"), Some("abc"));
        assert_eq!(header(later, "MCP-Protocol-Version"), Some("2025-06-18"));
        assert_eq!(header(later, "X-Api"), Some("configured"));
    }
    assert!(header(&seen[0], "Accept")
        .unwrap()
        .contains("text/event-stream"));
    let initialized: Value = serde_json::from_slice(seen[1].body.as_ref().unwrap()).unwrap();
    assert_eq!(initialized["method"], "notifications/initialized");
}

#[test]
fn a_server_request_in_an_sse_answer_is_answered_with_a_post() {
    let fake = Arc::new(ScriptedStream::new());
    init_answers(&fake);
    let sse = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":77,\"method\":\"roots/list\"}\n\nevent: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"content\":[]}}\n\n";
    fake.push(Ok(answer(
        200,
        &[("Content-Type", "text/event-stream")],
        sse,
    )));
    fake.push(Ok(answer(202, &[], "")));
    let mut client = connect(fake.clone(), "https://mcp.test/rpc", false).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    client
        .call("x", json!({}), Duration::from_secs(5), &cancel)
        .unwrap();
    let seen = fake.requests();
    let reply: Value = serde_json::from_slice(seen[3].body.as_ref().unwrap()).unwrap();
    assert_eq!(reply["id"], 77);
    assert_eq!(reply["result"]["roots"][0]["uri"], "file:///work");
}

#[test]
fn an_expired_session_and_http_errors_are_reported() {
    let fake = Arc::new(ScriptedStream::new());
    init_answers(&fake);
    fake.push(Ok(answer(404, &[], "gone")));
    fake.push(Ok(answer(500, &[], "boom")));
    let mut client = connect(fake.clone(), "https://mcp.test/rpc", false).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let expired = client.call("x", json!({}), Duration::from_secs(5), &cancel);
    assert_eq!(expired.unwrap_err(), McpError::Expired);
    let broken = client.call("x", json!({}), Duration::from_secs(5), &cancel);
    assert!(matches!(broken, Err(McpError::Closed(m)) if m.contains("500")));
}

#[test]
fn an_unsupported_protocol_version_is_refused() {
    let fake = Arc::new(ScriptedStream::new());
    fake.push(Ok(json_answer(
        &[],
        rpc(1, json!({"protocolVersion": "1999-01-01"})),
    )));
    let error = connect(fake, "https://mcp.test/rpc", false).err().unwrap();
    assert!(matches!(error, McpError::Protocol(m) if m.contains("1999-01-01")));
}

fn reply_for(body: &Value) -> Option<String> {
    let id = body.get("id")?.clone();
    let result = match body["method"].as_str()? {
        "initialize" => json!({"protocolVersion": "2025-03-26", "capabilities": {}}),
        "tools/list" => {
            json!({"tools": [{"name": "ping-http", "inputSchema": {"type": "object"}}]})
        }
        "tools/call" => json!({"content": [{"type": "text", "text": "from loopback"}]}),
        _ => json!({}),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string())
}

fn serve(mut socket: TcpStream) {
    let _ = socket.set_read_timeout(Some(Duration::from_secs(5)));
    let mut data = Vec::new();
    let mut buf = [0u8; 4096];
    let (head_end, length) = loop {
        let Ok(n) = socket.read(&mut buf) else { return };
        if n == 0 {
            return;
        }
        data.extend_from_slice(&buf[..n]);
        if let Some(at) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&data[..at]).to_ascii_lowercase();
            let length = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .and_then(|v| v.trim().parse::<usize>().ok())
                .unwrap_or(0);
            break (at + 4, length);
        }
    };
    while data.len() < head_end + length {
        let Ok(n) = socket.read(&mut buf) else { return };
        if n == 0 {
            return;
        }
        data.extend_from_slice(&buf[..n]);
    }
    let body: Value =
        serde_json::from_slice(&data[head_end..head_end + length]).unwrap_or_default();
    let response = match reply_for(&body) {
        Some(text) => format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nMcp-Session-Id: loop\r\nConnection: close\r\n\r\n{text}",
            text.len()
        ),
        None => "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(),
    };
    let _ = socket.write_all(response.as_bytes());
}

#[test]
fn talks_to_a_loopback_http_server_over_a_real_socket() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let thread = std::thread::spawn(move || {
        let end = Instant::now() + Duration::from_secs(20);
        while Instant::now() < end && !flag.load(std::sync::atomic::Ordering::SeqCst) {
            match listener.accept() {
                Ok((socket, _)) => {
                    socket.set_nonblocking(false).unwrap();
                    std::thread::spawn(move || serve(socket));
                }
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    });
    let url = format!("http://127.0.0.1:{port}/mcp");
    let mut client = connect(Arc::new(TlsStream), &url, true).unwrap();
    assert_eq!(client.protocol, "2025-03-26");
    let cancel = Arc::new(AtomicBool::new(false));
    let tools = client.list_tools(Duration::from_secs(5), &cancel).unwrap();
    assert_eq!(tools[0].name, "ping-http");
    let result = client
        .call("ping-http", json!({}), Duration::from_secs(5), &cancel)
        .unwrap();
    assert_eq!(result.content[0]["text"], "from loopback");
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    thread.join().unwrap();
}

struct Wait {
    pieces: Vec<Vec<u8>>,
    next: usize,
    after: Option<Arc<AtomicBool>>,
    endless: bool,
}

impl Read for Wait {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.endless {
            std::thread::sleep(Duration::from_millis(20));
            let text = b": keepalive\n\n";
            buf[..text.len()].copy_from_slice(text);
            return Ok(text.len());
        }
        if self.next >= self.pieces.len() {
            return Ok(0);
        }
        if self.next == 1 {
            if let Some(flag) = &self.after {
                let end = Instant::now() + Duration::from_secs(10);
                while !flag.load(std::sync::atomic::Ordering::SeqCst) && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
        let piece = &self.pieces[self.next];
        buf[..piece.len()].copy_from_slice(piece);
        self.next += 1;
        Ok(piece.len())
    }
}

struct Live {
    replied: Arc<AtomicBool>,
    endless: bool,
}

fn sse_head() -> Vec<(String, String)> {
    vec![("Content-Type".into(), "text/event-stream".into())]
}

impl HttpStream for Live {
    fn open(
        &self,
        request: &StreamRequest,
        _cancel: Arc<AtomicBool>,
    ) -> Result<StreamResponse, String> {
        let body: Value =
            serde_json::from_slice(request.body.as_ref().unwrap()).unwrap_or_default();
        let json = |value: Value| StreamResponse {
            status: 200,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: Box::new(std::io::Cursor::new(value.to_string().into_bytes())),
        };
        let empty = || StreamResponse {
            status: 202,
            headers: Vec::new(),
            body: Box::new(std::io::Cursor::new(Vec::new())),
        };
        match body.get("method").and_then(Value::as_str) {
            Some("initialize") => Ok(json(rpc(
                1,
                json!({"protocolVersion": "2025-06-18", "capabilities": {}}),
            ))),
            Some("tools/call") if self.endless => Ok(StreamResponse {
                status: 200,
                headers: sse_head(),
                body: Box::new(Wait {
                    pieces: Vec::new(),
                    next: 0,
                    after: None,
                    endless: true,
                }),
            }),
            Some("tools/call") => {
                let ask = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":55,\"method\":\"roots/list\"}\n\n";
                let done = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"content\":[{\"type\":\"text\",\"text\":\"fine\"}]}}\n\n";
                Ok(StreamResponse {
                    status: 200,
                    headers: sse_head(),
                    body: Box::new(Wait {
                        pieces: vec![ask.as_bytes().to_vec(), done.as_bytes().to_vec()],
                        next: 0,
                        after: Some(self.replied.clone()),
                        endless: false,
                    }),
                })
            }
            Some(_) => Ok(empty()),
            None => {
                if body.get("id") == Some(&json!(55)) {
                    self.replied
                        .store(true, std::sync::atomic::Ordering::SeqCst);
                }
                Ok(empty())
            }
        }
    }
}

#[test]
fn a_server_request_on_a_live_stream_is_answered_before_the_stream_ends() {
    let replied = Arc::new(AtomicBool::new(false));
    let live = Arc::new(Live {
        replied: replied.clone(),
        endless: false,
    });
    let mut client = connect(live, "https://mcp.test/rpc", false).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let result = client
        .call("x", json!({}), Duration::from_secs(5), &cancel)
        .unwrap();
    assert_eq!(result.content[0]["text"], "fine");
    assert!(replied.load(std::sync::atomic::Ordering::SeqCst));
}

#[test]
fn keepalive_comments_cannot_keep_a_call_past_its_deadline() {
    let live = Arc::new(Live {
        replied: Arc::new(AtomicBool::new(false)),
        endless: true,
    });
    let mut client = connect(live, "https://mcp.test/rpc", false).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let started = Instant::now();
    let error = client
        .call("x", json!({}), Duration::from_secs(1), &cancel)
        .unwrap_err();
    assert_eq!(error, McpError::Timeout);
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_list_changed_notice_that_arrives_during_a_listing_stays_pending() {
    let fake = Arc::new(ScriptedStream::new());
    init_answers(&fake);
    fake.push(Ok(json_answer(
        &[],
        json!([
            {"jsonrpc": "2.0", "method": "notifications/tools/list_changed"},
            rpc(2, json!({"tools": []}))
        ]),
    )));
    let mut client = connect(fake, "https://mcp.test/rpc", false).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    client.list_tools(Duration::from_secs(5), &cancel).unwrap();
    assert!(client.take_stale());
}

#[test]
fn a_server_that_trickles_its_headers_cannot_outlast_the_deadline() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut seen = Vec::new();
        let mut chunk = [0u8; 1024];
        while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = socket.read(&mut chunk).unwrap_or(0);
            if n == 0 {
                return;
            }
            seen.extend_from_slice(&chunk[..n]);
        }
        let end = Instant::now() + Duration::from_secs(6);
        for byte in
            b"HTTP/1.1 200 OK\r\nX-Slow: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".iter()
        {
            if Instant::now() >= end || socket.write_all(&[*byte]).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    });
    let wire = HttpWire::new(
        Arc::new(TlsStream),
        &format!("http://127.0.0.1:{port}/mcp"),
        Vec::new(),
        true,
    );
    let started = Instant::now();
    let result = Client::connect(
        Box::new(wire),
        Vec::new(),
        Duration::from_secs(1),
        &Arc::new(AtomicBool::new(false)),
    );
    let waited = started.elapsed();
    assert!(
        matches!(result, Err(McpError::Timeout)),
        "{:?}",
        result.err()
    );
    assert!(waited < Duration::from_secs(3), "{waited:?}");
    drop(server);
}
