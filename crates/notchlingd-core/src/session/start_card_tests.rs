use super::*;

const ASKS: &str = "consent-session-asks";
const ACTS_ALONE: &str = "consent-session-acts-alone";
const NETWORK: &str = "consent-session-network";
const OFFLINE: &str = "consent-session-offline";
const OFFLINE_PLAN: &str = "consent-session-offline-plan";
const NETWORK_WHEN_ALLOWED: &str = "consent-session-network-when-allowed";
const REVIEWER: &str = "consent-session-reviewer";
const UNLISTED: &str = "consent-session-unlisted";
const FOR_GOOD: &str = "consent-session-remove-for-good";
const KEPT: &str = "consent-session-remove-kept";

fn link(r: &Rig, from: &str, to: &str) {
    let mut links = r.dir.links.lock().unwrap();
    links.insert(from.to_string(), to.to_string());
}

fn says(reply: &Value, line: &str) -> bool {
    fact_lines(reply).iter().any(|l| l == line)
}

fn answered(r: &Rig, id: &str) -> Consent {
    let _ = r.consent.decide(id, true, None, "mac", None);
    r.consent.wait_for(id, Duration::from_secs(5)).unwrap()
}

fn listing(r: &Rig, tag: &str) -> TempDir {
    let (kept, catalog) = seeded(tag, &[], None);
    let model = |id: &str, efforts: &[&str]| LiveModel {
        id: id.to_string(),
        efforts: efforts.iter().map(|e| e.to_string()).collect(),
        ..LiveModel::default()
    };
    catalog.store_live(
        ToolId::Antigravity,
        &[model("m1", &["low", "high"]), model("m2", &["low"])],
    );
    kept.write(
        "codex/models_cache.json",
        r#"{"models":[
            {"slug":"m1","visibility":"list","supported_reasoning_levels":[{"effort":"low"},{"effort":"high"}]},
            {"slug":"m2","visibility":"list","supported_reasoning_levels":[{"effort":"low"}]}]}"#,
    );
    *r.dir.catalog.lock().unwrap() = Some(catalog);
    kept
}

#[test]
fn a_linked_folder_is_shown_and_started_where_it_really_is() {
    for c in cases() {
        let word = c.tool.name();
        let r = rig(&format!("card-link-{word}"));
        link(&r, "/work/link", "/work/a");
        let asked = with(c.tool, "folder", json!("/work/link"));
        let reply = r.call(ops::SESSION_START, asked).unwrap();
        let shown = &reply["request"]["facts"][0]["args"]["folder"];
        assert_eq!(shown, "/work/a", "{word}");
        let id = r.card_of(&reply);
        assert_eq!(r.allow(&id, "mac").state.as_str(), "applied", "{word}");
        let began = begun(&r);
        let ran = &began[0].1;
        let folder = ran.get("folder").or_else(|| ran.get("draft_folder"));
        assert_eq!(folder, Some(&json!("/work/a")), "{word}");
        let child = r.asks.children().get(c.session).expect(word);
        assert_eq!(child.folder, "/work/a", "{word}");
    }
}

#[test]
fn a_link_into_another_organization_is_refused() {
    for c in cases() {
        let word = c.tool.name();
        let r = rig(&format!("card-border-{word}"));
        link(&r, "/work/link", "/work/b");
        let asked = with(c.tool, "folder", json!("/work/link"));
        let e = r.call(ops::SESSION_START, asked).unwrap_err();
        assert_eq!(reason(&e), "other_organization", "{word}");
        assert_eq!(r.cards(), 0, "{word}");
    }
}

#[test]
fn a_folder_that_leads_elsewhere_after_the_card_is_withdrawn() {
    for c in cases() {
        let word = c.tool.name();
        let r = rig(&format!("card-moved-{word}"));
        let id = r.card_of(&r.call(ops::SESSION_START, args(c.tool)).unwrap());
        link(&r, "/work/a", "/work/secrets");
        assert_eq!(answered(&r, &id).state.as_str(), "withdrawn", "{word}");
        assert!(begun(&r).is_empty(), "{word}");
    }
}

