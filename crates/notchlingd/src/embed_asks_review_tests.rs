use super::*;

fn downloading(r: &Rig) {
    r.status.lock().unwrap()["fetch"] = json!([{"model": model(), "state": "downloading"}]);
}

#[test]
fn settings_that_cannot_be_read_are_refused_and_nothing_is_written() {
    let (r, _tmp) = rig("unreadable");
    r.broken.store(true, Ordering::SeqCst);
    for args in [json!({"on": false}), json!({"range": "all"})] {
        let err = r
            .call(ops::EMBED_REQUEST_SETTINGS, args.clone())
            .unwrap_err();
        assert_eq!(reason(&err), "unreadable", "{args}");
    }
    assert_eq!((r.cards(), r.writes()), (0, 0));
}

#[test]
fn a_free_write_is_stale_when_the_settings_moved_after_the_read() {
    let (r, _tmp) = rig("cas");
    r.set_now(semantic(true, false, "14d"));
    *r.script.lock().unwrap() = vec![
        Some(semantic(true, false, "all")),
        Some(semantic(true, false, "14d")),
    ];
    let err = r
        .call(ops::EMBED_REQUEST_SETTINGS, json!({"range": "30d"}))
        .unwrap_err();
    assert_eq!(reason(&err), "stale");
    assert_eq!((r.cards(), r.writes()), (0, 0));
    assert_eq!(r.now(), semantic(true, false, "14d"));
}

#[test]
fn a_refresh_runs_at_most_once_in_ten_minutes_and_says_when_it_can_run() {
    let (r, _tmp) = rig("refresh-limit");
    let first = r.call(ops::EMBED_REQUEST_REFRESH, json!({})).unwrap();
    assert_eq!(first["state"], "applied");
    r.clock.fetch_add(60_000, Ordering::SeqCst);
    let again = r.call(ops::EMBED_REQUEST_REFRESH, json!({})).unwrap();
    assert_eq!(again["free"], true);
    assert_eq!(again["state"], "waiting");
    assert_eq!(again["retryAfterMs"], json!(REFRESH_EVERY_MS - 60_000));
    let dry = r
        .call(ops::EMBED_REQUEST_REFRESH, json!({"dryRun": true}))
        .unwrap();
    assert_eq!(dry["would"], "wait");
    assert_eq!(r.refreshes.load(Ordering::SeqCst), 1);
    r.clock.fetch_add(REFRESH_EVERY_MS, Ordering::SeqCst);
    let later = r.call(ops::EMBED_REQUEST_REFRESH, json!({})).unwrap();
    assert_eq!(later["state"], "applied");
    assert_eq!(r.refreshes.load(Ordering::SeqCst), 2);
    downloading(&r);
    for _ in 0..2 {
        let cancel = r
            .call(ops::EMBED_REQUEST_CANCEL, json!({"model": model()}))
            .unwrap();
        assert_eq!(
            (cancel["free"].clone(), cancel["state"].clone()),
            (json!(true), json!("applied"))
        );
    }
    assert_eq!(r.cards(), 0);
}

#[test]
fn an_unknown_field_is_refused_and_nothing_happens() {
    let (r, _tmp) = rig("unknown");
    downloading(&r);
    for (op, args) in [
        (
            ops::EMBED_REQUEST_SETTINGS,
            json!({"on": false, "budget": 50}),
        ),
        (
            ops::EMBED_REQUEST_SETTINGS,
            json!({"range": "all", "cpu": 1}),
        ),
        (
            ops::EMBED_REQUEST_REMOVE,
            json!({"model": model(), "force": true}),
        ),
        (ops::EMBED_REQUEST_REFRESH, json!({"budget": 10})),
        (
            ops::EMBED_REQUEST_CANCEL,
            json!({"model": model(), "all": true}),
        ),
    ] {
        let err = r.call(op, args.clone()).unwrap_err();
        assert_eq!(err.code, ErrorCode::BadRequest, "{op} {args}");
        assert_eq!(reason(&err), "unknown_field", "{op} {args}");
    }
    assert_eq!((r.cards(), r.writes()), (0, 0));
    assert_eq!(r.refreshes.load(Ordering::SeqCst), 0);
    assert!(r.cancels.lock().unwrap().is_empty());
}

