#![cfg(unix)]
use crate::common;

use common::*;
use notchling_agent::cli::{self, Command, Deps};
use notchling_agent::secrets::{Env, MapEnv};
use notchling_engine::providers::http_stream::{ScriptedAnswer, ScriptedStream, TlsStream};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

fn words(s: &str) -> Vec<String> {
    s.split_whitespace().map(String::from).collect()
}

struct Run {
    code: i32,
    out: String,
    err: String,
    home: Temp,
}

fn deps(fake: &Arc<ScriptedStream>, env: MapEnv, home: &std::path::Path) -> Deps {
    Deps {
        env: Box::new(env),
        http: fake.clone(),
        cancel: cancel(),
        default_home: home.to_path_buf(),
        retry: Some(vec![Duration::ZERO]),
        interactive: false,
        vault: None,
        terminal: None,
    }
}

fn run_with(fake: &Arc<ScriptedStream>, env: MapEnv, args: &[&str]) -> Run {
    let home = temp("cli");
    let folder = temp("cli-folder");
    let mut all: Vec<String> = vec![
        folder.display().to_string(),
        "--tools".into(),
        "full".into(),
    ];
    all.extend(args.iter().map(|s| s.to_string()));
    let mut out = Vec::new();
    let mut err = Vec::new();
    let mut d = deps(fake, env, &home);
    let code = cli::run(&all, &mut d, &mut out, &mut err);
    Run {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
        home,
    }
}

fn keyed_env() -> MapEnv {
    let mut env = MapEnv::default();
    env.0.insert("LOCAL_QWEN_TOKEN".into(), KEY.into());
    env.0
        .insert("LOCAL_QWEN_URL".into(), "https://gpu.example.com/v1".into());
    env
}

fn transcripts(home: &std::path::Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![home.join("sessions")];
    while let Some(d) = stack.pop() {
        if let Ok(rd) = std::fs::read_dir(d) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else {
                    found.push(p);
                }
            }
        }
    }
    found
}

#[test]
fn arguments_parse_and_bad_ones_say_which() {
    let a = cli::parse(&words("/tmp/x -p hello --endpoint e --model m --max-turns 3 --timeout 9 --fail-on-deny --tools off --json")).unwrap();
    assert_eq!(a.command, Command::Prompt);
    assert_eq!(
        (
            a.prompt.as_deref(),
            a.endpoint.as_deref(),
            a.max_turns,
            a.timeout
        ),
        (Some("hello"), Some("e"), 3, 9)
    );
    assert!(a.fail_on_deny);
    assert_eq!(
        cli::parse(&words("probe --base-url http://x/v1 --model m"))
            .unwrap()
            .command,
        Command::Probe
    );
    assert_eq!(cli::parse(&words("home")).unwrap().command, Command::Home);
    for bad in [
        "-p",
        "--max-turns x",
        "--max-turns 0",
        "--tools maybe",
        "--output-format xml",
        "--price-input -1",
        "--nope",
        "/a /b",
    ] {
        assert!(cli::parse(&words(bad)).is_err(), "{bad}");
    }
}

#[test]
fn a_prompt_runs_end_to_end_and_the_text_goes_to_stdout() {
    let f = fake();
    f.push(Ok(tool_answer("c1", "Nothing", "{}")));
    f.push(Ok(text_answer("All done.")));
    let r = run_with(
        &f,
        keyed_env(),
        &["-p", "hi", "--endpoint", "local-qwen", "--model", "qwen"],
    );
    assert_eq!(r.code, 0, "{}", r.err);
    assert_eq!(r.out, "All done.\n");
    assert!(r.err.contains("[Nothing]"));
    assert_eq!(transcripts(&r.home).len(), 1);
    let sent = f.requests().remove(0);
    assert_eq!(sent.url, "https://gpu.example.com/v1/chat/completions");
}

