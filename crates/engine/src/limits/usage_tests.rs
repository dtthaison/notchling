use super::usage::*;
use serde_json::json;

#[test]
fn fixed_keys() {
    let usage = parse_usage(
        &json!({
            "five_hour": {"utilization": 42.0, "resets_at": "2026-11-01T15:00:00Z"},
            "seven_day": {"utilization": 10.0},
            "seven_day_opus": {"utilization": 3.0},
        }),
        7.0,
    );
    assert_eq!(usage.session.map(|w| w.percent), Some(42.0));
    assert!(usage.session.and_then(|w| w.resets_at).is_some());
    assert_eq!(usage.week.map(|w| w.percent), Some(10.0));
    let names: Vec<_> = usage.models.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["Opus"]);
    assert_eq!(usage.fetched, 7.0);
}

#[test]
fn limits_list_fills_a_missing_session() {
    let usage = parse_usage(
        &json!({
            "five_hour": null,
            "limits": [
                {"kind": "five_hour", "group": "session", "percent": 61.0, "resets_at": "2026-11-01T15:00:00Z"},
                {"kind": "seven_day", "group": "weekly", "percent": 30.0},
                {"kind": "seven_day", "group": "weekly", "percent": 12.0},
                {"kind": "model_week", "group": "weekly", "percent": 70.0,
                 "scope": {"model": {"display_name": "Opus"}}},
                {"kind": "daily_requests", "group": "daily", "percent": 5.0},
                {"kind": "no_percent", "group": "weekly"},
            ],
        }),
        0.0,
    );
    assert_eq!(usage.session.map(|w| w.percent), Some(61.0));
    assert_eq!(
        usage.week.map(|w| w.percent),
        Some(30.0),
        "the higher of two weekly limits wins"
    );
    assert_eq!(usage.models.len(), 1);
    assert_eq!(usage.models[0].name, "Opus");
    assert_eq!(usage.models[0].window.percent, 70.0);
    let other: Vec<_> = usage.other.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(other, ["Daily Requests"]);
    assert_eq!(
        usage.raw.last(),
        Some(&RawKey::Limit {
            key: "limits[5]".into(),
            kind: Some("no_percent".into()),
            model: None,
            percent: None,
        })
    );
}

#[test]
fn a_scoped_limit_replaces_the_fixed_model_key() {
    let usage = parse_usage(
        &json!({
            "seven_day_opus": {"utilization": 3.0},
            "limits": [{"kind": "x", "percent": 50.0, "scope": {"model": {"display_name": "Opus"}}}],
        }),
        0.0,
    );
    assert_eq!(usage.models.len(), 1);
    assert_eq!(usage.models[0].window.percent, 50.0);
}

#[test]
fn a_surface_scope_names_the_limit_and_integers_count() {
    let usage = parse_usage(
        &json!({"limits": [{"kind": "app_week", "percent": 8, "scope": {"surface": {"display_name": "Claude Code"}}}]}),
        0.0,
    );
    assert_eq!(usage.models[0].name, "Claude Code");
    assert_eq!(usage.models[0].window.percent, 8.0);
}

#[test]
fn an_empty_response_has_nothing() {
    let usage = parse_usage(&json!({}), 0.0);
    assert!(usage.session.is_none() && usage.week.is_none());
    assert!(usage.models.is_empty() && usage.other.is_empty());
    assert!(parse_usage(&json!("nonsense"), 0.0)
        .stopping_windows()
        .is_empty());
}

#[test]
fn stopping_windows_are_session_week_and_unknown_account_wide() {
    let usage = parse_usage(
        &json!({
            "five_hour": {"utilization": 1.0},
            "seven_day": {"utilization": 2.0},
            "seven_day_opus": {"utilization": 99.0},
            "limits": [{"kind": "monthly", "group": "monthly", "percent": 3.0}],
        }),
        0.0,
    );
    let percents: Vec<_> = usage.stopping_windows().iter().map(|w| w.percent).collect();
    assert_eq!(
        percents,
        [1.0, 2.0, 3.0],
        "a model's weekly limit doesn't stop the account"
    );
}

const FABLE: &str = include_str!("../../tests/fixtures/limits/usage-fable.json");

#[test]
fn a_fixed_weekly_key_for_a_newer_model_is_a_per_model_window() {
    let json: serde_json::Value = serde_json::from_str(FABLE).unwrap();
    let usage = parse_usage(&json, 5.0);
    let models: Vec<_> = usage
        .models
        .iter()
        .map(|m| (m.name.as_str(), m.window.percent))
        .collect();
    assert_eq!(models, [("Opus", 12.0), ("Sonnet", 3.0), ("Fable", 67.0)]);
    assert!(usage.models[2].window.resets_at.is_some());
    assert_eq!(usage.session.map(|w| w.percent), Some(23.0));
    assert_eq!(usage.week.map(|w| w.percent), Some(41.0));
}

