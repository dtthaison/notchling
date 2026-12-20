#![cfg(unix)]

use crate::common;

use common::{home, notchling, scratch, Daemon};
use serde_json::{json, Value};
use std::path::Path;

const DEVICES: &str = include_str!("../../../engine/src/bridge/net/testdata/devices.swift.json");
const HOSTNAME: &str = "planted-tunnel.example";
const CLIENT_SECRET: &str = "planted-client-secret";

fn plant(root: &Path) {
    let bridge = root.join("AgentConsole").join("bridge");
    std::fs::create_dir_all(&bridge).unwrap();
    std::fs::write(bridge.join("devices.json"), DEVICES).unwrap();
    let access = json!({"enabled": true, "hostname": HOSTNAME,
        "teamDomain": "t.cloudflareaccess.com", "audience": "a", "clientId": "i",
        "clientSecret": CLIENT_SECRET});
    std::fs::write(bridge.join("access.json"), access.to_string()).unwrap();
}

fn run(root: &Path, home: &Path, args: &[&str]) -> (i32, Value, String) {
    let (code, out, err) = notchling(root, home, args);
    let value = serde_json::from_str(&out).unwrap_or(Value::Null);
    (code, value, format!("{out}{err}"))
}

fn assert_clean(text: &str) {
    for secret in [
        "iPhone",
        "Triết",
        "Pixel",
        "7d465b470b1a1015ae97b446fd018206",
        "97bd566dddc475723b573e019fb35474",
        "6D0F2A58-3B77",
        "9B3E7C14-2A60",
        HOSTNAME,
        CLIENT_SECRET,
        "cloudflareaccess",
    ] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
}

#[test]
fn a_shell_reads_the_bridge_with_no_name_token_or_secret() {
    let dir = scratch("bridge-reads-e2e");
    let root = dir.0.join("root");
    let home = home(&dir.0);
    plant(&root);
    let _daemon = Daemon::start(&root, &home).warmed(&root);

    let (code, out, text) = run(&root, &home, &["bridge", "devices", "--json"]);
    assert_eq!(code, 0, "{text}");
    assert_clean(&text);
    let devices = out["devices"].as_array().unwrap();
    assert_eq!(devices.len(), 2, "{out}");
    assert_eq!(devices[0]["tag"], "6d0f2a58");
    assert_eq!(devices[0]["kind"], "ios");
    assert_eq!(devices[1]["kind"], "android");
    assert_eq!(devices[1]["last_seen"], Value::Null);
    for device in devices {
        let mut keys: Vec<&str> = device
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            ["kind", "last_seen", "paired", "paired_at", "tag"],
            "{device}"
        );
    }

    let (code, out, text) = run(&root, &home, &["bridge", "status", "--json"]);
    assert_eq!(code, 0, "{text}");
    assert_clean(&text);
    assert_eq!(out["state"], "off", "{out}");
    assert!(out.get("fingerprint").is_none(), "{out}");

    let (code, out, text) = run(&root, &home, &["bridge", "tunnel", "--json"]);
    assert_eq!(code, 0, "{text}");
    assert_clean(&text);
    assert_eq!(out["enabled"], true, "{out}");
    assert_eq!(out["configured"], true, "{out}");
    assert!(out.get("hostname").is_none(), "{out}");
}

#[test]
fn bridge_takes_one_known_read() {
    let dir = scratch("bridge-reads-e2e-usage");
    let root = dir.0.join("root");
    let home = home(&dir.0);
    for args in [
        vec!["bridge", "--json"],
        vec!["bridge", "pair", "--json"],
        vec!["bridge", "status", "devices", "--json"],
        vec!["bridge", "status", "--nope", "--json"],
    ] {
        let (code, _, text) = run(&root, &home, &args);
        assert_eq!(code, 2, "{args:?} {text}");
    }
}
