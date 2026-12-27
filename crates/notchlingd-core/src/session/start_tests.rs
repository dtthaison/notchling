use super::*;
use crate::catalog_ops_tests::seeded;
use notchling_engine::catalog::LiveModel;
use notchling_engine::contract::{Capability, Kind, Registry};

const LINE: &str = "fix the billing tests\nthen push";

struct Case {
    tool: ToolId,
    starts: &'static str,
    session: &'static str,
}

fn case(tool: ToolId) -> Case {
    let (starts, session) = match tool {
        ToolId::Claude => (ops::SESSION_NEW, "job-new"),
        ToolId::Codex => (ops::CODEX_SEND, "codex:new-1"),
        ToolId::Antigravity => (ops::AGY_SEND, "agy:new-1"),
        ToolId::Notchling => (ops::SESSION_NEW, "notchling:new-1"),
    };
    Case {
        tool,
        starts,
        session,
    }
}

fn cases() -> Vec<Case> {
    ToolId::PROVIDERS.into_iter().map(case).collect()
}

fn args(tool: ToolId) -> Value {
    let mut args = json!({"folder": "/work/a", "tool": tool.name(), "message": LINE});
    if tool == ToolId::Notchling {
        args["endpoint"] = json!("gpu");
        args["model"] = json!("qwen3");
    }
    args
}

fn with(tool: ToolId, key: &str, value: Value) -> Value {
    let mut args = args(tool);
    args[key] = value;
    args
}

fn begun(r: &Rig) -> Vec<(String, Value)> {
    let calls = r.calls.lock().unwrap().clone();
    calls
        .into_iter()
        .filter(|(op, args)| {
            op == ops::SESSION_NEW
                || ((op == ops::CODEX_SEND || op == ops::AGY_SEND) && args["check"].is_null())
        })
        .collect()
}

fn delivered(r: &Rig) -> usize {
    let ran = r.ops_run();
    let sends = ran.iter().filter(|op| *op == ops::SESSION_SEND).count();
    let first = begun(r);
    sends
        + first
            .iter()
            .filter(|(_, a)| a["text"] == json!(LINE))
            .count()
}

fn fact_lines(reply: &Value) -> Vec<String> {
    let facts = reply["request"]["facts"].as_array().unwrap();
    facts
        .iter()
        .filter_map(|f| f["line"].as_str().map(str::to_string))
        .collect()
}

#[test]
fn every_tool_the_contract_calls_native_starts_once_after_the_yes() {
    let registry = Registry::standard();
    for c in cases() {
        let word = c.tool.name();
        let kind = registry.support(c.tool, Capability::SessionNewAgent).kind();
        assert_eq!(kind, Kind::Native, "{word}");
        let r = rig(&format!("starts-{word}"));
        r.dir.trusted.lock().unwrap().insert("/work/a".to_string());
        let reply = r.call(ops::SESSION_START, args(c.tool)).unwrap();
        let id = r.card_of(&reply);
        assert!(begun(&r).is_empty(), "{word}: asking starts nothing");
        let row = r.allow(&id, "mac");
        assert_eq!(row.state.as_str(), "applied", "{word}");
        let result = row.result.unwrap();
        assert_eq!(result["session"], c.session, "{word}");
        assert_eq!(result["tool"], word);
        assert_eq!(result["started"], true);
        assert_eq!(result["messageQueued"], true, "{word}");
        let began = begun(&r);
        assert_eq!(began.len(), 1, "{word}: {began:?}");
        assert_eq!(began[0].0, c.starts, "{word}");
        assert_eq!(delivered(&r), 1, "{word}: the message goes once");
        let owned = r.asks.children().owned_by("parent", c.session);
        assert_eq!(owned.expect(word).tool, word);
    }
}

#[test]
fn a_no_starts_no_tool() {
    for c in cases() {
        let word = c.tool.name();
        let r = rig(&format!("starts-no-{word}"));
        let id = r.card_of(&r.call(ops::SESSION_START, args(c.tool)).unwrap());
        r.consent.decide(&id, false, None, "mac", None).unwrap();
        let row = r.consent.wait_for(&id, Duration::from_secs(5)).unwrap();
        assert_eq!(row.state.as_str(), "denied", "{word}");
        assert!(begun(&r).is_empty(), "{word}");
        assert!(r.asks.children().owned_by("parent", c.session).is_none());
    }
}