#[test]
fn raw_keys_keep_nulls_and_numbers_in_key_order() {
    let mut input: serde_json::Value = serde_json::from_str(FABLE).unwrap();
    for percent in [Some(67.0), None] {
        if percent.is_none() {
            input["seven_day_fable"] = serde_json::Value::Null;
        }
        let raw = parse_usage(&input, 5.0).raw;
        let keys: Vec<_> = raw
            .iter()
            .map(|row| match row {
                RawKey::Window { key, .. } | RawKey::Limit { key, .. } => key.as_str(),
            })
            .collect();
        assert_eq!(
            keys,
            [
                "extra_usage",
                "five_hour",
                "seven_day",
                "seven_day_cowork",
                "seven_day_fable",
                "seven_day_oauth_apps",
                "seven_day_opus",
                "seven_day_sonnet"
            ]
        );
        assert_eq!(
            raw[4],
            RawKey::Window {
                key: "seven_day_fable".into(),
                percent,
                resets_at: percent
                    .and_then(|_| crate::transcript::util::parse_date("2026-11-18T09:00:00+00:00")),
            }
        );
    }
}

#[test]
fn a_per_model_window_never_stops_or_switches_an_account() {
    let json: serde_json::Value = serde_json::from_str(FABLE).unwrap();
    let usage = parse_usage(&json, 5.0);
    let percents: Vec<_> = usage.stopping_windows().iter().map(|w| w.percent).collect();
    assert_eq!(percents, [23.0, 41.0], "Fable at 67 is display only");
    assert!(usage.other.is_empty());
}

#[test]
fn weekly_keys_without_a_reading_are_skipped_and_a_scoped_limit_merges_by_name() {
    let usage = parse_usage(
        &json!({
            "seven_day_cowork": null,
            "seven_day_oauth_apps": {"resets_at": "2026-11-18T09:00:00+00:00"},
            "seven_day_fable": {"utilization": 20.0},
            "limits": [{"kind": "x", "percent": 55.0, "scope": {"model": {"display_name": "Fable"}}}],
        }),
        0.0,
    );
    assert_eq!(usage.models.len(), 1);
    assert_eq!(usage.models[0].name, "Fable");
    assert_eq!(usage.models[0].window.percent, 55.0);
}

#[test]
fn raw_keys_drop_text_that_is_not_a_plain_name() {
    let long = "x".repeat(80);
    let json = json!({
        "seven_day_fable": {"utilization": 20.0},
        "sk-ant-oat01-abcdefghijklmnopqrstuvwxyz0123456789abcdef": {"utilization": 1.0},
        "limits": [
            {"kind": "weekly", "percent": 5.0, "scope": {"model": {"display_name": "Fable"}}},
            {"kind": "Bearer abc/def+ghi=", "percent": 6.0, "scope": {"model": {"display_name": long}}}
        ]
    });
    let raw = parse_usage(&json, 1.0).raw;
    let text = serde_json::to_string(&raw).unwrap();
    assert!(text.contains("seven_day_fable"), "{text}");
    assert!(text.contains("Fable"), "{text}");
    assert!(!text.contains("sk-ant"), "{text}");
    assert!(!text.contains("Bearer"), "{text}");
    assert!(!text.contains(&long), "{text}");
    assert_eq!(raw.len(), 3, "{text}");
}

#[test]
fn as_of_empties_the_windows_whose_reset_has_passed_and_keeps_the_rest() {
    let window = |percent: f64, resets_at: Option<f64>| UsageWindow { percent, resets_at };
    let named = |name: &str, percent: f64, resets_at: Option<f64>| NamedWindow {
        name: name.to_string(),
        window: window(percent, resets_at),
    };
    let usage = AccountUsage {
        session: Some(window(100.0, Some(50.0))),
        week: Some(window(90.0, Some(150.0))),
        models: vec![named("Opus", 80.0, Some(100.0))],
        other: vec![named("Extra", 70.0, None)],
        fetched: 7.0,
        ..AccountUsage::default()
    };
    let now = usage.clone().as_of(100.0);
    assert_eq!(now.session, Some(window(0.0, None)));
    assert_eq!(now.week, usage.week);
    assert_eq!(now.models, [named("Opus", 0.0, None)]);
    assert_eq!(now.other, usage.other);
    assert_eq!(now.fetched, 7.0);
}

#[test]
fn as_of_keeps_a_window_whose_reset_time_is_older_than_the_reading() {
    let window = |resets_at: f64| UsageWindow {
        percent: 100.0,
        resets_at: Some(resets_at),
    };
    let usage = AccountUsage {
        session: Some(window(50.0)),
        week: Some(window(60.0)),
        fetched: 60.0,
        ..AccountUsage::default()
    };
    let now = usage.clone().as_of(100.0);
    assert_eq!(now.session, usage.session);
    assert_eq!(now.week, usage.week);
}
