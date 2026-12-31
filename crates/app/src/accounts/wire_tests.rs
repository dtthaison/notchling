use super::*;

#[test]
fn the_calls_have_the_module_docs_shapes() {
    assert_eq!(Call::accounts_list(true).args, json!({"sync": true}));
    assert_eq!(Call::accounts_switch("a1").args, json!({"id": "a1"}));
    assert_eq!(
        Call::accounts_add_finish("l1", true).args,
        json!({"login": "l1", "cancel": true})
    );
    assert_eq!(
        Call::accounts_add_finish("l1", false).args,
        json!({"login": "l1"})
    );
    assert_eq!(
        Call::accounts_move_all(None, true).args,
        json!({"target": null, "dryRun": true})
    );
    assert_eq!(
        Call::providers_switch("codex", "u:a", true).args,
        json!({"provider": "codex", "id": "u:a", "confirm": true})
    );
    assert_eq!(
        Call::providers_add_begin("antigravity", false).args,
        json!({"provider": "antigravity"})
    );
    assert_eq!(
        Call::providers_usage("codex", false).args,
        json!({"provider": "codex", "refresh": false})
    );
    assert_eq!(Call::limits_status().op, "limits.status");
    assert_eq!(Call::cost_summary("all").args, json!({"range": "all"}));
}

#[test]
fn the_claude_list_and_lanes_are_read() {
    let list = parse_claude_list(&json!({"on": true, "active": "a1", "accounts": [
        {"id": "a1", "email": "me@example.com", "plan": "Max 20x", "needsLogin": false, "lane": null},
        {"id": "a2", "email": "ops@example.com", "needsLogin": true, "lane": "night"},
        {"email": "no id"}
    ]}));
    assert!(list.on);
    assert_eq!(list.active.as_deref(), Some("a1"));
    assert_eq!(list.accounts.len(), 2);
    assert_eq!(list.accounts[0].plan.as_deref(), Some("Max 20x"));
    assert!(list.accounts[1].needs_login);
    assert_eq!(list.accounts[1].lane.as_deref(), Some("night"));
    let lanes = parse_lanes(
        &json!({"lanes": [{"name": "night", "path": "/h/.claude-lanes/night",
        "accountID": "a2", "email": "ops@example.com", "folder": "/h/.claude-lanes/night"}]}),
    );
    assert_eq!(lanes[0].email.as_deref(), Some("ops@example.com"));
    assert_eq!(parse_claude_list(&Value::Null), ClaudeList::default());
    assert!(list.logins.is_empty());
    let under_way = parse_claude_list(&json!({"logins": {
        "a1": {"state": "sign_in", "message": "Waiting"}, "a2": {"message": "no state"}}}));
    assert_eq!(under_way.logins.len(), 1);
    assert!(under_way.logins["a1"].running());
    assert_eq!(under_way.logins["a1"].message, "Waiting");
}

#[test]
fn providers_usage_limits_and_cost_are_read() {
    let p = parse_providers(&json!({"accounts_on": false, "providers": [
        {"id": "codex", "title": "Codex", "capabilities": ["addAccount", "usage"], "available": true,
         "state": {"accounts": [{"id": "u:a", "email": "me@example.com", "plan": "Plus",
                   "needs_login": false, "switchable": true}],
                   "active_id": null, "busy": false, "adding": true, "sign_in_url": "https://x",
                   "unlisted_active_title": null}}]}));
    assert!(!p.accounts_on);
    let codex = &p.providers[0];
    assert!(codex.can("usage") && !codex.can("cost"));
    assert!(codex.adding && codex.active_id.is_none());
    assert_eq!(codex.accounts[0].plan.as_deref(), Some("Plus"));
    let usage = parse_usage(
        &json!({"provider": "codex", "reports": {"u:a": {"fetched": 1.0,
        "groups": [{"name": "Codex", "bars": [{"label": "5h", "kind": "session", "percent": 41.0,
        "resets_at": 2.0}]}]}}}),
    );
    assert_eq!(usage["u:a"].groups[0].bars[0].percent, 41.0);
    let limits = parse_limits(
        &json!({"accounts_on": true, "watching": true, "switch_at": 90,
        "providers": [{"id": "claude", "label": "Claude Code", "mode": "notify",
        "modes": ["off", "notify"], "registered": true, "active": "me@example.com",
        "active_id": "a1",
        "windows": [{"name": "5-hour", "percent": 41.0, "resets_at": 3.0}], "checked": 4.0}]}),
    );
    assert_eq!(limits.switch_at, 90);
    assert_eq!(limits.providers[0].windows[0].name, "5-hour");
    assert_eq!(limits.providers[0].active_id.as_deref(), Some("a1"));
    let cost = parse_cost(&json!({"range": "7", "scanned": null, "scanning": true,
        "summary": {"days": [{"day": "2026-11-08", "cost": 1.5}], "today": 1.5, "week": 9.0,
                    "month": 31.0, "models": [], "model_detail": [], "projects": [],
                    "accounts": [], "channels": [], "channel_tokens": {}},
        "by_account": {}}));
    assert!(cost.scanning && cost.scanned.is_none());
    assert_eq!(cost.summary.week, 9.0);
    assert_eq!(cost.range, "7");
}

