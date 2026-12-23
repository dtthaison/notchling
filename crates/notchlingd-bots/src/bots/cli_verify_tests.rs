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

#[test]
fn review_runs_one_pull_request() {
    match plan_of(&["review", "12", "--project", "p"]) {
        Plan::Call(op, args) => {
            assert_eq!(op, ops::BOTS_REVIEW_RUN);
            assert_eq!(args, json!({"project": "p", "pull": 12}));
        }
        _ => panic!("a call"),
    }
}

#[test]
fn review_settings_read_without_a_flag_and_ask_with_one() {
    match plan_of(&["review", "settings", "--project", "p"]) {
        Plan::Call(op, args) => {
            assert_eq!(op, ops::BOTS_REVIEW_SETTINGS_GET);
            assert_eq!(args, json!({"project": "p"}));
        }
        _ => panic!("a read"),
    }
    let got = plan_of(&[
        "review",
        "settings",
        "--project",
        "p",
        "--every",
        "15",
        "--post",
        "on",
        "--rules-file",
        "docs/RULES.md",
    ]);
    match got {
        Plan::Card(op, body) => {
            assert_eq!(op, ops::BOTS_REVIEW_SETTINGS_REQUEST);
            assert_eq!(body["everyMinutes"], 15);
            assert_eq!(body["post"], true);
            assert_eq!(body["rulesFile"], "docs/RULES.md");
        }
        _ => panic!("a request"),
    }
}

#[test]
fn review_settings_refuse_a_bad_post_word() {
    let raw: Vec<String> = ["review", "settings", "--project", "p", "--post", "maybe"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert!(plan(&scan_with_flags(&raw, USAGE, &own(), FLAGS).unwrap()).is_err());
}
