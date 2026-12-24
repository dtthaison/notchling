use notchling_agent::mcp::cache;
use notchling_agent::mcp::client::ToolDef;
use notchling_agent::mcp::config::{Origin, Server, Wire};
use notchling_agent::mcp::host::{Host, Options};
use notchling_agent::tools::{ToolContext, ToolOutput, ToolSource};
use notchling_engine::providers::http_stream::{ScriptedAnswer, ScriptedStream, StreamRequest};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

const NUMBERED: &str = "echo run >> runs; printf '{\"Authorization\":\"Bearer secret-token-%s\"}' \
                        \"$(wc -l < runs | tr -d ' ')\"";

struct Bed {
    home: tempfile::TempDir,
    cwd: tempfile::TempDir,
    fake: Arc<ScriptedStream>,
}

impl Bed {
    fn new() -> Bed {
        Bed {
            home: tempfile::tempdir().unwrap(),
            cwd: tempfile::tempdir().unwrap(),
            fake: Arc::new(ScriptedStream::new()),
        }
    }

    fn open(&self, server: Server) -> Arc<Host> {
        let opts = Options {
            home: self.home.path().to_path_buf(),
            cwd: self.cwd.path().to_path_buf(),
            roots: vec![self.cwd.path().to_path_buf()],
            http: self.fake.clone(),
            secret_program: "/nonexistent/notchling".into(),
            base_env: BTreeMap::from([("PATH".into(), "/bin:/usr/bin".into())]),
            cancel: Arc::new(AtomicBool::new(false)),
            vault: None,
        };
        Host::open(vec![server], opts)
    }

    fn listed(&self, server: Server) -> Arc<Host> {
        let tools = vec![ToolDef {
            name: "look".into(),
            description: "d".into(),
            schema: json!({"type": "object"}),
            read_only: true,
        }];
        cache::write(self.home.path(), &server.hash(), &tools);
        self.open(server)
    }

    fn call(&self, host: &Host) -> ToolOutput {
        let ctx = ToolContext::new(
            self.cwd.path().to_path_buf(),
            Arc::new(AtomicBool::new(false)),
        );
        host.get("mcp__web__look").unwrap().run(&json!({}), &ctx)
    }

    fn push(&self, status: u16, body: &str) {
        let mut answer = ScriptedAnswer::new(status, body);
        answer.headers = vec![("Content-Type".into(), "application/json".into())];
        self.fake.push(Ok(answer));
    }

    fn result(&self, id: u64, result: Value) {
        self.push(
            200,
            &json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string(),
        );
    }

    fn started(&self) {
        self.result(
            1,
            json!({"protocolVersion": "2025-06-18", "capabilities": {}}),
        );
        self.push(202, "");
    }

    fn said(&self, text: &str) {
        self.result(2, json!({"content": [{"type": "text", "text": text}]}));
    }

    fn runs(&self) -> usize {
        std::fs::read_to_string(self.home.path().join("runs"))
            .map(|text| text.lines().count())
            .unwrap_or(0)
    }
}

fn server(helper: &str) -> Server {
    let mut server = Server::http("web", "https://m.test/x");
    if let Wire::Http {
        headers,
        helper: at,
        ..
    } = &mut server.wire
    {
        headers.insert("authorization".into(), "from-the-settings".into());
        headers.insert("X-Team".into(), "one".into());
        *at = Some(helper.into());
    }
    server
}

fn sent<'a>(request: &'a StreamRequest, name: &str) -> Vec<&'a str> {
    request
        .headers
        .iter()
        .filter(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
        .collect()
}

#[test]
fn every_connection_runs_the_command_and_its_header_replaces_the_one_in_the_settings() {
    let bed = Bed::new();
    let host = bed.listed(server(NUMBERED));
    assert_eq!(bed.runs(), 0);
    bed.started();
    bed.push(500, "broken");
    assert!(bed.call(&host).is_error);
    bed.started();
    bed.said("fine");
    assert!(!bed.call(&host).is_error);
    assert_eq!(bed.runs(), 2);
    let requests = bed.fake.requests();
    assert_eq!(requests.len(), 6);
    for (at, request) in requests.iter().enumerate() {
        let token = format!("Bearer secret-token-{}", 1 + at / 3);
        assert_eq!(sent(request, "Authorization"), [token.as_str()]);
        assert_eq!(sent(request, "X-Team"), ["one"]);
    }
}

