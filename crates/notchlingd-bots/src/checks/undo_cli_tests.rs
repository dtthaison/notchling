use super::*;

fn args(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_string).collect()
}

fn given(text: &str) -> Result<Value, String> {
    body(&args(text), Path::new("shop")).map(|(body, _)| body)
}

#[test]
fn a_request_carries_the_folder_and_the_consent_flags() {
    let body = given("web --reason wrong --expires-in 60 --key k1").unwrap();
    assert_eq!(
        body,
        json!({"path": Path::new("shop").join("web").display().to_string(),
            "consent": {"reason": "wrong", "expiresInMs": 60_000, "key": "k1"}})
    );
    assert_eq!(given("--reason wrong").unwrap()["path"], "shop");
}

#[test]
fn only_a_dry_run_needs_no_reason() {
    assert_eq!(given("--dry-run").unwrap(), json!({"path": "shop"}));
    assert_eq!(given("").unwrap_err(), USAGE);
    assert_eq!(given("one two --reason wrong").unwrap_err(), USAGE);
}

#[test]
fn the_plan_is_printed_line_by_line_or_says_why_there_is_none() {
    let row = |text: &str| json!({"part": "hook", "text": text});
    let plan = json!({"project": "shop", "canUndo": true,
        "goesBack": [row("Goes back: the hook")], "stays": [row("Stays: the file")]});
    let text = plan_text(&plan);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3, "{text}");
    assert!(lines[0].contains("shop"), "{text}");
    assert_eq!(lines[1..], ["  Goes back: the hook", "  Stays: the file"]);
    let none = json!({"project": "shop", "canUndo": false, "message": "too old"});
    assert_eq!(plan_text(&none), "too old");
}

#[test]
fn the_end_names_what_went_back_and_what_stayed() {
    let reply = json!({"state": "applied", "result": {"project": "shop",
        "wentBack": [{"text": "one"}], "stays": [{"text": "two"}]}});
    let text = done_text(&reply);
    assert!(text.ends_with("\n  one\n  two"), "{text}");
}
