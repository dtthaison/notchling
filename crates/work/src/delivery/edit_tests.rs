use super::config::*;
use super::edit::*;
use serde_json::{json, Value};
use std::collections::BTreeSet;

const COMMITTED: &str = include_str!("../../../../.notchling/delivery.json");

fn committed() -> Config {
    parse(COMMITTED).unwrap()
}

fn with_extras() -> String {
    let mut root: Value = serde_json::from_str(COMMITTED).unwrap();
    root["x"] = json!({"b": 1});
    root["tiers"]["bogus"] = json!(["z"]);
    root.to_string()
}

#[test]
fn committed_file_is_the_fixed_point() {
    assert_eq!(render(&committed()), COMMITTED);
}

#[test]
fn render_is_idempotent() {
    let once = render(&parse_lenient(&with_extras()).unwrap());
    let twice = render(&parse_lenient(&once).unwrap());
    assert_eq!(once, twice);
    let plain = render(&committed());
    assert_eq!(render(&parse(&plain).unwrap()), plain);
}

#[test]
fn key_tables_match_the_config() {
    let value = serde_json::to_value(Config::defaults()).unwrap();
    let top: BTreeSet<&str> = value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(top, TOP_KEYS.iter().copied().collect::<BTreeSet<&str>>());
    let mut sections = 0;
    for (name, keys) in SECTION_KEYS {
        let section: BTreeSet<&str> = value[name]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            section,
            keys.iter().copied().collect::<BTreeSet<&str>>(),
            "{name}"
        );
        sections += 1;
    }
    let objects = value
        .as_object()
        .unwrap()
        .values()
        .filter(|v| v.is_object())
        .count();
    assert_eq!(sections, objects);
}