#[test]
fn the_card_says_whether_the_tool_asks_before_it_acts() {
    for c in cases() {
        let word = c.tool.name();
        let r = rig(&format!("card-asks-{word}"));
        let reply = r.call(ops::SESSION_START, args(c.tool)).unwrap();
        let alone = c.tool == ToolId::Codex;
        assert_eq!(says(&reply, ACTS_ALONE), alone, "{word}");
        assert_eq!(says(&reply, ASKS), !alone, "{word}");
        let held = c.tool == ToolId::Notchling;
        assert_eq!(says(&reply, NETWORK), !held, "{word}");
        assert_eq!(says(&reply, NETWORK_WHEN_ALLOWED), held, "{word}");
        assert!(!says(&reply, OFFLINE), "{word}");
        assert!(!says(&reply, REVIEWER), "{word}");
    }
}

#[test]
fn the_network_is_on_the_card_and_switched_later_withdraws_it() {
    for (on, line, other) in [(false, OFFLINE, NETWORK), (true, NETWORK, OFFLINE)] {
        let r = rig("card-network");
        r.network.store(on, Ordering::SeqCst);
        let reply = r.call(ops::SESSION_START, args(ToolId::Codex)).unwrap();
        assert!(says(&reply, line), "{on}");
        assert!(!says(&reply, other), "{on}");
        let id = r.card_of(&reply);
        r.network.store(!on, Ordering::SeqCst);
        assert_eq!(answered(&r, &id).state.as_str(), "withdrawn", "{on}");
        assert!(begun(&r).is_empty(), "{on}");
    }
}

#[test]
fn a_mode_says_who_decides_and_what_the_network_does() {
    for (mode, asks, network) in [
        ("plan", ASKS, OFFLINE_PLAN),
        ("ask", ASKS, NETWORK_WHEN_ALLOWED),
        ("edits", ASKS, NETWORK_WHEN_ALLOWED),
        ("auto", REVIEWER, NETWORK_WHEN_ALLOWED),
    ] {
        if cfg!(windows) && mode == "auto" {
            continue;
        }
        let r = rig("card-mode");
        *r.dir.defaults.lock().unwrap() = Defaults::of(None, Some(mode));
        let reply = r.call(ops::SESSION_START, args(ToolId::Notchling)).unwrap();
        for line in [ASKS, REVIEWER, ACTS_ALONE] {
            assert_eq!(says(&reply, line), line == asks, "{mode} {line}");
        }
        for line in [NETWORK, OFFLINE, OFFLINE_PLAN, NETWORK_WHEN_ALLOWED] {
            assert_eq!(says(&reply, line), line == network, "{mode} {line}");
        }
        let id = r.card_of(&reply);
        assert_eq!(r.allow(&id, "mac").state.as_str(), "applied", "{mode}");
        assert_eq!(begun(&r)[0].1["mode"], mode);
    }
}

#[test]
fn the_same_key_with_a_changed_part_is_refused() {
    let part = |tool, key: &str, value: Value| (tool, key.to_string(), value);
    let mut changed: Vec<(ToolId, String, Value)> = ToolId::PROVIDERS
        .into_iter()
        .map(|tool| part(tool, "message", json!("another task")))
        .collect();
    changed.extend([
        part(ToolId::Claude, "model", json!("opus")),
        part(ToolId::Codex, "model", json!("m1")),
        part(ToolId::Codex, "effort", json!("high")),
        part(ToolId::Antigravity, "effort", json!("high")),
        part(ToolId::Notchling, "model", json!("llama")),
        part(ToolId::Notchling, "effort", json!("high")),
        part(ToolId::Notchling, "mode", json!("edits")),
    ]);
    for (tool, key, value) in changed {
        let word = format!("{} {key}", tool.name());
        let r = rig("card-key");
        let mut first = with(tool, "consent", json!({"key": "k1"}));
        let id = r.card_of(&r.call(ops::SESSION_START, first.clone()).unwrap());
        first[key.as_str()] = value;
        let e = r.call(ops::SESSION_START, first.clone()).unwrap_err();
        assert_eq!(reason(&e), "key_reused", "{word}");
        assert_eq!(r.cards(), 1, "{word}");
        assert_eq!(r.allow(&id, "mac").state.as_str(), "applied", "{word}");
        let e = r.call(ops::SESSION_START, first).unwrap_err();
        assert_eq!(reason(&e), "key_reused", "{word}: after the yes");
        assert_eq!(begun(&r).len(), 1, "{word}");
    }
}