#[test]
fn outcomes_sign_ins_and_move_plans_are_read() {
    assert_eq!(
        parse_outcome(
            &json!({"state": "needs_confirmation", "confirmation": {"title": "Restart Antigravity?",
            "message": "Antigravity quits.", "button": "Restart"}})
        ),
        Outcome::NeedsConfirmation {
            title: "Restart Antigravity?".into(),
            message: "Antigravity quits.".into(),
            button: "Restart".into()
        }
    );
    assert_eq!(
        parse_outcome(
            &json!({"state": "waiting", "provider": "codex", "sign_in_url": "https://x"})
        ),
        Outcome::Done {
            state: "waiting".into(),
            sign_in_url: Some("https://x".into())
        }
    );
    let add = parse_add(
        &json!({"login": "l1", "state": "added", "account": {"email": "me@example.com"}}),
    );
    assert_eq!(add.unwrap().email.as_deref(), Some("me@example.com"));
    assert_eq!(parse_add(&json!({"state": "waiting"})), None);
    let plan = parse_move_plan(&json!({"plan": {"jobs": ["j1", "j2"], "closeLane": "night",
        "switchMain": true, "signedOut": ["t1"]}}));
    assert_eq!(plan.jobs, 2);
    assert_eq!(plan.close_lane.as_deref(), Some("night"));
    assert!(plan.switch_main);
    assert_eq!(parse_move_plan(&json!({"plan": {"jobs": 3}})).jobs, 3);
}

#[test]
fn a_move_all_result_names_what_failed_and_a_late_reply_is_pending() {
    let done = parse_move_result(&json!({"closedLane": "night", "switchedTo": "a2",
        "moved": ["job-1", "job-2"],
        "errors": {"job-3": "Couldn't move it: claude stop failed",
                   "accounts": "The lane's login can't be read."}}));
    assert_eq!(done.moved, ["job-1", "job-2"]);
    assert!(!done.pending);
    let banner = crate::accounts::flows::move_all_banner(&done).unwrap();
    assert!(banner.warning);
    assert_eq!(
        banner.text,
        "Moved 2 sessions. Not moved: job-3 (Couldn't move it: claude stop failed); \
         accounts (The lane's login can't be read.)"
    );
    let clean = parse_move_result(&json!({"moved": ["job-1"], "errors": {}}));
    let banner = crate::accounts::flows::move_all_banner(&clean).unwrap();
    assert_eq!(
        (banner.text.as_str(), banner.warning),
        ("Moved 1 session.", false)
    );
    let late = parse_move_result(&json!({"state": "moving"}));
    assert!(late.pending && late.moved.is_empty());
    assert_eq!(
        crate::accounts::flows::move_all_banner(&late).unwrap().text,
        "Moving the sessions; this says how it went when it ends."
    );
    assert!(
        !parse_move_result(&json!({"reason": "switch"})).is_result(),
        "an accounts event that isn't a move's end"
    );
    assert!(parse_move_result(&json!({"moved": []})).is_result());
}