#[test]
fn the_card_shows_the_tool_the_folder_and_the_whole_first_message() {
    for c in cases() {
        let word = c.tool.name();
        let r = rig(&format!("starts-card-{word}"));
        let reply = r.call(ops::SESSION_START, args(c.tool)).unwrap();
        let id = r.card_of(&reply);
        let first = &reply["request"]["facts"][0];
        assert_eq!(first["line"], "consent-session-start");
        assert_eq!(first["args"]["tool"], word);
        assert_eq!(first["args"]["folder"], "/work/a");
        let row = r.consent.store().get(&id).unwrap().unwrap();
        assert_eq!(row.change["message"], LINE, "{word}");
    }
}

#[test]
fn the_same_key_never_starts_a_second_session() {
    for c in cases() {
        let word = c.tool.name();
        let r = rig(&format!("starts-key-{word}"));
        let keyed = with(c.tool, "consent", json!({"key": "k1"}));
        let id = r.card_of(&r.call(ops::SESSION_START, keyed.clone()).unwrap());
        let again = r.call(ops::SESSION_START, keyed.clone()).unwrap();
        assert_eq!(again["request"]["id"], json!(id), "{word}");
        assert_eq!(r.cards(), 1, "{word}");
        r.allow(&id, "mac");
        let after = r.call(ops::SESSION_START, keyed).unwrap();
        assert_eq!(after["request"]["id"], json!(id), "{word}");
        assert_eq!(after["request"]["result"]["session"], c.session, "{word}");
        assert_eq!(begun(&r).len(), 1, "{word}");
        assert_eq!(delivered(&r), 1, "{word}");
    }
}

#[test]
fn the_same_key_for_another_tool_is_refused() {
    let r = rig("starts-key-other");
    let key = json!({"key": "k1"});
    let codex = with(ToolId::Codex, "consent", key.clone());
    r.card_of(&r.call(ops::SESSION_START, codex).unwrap());
    let agy = with(ToolId::Antigravity, "consent", key);
    let e = r.call(ops::SESSION_START, agy).unwrap_err();
    assert_eq!(reason(&e), "key_reused");
    assert_eq!(r.cards(), 1);
}

#[test]
fn a_daemon_restart_between_the_yes_and_the_start_never_starts_twice() {
    for c in cases() {
        let word = c.tool.name();
        let r = rig(&format!("starts-restart-{word}"));
        let keyed = with(c.tool, "consent", json!({"key": "k1"}));
        let id = r.card_of(&r.call(ops::SESSION_START, keyed.clone()).unwrap());
        let (consent, starts) = (r.consent.clone(), c.starts);
        *r.during.lock().unwrap() = Some(Box::new(move |op| {
            if op == starts {
                let now = consent.now();
                consent.store().restart(now).unwrap();
            }
            None
        }));
        let _ = r.consent.decide(&id, true, None, "mac", None);
        let row = r.consent.wait_for(&id, Duration::from_secs(5)).unwrap();
        assert_eq!(row.state.as_str(), "withdrawn", "{word}");
        let again = r.call(ops::SESSION_START, keyed).unwrap();
        assert_eq!(again["request"]["id"], json!(id), "{word}");
        assert_eq!(again["request"]["state"], "withdrawn", "{word}");
        assert_eq!(r.cards(), 0, "{word}: the retry asks nothing new");
        assert_eq!(begun(&r).len(), 1, "{word}: {:?}", begun(&r));
    }
}

#[test]
fn a_model_the_tool_does_not_list_is_refused_before_the_card() {
    for c in cases() {
        let word = c.tool.name();
        let r = rig(&format!("starts-model-{word}"));
        let (kept, catalog) = seeded(&format!("starts-model-{word}"), &[], None);
        let listed = LiveModel {
            id: "m1".to_string(),
            ..LiveModel::default()
        };
        catalog.store_live(ToolId::Antigravity, &[listed]);
        kept.write(
            "codex/models_cache.json",
            r#"{"models":[{"slug":"m1","visibility":"list"}]}"#,
        );
        *r.dir.catalog.lock().unwrap() = Some(catalog);
        let asked = with(c.tool, "model", json!("no-such-model-9"));
        let e = r.call(ops::SESSION_START, asked).unwrap_err();
        assert_eq!(e.code, ErrorCode::BadRequest, "{word}");
        assert_eq!(reason(&e), "bad_value", "{word}");
        assert_eq!(r.cards(), 0, "{word}");
        assert!(begun(&r).is_empty(), "{word}");
    }
}

