use super::config::*;
use crate::github::types::hash_text;
use serde_json::{json, Value};

const COMMITTED: &str = include_str!("../../../../.notchling/delivery.json");

fn patched(path: &str, value: Option<Value>) -> String {
    patch(COMMITTED, path, value)
}

fn patch(base: &str, path: &str, value: Option<Value>) -> String {
    let mut root: Value = serde_json::from_str(base).unwrap();
    let mut parts: Vec<&str> = path.split('.').collect();
    let last = parts.pop().unwrap();
    let mut node = &mut root;
    for part in parts {
        node = node.get_mut(part).unwrap();
    }
    let map = node.as_object_mut().unwrap();
    match value {
        Some(value) => {
            map.insert(last.into(), value);
        }
        None => {
            map.remove(last);
        }
    }
    root.to_string()
}

fn invalid_field(text: &str) -> Option<&'static str> {
    match parse(text) {
        Err(Problem::Invalid { field, .. }) => Some(field),
        _ => None,
    }
}

fn broken(text: &str) -> Problem {
    let loaded = load(Some(text));
    assert_eq!(loaded.state, State::Broken);
    assert_eq!(loaded.config, Config::defaults());
    assert_eq!(loaded.hash, Some(hash_text(text)));
    loaded.problem.unwrap()
}

#[test]
fn committed_file_is_valid() {
    let loaded = load(Some(COMMITTED));
    assert_eq!(loaded.state, State::Valid);
    assert_eq!(loaded.problem, None);
    assert_eq!(loaded.hash, Some(hash_text(COMMITTED)));
    assert_eq!(loaded.config.approvers, vec!["dtthaison".to_string()]);
    assert_eq!(loaded.config.main, "release");
    assert_eq!(parse(COMMITTED).unwrap(), loaded.config);
}

#[test]
fn phase_defaults_to_zero_and_reads_zero_to_four() {
    assert_eq!(Config::defaults().phase, 0);
    let absent = patched("phase", None);
    assert_eq!(parse(&absent).unwrap().phase, 0);
    for phase in 0..=4u8 {
        let text = patched("phase", Some(json!(phase)));
        assert_eq!(parse(&text).unwrap().phase, phase);
    }
}

#[test]
fn phase_outside_zero_to_four_is_invalid() {
    for value in [json!(5), json!(255), json!(-1), json!("1"), json!(1.5)] {
        let text = patched("phase", Some(value.clone()));
        assert!(parse(&text).is_err(), "{value}");
    }
}

#[test]
fn missing_file_is_defaults() {
    let loaded = load(None);
    assert_eq!(loaded.state, State::Missing);
    assert_eq!(loaded.config, Config::defaults());
    assert_eq!(loaded.problem, None);
    assert_eq!(loaded.hash, None);
    let config = Config::defaults();
    assert!(config.approvers.is_empty());
    assert_eq!(config.reviewer_app, None);
    assert!(config.author_apps.is_empty());
    assert_eq!(config.tiers, Tiers::default());
    assert!(config.tiers.t2.is_empty());
    assert!(config.tiers.t0.is_empty());
    assert!(config.tiers.t0_new_only.is_empty());
    assert!(config.tiers.tests.is_empty());
    assert!(config.tiers.generated.is_empty());
    assert_eq!(config.branch, "main");
    assert_eq!(config.main, "release");
}

