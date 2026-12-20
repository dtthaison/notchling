use crate::acting_ops_tests::FakeRoom;
use crate::daemon::FirstScan;
use crate::daemon_wiring::{Ops, Wired};
use crate::layout::Layout;
use notchling_local_api::{ops, Caller, ClientKind, Handler, OpSpec, Tier};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const DEVICES: &str = include_str!("../../../engine/src/bridge/net/testdata/devices.swift.json");
const HOSTNAME: &str = "planted-tunnel.example";
const CLIENT_SECRET: &str = "planted-client-secret";

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn rig(tag: &str) -> (Root, Wired, Ops) {
    let root = std::env::temp_dir().join(format!("nl-bridge-reads-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let bridge = root.join("AgentConsole").join("bridge");
    std::fs::create_dir_all(&bridge).unwrap();
    std::fs::write(bridge.join("devices.json"), DEVICES).unwrap();
    let access = json!({"enabled": true, "hostname": HOSTNAME,
        "teamDomain": "t.cloudflareaccess.com", "audience": "a", "clientId": "i",
        "clientSecret": CLIENT_SECRET});
    std::fs::write(bridge.join("access.json"), access.to_string()).unwrap();
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    let sessions = Arc::new(Mutex::new(json!([])));
    let wired = Wired::build(
        &layout,
        sessions.clone(),
        Arc::new(FakeRoom::default()),
        (0, 0),
    );
    let ops = wired.ops(&layout, sessions, FirstScan::open(), Duration::ZERO);
    (Root(root), wired, ops)
}

fn caller(tier: Tier) -> Caller {
    Caller {
        tier,
        client: if tier == Tier::App {
            ClientKind::App
        } else {
            ClientKind::Cli
        },
        peer: None,
        pid: None,
    }
}

fn read(ops: &Ops, tier: Tier, op: &str) -> Value {
    ops.call(&caller(tier), op, &json!({}))
        .unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

#[test]
fn the_three_bridge_reads_are_agent_reads_and_the_rest_stay_the_apps() {
    let (_root, wired, ops) = rig("tiers");
    for op in [
        ops::BRIDGE_STATUS,
        ops::BRIDGE_DEVICES,
        ops::BRIDGE_TUNNEL_STATUS,
    ] {
        assert_eq!(ops.spec(op), Some(OpSpec::AGENT_READ), "{op}");
    }
    for op in [
        ops::BRIDGE_SET,
        ops::BRIDGE_PAIR_BEGIN,
        ops::BRIDGE_PAIR_ANSWER,
        ops::BRIDGE_REVOKE,
    ] {
        assert_eq!(ops.spec(op), Some(OpSpec::APP), "{op}");
    }
    wired.close();
}

#[test]
fn an_agent_reads_each_op_without_a_name_token_or_hostname() {
    let (_root, wired, ops) = rig("agent");
    let devices = read(&ops, Tier::Agent, ops::BRIDGE_DEVICES);
    let status = read(&ops, Tier::Agent, ops::BRIDGE_STATUS);
    let tunnel = read(&ops, Tier::Agent, ops::BRIDGE_TUNNEL_STATUS);
    for reply in [&devices, &status, &tunnel] {
        let text = reply.to_string();
        for secret in [
            "iPhone",
            "Pixel",
            "7d465b470b1a1015ae97b446fd018206",
            "97bd566dddc475723b573e019fb35474",
            "6D0F2A58-3B77",
            HOSTNAME,
            CLIENT_SECRET,
        ] {
            assert!(!text.contains(secret), "{secret} in {text}");
        }
    }
    assert_eq!(devices["devices"][0]["tag"], "6d0f2a58");
    assert_eq!(devices["devices"][1]["kind"], "android");
    assert_eq!(status["state"], "off");
    assert!(status.get("fingerprint").is_none(), "{status}");
    assert_eq!(tunnel["enabled"], true);
    assert!(tunnel.get("hostname").is_none(), "{tunnel}");
    wired.close();
}

#[test]
fn the_app_still_gets_the_whole_reply() {
    let (_root, wired, ops) = rig("app");
    let devices = read(&ops, Tier::App, ops::BRIDGE_DEVICES);
    assert_eq!(devices["devices"][0]["name"], "iPhone của Triết");
    assert_eq!(
        devices["devices"][0]["id"],
        "6D0F2A58-3B77-4C0E-9A41-5E8B1C7D2F90"
    );
    let status = read(&ops, Tier::App, ops::BRIDGE_STATUS);
    assert!(status.get("fingerprint").is_some(), "{status}");
    let tunnel = read(&ops, Tier::App, ops::BRIDGE_TUNNEL_STATUS);
    assert_eq!(tunnel["hostname"], HOSTNAME);
    wired.close();
}
