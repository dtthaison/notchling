use super::*;
use notchling_engine::delegate::options::parse;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn a_claim_from_the_command_line_says_when_a_bot_runs_it() {
    let sent = |set: Option<&str>| {
        let asked = Asked::new(Some("opus".into()), &|name| {
            set.filter(|_| name == "NOTCHLING_DELEGATE_BOT")
                .map(String::from)
        });
        claim_args(Some("b"), &asked, Duration::from_secs(9))
    };
    let own = json!({"timeout_secs": 9, "account": "b", "model": "opus"});
    assert_eq!(sent(None), own);
    assert_eq!(sent(Some("")), own);
    let bot = json!({"timeout_secs": 9, "account": "b", "model": "opus", "bot": true});
    assert_eq!(sent(Some("1")), bot);
}

#[test]
fn a_claim_by_the_new_choice_says_what_the_rule_needs() {
    let sent = |line: &[&str]| {
        let parsed = parse(&words(line), Path::new("work"), None).unwrap();
        let mut asked = Asked::new(None, &|_| None);
        asked.choice = Some(ByRule::of(&parsed, Some(Tool::Codex)));
        claim_args(Some("auto"), &asked, Duration::from_secs(9))
    };
    let mut wanted = json!({"timeout_secs": 9, "account": "auto", "choice": "new",
                            "write": true, "urgent": false, "chat": "codex"});
    assert_eq!(sent(&["claude", "--write", "--", "go"]), wanted);
    wanted["write"] = json!(false);
    wanted["role"] = json!("review");
    let review = ["claude", "--for", "review", "--", "go"];
    assert_eq!(sent(&review), wanted);
    wanted["waiting_since"] = json!(1_798_000_000.0);
    let again = ["claude", "--for", "review", "--waiting-since", "1798000000"];
    assert_eq!(sent(&[&again[..], &["--", "go"]].concat()), wanted);
}

#[test]
fn only_the_claude_tool_asks_the_daemon_for_an_account() {
    assert!(wants_claude(&words(&["claude", "--", "hi"])));
    assert!(!wants_claude(&words(&["codex", "--", "hi"])));
    assert!(!wants_claude(&words(&[])));
}

#[test]
fn an_account_refusal_names_the_setting_and_has_no_command() {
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
    assert!(ask.get("command").is_none());
    assert!(refusal_failure(&json!({"id": "a"})).is_none());
}

#[test]
fn a_refusal_that_knows_the_reset_prints_it_and_another_prints_none() {
    let refused = |resets_at: Option<f64>| {
        let mut reply = json!({"refused": {
            "code": "limit_reached",
            "message": "Every account is at its limit.",
            "ask": "Wait.",
        }});
        if let Some(at) = resets_at {
            reply["refused"]["resetsAt"] = json!(at);
        }
        refusal_failure(&reply).unwrap().to_value()["error"].clone()
    };
    let known = refused(Some(1_800_000_000.0));
    assert_eq!(known["reason"], "limit_reached");
    assert_eq!(known["resetsAt"], 1_800_000_000.0);
    assert!(refused(None).get("resetsAt").is_none());
}

#[test]
fn a_refused_claim_prints_the_time_to_pass_back() {
    let mut reply = json!({"refused": {
        "code": "limit_reached",
        "message": "Every account is at its limit.",
        "ask": "Wait.",
    }});
    let printed = |reply: &Value| refusal_failure(reply).unwrap().to_value()["error"].clone();
    assert!(printed(&reply).get("waitingSince").is_none());
    reply["refused"]["waitingSince"] = json!(1_798_000_000);
    let error = printed(&reply);
    assert_eq!(error["waitingSince"].to_string(), "1798000000", "{error}");
}

#[test]
fn a_tool_switch_refusal_carries_the_command_that_turns_it_on() {
    let reply = json!({"refused": {
        "code": "switch_off",
        "message": "Claude Code is off.",
        "ask": "Ask the user.",
        "command": "notchling settings set delegateClaude true",
    }});
    let ask = refusal_failure(&reply).unwrap().ask.unwrap();
    assert_eq!(ask["command"], "notchling settings set delegateClaude true");
    assert_eq!(ask["key"], "delegateClaude");
}

#[test]
fn the_reply_becomes_the_target_account() {
    let target =
        target_of(&json!({"id": "a", "email": "a@x.com", "configDir": "/lanes/a", "job": "dj-1"}))
            .unwrap();
    assert_eq!(target.account, "a");
    assert_eq!(target.job, "dj-1");
    assert_eq!(target.config_dir.as_deref(), Some("/lanes/a"));
    let main = target_of(&json!({"id": "a", "email": "a@x.com", "configDir": null, "job": "dj-2"}))
        .unwrap();
    assert_eq!(main.config_dir, None);
    assert!(target_of(&json!({"id": "a", "email": "a@x.com", "configDir": null})).is_none());
    assert!(target_of(&json!({})).is_none());
}