#[test]
fn absent_keys_take_defaults() {
    let config = parse(r#"{"version":1,"approvers":["a"]}"#).unwrap();
    let mut want = Config::defaults();
    want.approvers = vec!["a".into()];
    assert_eq!(config, want);
    assert_eq!(config.size.t0_lines, 300);
    assert_eq!(config.size.t1_lines, 400);
    assert_eq!(config.size.t1_files, 20);
    assert_eq!(config.size.t1_commits, 3);
    assert_eq!(config.bug_repro.issue_label, "bug");
    assert_eq!(config.bug_repro.check, "repro");
    assert_eq!(config.train.batch, 1);
    assert_eq!(config.train.max_batch, 1);
    assert_eq!(config.train.timeout_minutes, 90);
    assert_eq!(config.train.after_land, None);
    assert_eq!(config.quarantine.file, ".notchling/quarantine.json");
    assert_eq!(config.quarantine.max, 15);
    assert_eq!(config.quarantine.days, 14);
    assert_eq!(config.sampling.per_day, 5);
    assert_eq!(config.sampling.pause_if_unsampled_days, 3);
}

#[test]
fn round_trips() {
    let config = parse(COMMITTED).unwrap();
    let text = serde_json::to_string(&config).unwrap();
    assert_eq!(parse(&text).unwrap(), config);
}

#[test]
fn wire_names_are_camel_case() {
    let value = serde_json::to_value(parse(COMMITTED).unwrap()).unwrap();
    assert!(value.get("reviewerApp").is_some());
    assert!(value.get("authorApps").is_some());
    assert!(value.get("bugRepro").is_some());
    assert!(value["tiers"].get("t0NewOnly").is_some());
    assert!(value["capabilities"].get("t1WithAck").is_some());
    assert!(value["size"].get("t1Commits").is_some());
    assert!(value["train"].get("maxBatch").is_some());
    assert!(value["train"].get("timeoutMinutes").is_some());
    assert!(value["train"].get("afterLand").is_some());
    assert!(value["sampling"].get("pauseIfUnsampledDays").is_some());
}

#[test]
fn state_serializes_lowercase() {
    assert_eq!(
        serde_json::to_string(&State::Missing).unwrap(),
        "\"missing\""
    );
    assert_eq!(serde_json::to_string(&State::Valid).unwrap(), "\"valid\"");
    assert_eq!(serde_json::to_string(&State::Broken).unwrap(), "\"broken\"");
}

#[test]
fn invalid_json_is_broken() {
    assert!(matches!(broken("{"), Problem::Unreadable(_)));
    assert!(matches!(broken(""), Problem::Unreadable(_)));
}

#[test]
fn unknown_keys_are_broken() {
    let top = patched("bogus", Some(json!(1)));
    assert_eq!(broken(&top), Problem::Unknown("bogus".into()));
    let nested = patched("tiers.bogus", Some(json!([])));
    assert_eq!(broken(&nested), Problem::Unknown("tiers.bogus".into()));
    assert_eq!(
        Problem::Unknown("tiers.bogus".into()).to_string(),
        ".notchling/delivery.json has an unknown key: tiers.bogus"
    );
}

#[test]
fn lenient_parse_accepts_unknown_keys() {
    let top = patched("bogus", Some(json!({"b": 1})));
    let config = parse_lenient(&top).unwrap();
    assert_eq!(config.extra.get("bogus"), Some(&json!({"b": 1})));
    assert_eq!(parse(&top), Err(Problem::Unknown("bogus".into())));
    let nested = patched("size.bogus", Some(json!(true)));
    assert_eq!(
        parse_lenient(&nested).unwrap().size.extra.get("bogus"),
        Some(&json!(true))
    );
    assert!(parse_lenient("{").is_err());
    assert_eq!(
        parse_lenient(&patched("version", Some(json!(2)))),
        Err(Problem::Version(2))
    );
    assert_eq!(
        invalid_field_lenient(&patched("size.t1Files", Some(json!(0)))),
        Some("size.t1Files")
    );
}

fn invalid_field_lenient(text: &str) -> Option<&'static str> {
    match parse_lenient(text) {
        Err(Problem::Invalid { field, .. }) => Some(field),
        _ => None,
    }
}

#[test]
fn unknown_keys_lists_nested_paths() {
    assert!(parse(COMMITTED).unwrap().unknown_keys().is_empty());
    let mut text = patched("x", Some(json!({"b": 1})));
    text = patch(&text, "tiers.bogus", Some(json!(["z"])));
    text = patch(&text, "train.also", Some(json!(1)));
    let config = parse_lenient(&text).unwrap();
    assert_eq!(
        config.unknown_keys(),
        vec!["tiers.bogus", "train.also", "x"]
    );
    assert_eq!(parse(&text), Err(Problem::Unknown("tiers.bogus".into())));
    assert_eq!(
        validate(&config),
        Err(Problem::Unknown("tiers.bogus".into()))
    );
    assert_eq!(validate_fields(&config), Ok(()));
}

