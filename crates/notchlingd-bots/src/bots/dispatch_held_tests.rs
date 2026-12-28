use super::*;

#[test]
fn show_reports_held_since_and_reason_until_a_run_fires() {
    use crate::bots_ops::BotsOps;
    use crate::consent_testkit::app_caller;
    use crate::op_group::OpGroup;
    use notchling_local_api::ops;
    use serde_json::json;

    let r = rig(Recipes::new().with(FakeRecipe::new(
        "r",
        vec![Script::Finish(RecipeOutcome::Pass)],
    )));
    set_up(&r, &[hourly("t1", "r", 9 * HOUR)]);
    let c = crate::setup_testkit::cards("show-held");
    let clock = r.clock.clone();
    let group = BotsOps::new(
        r.store.clone(),
        c.consent.clone(),
        r.switches.bots.clone(),
        Arc::new(move || clock.now_ms()),
    );
    group.bind_dispatcher(&r.dispatcher);
    let show = || {
        group
            .call(
                &app_caller(),
                ops::BOTS_GET,
                &json!({"bot": "reviewer", "project": "p"}),
            )
            .expect("show")
    };
    let before = show();
    assert!(before.get("heldSinceMs").is_none(), "{before}");
    assert!(before.get("heldReason").is_none(), "{before}");

    r.limits.set(
        "claude",
        Reading {
            five_hour: Some(61.0),
            ..Reading::room()
        },
    );
    assert_eq!(r.dispatcher.tick().skipped(Why::FiveHour), 1);
    let held = show();
    assert_eq!(held["heldSinceMs"], 10 * HOUR);
    let reason = held["heldReason"].as_str().expect("heldReason");
    assert!(
        reason.contains("5-hour") || reason.contains("60%"),
        "{reason}"
    );

    r.limits.set(
        "claude",
        Reading {
            weekly: Some(71.0),
            ..Reading::room()
        },
    );
    r.clock.set(11 * HOUR);
    assert_eq!(r.dispatcher.tick().skipped(Why::Weekly), 1);
    let held_again = show();
    assert_eq!(held_again["heldSinceMs"], 10 * HOUR);
    let reason_again = held_again["heldReason"].as_str().expect("heldReason");
    assert!(
        reason_again.contains("weekly") || reason_again.contains("70%"),
        "{reason_again}"
    );

    r.limits.set("claude", Reading::room());
    r.clock.set(12 * HOUR);
    assert_eq!(r.dispatcher.tick().fired, 1);
    assert!(r.dispatcher.wait_idle(WAIT));
    let after = show();
    assert!(after.get("heldSinceMs").is_none(), "{after}");
    assert!(after.get("heldReason").is_none(), "{after}");
}

#[test]
fn a_parked_run_shows_its_own_reason_until_it_resumes() {
    use crate::bots_dispatch::NowRefusal;
    use crate::bots_ops::BotsOps;
    use crate::consent_testkit::app_caller;
    use crate::op_group::OpGroup;
    use notchling_local_api::ops;
    use serde_json::json;

    let r = rig(Recipes::new().with(FakeRecipe::new(
        "r",
        vec![
            Script::Finish(RecipeOutcome::LimitHit {
                resets_at: 20 * HOUR,
            }),
            Script::Finish(RecipeOutcome::Pass),
        ],
    )));
    set_up(&r, &[hourly("t1", "r", 9 * HOUR)]);
    let c = crate::setup_testkit::cards("parked-reason");
    let clock = r.clock.clone();
    let group = BotsOps::new(
        r.store.clone(),
        c.consent.clone(),
        r.switches.bots.clone(),
        Arc::new(move || clock.now_ms()),
    );
    group.bind_dispatcher(&r.dispatcher);
    let show = || {
        group
            .call(
                &app_caller(),
                ops::BOTS_GET,
                &json!({"bot": "reviewer", "project": "p"}),
            )
            .expect("show")
    };

    assert_eq!(r.dispatcher.tick().fired, 1);
    assert!(r.dispatcher.wait_idle(WAIT));
    let parked = show();
    assert_eq!(parked["heldSinceMs"], 10 * HOUR);
    let reason = parked["heldReason"].as_str().expect("heldReason");
    assert!(reason.to_lowercase().contains("limit"), "{reason}");
    assert!(!reason.contains("previous hold"), "{reason}");

    assert_eq!(
        r.dispatcher.run_now("reviewer", "p", "r", None),
        Err(NowRefusal::Skipped(Why::Held))
    );
    let after_now = show();
    assert_eq!(after_now["heldReason"], parked["heldReason"]);

    r.clock.set(11 * HOUR);
    assert_eq!(r.dispatcher.tick().skipped(Why::Held), 1);
    let after_hourly = show();
    assert_eq!(after_hourly["heldSinceMs"], 10 * HOUR);
    let hourly_reason = after_hourly["heldReason"].as_str().expect("heldReason");
    assert!(
        hourly_reason.to_lowercase().contains("limit"),
        "{hourly_reason}"
    );
    assert!(!hourly_reason.contains("previous hold"), "{hourly_reason}");

    r.limits.set(
        "claude",
        Reading {
            five_hour: Some(61.0),
            ..Reading::room()
        },
    );
    r.clock.set(21 * HOUR);
    assert_eq!(r.dispatcher.tick().skipped(Why::FiveHour), 1);
    let blocked = show();
    let blocked_reason = blocked["heldReason"].as_str().expect("heldReason");
    assert!(
        blocked_reason.contains("5-hour") || blocked_reason.contains("60%"),
        "{blocked_reason}"
    );

    r.clock.set(22 * HOUR);
    assert_eq!(r.dispatcher.tick().skipped(Why::Held), 1);
    let still_blocked = show();
    assert_eq!(still_blocked["heldReason"], blocked["heldReason"]);

    r.limits.set("claude", Reading::room());
    r.clock.set(23 * HOUR);
    assert_eq!(r.dispatcher.tick().resumed, 1);
    assert!(r.dispatcher.wait_idle(WAIT));
    let cleared = show();
    assert!(cleared.get("heldSinceMs").is_none(), "{cleared}");
    assert!(cleared.get("heldReason").is_none(), "{cleared}");
}