#[test]
fn a_start_in_a_terminal_is_another_request_under_the_same_key() {
    let r = rig("card-key-terminal");
    let mut asked = json!({"folder": "/work/a", "tool": "agent", "endpoint": "gpu",
        "model": "qwen3", "consent": {"key": "k1"}});
    r.card_of(&r.call(ops::SESSION_START, asked.clone()).unwrap());
    asked["terminal"] = json!(true);
    let e = r.call(ops::SESSION_START, asked).unwrap_err();
    assert_eq!(reason(&e), "key_reused");
}

#[test]
fn the_first_message_is_stored_once_and_goes_when_the_request_closes() {
    for c in cases() {
        let word = c.tool.name();
        let r = rig(&format!("card-once-{word}"));
        let id = r.card_of(&r.call(ops::SESSION_START, args(c.tool)).unwrap());
        let row = r.consent.store().get(&id).unwrap().unwrap();
        assert_eq!(row.change["message"], LINE, "{word}");
        let kept = row.request.to_string();
        assert!(!kept.contains("billing"), "{word}: {kept}");
        let done = r.allow(&id, "mac");
        assert!(done.change.get("message").is_none(), "{word}");
        assert!(!done.request.to_string().contains("billing"), "{word}");
    }
}

#[test]
fn what_the_mac_changed_since_never_makes_a_retry_a_new_request() {
    let r = rig("card-key-retry");
    r.fail_new_once.store(true, Ordering::SeqCst);
    let keyed = with(ToolId::Claude, "consent", json!({"key": "k1"}));
    let reply = r.call(ops::SESSION_START, keyed.clone()).unwrap();
    assert!(says(&reply, "consent-session-trusts"));
    let id = r.card_of(&reply);
    r.allow(&id, "mac");
    r.dir.trusted.lock().unwrap().insert("/work/a".to_string());
    let again = r.call(ops::SESSION_START, keyed).unwrap();
    assert_eq!(again["request"]["id"], json!(id));
    assert_eq!(begun(&r).len(), 2, "the refused try and the trusted one");
}

