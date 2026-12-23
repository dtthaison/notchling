use crate::release_cli::{parse, request, Action};
use notchling_local_api::ops;

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_string).collect()
}

#[test]
fn smoke_record_carries_version_result_machine_and_build() {
    let parsed = parse(&words(
        "smoke record --version 2.1.0 --result pass --machine m1 --build main --project octo/hello --json",
    ))
    .unwrap();
    assert!(parsed.json);
    let (op, body) = request(&parsed);
    assert_eq!(op, ops::RELEASE_SMOKE_RECORD);
    assert_eq!(body["version"], "2.1.0");
    assert_eq!(body["result"], "pass");
    assert_eq!(body["machine"], "m1");
    assert_eq!(body["build"], "main");
    assert_eq!(body["project"], "octo/hello");
}

#[test]
fn smoke_record_needs_its_three_flags() {
    for line in [
        "smoke record --result pass --machine m1",
        "smoke record --version 2.1.0 --machine m1",
        "smoke record --version 2.1.0 --result pass",
    ] {
        assert!(parse(&words(line)).is_err(), "{line}");
    }
}

#[test]
fn status_cut_promote_and_the_switch_map_to_their_ops() {
    let op = |line: &str| request(&parse(&words(line)).unwrap()).0;
    assert_eq!(op("smoke status"), ops::RELEASE_SMOKE_STATUS);
    assert_eq!(
        op("smoke status --version 2.1.0"),
        ops::RELEASE_SMOKE_STATUS
    );
    assert_eq!(
        op("cut --version 2.1.0 --project octo/hello"),
        ops::RELEASE_CUT
    );
    assert_eq!(
        op("promote --version 2.1.0 --beta 1 --project octo/hello"),
        ops::RELEASE_PROMOTE
    );
    assert_eq!(op("switch on"), ops::RELEASE_SWITCH_ON);
    assert_eq!(op("switch off"), ops::RELEASE_SWITCH_OFF);
    assert!(parse(&words("cut --version 2.1.0")).is_err());
    assert!(parse(&words("promote")).is_err());
    assert!(parse(&words("ship it")).is_err());
}

#[test]
fn smoke_run_names_no_machine_by_default_and_needs_a_project() {
    assert!(parse(&words("smoke run --version 2.1.0")).is_err());
    let parsed = parse(&words(
        "smoke run --version 2.1.0 --project octo/hello --beta 2",
    ))
    .unwrap();
    assert_eq!(
        parsed.action,
        Action::SmokeRun {
            version: "2.1.0".to_string(),
            machine: None
        }
    );
    let (op, body) = request(&parsed);
    assert_eq!(op, ops::RELEASE_SMOKE_RUN);
    assert_eq!(body["version"], "2.1.0");
    assert_eq!(body["beta"], 2);
    assert!(body.get("machine").is_none());
}

#[test]
fn smoke_run_takes_a_machine() {
    let parsed = parse(&words(
        "smoke run --version 2.1.0 --project octo/hello --machine linux-1 --json",
    ))
    .unwrap();
    assert_eq!(
        parsed.action,
        Action::SmokeRun {
            version: "2.1.0".to_string(),
            machine: Some("linux-1".to_string())
        }
    );
}

#[test]
fn promote_needs_the_beta_number_and_the_project() {
    assert!(parse(&words("promote --version 2.1.0 --project octo/hello")).is_err());
    assert!(parse(&words("promote --version 2.1.0 --beta 2")).is_err());
    assert!(parse(&words(
        "promote --version 2.1.0 --beta x --project octo/hello"
    ))
    .is_err());
    let parsed = parse(&words(
        "promote --version 2.1.0 --beta 2 --project octo/hello",
    ))
    .unwrap();
    let (op, body) = request(&parsed);
    assert_eq!(op, ops::RELEASE_PROMOTE);
    assert_eq!(body["beta"], 2);
    assert_eq!(body["project"], "octo/hello");
}
