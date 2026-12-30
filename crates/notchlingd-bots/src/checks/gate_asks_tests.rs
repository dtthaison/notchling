use super::*;

#[test]
fn gate_set_and_pause_are_agent_acts_and_only_a_card_claims_pause() {
    let r = rig("gate-ask-tiers");
    for op in [ops::CHECKS_GATE_REQUEST_SET, ops::CHECKS_GATE_REQUEST_PAUSE] {
        assert_eq!(r.asks.spec(op), Some(OpSpec::AGENT_ACTS), "{op}");
    }
    assert_eq!(r.checks.spec(ops::CHECKS_GATE_PAUSE), Some(OpSpec::APP));
    let cited: &dyn Cited = &*r.asks;
    assert!(cited.claims(ops::CHECKS_GATE_PAUSE, &json!({"consentId": "c1"})));
    assert!(!cited.claims(ops::CHECKS_GATE_PAUSE, &json!({"session": "s1"})));
}

#[test]
fn a_stricter_gate_change_from_an_agent_applies_with_no_card() {
    use notchling_work::checks::gate::OnTimeout;
    let r = rig("gate-set-strict");
    r.gate_on_at_two();
    let _me = r.me();
    let reply = r
        .set_gate(json!({"maxRetries": 4, "onTimeout": "block"}))
        .expect("stricter");
    assert_eq!(reply["free"], true, "{reply}");
    assert_eq!(reply["state"], "applied");
    assert_eq!(reply["changes"].as_array().map(Vec::len), Some(2));
    let gate = r.gate();
    assert!(gate.on);
    assert_eq!(gate.retries(), 4);
    assert_eq!(gate.on_timeout, OnTimeout::Block);
    assert_eq!(r.open_cards("#gate-set"), 0);
}

#[test]
fn feedback_on_and_warm_start_on_ask_on_a_card() {
    use notchling_work::checks::turn_end::TurnTool;
    let r = rig("gate-set-neutral");
    r.gate_on_at_two();
    r.checks
        .call(
            &app_caller(),
            ops::CHECKS_GATE_SET,
            &json!({"path": r.path(), "feedback": {"codex": false}}),
        )
        .expect("turn feedback off");
    let _me = r.me();
    for args in [
        json!({"feedback": {"codex": true}}),
        json!({"warmStart": true}),
    ] {
        let reply = r.set_gate(args.clone()).expect("asks");
        assert_eq!(reply["state"], "waiting", "{args} {reply}");
    }
    assert_eq!(r.open_cards("#gate-set"), 2);
    assert!(!r.gate().feedback.contains(&TurnTool::Codex));
    assert!(!r.gate().warm);
}

#[test]
fn a_stricter_change_to_another_project_asks_on_a_card() {
    for (i, terminal) in [false, true].into_iter().enumerate() {
        let r = rig(&format!("gate-set-other-{i}"));
        r.gate_on_at_two();
        let elsewhere = r.tmp.path("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let root = if terminal {
            "Terminal".to_string()
        } else {
            elsewhere.display().to_string()
        };
        let _them = r.as_root(&root);
        let reply = r.set_gate(json!({"maxRetries": 3})).expect("asks");
        assert_eq!(reply["state"], "waiting", "{root} {reply}");
        let id = reply["request"]["id"].as_str().unwrap().to_string();
        assert!(r.consent.deny_by_app(&id));
        assert_eq!(r.gate().retries(), 2);
    }
}

#[test]
fn a_gate_that_is_off_is_set_through_setup() {
    let r = rig("gate-set-off");
    let _me = r.me();
    let err = r.set_gate(json!({"maxRetries": 4})).expect_err("off");
    assert_eq!(reason(&err), "gate_off");
    assert!(
        err.message.contains("checks.setup.request"),
        "{}",
        err.message
    );
    assert!(!r.gate_on());
    assert_eq!(r.open_cards("#gate"), 0);
}

