use super::*;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| (*w).to_string()).collect()
}

fn checked(name: &str, list: &[&str]) -> Result<Value, Failure> {
    let args = words(list);
    let parsed = parse(name, &args).map_err(Failure::usage)?;
    check(name, &parsed)
}

#[test]
fn a_flag_value_that_starts_with_two_dashes_is_a_usage_error() {
    for (name, list) in [
        ("limits", vec!["--tool", "--json"]),
        ("limits", vec!["--tool", "codex", "--pool", "--json"]),
        ("search", vec!["x", "--kind", "--since", "5"]),
        ("search", vec!["x", "--since", "--json"]),
        ("limits", vec!["--socket", "--tool", "codex"]),
        ("limits", vec!["--tool", ""]),
    ] {
        let failure = checked(name, &list).unwrap_err();
        assert_eq!(failure.exit, contract::BAD_REQUEST, "{list:?}");
    }
}

#[test]
fn inbox_takes_nothing_or_open() {
    assert!(checked("inbox", &[]).is_ok());
    assert!(checked("inbox", &["open"]).is_ok());
    for bad in [vec!["shut"], vec!["open", "now"]] {
        let failure = checked("inbox", &bad).unwrap_err();
        assert_eq!(failure.exit, contract::BAD_REQUEST, "{bad:?}");
    }
}

#[test]
fn inbox_open_fails_when_no_app_is_there_to_show_it() {
    for json in [true, false] {
        let mut ask = |_: &str, _: Value| Ok(json!({"ok": true, "shown": false}));
        assert_eq!(open_inbox(json, &mut ask), contract::NOT_RUNNING);
        let mut ask = |_: &str, _: Value| Ok(json!({"ok": true}));
        assert_eq!(open_inbox(json, &mut ask), contract::OK);
    }
}

#[test]
fn since_is_a_finite_number_of_seconds_from_zero() {
    for bad in ["NaN", "inf", "-inf", "-1", "soon"] {
        let failure = checked("search", &["x", "--since", bad]).unwrap_err();
        assert_eq!(failure.exit, contract::BAD_REQUEST, "{bad}");
    }
    let query = checked("search", &["x", "--since", "0"]).unwrap();
    assert_eq!(query["since"], json!(0.0));
}

#[test]
fn usage_is_checked_before_any_connection() {
    for (name, list) in [
        ("limits", vec!["--tool", "nope"]),
        ("limits", vec!["--pool", "x"]),
        ("search", vec!["x", "--kind", "folders"]),
        ("awake", vec!["maybe"]),
        ("awake", vec!["on", "off"]),
    ] {
        assert!(checked(name, &list).is_err(), "{name} {list:?}");
    }
    assert_eq!(
        checked("awake", &["on"]).unwrap()["mode"],
        json!("on"),
        "on and off are settled before a socket is opened"
    );
}

#[test]
fn raw_limits_is_a_claude_flag_and_prints_one_line_per_key() {
    assert!(checked("limits", &["--raw"]).is_err());
    assert!(checked("limits", &["--raw", "--tool", "codex"]).is_err());
    assert_eq!(
        checked("limits", &["--raw", "--tool", "claude"]).unwrap(),
        json!({"tool": "claude", "raw": true})
    );

    let mut out = Vec::new();
    write_raw_rows(
        &[
            json!({"key": "seven_day_fable", "percent": 67.0, "resetsAt": null}),
            json!({"key": "limits[0]", "kind": "model_week", "model": "Fable", "percent": 67.0}),
        ],
        &mut out,
    )
    .unwrap();
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "\"seven_day_fable\"\t67.0\tnull\n\"limits[0]\"\t\"model_week\"\t\"Fable\"\t67.0\n"
    );
}

#[test]
fn awake_on_forwards_the_socket_and_json_and_a_socket_named_on_is_not_the_word() {
    let args = words(&["--socket", "on", "off", "--json"]);
    let parsed = parse("awake", &args).unwrap();
    assert_eq!(parsed.words, words(&["off"]));
    assert_eq!(
        awake_set("off", &parsed, true),
        words(&["set", "mode", "off", "--socket", "on", "--json"])
    );
    let plain = parse("awake", &words(&["on"])).unwrap();
    assert_eq!(
        awake_set("on", &plain, false),
        words(&["set", "mode", "on"])
    );
}

#[test]
fn a_tool_that_is_not_usable_fails_with_the_real_reason_and_its_exit_code() {
    let query = json!({"tool": "codex"});
    for (reason, exit) in [
        ("credits_out", 1),
        ("pool_full", 1),
        ("signed_out", 1),
        ("stale", 1),
        ("limit_reached", 1),
        ("other_organization", 4),
    ] {
        let verdict = json!({"usable": false, "reason": reason});
        let failure = not_usable(&query, &verdict);
        assert_eq!(failure.reason, reason);
        assert_eq!(failure.exit, exit, "{reason}");
        assert!(failure.message.contains(reason), "{reason}");
    }
    let odd = not_usable(&query, &json!({"usable": false, "reason": "zzz"}));
    assert_eq!((odd.reason.as_str(), odd.exit), ("failed", 1));
    let none = not_usable(&query, &json!({"usable": false}));
    assert_eq!((none.reason.as_str(), none.exit), ("failed", 1));
}