#[test]
fn json_output_has_the_result_with_tokens_and_no_price_cost() {
    let f = fake();
    f.push(Ok(text_answer("Hi.")));
    let r = run_with(
        &f,
        keyed_env(),
        &[
            "-p",
            "hi",
            "--endpoint",
            "local-qwen",
            "--model",
            "qwen",
            "--json",
        ],
    );
    assert_eq!(r.code, 0, "{}", r.err);
    let v: Value = serde_json::from_str(r.out.trim()).unwrap();
    assert_eq!(v["text"], "Hi.");
    assert_eq!(v["stop"], "done");
    assert_eq!(v["usage"]["input"], 10);
    assert_eq!(v["usage"]["output"], 3);
    assert_eq!(v["cost"], "no price");
    assert!(v["session"].as_str().unwrap().len() > 8);
}

#[test]
fn a_local_endpoint_costs_self_hosted_and_a_price_gives_a_number() {
    let f = fake();
    f.push(Ok(text_answer("Hi.")));
    let r = run_with(
        &f,
        MapEnv::default(),
        &[
            "-p",
            "hi",
            "--base-url",
            "http://127.0.0.1:8000/v1",
            "--model",
            "qwen",
            "--json",
        ],
    );
    assert_eq!(r.code, 0, "{}", r.err);
    let v: Value = serde_json::from_str(r.out.trim()).unwrap();
    assert_eq!(v["cost"], "self-hosted");

    let f = fake();
    f.push(Ok(text_answer("Hi.")));
    let r = run_with(
        &f,
        keyed_env(),
        &[
            "-p",
            "hi",
            "--endpoint",
            "local-qwen",
            "--model",
            "q",
            "--json",
            "--price-input",
            "1",
            "--price-output",
            "2",
        ],
    );
    let v: Value = serde_json::from_str(r.out.trim()).unwrap();
    let cost = v["cost"].as_f64().unwrap();
    assert!(
        (cost - (10.0 * 1.0 + 3.0 * 2.0) / 1e6).abs() < 1e-12,
        "{cost}"
    );
}

#[test]
fn stream_json_writes_one_object_per_line_and_ends_with_the_result() {
    let f = fake();
    f.push(Ok(tool_answer("c1", "Nothing", "{}")));
    f.push(Ok(text_answer("Fin.")));
    let r = run_with(
        &f,
        keyed_env(),
        &[
            "-p",
            "hi",
            "--endpoint",
            "local-qwen",
            "--model",
            "q",
            "--output-format",
            "stream-json",
        ],
    );
    assert_eq!(r.code, 0, "{}", r.err);
    let lines: Vec<Value> = r
        .out
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines[0]["type"], "system");
    let kinds: Vec<&str> = lines.iter().map(|l| l["type"].as_str().unwrap()).collect();
    assert!(
        kinds.contains(&"tool_use") && kinds.contains(&"tool_result") && kinds.contains(&"text")
    );
    assert_eq!(*kinds.last().unwrap(), "result");
    assert_eq!(lines.last().unwrap()["stop"], "done");
}

#[test]
fn limits_and_failures_have_their_exit_codes() {
    let f = fake();
    for i in 0..3 {
        f.push(Ok(tool_answer(
            &format!("c{i}"),
            "Nothing",
            &format!("{{\"n\":{i}}}"),
        )));
    }
    let r = run_with(
        &f,
        keyed_env(),
        &[
            "-p",
            "x",
            "--endpoint",
            "local-qwen",
            "--model",
            "q",
            "--max-turns",
            "2",
            "--json",
        ],
    );
    assert_eq!(r.code, 7);
    assert_eq!(
        serde_json::from_str::<Value>(r.out.trim()).unwrap()["stop"],
        "max_steps"
    );

    let f = fake();
    for i in 0..3 {
        f.push(Ok(tool_answer(&format!("c{i}"), "Nothing", "{}")));
    }
    let r = run_with(
        &f,
        keyed_env(),
        &[
            "-p",
            "x",
            "--endpoint",
            "local-qwen",
            "--model",
            "q",
            "--json",
        ],
    );
    assert_eq!(r.code, 1);
    assert_eq!(
        serde_json::from_str::<Value>(r.out.trim()).unwrap()["stop"],
        "loop"
    );

    let f = fake();
    f.push(Ok(ScriptedAnswer::new(
        401,
        r#"{"error":{"message":"no"}}"#,
    )));
    let r = run_with(
        &f,
        keyed_env(),
        &["-p", "x", "--endpoint", "local-qwen", "--model", "q"],
    );
    assert_eq!(r.code, 1);
    assert!(r.err.contains("refused the key"), "{}", r.err);
}