#[test]
fn the_free_write_refuses_a_gate_that_changed_since_it_was_read() {
    let r = rig("gate-set-race");
    r.gate_on_at_two();
    let read = r.gate();
    r.checks
        .call(
            &app_caller(),
            ops::CHECKS_GATE_SET,
            &json!({"path": r.path(), "onTimeout": "block"}),
        )
        .expect("user");
    let err = r
        .checks
        .gate_set_if(&r.path(), &read, &json!({"maxRetries": 4}))
        .expect_err("stale");
    assert_eq!(reason(&err), "stale");
    assert_eq!(r.gate().retries(), 2);
    let now = r.gate();
    r.checks
        .gate_set_if(&r.path(), &now, &json!({"maxRetries": 4}))
        .expect("fresh");
    assert_eq!(r.gate().retries(), 4);
}

#[test]
fn a_looser_gate_change_makes_one_card_and_changes_nothing_until_yes() {
    let r = rig("gate-set-loose");
    r.gate_on_at_two();
    let _me = r.me();
    let reply = r
        .set_gate(json!({"maxRetries": 1, "warmStart": true}))
        .expect("looser");
    assert_eq!(reply["state"], "waiting", "{reply}");
    assert_eq!(r.open_cards("#gate-set"), 1);
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.change["action"], "gate_set");
    assert_eq!(
        row.change["changes"],
        json!([
            {"field": "maxRetries", "from": "2", "to": "1", "stricter": false},
            {"field": "warmStart", "from": "off", "to": "on", "stricter": false},
        ])
    );
    let lines: Vec<&str> = row
        .facts
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["line"].as_str())
        .collect();
    assert_eq!(
        lines,
        [
            "consent-checks-gate-set-retries",
            "consent-checks-gate-set-warm-on"
        ]
    );
    assert_eq!(row.facts[0]["args"]["from"], "2");
    assert_eq!(row.facts[0]["args"]["to"], "1");
    assert_eq!(r.gate().retries(), 2);
    assert!(!r.gate().warm);
    r.cite(&id, ops::CHECKS_GATE_SET).expect("yes");
    assert_eq!(r.gate().retries(), 1);
    assert!(r.gate().warm);
    assert!(r.gate().on);
    assert!(r.cite(&id, ops::CHECKS_GATE_SET).is_err());
}

#[test]
fn no_to_a_looser_gate_change_leaves_the_gate() {
    let r = rig("gate-set-deny");
    r.gate_on_at_two();
    let _me = r.me();
    let reply = r.set_gate(json!({"onTimeout": "block"})).expect("stricter");
    assert_eq!(reply["free"], true);
    let reply = r.set_gate(json!({"onTimeout": "pass"})).expect("looser");
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    assert!(r.consent.deny_by_app(&id));
    assert!(r.cite(&id, ops::CHECKS_GATE_SET).is_err());
    assert_eq!(
        r.gate().on_timeout,
        notchling_work::checks::gate::OnTimeout::Block
    );
}

#[test]
fn a_gate_changed_after_its_card_is_stale() {
    let r = rig("gate-set-stale");
    r.gate_on_at_two();
    let reply = r.set_gate(json!({"maxRetries": 1})).expect("looser");
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    r.checks
        .call(
            &app_caller(),
            ops::CHECKS_GATE_SET,
            &json!({"path": r.path(), "maxRetries": 5}),
        )
        .expect("user");
    let err = r.cite(&id, ops::CHECKS_GATE_SET).expect_err("stale");
    assert_eq!(reason(&err), "stale");
    assert_eq!(r.gate().retries(), 5);
}

#[test]
fn gate_set_refuses_on_off_and_no_change() {
    let r = rig("gate-set-refuse");
    r.gate_on_at_two();
    let err = r.set_gate(json!({"on": false})).expect_err("off");
    assert_eq!(reason(&err), "use_setup_or_off");
    let err = r.set_gate(json!({"maxRetries": 2})).expect_err("same");
    assert_eq!(reason(&err), "no_change");
    assert_eq!(r.open_cards("#gate"), 0);
}

