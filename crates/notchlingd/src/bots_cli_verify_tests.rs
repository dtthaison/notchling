use crate::bots_cli::{own, plan, Plan, FLAGS, USAGE};
use crate::jobs_cli::scan_with_flags;
use notchling_local_api::ops;
use serde_json::json;

fn plan_of(args: &[&str]) -> Plan {
    let raw: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    plan(&scan_with_flags(&raw, USAGE, &own(), FLAGS).unwrap()).unwrap()
}

#[test]
fn settings_without_a_change_only_read() {
    match plan_of(&["verify", "settings", "--project", "p"]) {
        Plan::Call(op, args) => {
            assert_eq!(op, ops::BOTS_VERIFY_SETTINGS_GET);
            assert_eq!(args["project"], "p");
        }
        _ => panic!("a read"),
    }
}

#[test]
fn settings_flags_ask_for_a_change() {
    let got = plan_of(&[
        "verify",
        "settings",
        "--post",
        "auto",
        "--reproduce-on",
        "m1",
        "--auto-queue",
        "on",
        "--cap",
        "comments=5",
        "--cap",
        "labels=2",
        "--trusted",
        "alice, bob",
    ]);
    match got {
        Plan::Card(op, args) => {
            assert_eq!(op, ops::BOTS_VERIFY_SETTINGS_REQUEST);
            assert_eq!(args["post"], "auto");
            assert_eq!(args["reproduceOn"], "m1");
            assert_eq!(args["autoQueue"], true);
            assert_eq!(args["caps"], json!({"comments": 5, "labels": 2}));
            assert_eq!(args["trusted"], json!(["alice", "bob"]));
        }
        _ => panic!("a card"),
    }
}

#[test]
fn a_cap_without_a_number_is_a_usage_error() {
    let raw: Vec<String> = ["verify", "settings", "--cap", "comments"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert!(plan(&scan_with_flags(&raw, USAGE, &own(), FLAGS).unwrap()).is_err());
}
