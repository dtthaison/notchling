use super::*;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn only_the_claude_tool_asks_the_daemon_for_an_account() {
    assert!(wants_claude(&words(&["claude", "--", "hi"])));
    assert!(!wants_claude(&words(&["codex", "--", "hi"])));
    assert!(!wants_claude(&words(&[])));
}

#[test]
fn a_refusal_is_exit_4_with_the_ask_naming_the_setting() {
    let reply = json!({"refused": {
        "code": "switch_off",
        "message": "b@x.com is not on for delegated work in Settings → Delegation.",
        "ask": "Ask the user to turn it on.",
    }});
    let failure = refusal_failure(&reply).unwrap();
    assert_eq!(failure.exit, contract::REFUSED);
    assert_eq!(failure.reason, "switch_off");
    let ask = failure.ask.unwrap();
    assert_eq!(ask["kind"], "settings");
    assert_eq!(ask["key"], KEY);
    assert_eq!(ask["text"], "Ask the user to turn it on.");
    assert!(refusal_failure(&json!({"id": "a"})).is_none());
}

#[test]
fn the_reply_becomes_the_target_account() {
    let target =
        target_of(&json!({"id": "a", "email": "a@x.com", "configDir": "/lanes/a"})).unwrap();
    assert_eq!(target.account, "a");
    assert_eq!(target.config_dir.as_deref(), Some("/lanes/a"));
    let main = target_of(&json!({"id": "a", "email": "a@x.com", "configDir": null})).unwrap();
    assert_eq!(main.config_dir, None);
    assert!(target_of(&json!({})).is_none());
}

#[test]
fn the_done_report_names_the_account_and_what_the_job_cost() {
    let target = ClaudeTarget {
        account: "a".into(),
        email: "a@x.com".into(),
        config_dir: None,
    };
    let mut outcome = Outcome::new(Tool::Claude);
    outcome.model = Some("sonnet".into());
    outcome.session = Some("s1".into());
    outcome.tokens = Some(42);
    outcome.cost_usd = Some(0.5);
    let args = done_args(&target, &outcome);
    assert_eq!(args["account"], "a");
    assert_eq!(args["tokens"], 42);
    assert_eq!(args["cost_usd"], 0.5);
    assert_eq!(args["ok"], true);
    outcome.error = Some("boom".into());
    assert_eq!(done_args(&target, &outcome)["ok"], false);
}
