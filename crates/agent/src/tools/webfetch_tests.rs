#![cfg(unix)]
use super::*;
use crate::catalog::ToolsMode;
use crate::endpoint::Endpoint;
use crate::permission::{Answer, Mode, Permissions, Prompter, Request, Verdict};
use crate::provider::openai::OpenAi;
use crate::run::{Config, Session, Stop};
use crate::secrets::Masker;
use crate::tools::Registry;
use crate::transcript::{self, Line, Meta, Writer};
use notchling_engine::providers::http_stream::{ScriptedAnswer, ScriptedStream};
use std::io::Write;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver};
use std::sync::Mutex;

const TEST_LIMIT: Duration = Duration::from_secs(4);

struct Reply {
    wire: String,
    stall: bool,
}

impl Reply {
    fn redirect(location: &str) -> Self {
        Self {
            wire: format!("HTTP/1.1 302 Found\r\nLocation: {location}\r\nSet-Cookie: fixture=only\r\nContent-Length: 0\r\n\r\n"),
            stall: false,
        }
    }

    fn html(body: &str) -> Self {
        Self {
            wire: format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\r\n{body}", body.len()),
            stall: false,
        }
    }
}

struct Server {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    requests: Receiver<Vec<String>>,
}

impl Server {
    fn start(replies: Vec<Reply>) -> Self {
        Self::start_on("127.0.0.1:0", replies)
    }

    fn start_on(at: &str, replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind(at).unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let (tx, requests) = mpsc::channel();
        std::thread::spawn(move || {
            let deadline = Instant::now() + TEST_LIMIT;
            let mut requests = Vec::new();
            for reply in replies {
                let (mut socket, _) = listener.accept().unwrap();
                if stopped.load(Ordering::SeqCst) {
                    break;
                }
                socket.set_write_timeout(Some(TEST_LIMIT)).unwrap();
                let mut request = Vec::new();
                let mut buf = [0; 1024];
                while !request.ends_with(b"\r\n\r\n") {
                    let left = deadline.saturating_duration_since(Instant::now());
                    assert!(!left.is_zero(), "fixture request timed out");
                    socket.set_read_timeout(Some(left)).unwrap();
                    let n = socket.read(&mut buf).unwrap();
                    assert!(n > 0 && request.len() < 4096);
                    request.extend_from_slice(&buf[..n]);
                }
                requests.push(String::from_utf8(request).unwrap());
                socket.write_all(reply.wire.as_bytes()).unwrap();
                if reply.stall {
                    let _ = socket.read(&mut buf);
                }
            }
            let _ = tx.send(requests);
        });
        Self {
            addr,
            stop,
            requests,
        }
    }

    fn url(&self) -> String {
        format!("http://{}/dir/page?x=1#test", self.addr)
    }

    fn requests(&self) -> Vec<String> {
        self.requests.recv_timeout(TEST_LIMIT).unwrap()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(100));
    }
}

fn context(path: &std::path::Path) -> ToolContext {
    ToolContext::new(path.to_owned(), Arc::new(AtomicBool::new(false)))
}

#[test]
fn the_transport_checks_the_socket_address_before_connecting() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let request = StreamRequest {
        method: "GET",
        url: format!("http://{addr}/"),
        headers: Vec::new(),
        body: None,
        connect_timeout: TEST_LIMIT,
        idle_timeout: TEST_LIMIT,
        allow_plain: true,
        trust: Trust::System,
    };
    let response = TlsStream.open_checked(
        &request,
        Arc::new(AtomicBool::new(false)),
        Instant::now() + TEST_LIMIT,
        |addresses| {
            assert_eq!(addresses, &[addr]);
            check_addresses(addresses, false)
        },
    );
    assert!(matches!(response, Err(error) if error.contains("private address")));
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
}

