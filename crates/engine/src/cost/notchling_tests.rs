use super::other::notchling::self_hosted;
use super::summary::Window;
use super::tracker::{Root, Tracker, NOTCHLING_AGENT};
use crate::catalog::Catalog;
use crate::sessions::testutil::TempDir;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

const NOW: f64 = 1_800_000_000.0;
const MODEL: &str = "qwen3.5-9b";

fn utc(_: f64) -> i64 {
    0
}

fn transcript(host: &str) -> String {
    let ms = (NOW * 1000.0) as u64;
    let meta = format!(
        r#"{{"v":1,"t":"meta","ts":{ms},"id":"s1","cwd":"/work/demo","endpoint":"box","host":"{host}","model":"{MODEL}"}}"#
    );
    let usage = format!(
        r#"{{"v":1,"t":"usage","ts":{ms},"turn":1,"model":"{MODEL}","input":1000,"cached":400,"output":500,"reasoning":0,"window":32768}}"#
    );
    format!("{meta}\n{usage}\n")
}

fn write(tmp: &TempDir, rel: &str, text: &str) -> PathBuf {
    let path = tmp.path(rel);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    let mut file = std::fs::File::create(&path).expect("create");
    file.write_all(text.as_bytes()).expect("write");
    path
}

fn tracker(tmp: &TempDir, catalog: Catalog) -> Tracker {
    Tracker::new(
        vec![Root {
            dir: tmp.path("agent/sessions"),
            channel: NOTCHLING_AGENT,
        }],
        Some(tmp.path("data")),
        Some(tmp.path("account-log.json")),
        Arc::new(catalog),
    )
    .with_zone(utc)
}

fn priced_catalog(tmp: &TempDir) -> Catalog {
    let path = write(
        tmp,
        "catalog.json",
        r#"{"notchling":{"prices":[{"match":"qwen3.5-9b","input":1.0,"output":2.0,"cacheRead":0.5}]}}"#,
    );
    Catalog::load(&path)
}

#[test]
fn a_priced_model_costs_its_tokens() {
    let tmp = TempDir::new("cost-agent-priced");
    let catalog = priced_catalog(&tmp);
    let mut t = tracker(&tmp, catalog);
    write(
        &tmp,
        "agent/sessions/2026/12/05/s1.jsonl",
        &transcript("10.0.0.5"),
    );
    assert!(t.refresh(NOW));
    let ranged = t.ranged(NOW);
    let summary = &ranged.overall[&Window::Days(30)];
    assert!((summary.today - 0.0018).abs() < 1e-9, "{}", summary.today);
    assert!(summary.unpriced.is_empty());
    assert!(summary.self_hosted.is_empty());
}

#[test]
fn a_model_with_no_price_on_a_tailscale_endpoint_is_self_hosted() {
    let tmp = TempDir::new("cost-agent-tailscale");
    let mut t = tracker(&tmp, Catalog::built_in());
    write(
        &tmp,
        "agent/sessions/2026/12/05/s1.jsonl",
        &transcript("workflow-gpu.tailaa5b8f.ts.net"),
    );
    assert!(t.refresh(NOW));
    let ranged = t.ranged(NOW);
    let summary = &ranged.overall[&Window::Days(30)];
    assert!(summary.today.abs() < 1e-12);
    assert_eq!(summary.unpriced, vec![MODEL.to_string()]);
    assert_eq!(summary.self_hosted, vec![MODEL.to_string()]);
}

#[test]
fn a_model_with_no_price_on_a_public_endpoint_has_no_price() {
    let tmp = TempDir::new("cost-agent-public");
    let mut t = tracker(&tmp, Catalog::built_in());
    write(
        &tmp,
        "agent/sessions/2026/12/05/s1.jsonl",
        &transcript("api.example.com"),
    );
    assert!(t.refresh(NOW));
    let ranged = t.ranged(NOW);
    let summary = &ranged.overall[&Window::Days(30)];
    assert_eq!(summary.unpriced, vec![MODEL.to_string()]);
    assert!(summary.self_hosted.is_empty());
}

#[test]
fn the_same_transcript_read_twice_counts_once() {
    let tmp = TempDir::new("cost-agent-twice");
    let catalog = priced_catalog(&tmp);
    let mut t = tracker(&tmp, catalog);
    write(
        &tmp,
        "agent/sessions/2026/12/05/s1.jsonl",
        &transcript("10.0.0.5"),
    );
    t.refresh(NOW);
    t.refresh(NOW + 5.0);
    let ranged = t.ranged(NOW);
    let summary = &ranged.overall[&Window::Days(30)];
    assert!((summary.today - 0.0018).abs() < 1e-9, "{}", summary.today);
}

