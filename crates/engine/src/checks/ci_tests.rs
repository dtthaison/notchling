use super::*;
use serde_json::json;

fn sets() -> BTreeSet<&'static str> {
    ["fast", "full"].into_iter().collect()
}

#[test]
fn reads_each_role() {
    let mut unknown = Vec::new();
    let ci = parse(
        &json!({
            "pr": {"fast": ["guard", "rust-affected"]},
            "train": {"full": ["rust-test"]},
            "repro": {"fast": "repro"}
        }),
        &sets(),
        &mut unknown,
    )
    .unwrap();
    assert_eq!(ci.pr["fast"], vec!["guard", "rust-affected"]);
    assert_eq!(ci.train["full"], vec!["rust-test"]);
    assert_eq!(ci.repro["fast"], "repro");
    assert!(unknown.is_empty());
    let fast = ci.of_set("fast");
    assert_eq!(fast[PR], vec!["guard", "rust-affected"]);
    assert_eq!(fast[REPRO], vec!["repro"]);
    assert!(!fast.contains_key(TRAIN));
}

#[test]
fn refuses_unknown_sets_and_bad_names() {
    let mut unknown = Vec::new();
    assert!(parse(&json!({"pr": {"nightly": ["a"]}}), &sets(), &mut unknown).is_err());
    assert!(parse(&json!({"pr": {"fast": ["a;b"]}}), &sets(), &mut unknown).is_err());
    assert!(parse(&json!({"pr": {"fast": "guard"}}), &sets(), &mut unknown).is_err());
    assert!(parse(&json!({"pr": ["guard"]}), &sets(), &mut unknown).is_err());
    assert!(parse(
        &json!({"repro": {"fast": "a", "full": "b"}}),
        &sets(),
        &mut unknown
    )
    .is_err());
    assert!(parse(&json!({"repro": {"fast": ""}}), &sets(), &mut unknown).is_err());
    assert!(parse(&json!(["pr"]), &sets(), &mut unknown).is_err());
}

#[test]
fn refuses_a_check_twice_in_one_role() {
    let mut unknown = Vec::new();
    let twice = json!({"pr": {"fast": ["guard"], "full": ["guard"]}});
    assert!(parse(&twice, &sets(), &mut unknown).is_err());
    let apart = json!({"pr": {"fast": ["guard"]}, "train": {"full": ["guard"]}});
    assert!(parse(&apart, &sets(), &mut unknown).is_ok());
}

#[test]
fn notes_unknown_roles() {
    let mut unknown = Vec::new();
    parse(&json!({"deploy": {}}), &sets(), &mut unknown).unwrap();
    assert_eq!(unknown, vec!["ci.deploy".to_string()]);
}

#[test]
fn names_stay_plain() {
    assert!(check_name_ok("rust-test / linux"));
    assert!(!check_name_ok(" lead"));
    assert!(!check_name_ok("trail "));
    assert!(!check_name_ok("a\\b"));
    assert!(!check_name_ok(&"a".repeat(101)));
}