#[test]
fn a_tool_that_is_not_installed_is_refused_before_the_card() {
    for tool in [ToolId::Codex, ToolId::Antigravity] {
        let word = tool.name();
        let r = rig(&format!("starts-missing-{word}"));
        *r.during.lock().unwrap() = Some(Box::new(|op| {
            (op == ops::CODEX_SEND || op == ops::AGY_SEND).then(|| {
                ApiError::new(ErrorCode::Failed, "Install it first").with_reason("not_installed")
            })
        }));
        let e = r.call(ops::SESSION_START, args(tool)).unwrap_err();
        assert_eq!(reason(&e), "not_installed", "{word}");
        assert_eq!(e.message, "Install it first");
        assert_eq!(r.cards(), 0, "{word}");
    }
}

#[test]
fn only_claude_code_trusts_the_folder_on_the_yes() {
    for c in cases() {
        let word = c.tool.name();
        let r = rig(&format!("starts-trust-{word}"));
        r.fail_new_once
            .store(c.tool == ToolId::Claude, Ordering::SeqCst);
        let reply = r.call(ops::SESSION_START, args(c.tool)).unwrap();
        let id = r.card_of(&reply);
        let said = fact_lines(&reply).contains(&"consent-session-trusts".to_string());
        assert_eq!(said, c.tool == ToolId::Claude, "{word}");
        assert_eq!(r.allow(&id, "mac").state.as_str(), "applied", "{word}");
        let ran = r.ops_run();
        let trusted = ran.iter().any(|op| op == ops::FOLDER_TRUST);
        assert_eq!(trusted, said, "{word}: nothing is trusted unsaid");
    }
}

#[test]
fn a_tool_that_needs_a_first_message_is_refused_without_one() {
    for tool in [ToolId::Codex, ToolId::Antigravity] {
        let r = rig(&format!("starts-empty-{}", tool.name()));
        let bare = json!({"folder": "/work/a", "tool": tool.name()});
        let e = r.call(ops::SESSION_START, bare).unwrap_err();
        assert_eq!(e.code, ErrorCode::BadRequest);
        assert_eq!(reason(&e), "usage");
        assert!(e.message.contains("first message"), "{}", e.message);
        assert_eq!(r.cards(), 0);
        assert!(r.ops_run().is_empty());
    }
}

#[test]
fn a_part_a_tool_does_not_take_is_a_usage_error() {
    let r = rig("starts-parts");
    for (tool, key, value) in [
        (ToolId::Claude, "effort", json!("high")),
        (ToolId::Claude, "endpoint", json!("gpu")),
        (ToolId::Codex, "mode", json!("plan")),
        (ToolId::Codex, "terminal", json!(true)),
        (ToolId::Antigravity, "endpoint", json!("gpu")),
    ] {
        let e = r.call(ops::SESSION_START, with(tool, key, value));
        assert_eq!(reason(&e.unwrap_err()), "usage", "{} {key}", tool.name());
    }
    assert_eq!(r.cards(), 0);
}

#[test]
fn an_effort_is_on_the_card_and_reaches_the_tool() {
    for tool in [ToolId::Codex, ToolId::Antigravity] {
        let r = rig(&format!("starts-effort-{}", tool.name()));
        let asked = with(tool, "effort", json!("high"));
        let reply = r.call(ops::SESSION_START, asked).unwrap();
        assert!(fact_lines(&reply).contains(&"consent-session-effort".to_string()));
        let id = r.card_of(&reply);
        r.allow(&id, "mac");
        assert_eq!(begun(&r)[0].1["effort"], "high");
    }
    let r = rig("starts-effort-notchling");
    let asked = with(ToolId::Notchling, "effort", json!("high"));
    let id = r.card_of(&r.call(ops::SESSION_START, asked).unwrap());
    r.allow(&id, "mac");
    assert_eq!(
        r.ops_run(),
        [ops::SESSION_NEW, ops::AGENT_SET_OPTION, ops::SESSION_SEND]
    );
}

#[test]
fn a_message_grant_never_starts_a_session() {
    for c in cases() {
        let word = c.tool.name();
        let r = rig(&format!("starts-grant-{word}"));
        let said = r
            .call(ops::SESSION_SAY, json!({"id": "other", "text": TEXT}))
            .unwrap();
        let app = Caller {
            tier: Tier::App,
            client: ClientKind::App,
            peer: None,
            pid: None,
        };
        let card = r.card_of(&said);
        let yes = json!({"consentId": card, "decision": "allow", "for": "8h"});
        r.consent.call(&app, ops::CONSENT_ANSWER, &yes).unwrap();
        r.consent.wait_for(&card, Duration::from_secs(5)).unwrap();
        r.card_of(&r.call(ops::SESSION_START, args(c.tool)).unwrap());
        assert!(begun(&r).is_empty(), "{word}");
    }
}

#[path = "start_card_tests.rs"]
mod card;
#[path = "start_retry_tests.rs"]
mod retry;
