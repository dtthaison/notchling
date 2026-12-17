use super::*;

fn hosted(r: &Rig, id: &str, state: TargetState) {
    r.dir.sessions.lock().unwrap().insert(
        id.to_string(),
        Target {
            id: id.to_string(),
            tool: "notchling",
            folder: "/work/a".to_string(),
            name: "agent session".to_string(),
            remote: false,
            state,
            also: Vec::new(),
        },
    );
}

#[test]
fn a_model_mode_or_effort_of_a_notchling_agent_session_is_changed_through_a_card() {
    let r = rig("notchling-tune");
    let id = "notchling:5a1b0010";
    hosted(&r, id, TargetState::Running);
    for (done, (option, value)) in [("model", "qwen3"), ("mode", "plan"), ("effort", "high")]
        .into_iter()
        .enumerate()
    {
        let said = r
            .call(
                ops::SESSION_TUNE,
                json!({"id": id, "option": option, "value": value}),
            )
            .unwrap();
        let card = r.card_of(&said);
        let before = r
            .ops_run()
            .iter()
            .filter(|op| *op == ops::AGENT_SET_OPTION)
            .count();
        assert_eq!(before, done);
        assert_eq!(r.allow(&card, "mac").state.as_str(), "applied", "{option}");
        let calls = r.calls.lock().unwrap();
        let last = calls.last().unwrap();
        assert_eq!(last.0, ops::AGENT_SET_OPTION);
        assert_eq!(last.1, json!({"id": id, "config": option, "value": value}));
    }
}

#[test]
fn full_is_refused_before_any_card_with_the_words_for_the_user() {
    let r = rig("notchling-tune-full");
    let id = "notchling:5a1b0011";
    hosted(&r, id, TargetState::Running);
    for value in ["full", "Full"] {
        let e = r
            .call(
                ops::SESSION_TUNE,
                json!({"id": id, "option": "mode", "value": value}),
            )
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Forbidden);
        assert_eq!(reason(&e), "never");
        assert_eq!(e.message, "Only you can turn on Full.");
    }
    assert_eq!(r.cards(), 0);
    assert!(r.ops_run().is_empty());
}

#[test]
fn an_agent_never_turns_on_auto() {
    let r = rig("notchling-tune-auto");
    let id = "notchling:5a1b0013";
    hosted(&r, id, TargetState::Running);
    for value in ["auto", "Auto"] {
        let e = r
            .call(
                ops::SESSION_TUNE,
                json!({"id": id, "option": "mode", "value": value}),
            )
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Forbidden);
        assert_eq!(reason(&e), "never");
        assert_eq!(e.message, "Only you can turn on Auto, in Notchling.");
    }
    assert_eq!(r.cards(), 0);
    assert!(r.ops_run().is_empty());
}

#[test]
fn only_model_mode_and_effort_are_options_of_a_notchling_agent_session() {
    let r = rig("notchling-tune-other");
    let id = "notchling:5a1b0012";
    hosted(&r, id, TargetState::Running);
    let e = r
        .call(
            ops::SESSION_TUNE,
            json!({"id": id, "option": "network", "value": "on"}),
        )
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    let remote = "00000000000000a1/notchling:5a1b0012";
    let e = r
        .call(
            ops::SESSION_TUNE,
            json!({"id": remote, "option": "model", "value": "qwen3"}),
        )
        .unwrap_err();
    assert_eq!(reason(&e), "not_yet");
    assert_eq!(r.cards(), 0);
    assert!(r.ops_run().is_empty());
}

#[test]
fn a_value_the_session_cannot_take_is_refused_before_any_card() {
    let r = rig("notchling-tune-values");
    let id = "notchling:5a1b0013";
    hosted(&r, id, TargetState::Running);
    for (option, value) in [
        ("model", "nonexistent"),
        ("mode", "bogus"),
        ("effort", "bogus"),
        ("effort", "default"),
    ] {
        let e = r
            .call(
                ops::SESSION_TUNE,
                json!({"id": id, "option": option, "value": value}),
            )
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::BadRequest, "{option} {value}");
    }
    assert_eq!(r.cards(), 0);
    assert!(r.ops_run().is_empty());
}

#[test]
fn an_endpoint_with_no_listed_models_takes_no_model_card() {
    let r = rig("notchling-tune-nomodels");
    let id = "notchling:5a1b0014";
    hosted(&r, id, TargetState::Running);
    *r.dir.endpoint_now.lock().unwrap() = Some(Some(Listed {
        name: "gpu".to_string(),
        host: "gpu.example".to_string(),
        models: Vec::new(),
    }));
    let e = r
        .call(
            ops::SESSION_TUNE,
            json!({"id": id, "option": "model", "value": "qwen3"}),
        )
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    assert_eq!(r.cards(), 0);
}

#[test]
fn an_open_session_takes_a_model_its_own_host_lists_not_the_endpoints() {
    let r = rig("notchling-tune-live");
    let id = "notchling:5a1b0015";
    hosted(&r, id, TargetState::Running);
    *r.dir.live_models.lock().unwrap() =
        Offered::Live(vec!["live-only".to_string(), "other".to_string()]);
    let e = r
        .call(
            ops::SESSION_TUNE,
            json!({"id": id, "option": "model", "value": "qwen3"}),
        )
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    assert!(e.message.contains("live-only"), "{}", e.message);
    assert_eq!(r.cards(), 0);
    let said = r
        .call(
            ops::SESSION_TUNE,
            json!({"id": id, "option": "model", "value": "live-only"}),
        )
        .unwrap();
    assert_eq!(said["state"], "waiting", "{said}");
    assert_eq!(r.cards(), 1);
}

#[test]
fn an_open_session_whose_endpoint_is_gone_still_takes_a_live_model() {
    let r = rig("notchling-tune-live-gone");
    let id = "notchling:5a1b0016";
    hosted(&r, id, TargetState::Running);
    *r.dir.endpoint_now.lock().unwrap() = Some(None);
    *r.dir.live_models.lock().unwrap() = Offered::Live(vec!["live-only".to_string()]);
    let said = r
        .call(
            ops::SESSION_TUNE,
            json!({"id": id, "option": "model", "value": "live-only"}),
        )
        .unwrap();
    assert_eq!(said["state"], "waiting", "{said}");
}

#[test]
fn a_model_for_a_session_that_is_still_loading_is_refused_without_a_card() {
    let r = rig("notchling-tune-loading");
    let id = "notchling:5a1b0017";
    hosted(&r, id, TargetState::Running);
    *r.dir.live_models.lock().unwrap() = Offered::Loading;
    let e = r
        .call(
            ops::SESSION_TUNE,
            json!({"id": id, "option": "model", "value": "qwen3"}),
        )
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    assert!(e.message.contains("still loading"), "{}", e.message);
    assert_eq!(r.cards(), 0);
}

#[test]
fn a_session_whose_host_offers_no_models_says_so_plainly() {
    let r = rig("notchling-tune-no-models");
    let id = "notchling:5a1b0018";
    hosted(&r, id, TargetState::Running);
    *r.dir.live_models.lock().unwrap() = Offered::Live(Vec::new());
    let e = r
        .call(
            ops::SESSION_TUNE,
            json!({"id": id, "option": "model", "value": "qwen3"}),
        )
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    assert_eq!(e.message, "This session doesn't offer a choice of model.");
    assert_eq!(r.cards(), 0);
}