#[test]
fn resuming_is_free_and_pausing_makes_a_card() {
    let r = rig("gate-pause");
    let _me = r.me();
    let reply = r.pause_gate(json!({})).expect("pause");
    assert_eq!(reply["state"], "waiting", "{reply}");
    assert_eq!(r.open_cards("#gate-pause:"), 1);
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.change["action"], "gate_pause");
    assert_eq!(row.facts[0]["line"], "consent-checks-gate-pause");
    assert_eq!(row.facts[0]["args"]["project"], json!(r.path()));
    let session = row.change["session"].as_str().unwrap().to_string();
    assert!(!session.is_empty());
    assert!(!r.checks.gate_paused(&session));
    r.cite(&id, ops::CHECKS_GATE_PAUSE).expect("yes");
    assert!(r.checks.gate_paused(&session));
    let again = r.pause_gate(json!({})).expect_err("paused already");
    assert_eq!(reason(&again), "already_paused");
    let reply = r.pause_gate(json!({"paused": false})).expect("resume");
    assert_eq!(reply["free"], true, "{reply}");
    assert_eq!(reply["paused"], false);
    assert!(!r.checks.gate_paused(&session));
    assert_eq!(r.open_cards("#gate-pause:"), 0);
}

#[test]
fn no_to_a_pause_leaves_the_gate_holding() {
    let r = rig("gate-pause-deny");
    let _me = r.me();
    let reply = r.pause_gate(json!({})).expect("pause");
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    let session = r.consent.get_row(&id).unwrap().change["session"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(r.consent.deny_by_app(&id));
    assert!(r.cite(&id, ops::CHECKS_GATE_PAUSE).is_err());
    assert!(!r.checks.gate_paused(&session));
}

#[test]
fn an_agent_pauses_only_its_own_session_in_its_own_project() {
    let r = rig("gate-pause-own");
    let elsewhere = r.tmp.path("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let elsewhere = std::fs::canonicalize(&elsewhere).unwrap();
    {
        let _me = r.me();
        let err = r
            .pause_gate(json!({"session": "someone-else"}))
            .expect_err("other session");
        assert_eq!(reason(&err), "not_own_session");
        let err = r
            .pause_gate(json!({"session": "someone-else", "paused": false}))
            .expect_err("other session");
        assert_eq!(reason(&err), "not_own_session");
        let err = r
            .pause_gate(json!({"path": elsewhere.display().to_string()}))
            .expect_err("other project");
        assert_eq!(reason(&err), "not_own_project");
        let reply = r
            .pause_gate(json!({"session": "s-test", "path": r.path()}))
            .expect("own");
        assert_eq!(reply["state"], "waiting", "{reply}");
    }
    let _shell = r.as_root("Terminal");
    let err = r.pause_gate(json!({})).expect_err("no project");
    assert_eq!(reason(&err), "not_own_project");
    assert_eq!(r.open_cards("#gate-pause:"), 1);
    assert!(r.chain_of("someone-else").is_none());
}

#[test]
fn resuming_a_session_that_is_not_paused_makes_no_chain() {
    let r = rig("gate-resume-unknown");
    let _me = r.me();
    let err = r
        .pause_gate(json!({"paused": false}))
        .expect_err("not paused");
    assert_eq!(reason(&err), "not_paused");
    assert!(r.chain_of("s-test").is_none());
    r.checks
        .call(
            &app_caller(),
            ops::CHECKS_GATE_PAUSE,
            &json!({"session": "never-seen", "paused": false}),
        )
        .expect("app resume");
    assert!(r.chain_of("never-seen").is_none());
}

#[test]
fn a_session_in_a_subfolder_owns_its_project_and_a_parent_folder_does_not() {
    let r = rig("gate-set-sub");
    r.gate_on_at_two();
    let sub = r.project.join("crates").join("x");
    std::fs::create_dir_all(&sub).unwrap();
    {
        let _me = r.as_root(&sub.display().to_string());
        let reply = r.set_gate(json!({"maxRetries": 3})).expect("free");
        assert_eq!(reply["state"], "applied", "{reply}");
    }
    assert_eq!(r.gate().retries(), 3);
    let parent = r.project.parent().unwrap().display().to_string();
    let _up = r.as_root(&parent);
    let reply = r.set_gate(json!({"maxRetries": 4})).expect("asks");
    assert_eq!(reply["state"], "waiting", "{reply}");
    assert_eq!(r.gate().retries(), 3);
}
