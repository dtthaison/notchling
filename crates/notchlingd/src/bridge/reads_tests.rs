use super::*;

const NAME: &str = "Planted Phone of Someone";
const TOKEN: &str = "planted-token-7d465b470b1a1015";
const PUSH: &str = "planted-push-id-0c5d7a9b";
const ADDRESS: &str = "192.168.77.31";
const FINGERPRINT: &str = "AB:CD:planted-fingerprint";

fn planted_devices() -> Value {
    json!({"devices": [
        {"id": "6D0F2A58-3B77-4C0E-9A41-5E8B1C7D2F90", "name": NAME, "platform": "ios",
         "paired_at": 1_759_393_800_000_i64, "last_seen": 1_762_550_045_000_i64,
         "token": TOKEN, "tokenHash": TOKEN, "pushId": PUSH, "address": ADDRESS, "key": TOKEN},
        {"id": "9B3E7C14-2A60-4D85-8F1E-0C5D7A9B3E62", "name": "Pixel / work", "platform": "Plan 9 phone",
         "paired_at": 1_761_998_400_000_i64, "last_seen": null},
    ]})
}

fn assert_clean(text: &str) {
    for secret in [
        NAME,
        "Pixel / work",
        TOKEN,
        PUSH,
        ADDRESS,
        FINGERPRINT,
        "6D0F2A58-3B77",
        "Plan 9",
        "planted-tunnel.example",
        "planted-client-secret",
        "planted-code",
    ] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
}

#[test]
fn an_agent_sees_devices_by_tag_kind_and_dates_only() {
    let shown = shown(Tier::Agent, ops::BRIDGE_DEVICES, planted_devices());
    assert_clean(&shown.to_string());
    assert_eq!(
        shown,
        json!({"devices": [
            {"tag": "6d0f2a58", "kind": "ios", "paired": true,
             "paired_at": 1_759_393_800_000_i64, "last_seen": 1_762_550_045_000_i64},
            {"tag": "9b3e7c14", "kind": "other", "paired": true,
             "paired_at": 1_761_998_400_000_i64, "last_seen": null},
        ]})
    );
}

#[test]
fn the_tag_is_stable_and_short() {
    assert_eq!(tag("6D0F2A58-3B77-4C0E"), tag("6D0F2A58-3B77-4C0E"));
    assert_eq!(tag("6D0F2A58-3B77-4C0E").len(), TAG_LEN);
    assert_eq!(tag(""), "");
}

#[test]
fn an_agent_sees_the_status_without_fingerprint_or_error() {
    let on = json!({"state": "on", "port": 7311, "fingerprint": FINGERPRINT,
        "tunnelPort": 7312, "connections": 2, "code": "planted-code"});
    let shown_on = shown(Tier::Agent, ops::BRIDGE_STATUS, on);
    assert_eq!(
        shown_on,
        json!({"state": "on", "port": 7311, "tunnelPort": 7312, "connections": 2})
    );
    let failed = json!({"state": "failed", "port": null, "fingerprint": null,
        "error": format!("can't bind {ADDRESS}")});
    let shown_failed = shown(Tier::Agent, ops::BRIDGE_STATUS, failed);
    assert_eq!(shown_failed, json!({"state": "failed", "port": null}));
    assert_clean(&shown_failed.to_string());
}

#[test]
fn an_agent_sees_the_tunnel_without_its_hostname() {
    let tunnel = json!({"enabled": true, "configured": true, "connected": false,
        "last_connection": null, "listening": false, "hostname": "planted-tunnel.example",
        "clientSecret": "planted-client-secret"});
    let shown = shown(Tier::Agent, ops::BRIDGE_TUNNEL_STATUS, tunnel);
    assert_clean(&shown.to_string());
    assert_eq!(
        shown,
        json!({"enabled": true, "configured": true, "connected": false,
            "last_connection": null, "listening": false})
    );
}

#[test]
fn the_app_keeps_every_reply_whole() {
    for op in READS {
        let reply = json!({"devices": [{"name": NAME}], "hostname": "planted-tunnel.example",
            "fingerprint": FINGERPRINT});
        assert_eq!(shown(Tier::App, op, reply.clone()), reply, "{op}");
    }
}

#[test]
fn an_op_that_is_not_a_read_passes_through() {
    let reply = json!({"code": "planted-code"});
    assert_eq!(
        shown(Tier::Agent, ops::BRIDGE_PAIR_BEGIN, reply.clone()),
        reply
    );
    assert!(!is_read(ops::BRIDGE_SET));
}

#[test]
fn a_listed_key_keeps_only_a_plain_value() {
    let reply = serde_json::json!({
        "state": "listening on 10.0.0.7:8443",
        "port": {"host": "10.0.0.7"},
        "tunnelPort": 9443,
        "connections": [1],
    });
    let shown = super::for_agent(notchling_local_api::ops::BRIDGE_STATUS, &reply);
    assert_eq!(shown, serde_json::json!({"tunnelPort": 9443}));
    let reply = serde_json::json!({"state": "on", "last_connection": "2026-12-17T10:00:00Z"});
    let shown = super::for_agent(notchling_local_api::ops::BRIDGE_TUNNEL_STATUS, &reply);
    assert_eq!(shown, serde_json::json!({}));
}