#[test]
fn claude_usage_is_read_per_account_with_its_reasons_and_the_refreshing_flag() {
    let call = Call::limits_usage(true);
    assert_eq!(
        (call.op, call.args),
        ("limits.usage", json!({"refresh": true}))
    );
    let reply = json!({"accounts_on": true, "refreshing": true,
        "reports": {"a1": {"fetched": 5.0, "groups": [{"name": null, "bars": [
            {"label": "5 hours", "kind": "session", "percent": 42.0, "resets_at": null}]}]}},
        "errors": {"a2": "The saved login has expired. Add the account again to sign in.",
                   "a3": 7}});
    let usage = parse_claude_usage(&reply);
    assert_eq!(usage.reports["a1"].groups[0].bars[0].percent, 42.0);
    assert_eq!(
        usage.errors.len(),
        1,
        "a reason that isn't text is left out"
    );
    assert!(usage.errors["a2"].starts_with("The saved login"));
    assert!(still_refreshing(&reply));
    assert!(!still_refreshing(&json!({"reports": {}})));
    assert_eq!(parse_claude_usage(&Value::Null), ClaudeUsage::default());
}

#[test]
fn the_settings_limit_rows_reach_the_daemon_as_set_mode() {
    let call = Call::limits_setting("antigravityLimitMode", &json!("notifyAndSwitch")).unwrap();
    assert_eq!(call.op, "limits.set_mode");
    assert_eq!(
        call.args,
        json!({"provider": "antigravity", "mode": "notifyAndSwitch"})
    );
    assert_eq!(
        Call::limits_setting("codexLimitMode", &json!("off"))
            .unwrap()
            .args,
        json!({"provider": "codex", "mode": "off"})
    );
    assert_eq!(
        Call::limits_setting("limitSwitchAt", &json!(92))
            .unwrap()
            .args,
        json!({"provider": "claude", "switch_at": 92})
    );
    assert!(Call::limits_setting("hideNotch", &json!(true)).is_none());
    assert!(Call::limits_setting("limitMode", &json!(3)).is_none());
}

#[test]
fn lanes_reply_reads_codex_support_and_accounts_tolerantly() {
    let reply = parse_lanes_reply(&json!({
        "lanes": [{"name": "night", "path": "lanes/night", "accountID": "a2", "email": "ops@example.com"}],
        "codexLanesSupported": true,
        "codexAccounts": [
            {
                "id": "raw-1",
                "opaqueId": "acct-1111111111111111",
                "label": "a***@e***.com",
                "organization": "personal",
                "active": true,
                "signedIn": true,
                "limits": {"fetched": 10.0, "groups": [{"name": "Codex", "bars": [
                    {"label": "5h", "kind": "session", "percent": 25.0, "resets_at": 99.0}
                ]}]},
                "sessions": 2
            },
            {
                "id": "raw-2",
                "opaqueId": "acct-2222222222222222",
                "label": "b***@e***.com",
                "organization": "personal",
                "active": false,
                "signedIn": false,
                "limits": null,
                "sessions": 1
            },
            {
                "id": "raw-3",
                "opaqueId": "acct-3333333333333333",
                "label": "c***@e***.com",
                "organization": "work",
                "active": false,
                "signedIn": null,
                "sessions": 0
            },
            {"label": "missing id"}
        ]
    }));
    assert_eq!(reply.lanes.len(), 1);
    assert!(reply.codex_supported);
    assert_eq!(reply.codex_accounts.len(), 3);
    assert_eq!(
        reply.codex_accounts[0].opaque_id.as_deref(),
        Some("acct-1111111111111111")
    );
    assert_eq!(
        reply.codex_accounts[0].organization.as_deref(),
        Some("personal")
    );
    assert!(reply.codex_accounts[0].active);
    assert_eq!(reply.codex_accounts[0].signed_in, Some(true));
    assert_eq!(reply.codex_accounts[0].sessions, 2);
    assert!(reply.codex_accounts[0].limits.is_some());
    assert_eq!(reply.codex_accounts[1].signed_in, Some(false));
    assert!(reply.codex_accounts[1].limits.is_none());
    assert_eq!(reply.codex_accounts[2].signed_in, None);
    assert_eq!(
        reply.codex_accounts[2].organization.as_deref(),
        Some("work")
    );
    assert_eq!(parse_lanes_reply(&Value::Null), LanesReply::default());
}