#[test]
fn the_loopback_fixture_requires_injection_and_redirects_send_only_web_headers() {
    let server = Server::start(vec![
        Reply::redirect("../next?q=2#ignored"),
        Reply::html("<h1>Fixture</h1><nav>Discard this</nav><a href='item'>Item</a>"),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let ctx = context(dir.path());
    let input = json!({"url": server.url(), "prompt": "Find the heading"});
    let refused = WebFetch::default().run(&input, &ctx);
    assert!(
        refused.is_error && refused.content.contains("private address"),
        "{refused:?}"
    );
    let output = WebFetch::new(true).run(&input, &ctx);
    assert!(!output.is_error, "{output:?}");
    assert!(output.content.contains("Requested focus: Find the heading"));
    assert!(output.content.contains("Untrusted web content"));
    assert!(output.content.contains("# Fixture"));
    assert!(output
        .content
        .contains(&format!("[Item](http://{}/item)", server.addr)));
    assert!(!output.content.contains("Discard this"));
    let requests = server.requests();
    assert!(requests[0].starts_with("GET /dir/page?x=1 HTTP/1.1\r\n"));
    assert!(requests[1].starts_with("GET /next?q=2 HTTP/1.1\r\n"));
    for request in requests {
        assert!(request.contains("User-Agent: notchling-agent\r\n"));
        let lower = request.to_ascii_lowercase();
        assert!(!lower.contains("authorization:") && !lower.contains("cookie:"));
    }
}

#[test]
fn private_redirects_are_refused_even_with_an_allow_rule_and_fixture_switch() {
    let server = Server::start(vec![Reply::redirect("http://169.254.169.254/")]);
    let dir = tempfile::tempdir().unwrap();
    let error = WebFetch::new(true)
        .fetch(
            Target::parse(&server.url()).unwrap(),
            &context(dir.path()),
            Approval::Rule,
            &mut |_| panic!("a blocked address should never ask"),
            TEST_LIMIT,
        )
        .unwrap_err();
    assert!(error.contains("private address"), "{error}");
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn redirect_to_another_domain_requires_its_own_approval() {
    let server = Server::start(vec![Reply::redirect("//DOCS.RS./docs")]);
    let dir = tempfile::tempdir().unwrap();
    let tool = WebFetch::new(true);
    let mut domains = Vec::new();
    let result = tool.run_with_approval(
        &json!({"url": server.url()}),
        &context(dir.path()),
        Approval::Rule,
        &mut |input| {
            domains.push(tool.detail(input));
            Err("The user denied this.".into())
        },
    );
    assert_eq!(result, ToolOutput::error("The user denied this."));
    assert_eq!(domains, ["docs.rs"]);
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn time_taken_to_approve_a_redirect_is_not_the_fetchs_own_time() {
    let other = Server::start_on("[::1]:0", vec![Reply::html("<p>Arrived</p>")]);
    let server = Server::start(vec![Reply::redirect(&format!("http://{}/", other.addr))]);
    let dir = tempfile::tempdir().unwrap();
    let limit = Duration::from_secs(1);
    let page = WebFetch::new(true)
        .fetch(
            Target::parse(&server.url()).unwrap(),
            &context(dir.path()),
            Approval::Standard,
            &mut |_| {
                std::thread::sleep(limit + Duration::from_millis(200));
                Ok(Approval::Standard)
            },
            limit,
        )
        .expect("the fetch had its whole second left");
    assert!(page.contains("Arrived"), "{page}");
    assert_eq!(other.requests().len(), 1);
}

struct StopsAt {
    stop: Arc<AtomicBool>,
    at: usize,
    asked: Mutex<usize>,
}

impl Prompter for StopsAt {
    fn confirm(&self, _: &str, _: &str) -> Answer {
        let mut asked = self.asked.lock().unwrap();
        *asked += 1;
        if *asked < self.at {
            return Answer::Yes;
        }
        self.stop.store(true, Ordering::SeqCst);
        Answer::No
    }

    fn ask(&self, _: &str, _: &[String]) -> Option<String> {
        None
    }
}

#[test]
fn a_stop_while_a_fetch_waits_for_approval_is_not_a_denial() {
    for at in [1, 2] {
        let replies = (at == 2).then(|| Reply::redirect("http://[::1]:9/"));
        let server = Server::start(replies.into_iter().collect());
        let dir = tempfile::tempdir().unwrap();
        let fake = Arc::new(ScriptedStream::new());
        let args = json!({"url": server.url(), "prompt": null}).to_string();
        let turn = json!({"choices": [{"index": 0, "finish_reason": "tool_calls", "delta": {
            "tool_calls": [{"index": 0, "id": "fetch", "function": {
                "name": "WebFetch", "arguments": args
            }}]
        }}]});
        fake.push(Ok(ScriptedAnswer::new(
            200,
            &format!("data: {turn}\n\ndata: [DONE]\n\n"),
        )));
        let provider = OpenAi::new(
            Endpoint::keyless("http://127.0.0.1/v1").unwrap(),
            fake.clone(),
        );
        let registry = Registry::new().with(Box::new(WebFetch::new(true)));
        let config = Config {
            model: "fixture".into(),
            system: String::new(),
            max_steps: 3,
            max_budget_tokens: None,
            tools: ToolsMode::Native,
            window: 32768,
            source: "oneshot".into(),
            context: String::new(),
        };
        let stop = Arc::new(AtomicBool::new(false));
        let prompter = StopsAt {
            stop: stop.clone(),
            at,
            asked: Mutex::new(0),
        };
        let mut session = Session::new(
            &provider,
            &registry,
            config,
            dir.path().to_path_buf(),
            None,
            Masker::none(),
        )
        .with_permissions(Permissions::new(Mode::Ask, Some(Arc::new(prompter))));
        let outcome = session.run("Fetch the fixture", &stop, &mut |_| {});
        assert_eq!(outcome.stop, Stop::Interrupted, "approval {at}");
        assert_eq!(outcome.denied, 0, "approval {at}: {:?}", outcome.denials);
    }
}

#[test]
fn a_sixth_redirect_is_refused() {
    let server = Server::start((0..6).map(|_| Reply::redirect("/next")).collect());
    let dir = tempfile::tempdir().unwrap();
    let output = WebFetch::new(true).run(&json!({"url": server.url()}), &context(dir.path()));
    assert_eq!(
        output,
        ToolOutput::error("WebFetch stopped after five redirects.")
    );
    assert_eq!(server.requests().len(), 6);
}

#[test]
fn reading_a_stalled_body_respects_the_fetch_deadline() {
    let server = Server::start(vec![Reply {
        wire: "HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\npartial".into(),
        stall: true,
    }]);
    let dir = tempfile::tempdir().unwrap();
    let start = Instant::now();
    let error = WebFetch::new(true)
        .fetch(
            Target::parse(&server.url()).unwrap(),
            &context(dir.path()),
            Approval::Standard,
            &mut |_| unreachable!(),
            Duration::from_millis(300),
        )
        .unwrap_err();
    assert_eq!(error, "WebFetch timed out.");
    assert!(start.elapsed() < Duration::from_secs(2));
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn caps_the_body_at_five_mib() {
    assert_eq!(
        read_body(io::repeat(b'x').take(MAX_BODY as u64))
            .unwrap()
            .len(),
        MAX_BODY
    );
    assert_eq!(read_body(io::repeat(b'x')), Err(TOO_LARGE.into()));
}

#[test]
fn the_session_spills_a_large_fetched_page_and_gives_the_model_a_capped_result() {
    let body = "<p>fetch line</p>".repeat(3000);
    let server = Server::start(vec![Reply::html(&body)]);
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().to_path_buf();
    let fake = Arc::new(ScriptedStream::new());
    let args = json!({"url": server.url(), "prompt": null}).to_string();
    let turn = json!({"choices": [{"index": 0, "finish_reason": "tool_calls", "delta": {
        "tool_calls": [{"index": 0, "id": "fetch", "function": {
            "name": "WebFetch", "arguments": args
        }}]
    }}]});
    fake.push(Ok(ScriptedAnswer::new(
        200,
        &format!("data: {turn}\n\ndata: [DONE]\n\n"),
    )));
    let end = json!({"choices": [{"delta": {"content": "Read."}, "finish_reason": "stop"}]});
    fake.push(Ok(ScriptedAnswer::new(
        200,
        &format!("data: {end}\n\ndata: [DONE]\n\n"),
    )));
    let provider = OpenAi::new(
        Endpoint::keyless("http://127.0.0.1/v1").unwrap(),
        fake.clone(),
    );
    let registry = Registry::new().with(Box::new(WebFetch::new(true)));
    let meta = Meta {
        id: "webfetch-test".into(),
        cwd: cwd.display().to_string(),
        endpoint: "fixture".into(),
        host: String::new(),
        api: "openai".into(),
        model: "fixture".into(),
        mode: "full".into(),
        network: true,
        sandbox: "none".into(),
        tool_calls: "native".into(),
        profile: "full".into(),
        parent: None,
        agent: "0".into(),
        instructions: Vec::new(),
    };
    let config = Config {
        model: meta.model.clone(),
        system: String::new(),
        max_steps: 3,
        max_budget_tokens: None,
        tools: ToolsMode::Native,
        window: 32768,
        source: "oneshot".into(),
        context: String::new(),
    };
    let writer = Writer::create(&cwd, meta, 1_796_380_800_000, Masker::none()).unwrap();
    let transcript_path = writer.path().to_owned();
    let mut session = Session::new(
        &provider,
        &registry,
        config,
        cwd,
        Some(writer),
        Masker::none(),
    )
    .with_permissions(Permissions::headless(Mode::Full));
    let outcome = session.run(
        "Fetch the fixture",
        &Arc::new(AtomicBool::new(false)),
        &mut |_| {},
    );
    assert_eq!(outcome.stop, Stop::Done);
    assert_eq!(outcome.denied, 0);
    assert_eq!(server.requests().len(), 1);
    let spill = transcript::read(&transcript_path)
        .unwrap()
        .into_iter()
        .find_map(|record| match record.line {
            Line::ToolResult {
                cut: Some(true),
                error: false,
                spill,
                ..
            } => spill,
            _ => None,
        })
        .unwrap();
    let full = std::fs::read_to_string(spill).unwrap();
    assert_eq!(full.matches("fetch line").count(), 3000);
    let requests = fake.requests();
    let followup: Value = serde_json::from_slice(requests[1].body.as_ref().unwrap()).unwrap();
    let result = followup["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|message| message["role"] == "tool")
        .unwrap()["content"]
        .as_str()
        .unwrap();
    assert!(result.contains("The full output is in"));
    assert!(result.matches("fetch line").count() < 3000);
}

#[test]
fn html_keeps_readable_structure_and_drops_non_content() {
    let html = concat!(
        "<!DOCTYPE html><HEAD><title>ignore</title></HEAD><h2>A &amp; B</h2>",
        "<nav>Menu<nav>Nested</nav>More</nav><!-- comment -->",
        "<p>Hello <em>world</em>. <a title='a > b' HREF='../item?q=1&amp;y=2'>Read it</a>",
        " <a href='javascript:whatever()'>unsafe link</a>.</p>",
        "<ol><li>First</li><li>Second<ul><li>Nested</li></ul></li></ol>",
        "<SCRIPT>if (3 < 5) { ignore(); }</sCrIpT><style>.p { color: red }</style>",
        "<pre><code>test(&lt;1);\n  indent();</code></pre><p>Use <code>x</code> &#x2014; &#169;.</p>",
    );
    let base = url::Url::parse("https://docs.rs/dir/index").unwrap();
    assert_eq!(
        html::convert(html, &base, 10000),
        concat!(
            "## A & B\n\nHello world. [Read it](https://docs.rs/item?q=1&y=2) unsafe link.\n\n",
            "1. First\n2. Second\n  - Nested\n\n",
            "```\ntest(<1);\n  indent();\n```\n\nUse `x` — ©.",
        )
    );
    assert_eq!(
        html::convert("ééé", &base, 3),
        "é\n\n[WebFetch text truncated.]"
    );
    assert_eq!(
        html::convert("x < y <broken <b>z</b>", &base, 100),
        "x < y <broken z"
    );
}

#[derive(Default)]
struct Recorder(Mutex<Vec<String>>);

impl Prompter for Recorder {
    fn confirm(&self, tool: &str, detail: &str) -> Answer {
        self.0.lock().unwrap().push(format!("{tool}:{detail}"));
        Answer::Session
    }

    fn ask(&self, _: &str, _: &[String]) -> Option<String> {
        unreachable!()
    }
}

#[test]
fn webfetch_asks_per_domain_in_plan_ask_and_edits_and_is_allowed_in_full() {
    let tool = WebFetch::default();
    for mode in [Mode::Plan, Mode::Ask, Mode::Edits, Mode::Full] {
        let recorder = Arc::new(Recorder::default());
        let mut interactive = Permissions::new(mode, Some(recorder.clone()));
        let mut headless = Permissions::headless(mode);
        for url in [
            "https://docs.rs/",
            "http://DOCS.rs./other",
            "https://example.org/",
        ] {
            let input = json!({"url": url});
            let request = Request {
                class: tool.class(),
                tool: "WebFetch",
                detail: &tool.detail(&input),
                grant: tool.grant(&input),
            };
            let mut note = |state: &str, by: &str, reason: Option<&str>| {
                assert!(Approval::from_decision(state, by, reason) != Approval::Rule);
            };
            assert_eq!(interactive.decide(&request, &mut note), Verdict::Run);
            match headless.decide(&request, &mut note) {
                Verdict::Run => assert_eq!(mode, Mode::Full),
                Verdict::Refused(reason) => {
                    assert_ne!(mode, Mode::Full);
                    assert!(reason.contains("no one to ask (-p)"));
                }
            }
        }
        let asked = recorder.0.lock().unwrap();
        if mode == Mode::Full {
            assert!(asked.is_empty());
        } else {
            assert_eq!(*asked, ["WebFetch:docs.rs", "WebFetch:example.org"]);
        }
    }
}

#[test]
fn only_a_persistent_allow_rule_can_authorize_other_ports() {
    for (state, by, reason, permits_port) in [
        ("allow", "rule", None, true),
        ("allow", "terminal", Some("saved a folder rule"), true),
        ("allow", "rule", Some("allowed for this session"), false),
        ("allow", "terminal", None, false),
        ("session", "terminal", None, false),
        ("allow", "mode", None, false),
        ("deny", "rule", None, false),
    ] {
        let target = Target::parse("https://docs.rs:8443/").unwrap();
        let approval = Approval::from_decision(state, by, reason);
        assert_eq!(
            target.check_port(approval == Approval::Rule, false).is_ok(),
            permits_port
        );
    }
}
