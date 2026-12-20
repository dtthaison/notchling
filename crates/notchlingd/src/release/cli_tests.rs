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
    assert_eq!(op("promote --version 2.1.0"), ops::RELEASE_PROMOTE);
    assert_eq!(op("switch on"), ops::RELEASE_SWITCH_ON);
    assert_eq!(op("switch off"), ops::RELEASE_SWITCH_OFF);
    assert!(parse(&words("cut --version 2.1.0")).is_err());
    assert!(parse(&words("promote")).is_err());
    assert!(parse(&words("ship it")).is_err());
}

#[test]
fn smoke_run_asks_the_smoke_run_op_for_m1_by_default() {
    let parsed = parse(&words("smoke run --version 2.1.0")).unwrap();
    assert_eq!(
        parsed.action,
        Action::SmokeRun {
            version: "2.1.0".to_string(),
            machine: "m1".to_string()
        }
    );
    let (op, body) = request(&parsed);
    assert_eq!(op, ops::RELEASE_SMOKE_RUN);
    assert_eq!(body["version"], "2.1.0");
    assert_eq!(body["machine"], "m1");
}

#[test]
fn smoke_run_takes_a_machine() {
    let parsed = parse(&words("smoke run --version 2.1.0 --machine linux-1 --json")).unwrap();
    assert_eq!(
        parsed.action,
        Action::SmokeRun {
            version: "2.1.0".to_string(),
            machine: "linux-1".to_string()
        }
    );
}