fn meta_line(fields: &str) -> String {
    let ms = (NOW * 1000.0) as u64;
    format!(
        r#"{{"v":1,"t":"meta","ts":{ms},"id":"s1","cwd":"/work/demo",{fields},"model":"{MODEL}"}}"#
    )
}

fn usage_line(turn: u32) -> String {
    let ms = (NOW * 1000.0) as u64;
    format!(
        r#"{{"v":1,"t":"usage","ts":{ms},"turn":{turn},"model":"{MODEL}","input":1000,"cached":400,"output":500,"reasoning":0,"window":32768}}"#
    )
}

fn append(path: &PathBuf, text: &str) {
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .expect("open");
    file.write_all(text.as_bytes()).expect("append");
}

#[test]
fn usage_lines_that_arrive_after_the_meta_keep_the_model_self_hosted() {
    let tmp = TempDir::new("cost-agent-incremental");
    let mut t = tracker(&tmp, Catalog::built_in());
    let path = write(
        &tmp,
        "agent/sessions/2026/12/05/s1.jsonl",
        &format!("{}\n", meta_line(r#""endpoint":"box","host":"10.0.0.5""#)),
    );
    t.refresh(NOW);
    append(&path, &format!("{}\n", usage_line(1)));
    assert!(t.refresh(NOW + 5.0));
    let ranged = t.ranged(NOW);
    let summary = &ranged.overall[&Window::Days(30)];
    assert_eq!(summary.unpriced, vec![MODEL.to_string()]);
    assert_eq!(summary.self_hosted, vec![MODEL.to_string()]);
}

#[test]
fn a_later_usage_line_does_not_make_a_public_model_self_hosted() {
    let tmp = TempDir::new("cost-agent-incremental-public");
    let mut t = tracker(&tmp, Catalog::built_in());
    let path = write(
        &tmp,
        "agent/sessions/2026/12/05/s1.jsonl",
        &format!(
            "{}\n{}\n",
            meta_line(r#""endpoint":"box","host":"api.example.com""#),
            usage_line(1)
        ),
    );
    t.refresh(NOW);
    append(&path, &format!("{}\n", usage_line(2)));
    assert!(t.refresh(NOW + 5.0));
    let ranged = t.ranged(NOW);
    let summary = &ranged.overall[&Window::Days(30)];
    assert_eq!(summary.unpriced, vec![MODEL.to_string()]);
    assert!(summary.self_hosted.is_empty());
}

#[test]
fn the_keyless_local_endpoint_is_self_hosted() {
    let tmp = TempDir::new("cost-agent-keyless");
    let mut t = tracker(&tmp, Catalog::built_in());
    write(
        &tmp,
        "agent/sessions/2026/12/05/s1.jsonl",
        &format!(
            "{}\n{}\n",
            meta_line(r#""endpoint":"local""#),
            usage_line(1)
        ),
    );
    assert!(t.refresh(NOW));
    let ranged = t.ranged(NOW);
    let summary = &ranged.overall[&Window::Days(30)];
    assert_eq!(summary.self_hosted, vec![MODEL.to_string()]);
}

#[test]
fn a_named_endpoint_without_a_host_says_nothing_about_self_hosting() {
    let object: serde_json::Value =
        serde_json::from_str(&meta_line(r#""endpoint":"box""#)).expect("json");
    match super::other::notchling::parse(&object) {
        Some(super::other::notchling::Event::Meta { local, .. }) => assert_eq!(local, None),
        _ => panic!("not a meta event"),
    }
    let keyless: serde_json::Value =
        serde_json::from_str(&meta_line(r#""endpoint":"local""#)).expect("json");
    match super::other::notchling::parse(&keyless) {
        Some(super::other::notchling::Event::Meta { local, .. }) => {
            assert_eq!(local, Some(true));
        }
        _ => panic!("not a meta event"),
    }
}

#[test]
fn hosts_on_this_mac_or_a_private_network_are_self_hosted() {
    for host in [
        "localhost",
        "127.0.0.1",
        "http://127.0.0.1:8080/v1",
        "[::1]",
        "10.1.2.3",
        "172.16.0.9",
        "172.31.255.1",
        "192.168.1.20",
        "fd12:3456::1",
        "100.64.0.1",
        "100.127.255.254",
        "workflow-gpu.tailaa5b8f.ts.net",
        "https://box.tailaa5b8f.ts.net:11434/v1",
    ] {
        assert!(self_hosted(host), "{host}");
    }
}

#[test]
fn public_hosts_are_not_self_hosted() {
    for host in [
        "api.openai.com",
        "8.8.8.8",
        "172.32.0.1",
        "172.15.0.1",
        "100.63.0.1",
        "100.128.0.1",
        "192.169.0.1",
        "2001:db8::1",
        "ts.net.example.com",
        "",
    ] {
        assert!(!self_hosted(host), "{host}");
    }
}