#[test]
fn a_settings_card_targets_its_fields_so_one_no_cools_down_only_that_change() {
    let (r, _tmp) = rig("targets");
    r.set_now(semantic(false, false, "30d"));
    let id = r.card(ops::EMBED_REQUEST_SETTINGS, json!({"range": "all"}));
    assert_eq!(
        r.consent.get_row(&id).unwrap().target,
        "semantic-settings:range"
    );
    assert!(r.consent.deny_by_app(&id));
    let other = r.card(ops::EMBED_REQUEST_SETTINGS, json!({"on": true}));
    assert_eq!(
        r.consent.get_row(&other).unwrap().target,
        "semantic-settings:on"
    );
    let both = r.card(
        ops::EMBED_REQUEST_SETTINGS,
        json!({"on": true, "range": "all"}),
    );
    assert_eq!(
        r.consent.get_row(&both).unwrap().target,
        "semantic-settings:on,range"
    );
    let err = r
        .call(ops::EMBED_REQUEST_SETTINGS, json!({"range": "all"}))
        .unwrap_err();
    assert_eq!(reason(&err), "busy");
}

#[test]
fn a_retry_with_the_same_key_after_yes_returns_the_applied_card() {
    let (r, _tmp) = rig("replay");
    let args = json!({"range": "all", "consent": {"key": "k-settings"}});
    let id = r.card(ops::EMBED_REQUEST_SETTINGS, args.clone());
    r.apply(&id).unwrap();
    assert_eq!(r.now().range, "all");
    let again = r.call(ops::EMBED_REQUEST_SETTINGS, args).unwrap();
    assert_eq!(again["request"]["id"], json!(id));
    assert_eq!(again["state"], "applied");
    let args = json!({"model": model(), "consent": {"key": "k-remove"}});
    let id = r.card(ops::EMBED_REQUEST_REMOVE, args.clone());
    r.apply(&id).unwrap();
    r.status.lock().unwrap()["models"][0]["present"] = json!(false);
    let again = r.call(ops::EMBED_REQUEST_REMOVE, args).unwrap();
    assert_eq!(again["request"]["id"], json!(id));
    assert_eq!(again["state"], "applied");
    let err = r
        .call(ops::EMBED_REQUEST_REMOVE, json!({"model": model()}))
        .unwrap_err();
    assert_eq!(reason(&err), "absent");
}

#[test]
fn a_dry_run_says_refused_when_a_cooldown_or_the_quota_would_refuse() {
    let (r, _tmp) = rig("dry-refused");
    let id = r.card(ops::EMBED_REQUEST_SETTINGS, json!({"range": "all"}));
    assert!(r.consent.deny_by_app(&id));
    let dry = r
        .call(
            ops::EMBED_REQUEST_SETTINGS,
            json!({"range": "all", "dryRun": true}),
        )
        .unwrap();
    assert_eq!(dry["would"], "refused", "{dry}");
    assert!(dry["retryAfterMs"].as_i64().unwrap() > 0, "{dry}");
    assert_eq!(dry["error"]["data"]["reason"], "busy", "{dry}");
    r.set_now(semantic(false, true, "14d"));
    r.card(ops::EMBED_REQUEST_SETTINGS, json!({"on": true}));
    r.card(ops::EMBED_REQUEST_SETTINGS, json!({"paused": false}));
    r.card(
        ops::EMBED_REQUEST_SETTINGS,
        json!({"on": true, "paused": false}),
    );
    let opened = r.cards();
    let dry = r
        .call(
            ops::EMBED_REQUEST_REMOVE,
            json!({"model": model(), "dryRun": true}),
        )
        .unwrap();
    assert_eq!(dry["would"], "refused", "{dry}");
    assert_eq!(r.cards(), opened);
    assert_eq!(r.writes(), 0);
}