#[test]
fn the_done_report_names_the_account_and_what_the_job_cost() {
    let target = ClaudeTarget {
        account: "a".into(),
        email: "a@x.com".into(),
        masked: false,
        config_dir: None,
        job: "dj-3".into(),
        reason: None,
    };
    let mut outcome = Outcome::new(Tool::Claude);
    outcome.model = Some("sonnet".into());
    outcome.session = Some("s1".into());
    outcome.tokens = Some(42);
    outcome.cost_usd = Some(0.5);
    let args = done_args(&target, &outcome);
    assert_eq!(args["job"], "dj-3");
    assert!(args.get("account").is_none() && args.get("email").is_none());
    assert_eq!(args["tokens"], 42);
    assert_eq!(args["cost_usd"], 0.5);
    assert_eq!(args["ok"], true);
    outcome.error = Some("boom".into());
    assert_eq!(done_args(&target, &outcome)["ok"], false);
}

#[test]
fn the_started_call_names_the_job_and_the_child_pid() {
    let target = ClaudeTarget {
        account: "a".into(),
        email: "a@x.com".into(),
        masked: false,
        config_dir: None,
        job: "dj-1".into(),
        reason: None,
    };
    assert_eq!(
        started_args(&target, 4242),
        serde_json::json!({"job": "dj-1", "pid": 4242})
    );
}

fn target() -> ClaudeTarget {
    ClaudeTarget {
        account: "a".into(),
        email: "a@x.com".into(),
        masked: false,
        config_dir: None,
        job: "dj-9".into(),
        reason: None,
    }
}

#[test]
fn the_done_report_carries_the_error_capped() {
    let mut outcome = Outcome::new(Tool::Claude);
    outcome.error = Some("You've hit your weekly limit · resets Dec 10 at 12pm".into());
    let args = done_args(&target(), &outcome);
    assert_eq!(
        args["error"],
        "You've hit your weekly limit · resets Dec 10 at 12pm"
    );
    outcome.error = Some("é".repeat(MAX_ERROR + 500));
    let capped = done_args(&target(), &outcome);
    assert_eq!(capped["error"].as_str().unwrap().chars().count(), MAX_ERROR);
    outcome.error = None;
    assert!(done_args(&target(), &outcome).get("error").is_none());
    assert!(done_args(&target(), &outcome).get("stderr").is_none());
    outcome.error = Some("Error: not logged in".into());
    outcome.stderr_only = true;
    assert_eq!(done_args(&target(), &outcome)["stderr"], true);
}

#[test]
fn a_limit_error_with_no_reply_is_a_limit_hit() {
    let mut outcome = Outcome::new(Tool::Claude);
    outcome.error = Some("You've hit your weekly limit · resets Dec 10 at 12pm".into());
    assert!(limit_hit(&outcome));
    outcome.reply = "You've hit your weekly limit · resets Dec 10 at 12pm".into();
    assert!(limit_hit(&outcome));
    outcome.reply = "Here is the answer.\nYou've hit your weekly limit".into();
    assert!(!limit_hit(&outcome));
    outcome.reply = "Done: I changed two files.".into();
    assert!(!limit_hit(&outcome));
    outcome.reply = String::new();
    outcome.error = Some("boom".into());
    assert!(!limit_hit(&outcome));
    outcome.error = None;
    assert!(!limit_hit(&outcome));
}

#[test]
fn only_an_auto_request_fails_over() {
    assert!(is_auto(None));
    assert!(is_auto(Some("auto")));
    assert!(!is_auto(Some("b@x.com")));
}

#[test]
fn a_retry_gets_the_time_that_is_left() {
    let base = words(&["claude", "--timeout", "600", "--", "hi"]);
    let retry = retry_args(&base, Duration::from_secs(90));
    assert_eq!(retry, words(&["claude", "--timeout", "90", "--", "hi"]));
}

#[test]
fn a_report_no_daemon_takes_is_kept_for_the_next_one() {
    let dir = std::env::temp_dir().join(format!("nl-late-report-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let target = ClaudeTarget {
        account: "a".into(),
        email: "a@x.com".into(),
        masked: false,
        config_dir: None,
        job: "dj-7".into(),
        reason: None,
    };
    let mut outcome = Outcome::new(Tool::Claude);
    outcome.tokens = Some(7);
    let going = AtomicBool::new(false);
    report_done_within(
        Duration::ZERO,
        &dir.join("none.sock"),
        &dir,
        &target,
        &outcome,
        &going,
    );
    let kept = claude_late::files(&dir);
    assert_eq!(kept.len(), 1);
    let late = claude_late::read(&kept[0]).unwrap().unwrap();
    assert_eq!(late.args, done_args(&target, &outcome));
    assert!(late.at > 0.0);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_start_is_told_again_until_the_daemon_is_back_but_a_refusal_ends_it() {
    let going = AtomicBool::new(false);
    let mut tries = 0;
    let heard = until_heard(Duration::from_secs(20), &going, || {
        tries += 1;
        match tries {
            1 | 2 => Err(ClientError::Closed),
            _ => Ok(()),
        }
    });
    assert!(heard);
    assert_eq!(tries, 3);
    let mut asked = 0;
    assert!(!until_heard(Duration::from_secs(20), &going, || {
        asked += 1;
        Err(ClientError::Api(
            notchling_local_api::ApiError::bad_request("no"),
        ))
    }));
    assert_eq!(asked, 1);
    assert!(!until_heard(Duration::ZERO, &going, || Err(
        ClientError::Timeout
    )));
    going.store(true, Ordering::SeqCst);
    let began = Instant::now();
    assert!(!until_heard(Duration::from_secs(20), &going, || Err(
        ClientError::Closed
    )));
    assert!(began.elapsed() < Duration::from_secs(5));
}