#[test]
fn a_bad_call_exits_2_and_says_what_to_fix() {
    let f = fake();
    let r = run_with(&f, MapEnv::default(), &["-p", "x", "--model", "q"]);
    assert_eq!(r.code, 2);
    assert!(r.err.contains("Name an endpoint"));
    let r = run_with(
        &f,
        MapEnv::default(),
        &["-p", "x", "--endpoint", "local-qwen", "--model", "q"],
    );
    assert_eq!(r.code, 2);
    assert!(
        r.err
            .contains("notchling secret local-qwen -- notchling agent"),
        "{}",
        r.err
    );
    let r = run_with(
        &f,
        MapEnv::default(),
        &["--base-url", "http://127.0.0.1:1/v1", "--model", "q"],
    );
    assert_eq!(r.code, 2);
    assert!(r.err.contains("needs a terminal"));
    let r = run_with(
        &f,
        MapEnv::default(),
        &[
            "-p",
            "x",
            "--base-url",
            "http://gpu.example.com/v1",
            "--model",
            "q",
        ],
    );
    assert_eq!(r.code, 2, "{}", r.err);
    assert!(f.requests().is_empty());
}

#[test]
fn the_key_is_taken_from_the_environment_and_never_shows_anywhere() {
    let f = fake();
    f.push(Ok(answer(&[
        text_chunk(&format!("your key is {KEY}")),
        finish_chunk("stop"),
    ])));
    let home = temp("cli-key");
    let folder = temp("cli-key-folder");
    let mut env = keyed_env();
    env.0.insert("OTHER".into(), "kept".into());
    let probe = MapEnv(env.0.clone());
    let mut d = Deps {
        env: Box::new(env),
        ..deps(&f, MapEnv::default(), &home)
    };
    let args = vec![
        folder.display().to_string(),
        "-p".into(),
        "x".into(),
        "--endpoint".into(),
        "local-qwen".into(),
        "--model".into(),
        "q".into(),
        "--json".into(),
        "--tools".into(),
        "full".into(),
    ];
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(cli::run(&args, &mut d, &mut out, &mut err), 0);
    let (out, err) = (
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    );
    assert!(!out.contains(KEY) && !err.contains(KEY));
    assert!(out.contains("***"));
    assert_eq!(d.env.get("LOCAL_QWEN_TOKEN"), None);
    assert_eq!(d.env.get("LOCAL_QWEN_URL"), None);
    assert_eq!(d.env.get("OTHER").as_deref(), Some("kept"));
    assert_eq!(probe.get("LOCAL_QWEN_TOKEN").as_deref(), Some(KEY));
    for t in transcripts(&home) {
        assert!(!std::fs::read_to_string(t).unwrap().contains(KEY));
    }
    let sent = f.requests().remove(0);
    assert!(sent
        .headers
        .iter()
        .any(|(k, v)| k == "Authorization" && v.contains(KEY)));
    assert!(sent.url.starts_with("https://gpu.example.com/"));
}

