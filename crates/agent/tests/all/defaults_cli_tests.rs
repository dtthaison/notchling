#![cfg(unix)]
use crate::common;

use common::*;
use notchling_agent::cli::{self, Deps};
use notchling_agent::defaults::{ENDPOINT_KEY, MODE_KEY};
use notchling_agent::endpoints::{Registry, Saved, FILE};
use notchling_agent::secrets::MapEnv;
use notchling_agent::transcript::{self, Line};
use notchling_engine::providers::http_stream::ScriptedAnswer;
use notchling_engine::settings::Settings;
use serde_json::json;
use std::path::Path;
use std::time::Duration;

struct Rig {
    data: Temp,
    home: Temp,
    folder: Temp,
}

fn rig() -> Rig {
    let rig = Rig {
        data: temp("defaults-data"),
        home: temp("defaults-home"),
        folder: temp("defaults-folder"),
    };
    let mut registry = Registry::default();
    registry.upsert(Saved::new("gpu", "custom", "http://127.0.0.1:8000/v1"));
    registry.upsert(Saved::new("alt", "custom", "http://127.0.0.1:8001/v1"));
    registry.save(&rig.data.join(FILE)).unwrap();
    rig
}

fn set(data: &Path, key: &str, value: serde_json::Value) {
    let mut settings = Settings::open(&data.join("settings.json")).unwrap();
    settings.set(key, value).unwrap();
}

fn run(rig: &Rig, extra: &[&str]) -> (i32, String) {
    let http = fake();
    http.push(Ok(text_answer("Done.")));
    let mut deps = Deps {
        env: Box::new(MapEnv::default()),
        http,
        cancel: cancel(),
        default_home: rig.home.to_path_buf(),
        retry: Some(vec![Duration::ZERO]),
        interactive: false,
        vault: None,
        terminal: None,
    };
    let mut args: Vec<String> = [
        &rig.folder.display().to_string(),
        "-p",
        "hi",
        "--model",
        "m",
        "--no-sandbox",
        "--no-instructions",
        "--tools",
        "full",
        "--timeout",
        "10",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    args.extend(extra.iter().map(|s| s.to_string()));
    let socket = rig.data.join("notchlingd.sock");
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = cli::run_with_paths(
        &args,
        &mut deps,
        &mut out,
        &mut err,
        Some((&rig.data, &socket)),
    );
    (code, String::from_utf8_lossy(&err).into_owned())
}

fn meta(rig: &Rig) -> (String, String) {
    let session = notchling_agent::store::list(&rig.home, None).remove(0);
    let records = transcript::read(&session.path).unwrap();
    let Line::Meta(meta) = &records[0].line else {
        panic!("missing meta");
    };
    (meta.endpoint.clone(), meta.mode.clone())
}

#[test]
fn defaults_fill_a_missing_endpoint_and_mode() {
    let rig = rig();
    set(&rig.data, ENDPOINT_KEY, json!("gpu"));
    set(&rig.data, MODE_KEY, json!("plan"));
    let (code, err) = run(&rig, &[]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(meta(&rig), ("gpu".to_string(), "plan".to_string()));
}

#[test]
fn flags_win_over_the_defaults() {
    let rig = rig();
    set(&rig.data, ENDPOINT_KEY, json!("gpu"));
    set(&rig.data, MODE_KEY, json!("plan"));
    let (code, err) = run(&rig, &["--endpoint", "alt", "--mode", "edits"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(meta(&rig), ("alt".to_string(), "edits".to_string()));
}

#[test]
fn without_defaults_the_mode_is_ask_and_an_endpoint_is_still_needed() {
    let rig = rig();
    let (code, err) = run(&rig, &[]);
    assert_eq!(code, 2);
    assert!(err.contains("Name an endpoint"), "{err}");
    let (code, err) = run(&rig, &["--endpoint", "gpu"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(meta(&rig).1, "ask");
}

#[test]
fn a_stale_default_endpoint_gives_a_plain_error() {
    let rig = rig();
    set(&rig.data, ENDPOINT_KEY, json!("gone"));
    let (code, err) = run(&rig, &[]);
    assert_eq!(code, 2);
    assert!(
        err.contains("The default endpoint gone is not saved"),
        "{err}"
    );
    assert!(notchling_agent::store::list(&rig.home, None).is_empty());
    let (code, err) = run(&rig, &["--endpoint", "gpu"]);
    assert_eq!(code, 0, "{err}");
}

fn probe(rig: &Rig, extra: &[&str]) -> (i32, String, Vec<String>) {
    let http = fake();
    http.push(Ok(ScriptedAnswer::new(200, r#"{"data":[]}"#)));
    http.push(Ok(tool_answer("p", "probe_ping", r#"{"value":1}"#)));
    let mut deps = Deps {
        env: Box::new(MapEnv::default()),
        http: http.clone(),
        cancel: cancel(),
        default_home: rig.home.to_path_buf(),
        retry: Some(vec![Duration::ZERO]),
        interactive: false,
        vault: None,
        terminal: None,
    };
    let mut args: Vec<String> = ["probe", "--model", "m"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    args.extend(extra.iter().map(|s| s.to_string()));
    let socket = rig.data.join("notchlingd.sock");
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = cli::run_with_paths(
        &args,
        &mut deps,
        &mut out,
        &mut err,
        Some((&rig.data, &socket)),
    );
    let urls = http.requests().into_iter().map(|r| r.url).collect();
    (code, String::from_utf8_lossy(&err).into_owned(), urls)
}

#[test]
fn probe_uses_the_default_endpoint_and_a_stale_one_is_a_plain_error() {
    let rig = rig();
    let (code, err, urls) = probe(&rig, &[]);
    assert_eq!(code, 2);
    assert!(err.contains("Name an endpoint"), "{err}");
    assert!(urls.is_empty());
    set(&rig.data, ENDPOINT_KEY, json!("gpu"));
    let (code, err, urls) = probe(&rig, &[]);
    assert_eq!(code, 0, "{err}");
    assert!(!urls.is_empty());
    assert!(
        urls.iter().all(|u| u.starts_with("http://127.0.0.1:8000/")),
        "{urls:?}"
    );
    let (code, _, urls) = probe(&rig, &["--endpoint", "alt"]);
    assert_eq!(code, 0);
    assert!(
        urls.iter().all(|u| u.starts_with("http://127.0.0.1:8001/")),
        "{urls:?}"
    );
    set(&rig.data, ENDPOINT_KEY, json!("gone"));
    let (code, err, urls) = probe(&rig, &[]);
    assert_eq!(code, 2);
    assert!(
        err.contains("The default endpoint gone is not saved"),
        "{err}"
    );
    assert!(urls.is_empty());
}