#[test]
fn render_shapes() {
    let mut root: Value = serde_json::from_str(COMMITTED).unwrap();
    root["x"] = json!("a\"b\n");
    root["y"] = json!({});
    root["z"] = json!([{"a": 1}, []]);
    let text = render(&parse_lenient(&root.to_string()).unwrap());
    assert!(text.ends_with("}\n"));
    assert!(text.contains(r#"  "x": "a\"b\n","#));
    assert!(text.contains("  \"y\": {},"));
    assert!(text.contains("  \"z\": [{ \"a\": 1 }, []]\n"));
    assert!(text.contains("  \"size\": { \"t0Lines\": 300, \"t1Lines\": 400,"));
    assert!(text.contains("    \"t0NewOnly\": [],"));
}

#[test]
fn unknown_keys_survive_an_edit() {
    let text = with_extras();
    let before = render(&parse_lenient(&text).unwrap());
    let edit = set(Some(&text), "size.t1Lines", "500").unwrap();
    assert!(edit.content.contains(r#""x": { "b": 1 }"#));
    assert!(edit.content.contains(r#""bogus": ["z"]"#));
    assert_eq!(
        edit.unknown,
        vec!["tiers.bogus".to_string(), "x".to_string()]
    );
    assert_eq!(
        parse(&edit.content),
        Err(Problem::Unknown("tiers.bogus".into()))
    );
    assert!(parse_lenient(&edit.content).is_ok());
    assert_eq!(
        edit.content,
        before.replace("\"t1Lines\": 400", "\"t1Lines\": 500")
    );
    assert_eq!(edit.path, FILE);
}

#[test]
fn one_change_with_old_and_new() {
    let edit = set(Some(COMMITTED), "size.t1Lines", "500").unwrap();
    assert_eq!(
        edit.changes,
        vec![Change {
            key: "size.t1Lines".into(),
            from: json!(400),
            to: json!(500)
        }]
    );
    assert!(edit.unknown.is_empty());
    assert_eq!(parse(&edit.content).unwrap().size.t1_lines, 500);
}

#[test]
fn phase_is_set_as_a_number_from_zero_to_three() {
    for phase in 0..=3u8 {
        let edit = set(Some(COMMITTED), "phase", &phase.to_string()).unwrap();
        assert_eq!(parse(&edit.content).unwrap().phase, phase);
    }
    let edit = set(Some(COMMITTED), "phase", "1").unwrap();
    assert_eq!(
        edit.changes,
        vec![Change {
            key: "phase".into(),
            from: json!(3),
            to: json!(1)
        }]
    );
    assert!(edit.content.contains("\"phase\": 1,"));
    for bad in ["4", "-1", "1.5", "one", "300", "null"] {
        assert!(set(Some(COMMITTED), "phase", bad).is_err(), "{bad}");
    }
}

#[test]
fn a_list_is_set_by_json() {
    let edit = set(Some(COMMITTED), "tiers.t2", r#"["a","b"]"#).unwrap();
    assert_eq!(
        parse(&edit.content).unwrap().tiers.t2,
        vec!["a".to_string(), "b".to_string()]
    );
    assert!(edit.content.contains(r#""t2": ["a", "b"],"#));
    assert_eq!(
        edit.changes,
        vec![Change {
            key: "tiers.t2".into(),
            from: json!(["**"]),
            to: json!(["a", "b"])
        }]
    );
}

#[test]
fn plain_text_is_a_string() {
    let edit = set(Some(COMMITTED), "branch", "release").unwrap();
    assert_eq!(parse(&edit.content).unwrap().branch, "release");
    assert_eq!(edit.changes.len(), 1);
    assert_eq!(edit.changes[0].to, json!("release"));
}

#[test]
fn null_clears_an_optional() {
    let edit = set(Some(COMMITTED), "reviewerApp", "null").unwrap();
    assert_eq!(parse(&edit.content).unwrap().reviewer_app, None);
    assert!(edit.content.contains("\"reviewerApp\": null,"));
}

#[test]
fn a_value_of_the_wrong_type_is_bad() {
    assert!(matches!(
        set(Some(COMMITTED), "size.t1Lines", "abc"),
        Err(EditError::BadValue(_))
    ));
    assert!(matches!(
        set(Some(COMMITTED), "approvers", "5"),
        Err(EditError::BadValue(_))
    ));
}

#[test]
fn an_invalid_result_has_no_content() {
    let result = set(Some(COMMITTED), "size.t1Lines", "0");
    assert!(matches!(
        result,
        Err(EditError::Invalid(Problem::Invalid {
            field: "size.t1Lines",
            ..
        }))
    ));
}

#[test]
fn version_is_read_only() {
    assert_eq!(
        set(Some(COMMITTED), "version", "2"),
        Err(EditError::ReadOnly("version".into()))
    );
}

#[test]
fn unknown_names_are_refused() {
    for key in [
        "nope",
        "tiers.nope",
        "tiers.t2.x",
        "reviewerApp.x",
        "",
        "a.b.c",
        "x",
    ] {
        assert_eq!(
            set(Some(COMMITTED), key, "1"),
            Err(EditError::NoSuchKey(key.to_string())),
            "{key}"
        );
    }
    let extras = with_extras();
    assert_eq!(
        set(Some(&extras), "tiers.bogus", "[]"),
        Err(EditError::NoSuchKey("tiers.bogus".into()))
    );
}

#[test]
fn setting_the_same_value_changes_nothing() {
    let edit = set(Some(COMMITTED), "branch", "main").unwrap();
    assert!(edit.changes.is_empty());
    assert_eq!(edit.content, COMMITTED);
}

#[test]
fn several_edits_are_ordered_by_key() {
    let edit = apply(
        Some(COMMITTED),
        &[
            ("size.t1Lines", "500"),
            ("branch", "release"),
            ("size.t1Lines", "600"),
        ],
    )
    .unwrap();
    let keys: Vec<&str> = edit.changes.iter().map(|c| c.key.as_str()).collect();
    assert_eq!(keys, vec!["branch", "size.t1Lines"]);
    assert_eq!(edit.changes[1].to, json!(600));
}

#[test]
fn get_reads_a_leaf_a_section_and_everything() {
    let config = committed();
    assert_eq!(get(&config, "size.t1Lines"), Ok(json!(400)));
    assert_eq!(get(&config, "version"), Ok(json!(1)));
    assert_eq!(get(&config, "approvers"), Ok(json!(["dtthaison"])));
    assert_eq!(get(&config, "train.afterLand"), Ok(Value::Null));
    assert_eq!(
        get(&config, "size"),
        Ok(json!({"t0Lines": 300, "t1Lines": 400, "t1Files": 20, "t1Commits": 3}))
    );
    assert_eq!(get(&config, ""), Ok(serde_json::to_value(&config).unwrap()));
    assert_eq!(
        get(&config, "nope"),
        Err(EditError::NoSuchKey("nope".into()))
    );
}

#[test]
fn a_new_project_starts_from_defaults() {
    let edit = set(None, "approvers", r#"["a"]"#).unwrap();
    assert_eq!(
        edit.changes,
        vec![Change {
            key: "approvers".into(),
            from: json!([]),
            to: json!(["a"])
        }]
    );
    let config = parse(&edit.content).unwrap();
    assert_eq!(config.approvers, vec!["a".to_string()]);
    assert_eq!(render(&config), edit.content);
}

#[test]
fn a_new_project_needs_an_approver() {
    assert!(matches!(
        set(None, "branch", "x"),
        Err(EditError::Invalid(Problem::Invalid {
            field: "approvers",
            ..
        }))
    ));
}

#[test]
fn a_file_the_judge_cannot_read_is_never_edited() {
    assert!(matches!(
        set(Some("{"), "branch", "x"),
        Err(EditError::Unreadable(_))
    ));
    let version_two = COMMITTED.replace("\"version\": 1", "\"version\": 2");
    assert_eq!(
        set(Some(&version_two), "branch", "x"),
        Err(EditError::Unreadable(Problem::Version(2)))
    );
}

#[test]
fn errors_and_edits_read_plainly() {
    assert_eq!(
        EditError::ReadOnly("version".into()).to_string(),
        "version can't be changed"
    );
    assert_eq!(
        EditError::NoSuchKey("nope".into()).to_string(),
        "there is no setting called nope"
    );
    let edit = set(Some(COMMITTED), "size.t1Lines", "500").unwrap();
    let value = serde_json::to_value(&edit).unwrap();
    assert_eq!(value["path"], json!(".notchling/delivery.json"));
    assert_eq!(value["changes"][0]["key"], json!("size.t1Lines"));
}

#[test]
fn a_whole_section_cannot_be_replaced() {
    for key in ["size", "tiers", "train"] {
        let error = set(Some(COMMITTED), key, r#"{"bogus": 1}"#).unwrap_err();
        assert_eq!(error, EditError::NoSuchKey(key.to_string()));
    }
}

#[test]
fn an_edit_that_renders_over_the_limit_is_refused() {
    let entry = "a".repeat(195);
    let list: Vec<String> = (0..500).map(|i| format!("{i:03}{entry}")).collect();
    let text = serde_json::to_string(&list).unwrap();
    let error = set(Some(COMMITTED), "tiers.t2", &text).unwrap_err();
    assert_eq!(error, EditError::Invalid(Problem::TooLarge));
}

#[test]
fn text_that_looks_like_json_stays_text_in_a_text_slot() {
    let edit = set(Some(COMMITTED), "branch", "123").unwrap();
    assert!(edit.content.contains("\"branch\": \"123\""));
    let edit = set(Some(COMMITTED), "bugRepro.issueLabel", "true").unwrap();
    assert!(edit.content.contains("\"issueLabel\": \"true\""));
    let edit = set(Some(COMMITTED), "reviewerApp", "null").unwrap();
    assert!(edit.content.contains("\"reviewerApp\": null"));
    let edit = set(Some(COMMITTED), "branch", "\"dev\"").unwrap();
    assert!(edit.content.contains("\"branch\": \"dev\""));
}

#[test]
fn a_file_with_a_bad_field_can_be_repaired_by_an_edit() {
    let text = r#"{"version":1,"approvers":["a"],"size":{"t1Lines":0}}"#;
    let edit = set(Some(text), "size.t1Lines", "400").unwrap();
    assert!(parse(&edit.content).is_ok());
    let edit = set(Some(r#"{"version":1}"#), "approvers", r#"["octocat"]"#).unwrap();
    assert!(parse(&edit.content).is_ok());
    let error = set(Some(r#"{"version":2}"#), "branch", "x").unwrap_err();
    assert_eq!(error, EditError::Unreadable(Problem::Version(2)));
}