#[test]
fn removing_a_child_goes_by_who_stopped_it_and_whether_the_tool_keeps_it() {
    for (tool, row, for_good, kept) in [
        (ToolId::Claude, "job-kid", false, true),
        (ToolId::Codex, "codex:kid", true, false),
        (ToolId::Antigravity, "agy:kid", false, true),
        (ToolId::Notchling, "notchling:kid", false, false),
    ] {
        for stopper in ["parent", "user", "nobody"] {
            let word = format!("{} {stopper}", tool.name());
            let r = rig(&format!("card-remove-{}-{stopper}", tool.name()));
            let mut kid = target(row, "/work/a");
            kid.tool = tool.name();
            r.dir.sessions.lock().unwrap().insert(row.to_string(), kid);
            r.make_child(row, "parent");
            if stopper == "parent" {
                let stop = json!({"id": row, "how": "stop"});
                r.call(ops::SESSION_HALT, stop).unwrap();
                if tool != ToolId::Claude {
                    r.dir
                        .store
                        .record_stop(
                            row,
                            10,
                            crate::control_stops::StopBy::Agent {
                                session: Some("parent".into()),
                            },
                        )
                        .unwrap();
                }
            }
            if stopper != "nobody" || tool == ToolId::Notchling {
                let mut sessions = r.dir.sessions.lock().unwrap();
                sessions.get_mut(row).unwrap().state = match stopper {
                    "user" => TargetState::Stopped,
                    _ => TargetState::Ended,
                };
            }
            let before = r.ops_run().len();
            let dry = json!({"id": row, "dryRun": true});
            let would = r.call(ops::SESSION_DISCARD, dry);
            let said = r.call(ops::SESSION_DISCARD, json!({"id": row}));
            if stopper == "nobody" {
                for e in [would.unwrap_err(), said.unwrap_err()] {
                    assert_eq!(e.message, "Stop that session first.", "{word}");
                    assert_eq!(reason(&e), "usage", "{word}");
                }
                assert_eq!((r.cards(), r.ops_run().len()), (0, before), "{word}");
                continue;
            }
            let (would, reply) = (would.unwrap(), said.unwrap());
            let asks = for_good || stopper == "user";
            assert_eq!(would["would"], if asks { "ask" } else { "apply" }, "{word}");
            assert_eq!(reply["free"] == json!(true), !asks, "{word}: {reply}");
            if asks {
                assert_eq!(r.ops_run().len(), before, "{word}: nothing goes unasked");
                assert_eq!(says(&reply, FOR_GOOD), for_good, "{word}");
                assert_eq!(says(&reply, KEPT), kept, "{word}");
                let id = r.card_of(&reply);
                assert_eq!(r.allow(&id, "mac").state.as_str(), "applied", "{word}");
            }
            assert_eq!(r.ops_run().len(), before + 1, "{word}");
            assert!(r.asks.children().get(row).is_none(), "{word}");
        }
    }
}

#[test]
fn an_effort_the_tool_does_not_offer_is_refused_before_the_card() {
    for tool in [ToolId::Codex, ToolId::Antigravity] {
        let word = tool.name();
        let r = rig(&format!("card-effort-{word}"));
        let _kept = listing(&r, &format!("card-effort-{word}"));
        for (model, effort) in [(None, "turbo"), (Some("m1"), "turbo"), (Some("m2"), "high")] {
            let mut asked = with(tool, "effort", json!(effort));
            asked["model"] = json!(model);
            let e = r.call(ops::SESSION_START, asked).unwrap_err();
            assert_eq!(reason(&e), "bad_value", "{word} {model:?} {effort}");
            assert_eq!(field(&e, "field"), "effort", "{word}");
            assert!(e.message.contains("low"), "{}", e.message);
        }
        assert_eq!(r.cards(), 0, "{word}");
        assert!(r.ops_run().is_empty(), "{word}");
        let mut fits = with(tool, "effort", json!("high"));
        fits["model"] = json!("m1");
        let reply = r.call(ops::SESSION_START, fits).unwrap();
        assert!(!says(&reply, UNLISTED), "{word}");
        let some = with(tool, "effort", json!("high"));
        let reply = r.call(ops::SESSION_START, some).unwrap();
        assert!(says(&reply, UNLISTED), "{word}: m2 doesn't offer it");
    }
    let r = rig("card-effort-notchling");
    let asked = with(ToolId::Notchling, "effort", json!("turbo"));
    let e = r.call(ops::SESSION_START, asked).unwrap_err();
    assert_eq!(reason(&e), "usage");
    assert_eq!(r.cards(), 0);
}

#[test]
fn a_pick_the_mac_has_no_list_for_is_said_on_the_card() {
    for tool in [ToolId::Codex, ToolId::Antigravity] {
        for key in ["model", "effort"] {
            let word = format!("{} {key}", tool.name());
            let r = rig("card-unlisted");
            let reply = r.call(ops::SESSION_START, with(tool, key, json!("m9")));
            assert!(says(&reply.unwrap(), UNLISTED), "{word}");
        }
        let r = rig("card-listed");
        let bare = r.call(ops::SESSION_START, args(tool)).unwrap();
        assert!(!says(&bare, UNLISTED), "{}: nothing picked", tool.name());
    }
}
