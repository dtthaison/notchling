use super::*;

fn start(r: &Rig, extra: Value) -> Result<Value, ApiError> {
    let mut args = json!({"folder": "/work/a", "tool": "agent"});
    if let (Some(into), Some(from)) = (args.as_object_mut(), extra.as_object()) {
        into.extend(from.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    r.call(ops::SESSION_START, args)
}

fn lines(reply: &Value) -> Vec<String> {
    reply["request"]["facts"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["line"].as_str().map(str::to_string))
        .collect()
}

#[test]
fn an_agent_start_shows_the_endpoint_model_and_mode_and_runs_session_new_when_allowed() {
    let r = rig("agent-start");
    let reply = start(
        &r,
        json!({"endpoint": "gpu", "model": "qwen3", "mode": "edits"}),
    )
    .unwrap();
    let id = r.card_of(&reply);
    assert!(r.ops_run().is_empty(), "asking runs nothing");
    assert_eq!(
        lines(&reply),
        [
            "consent-session-start",
            "consent-session-endpoint",
            "consent-session-model",
            "consent-session-mode",
            "consent-session-untrusted",
            "consent-session-child"
        ]
    );
    let facts = &reply["request"]["facts"];
    assert_eq!(facts[0]["args"]["tool"], "notchling");
    assert_eq!(
        facts[1]["args"],
        json!({"endpoint": "gpu", "host": "gpu.example"})
    );
    assert_eq!(facts[2]["args"]["model"], "qwen3");
    assert_eq!(facts[3]["args"]["mode"], "edits");
    let done = r.allow(&id, "mac");
    assert_eq!(done.state.as_str(), "applied");
    let calls = r.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, ops::SESSION_NEW);
    assert_eq!(
        calls[0].1,
        json!({"folder": "/work/a", "tool": "notchling", "endpoint": "gpu",
            "model": "qwen3", "mode": "edits"})
    );
}

#[test]
fn the_mode_defaults_to_ask() {
    let r = rig("agent-default-mode");
    let reply = start(&r, json!({"endpoint": "gpu", "model": "llama"})).unwrap();
    assert_eq!(reply["request"]["facts"][3]["args"]["mode"], "ask");
}

#[test]
fn an_agent_start_is_refused_for_an_unknown_endpoint_model_or_mode() {
    let r = rig("agent-bad");
    for extra in [
        json!({"endpoint": "nowhere", "model": "qwen3"}),
        json!({"endpoint": "gpu", "model": "gpt-9"}),
        json!({"endpoint": "gpu", "model": "qwen3", "mode": "yolo"}),
        json!({"model": "qwen3"}),
        json!({"endpoint": "gpu"}),
        json!({"endpoint": "gpu", "model": "qwen3", "effort": "high"}),
        json!({"endpoint": "gpu", "model": "qwen3", "message": "hello"}),
    ] {
        let e = start(&r, extra.clone()).unwrap_err();
        assert_eq!(e.code, ErrorCode::BadRequest, "{extra}");
    }
    assert_eq!(r.cards(), 0);
}

#[test]
fn full_mode_and_the_permission_skipping_keys_are_never_for_an_agent() {
    let r = rig("agent-never");
    let full = start(
        &r,
        json!({"endpoint": "gpu", "model": "qwen3", "mode": "full"}),
    )
    .unwrap_err();
    assert_eq!(full.code, ErrorCode::Forbidden);
    assert_eq!(reason(&full), "never");
    for key in SKIP_KEYS {
        let mut extra = json!({"endpoint": "gpu", "model": "qwen3"});
        extra[key] = json!(true);
        let e = start(&r, extra).unwrap_err();
        assert_eq!(e.code, ErrorCode::Forbidden, "{key}");
        assert_eq!(reason(&e), "never");
    }
    assert_eq!(r.cards(), 0);
}

#[test]
fn an_agent_start_never_asks_to_trust_the_folder() {
    let r = rig("agent-trust");
    let reply = start(&r, json!({"endpoint": "gpu", "model": "qwen3"})).unwrap();
    assert!(!lines(&reply).contains(&"consent-session-trusts".to_string()));
}

#[test]
fn an_agent_start_in_an_untrusted_folder_says_it_runs_without_project_files_and_never_trusts() {
    let r = rig("agent-untrusted");
    let reply = start(&r, json!({"endpoint": "gpu", "model": "qwen3"})).unwrap();
    assert!(lines(&reply).contains(&"consent-session-untrusted".to_string()));
    assert_eq!(reply["request"]["facts"][0]["args"]["tool"], "notchling");
    r.dir.trusted.lock().unwrap().insert("/work/a".to_string());
    let trusted = start(&r, json!({"endpoint": "gpu", "model": "qwen3"})).unwrap();
    assert!(!lines(&trusted).contains(&"consent-session-untrusted".to_string()));
    assert!(!lines(&trusted).contains(&"consent-session-trusts".to_string()));
}

#[test]
fn the_agent_word_and_the_notchling_word_name_the_same_tool() {
    assert_eq!(tool_word("agent"), Some("notchling"));
    assert_eq!(tool_word("notchling"), Some("notchling"));
}

#[test]
fn a_dry_run_of_an_agent_start_reports_the_card_and_acts_on_nothing() {
    let r = rig("agent-dry");
    let reply = start(
        &r,
        json!({"endpoint": "gpu", "model": "qwen3", "dryRun": true}),
    )
    .unwrap();
    assert_eq!(reply["would"], "ask");
    assert_eq!(reply["change"]["endpoint"], "gpu");
    assert_eq!(r.cards(), 0);
    assert!(r.ops_run().is_empty());
}

fn listed(host: &str, models: &[&str]) -> Option<Listed> {
    Some(Listed {
        name: "gpu".to_string(),
        host: host.to_string(),
        models: models.iter().map(|m| m.to_string()).collect(),
    })
}

fn withdrawn_after(tag: &str, now: Option<Listed>) {
    let r = rig(tag);
    let reply = start(&r, json!({"endpoint": "gpu", "model": "qwen3"})).unwrap();
    let id = r.card_of(&reply);
    *r.dir.endpoint_now.lock().unwrap() = Some(now);
    let _ = r.consent.decide(&id, true, None, "mac", None);
    let row = r.consent.wait_for(&id, Duration::from_secs(5)).unwrap();
    assert_eq!(row.state.as_str(), "withdrawn", "{tag}");
    assert!(r.ops_run().is_empty(), "{tag}");
    assert!(r.calls.lock().unwrap().is_empty(), "{tag}");
}

#[test]
fn an_agent_start_is_withdrawn_when_its_endpoint_is_removed() {
    withdrawn_after("agent-removed", None);
}

#[test]
fn an_agent_start_is_withdrawn_when_its_endpoint_moved_to_another_host() {
    withdrawn_after("agent-moved", listed("elsewhere.example", &["qwen3"]));
}

#[test]
fn an_agent_start_is_withdrawn_when_its_model_was_dropped() {
    withdrawn_after("agent-dropped", listed("gpu.example", &["llama"]));
}

#[test]
fn an_agent_start_still_runs_when_its_endpoint_is_unchanged() {
    let r = rig("agent-same");
    let reply = start(&r, json!({"endpoint": "gpu", "model": "qwen3"})).unwrap();
    let id = r.card_of(&reply);
    *r.dir.endpoint_now.lock().unwrap() = Some(listed("gpu.example", &["qwen3", "other"]));
    assert_eq!(r.allow(&id, "mac").state.as_str(), "applied");
}

fn defaults(endpoint: Option<&str>, mode: Option<&str>) -> Defaults {
    Defaults::of(endpoint, mode)
}

#[test]
fn a_start_without_an_endpoint_or_mode_uses_the_defaults() {
    let r = rig("agent-defaults");
    *r.dir.defaults.lock().unwrap() = defaults(Some("gpu"), Some("edits"));
    let reply = start(&r, json!({"model": "qwen3"})).unwrap();
    let id = r.card_of(&reply);
    let facts = &reply["request"]["facts"];
    assert_eq!(facts[1]["args"]["endpoint"], "gpu");
    assert_eq!(facts[3]["args"]["mode"], "edits");
    r.allow(&id, "mac");
    let calls = r.calls.lock().unwrap().clone();
    assert_eq!(
        calls[0].1,
        json!({"folder": "/work/a", "tool": "notchling", "endpoint": "gpu",
            "model": "qwen3", "mode": "edits"})
    );
}

#[test]
fn what_the_caller_names_wins_over_the_defaults() {
    let r = rig("agent-defaults-win");
    *r.dir.defaults.lock().unwrap() = defaults(Some("other"), Some("edits"));
    let reply = start(
        &r,
        json!({"endpoint": "gpu", "model": "llama", "mode": "plan"}),
    )
    .unwrap();
    let facts = &reply["request"]["facts"];
    assert_eq!(facts[1]["args"]["endpoint"], "gpu");
    assert_eq!(facts[3]["args"]["mode"], "plan");
    let id = r.card_of(&reply);
    r.allow(&id, "mac");
    let calls = r.calls.lock().unwrap().clone();
    assert_eq!(calls[0].1["endpoint"], "gpu");
    assert_eq!(calls[0].1["mode"], "plan");
}

#[test]
fn a_default_endpoint_that_is_not_saved_is_a_plain_error() {
    let r = rig("agent-defaults-stale");
    *r.dir.defaults.lock().unwrap() = defaults(Some("gone"), None);
    let e = start(&r, json!({"model": "qwen3"})).unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    assert_eq!(reason(&e), "bad_value");
    assert!(e.message.contains("The default endpoint gone is not saved"));
    assert_eq!(r.cards(), 0);
    let named = start(&r, json!({"endpoint": "gone", "model": "qwen3"})).unwrap_err();
    assert!(named.message.contains("There is no endpoint named gone"));
}

#[test]
fn full_is_never_a_default_mode() {
    let r = rig("agent-defaults-full");
    *r.dir.defaults.lock().unwrap() = defaults(Some("gpu"), Some("full"));
    let reply = start(&r, json!({"model": "qwen3"})).unwrap();
    assert_eq!(reply["request"]["facts"][3]["args"]["mode"], "ask");
}

#[test]
fn session_start_takes_the_tools_the_contract_calls_native_and_refuses_the_rest() {
    use notchling_engine::contract::{Capability, Kind, Registry, Tool};
    let registry = Registry::standard();
    for (tool, word, extra) in [
        (Tool::Claude, "claude", json!({})),
        (Tool::Codex, "codex", json!({})),
        (Tool::Antigravity, "agy", json!({})),
        (
            Tool::Notchling,
            "agent",
            json!({"endpoint": "gpu", "model": "qwen3"}),
        ),
    ] {
        let r = rig(&format!("agent-contract-{word}"));
        let native = registry.support(tool, Capability::SessionNewAgent).kind() == Kind::Native;
        let mut args = json!({"folder": "/work/a", "tool": word});
        args.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let answer = r.call(ops::SESSION_START, args);
        if native {
            let reply = answer.unwrap_or_else(|e| panic!("{word}: {}", e.message));
            let id = r.card_of(&reply);
            assert!(r.ops_run().is_empty(), "{word}: asking runs nothing");
            r.allow(&id, "mac");
            let calls = r.calls.lock().unwrap().clone();
            assert_eq!(calls.len(), 1, "{word}");
            assert_eq!(calls[0].0, ops::SESSION_NEW, "{word}");
        } else {
            let e = answer.expect_err(word);
            assert_eq!(reason(&e), "not_yet", "{word}");
            assert_eq!(r.cards(), 0, "{word}");
        }
    }
}