#[test]
fn unknown_keys_survive_a_round_trip() {
    let text = patched("tiers.bogus", Some(json!(["z"])));
    let config = parse_lenient(&text).unwrap();
    let again = serde_json::to_string(&config).unwrap();
    assert_eq!(parse_lenient(&again).unwrap(), config);
}

#[test]
fn version_must_be_one() {
    assert_eq!(
        broken(&patched("version", Some(json!(2)))),
        Problem::Version(2)
    );
    assert_eq!(
        broken(&patched("version", Some(json!(0)))),
        Problem::Version(0)
    );
    assert!(matches!(
        broken(&patched("version", None)),
        Problem::Unreadable(_)
    ));
}

#[test]
fn too_large_is_broken() {
    let pad = "x".repeat(MAX_BYTES);
    let text = format!(r#"{{"version":1,"approvers":["a"],"pad":"{pad}"}}"#);
    assert!(text.len() > MAX_BYTES);
    assert_eq!(broken(&text), Problem::TooLarge);
    assert_eq!(parse(&text), Err(Problem::TooLarge));
}

#[test]
fn unreadable_message_is_cut() {
    let text = patched("version", Some(json!("k".repeat(500))));
    match broken(&text) {
        Problem::Unreadable(message) => assert_eq!(message.chars().count(), 200),
        other => panic!("expected Unreadable, got {other:?}"),
    }
}

#[test]
fn no_approvers_is_broken() {
    let problem = broken(r#"{"version":1}"#);
    assert!(matches!(
        problem,
        Problem::Invalid {
            field: "approvers",
            ..
        }
    ));
}

#[test]
fn bad_values_name_their_field() {
    let cases: Vec<(&str, Value, &str)> = vec![
        ("approvers", json!([]), "approvers"),
        ("approvers", json!(["bad name"]), "approvers"),
        ("approvers", json!(["-lead"]), "approvers"),
        ("approvers", json!(["a", "A"]), "approvers"),
        ("approvers", json!(["x".repeat(40)]), "approvers"),
        (
            "approvers",
            json!((0..21).map(|i| format!("u{i}")).collect::<Vec<_>>()),
            "approvers",
        ),
        ("reviewerApp", json!("notchling-delivery"), "reviewerApp"),
        ("reviewerApp", json!("[bot]"), "reviewerApp"),
        ("authorApps", json!(["ok[bot]", "bad"]), "authorApps"),
        (
            "authorApps",
            json!((0..11).map(|i| format!("a{i}[bot]")).collect::<Vec<_>>()),
            "authorApps",
        ),
        ("verifierAppId", json!("12ab"), "verifierAppId"),
        ("verifierAppId", json!(""), "verifierAppId"),
        ("deliveryAppId", json!("12ab"), "deliveryAppId"),
        ("deliveryAppId", json!("12"), "deliveryAppId"),
        ("deliveryAppKey", json!("Bad Name"), "deliveryAppKey"),
        ("deliveryAppKey", json!("fine-name"), "deliveryAppId"),
        ("branch", json!("../x"), "branch"),
        ("branch", json!("-x"), "branch"),
        ("branch", json!("/x"), "branch"),
        ("branch", json!("x/"), "branch"),
        ("branch", json!("x.lock"), "branch"),
        ("branch", json!("a..b"), "branch"),
        ("branch", json!(""), "branch"),
        ("branch", json!("."), "branch"),
        ("branch", json!("./a"), "branch"),
        ("branch", json!("a/."), "branch"),
        ("branch", json!("a//b"), "branch"),
        ("branch", json!("foo.lock/bar"), "branch"),
        ("branch", json!(".hidden"), "branch"),
        ("phase", json!(5), "phase"),
        ("main", json!("Release"), "main"),
        ("main", json!("1st"), "main"),
        ("main", json!(""), "main"),
        ("main", json!("a".repeat(21)), "main"),
        ("tiers.t2", json!(["a/../b"]), "tiers.t2"),
        ("tiers.t0", json!(["/abs"]), "tiers.t0"),
        ("tiers.t0NewOnly", json!(["a\\b"]), "tiers.t0NewOnly"),
        ("tiers.tests", json!([""]), "tiers.tests"),
        ("tiers.generated", json!(["!/abs"]), "tiers.generated"),
        ("tiers.generated", json!(["!"]), "tiers.generated"),
        ("tiers.t2", json!(["a".repeat(201)]), "tiers.t2"),
        (
            "tiers.t2",
            json!((0..501).map(|i| format!("p{i}")).collect::<Vec<_>>()),
            "tiers.t2",
        ),
        ("capabilities.t2", json!(["cap-x"]), "capabilities.t2"),
        ("capabilities.t2", json!(["CAP-"]), "capabilities.t2"),
        (
            "capabilities.t1WithAck",
            json!(["CAP-a"]),
            "capabilities.t1WithAck",
        ),
        ("size.t0Lines", json!(401), "size.t0Lines"),
        ("size.t0Lines", json!(0), "size.t0Lines"),
        ("size.t1Lines", json!(100_001), "size.t1Lines"),
        ("size.t1Files", json!(1001), "size.t1Files"),
        ("size.t1Commits", json!(0), "size.t1Commits"),
        ("bugRepro.issueLabel", json!(""), "bugRepro.issueLabel"),
        (
            "bugRepro.issueLabel",
            json!("bad;label"),
            "bugRepro.issueLabel",
        ),
        ("bugRepro.check", json!(" lead"), "bugRepro.check"),
        ("checks.pr", json!(["a", "a"]), "checks.pr"),
        ("checks.train", json!([" lead"]), "checks.train"),
        ("checks.train", json!(["bad;name"]), "checks.train"),
        (
            "checks.pr",
            json!((0..51).map(|i| format!("c{i}")).collect::<Vec<_>>()),
            "checks.pr",
        ),
        ("train.batch", json!(51), "train.batch"),
        ("train.batch", json!(0), "train.batch"),
        ("train.batch", json!(5), "train.maxBatch"),
        ("train.maxBatch", json!(51), "train.maxBatch"),
        ("train.timeoutMinutes", json!(0), "train.timeoutMinutes"),
        ("train.timeoutMinutes", json!(1441), "train.timeoutMinutes"),
        ("train.afterLand", json!("after"), "train.afterLand"),
        ("train.afterLand", json!("wait-for:"), "train.afterLand"),
        ("quarantine.file", json!("/etc/x"), "quarantine.file"),
        ("quarantine.file", json!("a/../x"), "quarantine.file"),
        ("quarantine.file", json!(""), "quarantine.file"),
        ("quarantine.file", json!("."), "quarantine.file"),
        ("quarantine.file", json!("./"), "quarantine.file"),
        ("quarantine.file", json!(".notchling/"), "quarantine.file"),
        ("quarantine.file", json!("a\nb"), "quarantine.file"),
        ("quarantine.max", json!(0), "quarantine.max"),
        ("quarantine.days", json!(0), "quarantine.days"),
        ("quarantine.days", json!(91), "quarantine.days"),
        ("sampling.perDay", json!(1001), "sampling.perDay"),
        (
            "sampling.pauseIfUnsampledDays",
            json!(0),
            "sampling.pauseIfUnsampledDays",
        ),
    ];
    for (path, value, field) in cases {
        let text = patched(path, Some(value.clone()));
        assert_eq!(invalid_field(&text), Some(field), "{path} = {value}");
        assert_eq!(load(Some(&text)).state, State::Broken, "{path} = {value}");
    }
}

#[test]
fn good_values_pass() {
    let cases: Vec<(&str, Value)> = vec![
        ("tiers.t0", json!(["!docs/**", "src/*.rs"])),
        ("train.afterLand", json!("wait-for:Deploy")),
        ("train.afterLand", Value::Null),
        ("reviewerApp", Value::Null),
        ("sampling.perDay", json!(0)),
        ("train.batch", json!(5)),
        ("branch", json!("release/1.x")),
        ("main", json!("a")),
        ("phase", json!(3)),
        ("checks.pr", json!([])),
        ("capabilities.t2", json!(["CAP-A1-B2"])),
        ("bugRepro.issueLabel", json!("type: bug")),
    ];
    for (path, value) in cases {
        let base = patched("train.maxBatch", Some(json!(5)));
        let text = patch(&base, path, Some(value.clone()));
        let parsed = parse(&text);
        assert!(parsed.is_ok(), "{path} = {value}: {parsed:?}");
    }
}

#[test]
fn negated_glob_is_kept_verbatim() {
    let text = patched("tiers.t0", Some(json!(["!docs/**"])));
    assert_eq!(parse(&text).unwrap().tiers.t0, vec!["!docs/**".to_string()]);
}

#[test]
fn main_token_is_kept_verbatim() {
    let text = patched("main", Some(json!("stable-line")));
    assert_eq!(parse(&text).unwrap().main, "stable-line");
}

#[test]
fn problem_text_is_plain() {
    assert_eq!(
        Problem::Version(2).to_string(),
        ".notchling/delivery.json version 2 is not supported (use 1)"
    );
    assert_eq!(
        Problem::Invalid {
            field: "size.t1Lines",
            why: "is out of range"
        }
        .to_string(),
        ".notchling/delivery.json: size.t1Lines is out of range"
    );
    assert_eq!(
        Problem::TooLarge.to_string(),
        ".notchling/delivery.json is larger than 64 KB"
    );
}

#[test]
fn the_delivery_app_is_named_by_its_number_and_its_vault_entry_together() {
    let text = r#"{"version":1,"approvers":["a"],"deliveryAppId":"123456","deliveryAppKey":"github-notchling-delivery-app-key"}"#;
    let config = parse(text).unwrap();
    assert_eq!(config.delivery_app_id.as_deref(), Some("123456"));
    assert_eq!(
        config.delivery_app_key.as_deref(),
        Some("github-notchling-delivery-app-key")
    );
    assert!(Config::defaults().delivery_app_id.is_none());
}

#[test]
fn one_app_may_be_both_and_the_verifier_app_is_not_needed() {
    let base = r#"{"version":1,"approvers":["a"],"deliveryAppId":"123456","deliveryAppKey":"k""#;
    for (extra, verifier) in [
        (r#","verifierAppId":"123456"}"#, Some("123456")),
        ("}", None),
        (r#","verifierAppId":"654321"}"#, Some("654321")),
    ] {
        let config = parse(&format!("{base}{extra}")).unwrap();
        assert_eq!(config.verifier_app_id.as_deref(), verifier);
        assert_eq!(config.delivery_app_id.as_deref(), Some("123456"));
    }
}

#[test]
fn the_release_section_takes_absolute_paths_and_an_https_feed() {
    let good = r#"{"version":1,"approvers":["a"],"releaseFeed":"https://example.com/appcast.xml","release":{"repo":"/Users/me/notchling","python":"/usr/bin/python3","smokeMachine":"m1","bundles":{"m1":"/Users/ci/build/Notchling.app"}}}"#;
    let config = parse(good).unwrap();
    assert_eq!(config.release.repo.as_deref(), Some("/Users/me/notchling"));
    assert_eq!(
        config.release.bundle_on("m1"),
        Some("/Users/ci/build/Notchling.app")
    );
    assert_eq!(config.release.bundle_on("m2"), None);
    assert!(Config::defaults().release.smoke_machine.is_none());
    for (bad, field) in [
        (r#""releaseFeed":"http://x.example/a.xml""#, "releaseFeed"),
        (r#""release":{"repo":"relative/path"}"#, "release.repo"),
        (r#""release":{"python":"python3"}"#, "release.python"),
        (
            r#""release":{"smokeMachine":"m 1"}"#,
            "release.smokeMachine",
        ),
        (
            r#""release":{"bundles":{"m1":"build/Notchling.app"}}"#,
            "release.bundles",
        ),
        (r#""release":{"other":1}"#, "release.other"),
        (r#""floor":{"paths":["/abs"]}"#, "floor.paths"),
    ] {
        let text = format!(r#"{{"version":1,"approvers":["a"],{bad}}}"#);
        let error = parse(&text).unwrap_err().to_string();
        assert!(error.contains(field), "{bad}: {error}");
    }
}