#[test]
fn probe_reports_the_tools_and_home_prints_the_folder() {
    let f = fake();
    f.push(Ok(ScriptedAnswer::new(200, r#"{"data":[]}"#)));
    f.push(Ok(tool_answer("p", "probe_ping", r#"{"value":1}"#)));
    let r = run_with(
        &f,
        keyed_env(),
        &["--endpoint", "local-qwen", "--model", "q"],
    );
    assert_eq!(r.code, 2);
    let home = temp("cli-probe");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut d = deps(&f, keyed_env(), &home);
    let args = words("probe --endpoint local-qwen --model q --json");
    assert_eq!(
        cli::run(&args, &mut d, &mut out, &mut err),
        0,
        "{}",
        String::from_utf8_lossy(&err)
    );
    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["tools"], "native");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(cli::run(&words("home"), &mut d, &mut out, &mut err), 0);
    assert_eq!(
        String::from_utf8(out).unwrap().trim(),
        home.display().to_string()
    );
}

#[test]
fn a_probe_that_finds_no_tools_makes_the_run_chat_only_and_it_still_succeeds() {
    let f = fake();
    f.push(Ok(ScriptedAnswer::new(404, "no")));
    f.push(Ok(ScriptedAnswer::new(
        400,
        r#"{"error":{"message":"tools are not supported"}}"#,
    )));
    f.push(Ok(text_answer("Chat only.")));
    let r = run_with(
        &f,
        keyed_env(),
        &[
            "-p",
            "x",
            "--endpoint",
            "local-qwen",
            "--model",
            "q",
            "--probe",
            "--json",
        ],
    );
    assert_eq!(r.code, 0, "{}", r.err);
    let v: Value = serde_json::from_str(r.out.trim()).unwrap();
    assert_eq!(v["toolsOff"], true);
    assert_eq!(v["text"], "Chat only.");
}

fn serve_once(body: &'static str) -> (std::net::SocketAddr, std::thread::JoinHandle<String>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = std::thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        let waiting = std::time::Instant::now();
        let mut s = loop {
            match listener.accept() {
                Ok((s, _)) => break s,
                Err(_) if waiting.elapsed() < Duration::from_secs(10) => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => panic!("nobody connected: {e}"),
            }
        };
        s.set_nonblocking(false).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = s.read(&mut buf).unwrap_or(0);
            got.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&got).to_string();
            if n == 0 || text.contains("}\n") || text.ends_with('}') {
                break;
            }
        }
        let head = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n",
            body.len(),
            body
        );
        let _ = s.write_all(head.as_bytes());
        String::from_utf8_lossy(&got).to_string()
    });
    (addr, handle)
}

#[test]
fn the_real_client_streams_from_a_loopback_server_with_a_deadline() {
    const BODY: &str = "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":4,\"completion_tokens\":2}}\n\ndata: [DONE]\n\n";
    let (addr, server) = serve_once(BODY);
    let home = temp("cli-real");
    let folder = temp("cli-real-folder");
    let mut d = Deps {
        env: Box::new(MapEnv::default()),
        http: Arc::new(TlsStream),
        cancel: cancel(),
        default_home: home.to_path_buf(),
        retry: Some(vec![]),
        interactive: false,
        vault: None,
        terminal: None,
    };
    let args = vec![
        folder.display().to_string(),
        "-p".into(),
        "hi".into(),
        "--base-url".into(),
        format!("http://127.0.0.1:{}/v1", addr.port()),
        "--model".into(),
        "q".into(),
        "--tools".into(),
        "off".into(),
        "--timeout".into(),
        "20".into(),
        "--json".into(),
    ];
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = cli::run(&args, &mut d, &mut out, &mut err);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["text"], "Hello");
    assert_eq!(v["usage"]["input"], 4);
    let request = server.join().unwrap();
    assert!(
        request.starts_with("POST /v1/chat/completions"),
        "{request}"
    );
}

#[test]
fn a_relative_folder_is_made_absolute_when_parsed() {
    let a = cli::parse(&words(". -p hello --base-url http://x/v1 --model m")).unwrap();
    assert!(a.folder.unwrap().is_absolute());
}