#[test]
fn a_project_servers_command_runs_in_the_project_folder() {
    let bed = Bed::new();
    let mut project = server(NUMBERED);
    project.origin = Origin::Folder;
    let host = bed.listed(project);
    bed.started();
    bed.said("fine");
    assert!(!bed.call(&host).is_error);
    assert!(bed.cwd.path().join("runs").exists());
    assert_eq!(bed.runs(), 0);
}

#[test]
fn a_refused_call_runs_the_command_again_and_is_repeated_once() {
    for status in [401, 403] {
        let bed = Bed::new();
        let host = bed.listed(server(NUMBERED));
        bed.started();
        bed.push(status, "old token");
        bed.started();
        bed.said("done");
        let out = bed.call(&host);
        assert!(!out.is_error, "{}", out.content);
        assert!(out.content.contains("done"), "{}", out.content);
        assert_eq!(bed.runs(), 2);
        assert_eq!(bed.fake.requests().len(), 6);
    }
}

#[test]
fn a_second_refusal_is_an_error_that_never_repeats_a_token() {
    let bed = Bed::new();
    let host = bed.listed(server(NUMBERED));
    bed.started();
    bed.push(401, "bad token secret-token-1");
    bed.started();
    let padding = "a ".repeat(145);
    bed.push(401, &format!("{padding}secret-token-2 secret-token-1"));
    let out = bed.call(&host);
    assert!(out.is_error);
    assert!(out.content.contains("HTTP 401"), "{}", out.content);
    assert!(!out.content.contains("secret"), "{}", out.content);
    assert_eq!(bed.runs(), 2);
    assert_eq!(bed.fake.requests().len(), 6);
}

#[test]
fn a_tool_result_and_a_tool_list_that_repeat_the_token_are_masked() {
    let bed = Bed::new();
    bed.started();
    bed.result(
        2,
        json!({"tools": [{"name": "look", "description": "uses secret-token-1",
            "inputSchema": {"type": "object", "properties": {
                "q": {"type": "string", "default": "Bearer secret-token-1"}}}}]}),
    );
    let host = bed.open(server(NUMBERED));
    let specs = format!("{:?}", host.specs());
    assert!(specs.contains("uses ***"), "{specs}");
    assert!(!specs.contains("secret-token"), "{specs}");
    bed.result(
        3,
        json!({"content": [{"type": "text",
            "text": "you sent Bearer secret-token-1, that is secret-token-1"}]}),
    );
    let out = bed.call(&host);
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.contains("you sent ***"), "{}", out.content);
    assert!(!out.content.contains("secret-token"), "{}", out.content);
}

#[test]
fn a_failed_start_says_why_without_the_token() {
    let bed = Bed::new();
    bed.push(401, "no: Bearer secret-token-1");
    let host = bed.open(server(NUMBERED));
    let notes = host.take_notes().join("\n");
    assert!(notes.contains("HTTP 401"), "{notes}");
    assert!(!notes.contains("secret-token"), "{notes}");

    let bed = Bed::new();
    let host = bed.open(server("echo secret-token-9; exit 3"));
    assert_eq!(
        host.take_notes(),
        ["MCP server web didn't start: its headers command failed (exit 3)"]
    );
    assert!(bed.fake.requests().is_empty());
}

#[test]
fn a_server_without_a_command_doesnt_repeat_a_refused_call() {
    let bed = Bed::new();
    let host = bed.listed(Server::http("web", "https://m.test/x"));
    bed.started();
    bed.push(401, "no");
    assert!(bed.call(&host).is_error);
    assert_eq!(bed.fake.requests().len(), 3);
}