#[test]
fn a_wrong_tool_or_pool_is_a_usage_error_that_says_what_was_wrong() {
    let tool = not_usable(
        &json!({"tool": "gemini"}),
        &json!({"usable": false, "reason": "unknown_tool", "tools": ["claude", "codex"]}),
    );
    assert_eq!((tool.reason.as_str(), tool.exit), ("unknown_tool", 2));
    assert_eq!(
        tool.message,
        "Unknown tool gemini. Pick one of: claude, codex."
    );
    let none = not_usable(
        &json!({"tool": "agy", "pool": "nope"}),
        &json!({"usable": false, "reason": "unknown_pool", "pools": ["Gemini Pro", "Claude"]}),
    );
    assert_eq!((none.reason.as_str(), none.exit), ("unknown_pool", 2));
    assert_eq!(
        none.message,
        "agy has no pool nope. Pick a pool with --pool: Gemini Pro, Claude."
    );
    let many = not_usable(
        &json!({"tool": "agy", "pool": "gem"}),
        &json!({"usable": false, "reason": "ambiguous_pool", "pools": ["Gemini Pro", "Gemini Flash"]}),
    );
    assert_eq!((many.reason.as_str(), many.exit), ("ambiguous_pool", 2));
    assert_eq!(
        many.message,
        "More than one pool of agy matches gem. Pick a pool with --pool: Gemini Pro, Gemini Flash."
    );
    for failure in [&tool, &none, &many] {
        assert!(!failure.message.contains("not usable now"));
    }
}

#[test]
fn search_mode_is_text_hybrid_or_semantic() {
    for mode in ["text", "hybrid", "semantic"] {
        let query = checked("search", &["x", "--mode", mode]).unwrap();
        assert_eq!(query["mode"], json!(mode));
    }
    assert!(checked("search", &["x"]).unwrap().get("mode").is_none());
    for bad in ["fuzzy", "HYBRID", "on"] {
        let failure = checked("search", &["x", "--mode", bad]).unwrap_err();
        assert_eq!(failure.exit, contract::BAD_REQUEST, "{bad}");
    }
    for list in [vec!["x", "--mode"], vec!["x", "--mode", "--json"]] {
        let failure = checked("search", &list).unwrap_err();
        assert_eq!(failure.exit, contract::BAD_REQUEST, "{list:?}");
    }
    assert!(checked("limits", &["--mode", "hybrid"]).is_err());
}

#[test]
fn wants_json_treats_the_token_after_mode_as_its_value() {
    let args = words(&["x", "--mode", "hybrid", "--json"]);
    assert!(contract::wants_json(&args));
    let args = words(&["x", "--mode", "--json"]);
    assert!(!contract::wants_json(&args));
}

#[test]
fn limits_recheck_takes_codex_or_agy_and_nothing_else() {
    assert_eq!(
        checked("limits recheck", &["--tool", "agy"]).unwrap(),
        json!({"tool": "agy"})
    );
    assert_eq!(
        checked("limits recheck", &["--tool", "antigravity"]).unwrap(),
        json!({"tool": "agy"})
    );
    assert_eq!(
        checked("limits recheck", &["--tool", "codex"]).unwrap(),
        json!({"tool": "codex"})
    );
    assert!(checked("limits recheck", &["--tool", "claude"]).is_err());
    assert!(checked("limits recheck", &[]).is_err());
    assert!(checked("limits recheck", &["--tool"]).is_err());
}

#[test]
fn limits_recheck_is_its_own_command() {
    let Ok(crate::cli::Command::Read { name, args }) =
        crate::cli::parse(words(&["limits", "recheck", "--tool", "agy", "--json"]))
    else {
        panic!("limits recheck is a read command");
    };
    assert_eq!(name, "limits recheck");
    assert_eq!(args, words(&["--tool", "agy", "--json"]));
}

#[test]
fn the_accounts_of_a_tool_that_is_not_usable_print_one_line_each() {
    let rows = vec![
        json!({"name": "a***@w***.com", "active": true, "off": true, "signedOut": false,
        "pools": [{"name": null, "windows": [
            {"label": "5 hours", "percent": 100.0, "resetsAt": 1.0},
            {"label": "Week", "percent": 7.4, "resetsAt": null},
        ]}]}),
        json!({"name": "b***@w***.com", "active": false, "off": false, "signedOut": true,
            "pools": []}),
        json!({"name": "c***@w***.com", "active": false, "off": false, "signedOut": false,
            "pools": [{"name": "Gemini", "windows": [{"label": "Week", "percent": 3.0}]}]}),
    ];
    let mut out = Vec::new();
    write_accounts(&rows, &mut out).unwrap();
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "a***@w***.com (in use, off for delegated work): 5 hours 100%, Week 7%\n\
         b***@w***.com (signed out): no reading\n\
         c***@w***.com: Gemini Week 3%\n"
    );
}