#[test]
fn hold_is_hidden_while_switch_bot_or_trigger_is_off_or_paused() {
    use crate::bots_ops::BotsOps;
    use crate::consent_testkit::app_caller;
    use crate::op_group::OpGroup;
    use notchling_local_api::ops;
    use serde_json::json;

    let r = rig(Recipes::new().with(FakeRecipe::new(
        "r",
        vec![Script::Finish(RecipeOutcome::Pass)],
    )));
    set_up(&r, &[hourly("t1", "r", 9 * HOUR)]);
    let c = crate::setup_testkit::cards("hidden-hold");
    let clock = r.clock.clone();
    let group = BotsOps::new(
        r.store.clone(),
        c.consent.clone(),
        r.switches.bots.clone(),
        Arc::new(move || clock.now_ms()),
    );
    group.bind_dispatcher(&r.dispatcher);
    let show = || {
        group
            .call(
                &app_caller(),
                ops::BOTS_GET,
                &json!({"bot": "reviewer", "project": "p"}),
            )
            .expect("show")
    };

    r.limits.set(
        "claude",
        Reading {
            five_hour: Some(61.0),
            ..Reading::room()
        },
    );
    assert_eq!(r.dispatcher.tick().skipped(Why::FiveHour), 1);
    assert!(show().get("heldReason").is_some());

    r.switches.bots.set(false);
    assert!(show().get("heldReason").is_none(), "{}", show());
    assert!(show().get("heldSinceMs").is_none(), "{}", show());
    r.switches.bots.set(true);
    assert!(show().get("heldReason").is_some());

    r.store.set_paused(Some("p"), true).unwrap();
    assert!(show().get("heldReason").is_none(), "{}", show());
    r.store.set_paused(Some("p"), false).unwrap();
    assert!(show().get("heldReason").is_some());

    r.store.set_trigger_on("t1", false).unwrap();
    assert!(show().get("heldReason").is_none(), "{}", show());
    r.store.set_trigger_on("t1", true).unwrap();
    assert!(show().get("heldReason").is_some());

    let mut off = instance("p");
    off.level = Level::Off;
    r.store.upsert_instance(&off).unwrap();
    assert!(show().get("heldReason").is_none(), "{}", show());
    r.store.upsert_instance(&instance("p")).unwrap();
    assert!(show().get("heldReason").is_some());
}

#[test]
fn an_overlap_skip_is_not_recorded_as_a_hold() {
    use crate::bots_ops::BotsOps;
    use crate::consent_testkit::app_caller;
    use crate::op_group::OpGroup;
    use notchling_local_api::ops;
    use serde_json::json;

    let r = rig(Recipes::new().with(FakeRecipe::new("r", vec![Script::UntilCancelled])));
    set_up(&r, &[hourly("t1", "r", 9 * HOUR)]);
    let c = crate::setup_testkit::cards("overlap-no-hold");
    let clock = r.clock.clone();
    let group = BotsOps::new(
        r.store.clone(),
        c.consent.clone(),
        r.switches.bots.clone(),
        Arc::new(move || clock.now_ms()),
    );
    group.bind_dispatcher(&r.dispatcher);
    let show = || {
        group
            .call(
                &app_caller(),
                ops::BOTS_GET,
                &json!({"bot": "reviewer", "project": "p"}),
            )
            .expect("show")
    };

    assert_eq!(r.dispatcher.tick().fired, 1);
    assert_eq!(r.dispatcher.live_runs(), 1);
    r.clock.set(11 * HOUR);
    assert_eq!(r.dispatcher.tick().skipped(Why::Overlap), 1);

    let during = show();
    assert!(during.get("heldSinceMs").is_none(), "{during}");
    assert!(during.get("heldReason").is_none(), "{during}");

    r.dispatcher.stop_all();
    assert!(r.dispatcher.wait_idle(WAIT));
    let after = show();
    assert!(after.get("heldSinceMs").is_none(), "{after}");
    assert!(after.get("heldReason").is_none(), "{after}");

    let triggers = group
        .call(
            &app_caller(),
            ops::BOTS_TRIGGERS,
            &json!({"bot": "reviewer", "project": "p"}),
        )
        .expect("triggers");
    assert_eq!(triggers["triggers"][0]["lastSkipWhy"], "overlap");
}
