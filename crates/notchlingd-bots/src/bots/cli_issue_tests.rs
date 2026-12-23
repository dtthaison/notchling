use super::*;
use crate::jobs_cli::scan_with_flags;
use serde_json::Value;

fn plan_of(args: &[&str]) -> Result<Plan, String> {
    let raw: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let own = crate::bots_cli::own();
    let scanned = scan_with_flags(&raw, USAGE, &own, crate::bots_cli::FLAGS)?;
    crate::bots_cli::plan(&scanned)
}

fn file(tag: &str, text: &str) -> String {
    let path = crate::test_tmp::sweep_at_exit(
        std::env::temp_dir().join(format!("nl-issue-cli-{tag}-{}", std::process::id())),
    );
    std::fs::write(&path, text).unwrap();
    path.to_string_lossy().into_owned()
}

fn call(plan: Plan) -> (&'static str, Value) {
    match plan {
        Plan::Call(op, args) => (op, args),
        Plan::Card(..) => panic!("a call"),
    }
}

#[test]
fn the_files_become_the_text_of_the_call() {
    let body = file("body", "the body");
    let repro = file("repro", "steps");
    let (op, args) = call(
        plan_of(&[
            "issue",
            "open",
            "--title",
            "A title",
            "--body-file",
            &body,
            "--small",
            "--repro",
            &repro,
            "--project",
            "p",
        ])
        .unwrap(),
    );
    assert_eq!(op, ops::BOTS_ISSUE_OPEN);
    assert_eq!(
        args,
        json!({"title": "A title", "body": "the body", "small": true, "repro": "steps",
            "project": "p"})
    );
}

#[test]
fn without_small_or_a_repro_the_call_has_neither() {
    let body = file("plain", "text");
    let (_, args) =
        call(plan_of(&["issue", "open", "--title", "T", "--body-file", &body]).unwrap());
    assert_eq!(args, json!({"title": "T", "body": "text"}));
}

#[test]
fn a_missing_title_body_or_file_is_a_usage_error() {
    let body = file("usage", "text");
    assert!(plan_of(&["issue", "open", "--body-file", &body]).is_err());
    assert!(plan_of(&["issue", "open", "--title", "T"]).is_err());
    assert!(plan_of(&["issue", "open", "--title", "T", "--body-file", "/nope/none"]).is_err());
    assert!(plan_of(&[
        "issue",
        "open",
        "--title",
        "T",
        "--body-file",
        &body,
        "--repro",
        "/nope/none"
    ])
    .is_err());
}
