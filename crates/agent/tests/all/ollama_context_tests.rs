#![cfg(unix)]
use crate::common;

use common::*;
use notchling_agent::cli::{self, Deps};
use notchling_agent::secrets::MapEnv;
use notchling_engine::providers::http_stream::{ScriptedAnswer, ScriptedStream, TlsStream};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn words(s: &str) -> Vec<String> {
    s.split_whitespace().map(String::from).collect()
}

fn json_answer(body: Value) -> ScriptedAnswer {
    ScriptedAnswer::new(200, &body.to_string())
}

fn run_scripted(f: &Arc<ScriptedStream>, args: &str) -> (i32, String, String) {
    let home = temp("ollama-home");
    let mut d = Deps {
        env: Box::new(MapEnv::default()),
        http: f.clone(),
        cancel: cancel(),
        default_home: home.to_path_buf(),
        retry: Some(vec![]),
        interactive: false,
        vault: None,
        terminal: None,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut all = words(args);
    let folder = all
        .first()
        .is_some_and(|w| w == "-p")
        .then(|| temp("ollama-folder"));
    if let Some(folder) = &folder {
        all.insert(0, folder.display().to_string());
        all.push("--no-instructions".into());
    }
    let code = cli::run(&all, &mut d, &mut out, &mut err);
    (
        code,
        String::from_utf8_lossy(&out).into(),
        String::from_utf8_lossy(&err).into(),
    )
}

const PROBE: &str = "probe --base-url http://127.0.0.1:8000/v1 --model qwen3.5:9b --json";

fn probe_with(answers: Vec<ScriptedAnswer>) -> (Value, Arc<ScriptedStream>) {
    let f = fake();
    f.push(Ok(json_answer(json!({"data": [{"id": "qwen3.5:9b"}]}))));
    f.push(Ok(tool_answer("p", "probe_ping", r#"{"value":1}"#)));
    for a in answers {
        f.push(Ok(a));
    }
    let (code, out, err) = run_scripted(&f, PROBE);
    assert_eq!(code, 0, "{err}");
    (serde_json::from_str(out.trim()).unwrap(), f)
}

fn ps(context: u64) -> ScriptedAnswer {
    json_answer(
        json!({"models": [{"name": "qwen3.5:9b", "model": "qwen3.5:9b", "context_length": context}]}),
    )
}

fn show(max: u64, parameters: &str) -> ScriptedAnswer {
    json_answer(json!({
        "model_info": {"general.architecture": "qwen35", "qwen35.context_length": max},
        "parameters": parameters
    }))
}

fn missing() -> ScriptedAnswer {
    ScriptedAnswer::new(404, "not found")
}

#[test]
fn the_loaded_context_from_api_ps_is_the_window() {
    let (v, f) = probe_with(vec![ps(131_072), show(262_144, "")]);
    assert_eq!(v["context"], 131_072);
    assert_eq!(v["contextSource"], "/api/ps");
    let urls: Vec<String> = f.requests().iter().map(|r| r.url.clone()).collect();
    assert_eq!(urls[2], "http://127.0.0.1:8000/api/ps");
    assert_eq!(urls[3], "http://127.0.0.1:8000/api/show");
}

#[test]
fn the_models_own_maximum_caps_the_loaded_context() {
    let (v, _) = probe_with(vec![ps(131_072), show(40_960, "")]);
    assert_eq!(v["context"], 40_960);
    assert_eq!(v["contextSource"], "/api/show context_length");
}

#[test]
fn a_modelfile_num_ctx_is_used_when_nothing_is_loaded() {
    let (v, _) = probe_with(vec![
        json_answer(json!({"models": []})),
        show(
            262_144,
            "num_ctx                        8192\nstop \"<|im_end|>\"",
        ),
    ]);
    assert_eq!(v["context"], 8192);
    assert_eq!(v["contextSource"], "/api/show num_ctx");
}

#[test]
fn a_gateway_without_the_ollama_paths_leaves_the_window_unknown() {
    let (v, _) = probe_with(vec![missing(), missing()]);
    assert!(v["context"].is_null());
    assert!(v["contextSource"].is_null());
}

#[test]
fn the_models_list_wins_when_it_has_a_window() {
    let f = fake();
    f.push(Ok(json_answer(
        json!({"data": [{"id": "qwen3.5:9b", "max_model_len": 65536}]}),
    )));
    f.push(Ok(tool_answer("p", "probe_ping", r#"{"value":1}"#)));
    let (code, out, _) = run_scripted(&f, PROBE);
    assert_eq!(code, 0);
    let v: Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(v["context"], 65_536);
    assert_eq!(v["contextSource"], "/models");
    assert_eq!(f.requests().len(), 2);
}

#[test]
fn context_overrides_everything_and_skips_the_lookups() {
    let f = fake();
    f.push(Ok(text_answer("ok")));
    let (code, out, err) = run_scripted(
        &f,
        "-p hi --base-url http://127.0.0.1:8000/v1 --model qwen3.5:9b --context 20000 --tools off --json",
    );
    assert_eq!(code, 0, "{err} {out}");
    let v: Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(v["context"]["window"], 20_000);
    assert_eq!(f.requests().len(), 1);
    let (code, _, err) = run_scripted(&f, "-p hi --model m --base-url http://x/v1 --context 0");
    assert_eq!(code, 2);
    assert!(err.contains("--context"), "{err}");
}

#[test]
fn a_run_uses_the_loaded_context_of_the_model() {
    let f = fake();
    f.push(Ok(json_answer(json!({"data": [{"id": "qwen3.5:9b"}]}))));
    f.push(Ok(ps(131_072)));
    f.push(Ok(show(262_144, "")));
    f.push(Ok(text_answer("ok")));
    let (code, out, err) = run_scripted(
        &f,
        "-p hi --base-url http://127.0.0.1:8000/v1 --model qwen3.5:9b --json",
    );
    assert_eq!(code, 0, "{err}");
    let v: Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(v["context"]["window"], 131_072);
}

struct Loopback {
    port: u16,
    stop: Arc<AtomicBool>,
    seen: Arc<Mutex<Vec<String>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Loopback {
    fn start(routes: Vec<(&'static str, &'static str, String)>) -> Loopback {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (flag, log) = (stop.clone(), seen.clone());
        let thread = std::thread::spawn(move || {
            let started = Instant::now();
            while !flag.load(Ordering::SeqCst) && started.elapsed() < Duration::from_secs(30) {
                let Ok((mut s, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                };
                s.set_nonblocking(false).unwrap();
                s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    let n = s.read(&mut buf).unwrap_or(0);
                    got.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&got).to_string();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else {
                        if n == 0 {
                            break;
                        }
                        continue;
                    };
                    let length = head
                        .lines()
                        .find_map(|l| {
                            l.to_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if body.len() >= length || n == 0 {
                        break;
                    }
                }
                let text = String::from_utf8_lossy(&got).to_string();
                let line = text.lines().next().unwrap_or("").to_string();
                log.lock().unwrap().push(line.clone());
                let reply = routes
                    .iter()
                    .find(|(m, p, _)| line.starts_with(&format!("{m} {p} ")))
                    .map(|r| r.2.clone());
                let (status, kind, body) = match reply {
                    Some(b) if b.starts_with("data:") => ("200 OK", "text/event-stream", b),
                    Some(b) => ("200 OK", "application/json", b),
                    None => ("404 Not Found", "text/plain", "not found".to_string()),
                };
                let _ = s.write_all(
                    format!(
                        "HTTP/1.1 {status}\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                );
            }
        });
        Loopback {
            port,
            stop,
            seen,
            thread: Some(thread),
        }
    }

    fn finish(mut self) -> Vec<String> {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            t.join().unwrap();
        }
        self.seen.lock().unwrap().clone()
    }
}

#[test]
fn a_loopback_ollama_gateway_reports_its_real_window() {
    let chat = sse(&[text_chunk("pong"), finish_chunk("stop"), usage_chunk(5, 1)]);
    let server = Loopback::start(vec![
        (
            "GET",
            "/v1/models",
            json!({"data": [{"id": "qwen3.5:9b"}]}).to_string(),
        ),
        (
            "GET",
            "/api/ps",
            json!({"models": [{"name": "qwen3.5:9b", "context_length": 131072}]}).to_string(),
        ),
        (
            "POST",
            "/api/show",
            json!({"model_info": {"qwen35.context_length": 262144}}).to_string(),
        ),
        ("POST", "/v1/chat/completions", chat),
    ]);
    let home = temp("ollama-loop-home");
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
        "probe".to_string(),
        "--base-url".into(),
        format!("http://127.0.0.1:{}/v1", server.port),
        "--model".into(),
        "qwen3.5:9b".into(),
        "--json".into(),
    ];
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = cli::run(&args, &mut d, &mut out, &mut err);
    let seen = server.finish();
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["context"], 131_072, "{seen:?}");
    assert_eq!(v["contextSource"], "/api/ps");
}

fn version() -> ScriptedAnswer {
    json_answer(json!({"version": "0.5.0"}))
}

#[test]
fn a_model_with_no_runtime_value_falls_back_to_the_ollama_default_capped_by_its_maximum() {
    let (v, f) = probe_with(vec![
        json_answer(json!({"models": []})),
        show(32_768, ""),
        version(),
    ]);
    assert_eq!(v["context"], 4096);
    assert_eq!(v["contextSource"], "ollama default");
    assert_eq!(f.requests().len(), 5);
    let (v, _) = probe_with(vec![
        json_answer(json!({"models": []})),
        show(2048, ""),
        version(),
    ]);
    assert_eq!(v["context"], 2048);
    assert_eq!(v["contextSource"], "/api/show context_length");
}

#[test]
fn an_absurd_window_is_ignored() {
    let (v, _) = probe_with(vec![ps(20_000_000), show(262_144, ""), version()]);
    assert_eq!(v["context"], 4096);
    assert_eq!(v["contextSource"], "ollama default");
    let f = fake();
    f.push(Ok(json_answer(
        json!({"data": [{"id": "qwen3.5:9b", "max_model_len": 99_000_000_000u64}]}),
    )));
    f.push(Ok(tool_answer("p", "probe_ping", r#"{"value":1}"#)));
    f.push(Ok(missing()));
    f.push(Ok(missing()));
    f.push(Ok(missing()));
    let (code, out, err) = run_scripted(&f, PROBE);
    assert_eq!(code, 0, "{err}");
    let v: Value = serde_json::from_str(out.trim()).unwrap();
    assert!(v["context"].is_null(), "{v}");
}

#[test]
fn a_public_endpoint_without_api_version_never_gets_the_ollama_lookups() {
    let f = fake();
    f.push(Ok(json_answer(json!({"data": [{"id": "gpt-x"}]}))));
    f.push(Ok(tool_answer("p", "probe_ping", r#"{"value":1}"#)));
    f.push(Ok(missing()));
    let (code, out, err) = run_scripted(
        &f,
        "probe --base-url https://api.example.test/v1 --model gpt-x --json",
    );
    assert_eq!(code, 0, "{err}");
    let v: Value = serde_json::from_str(out.trim()).unwrap();
    assert!(v["context"].is_null());
    let urls: Vec<String> = f.requests().iter().map(|r| r.url.clone()).collect();
    assert!(urls.iter().any(|u| u.ends_with("/api/version")), "{urls:?}");
    assert!(
        !urls
            .iter()
            .any(|u| u.contains("/api/ps") || u.contains("/api/show")),
        "{urls:?}"
    );
}
