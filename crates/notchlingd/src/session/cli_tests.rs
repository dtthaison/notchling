use super::*;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn new_takes_a_folder_a_model_and_a_first_message() {
    let a = parse(&words(&[
        "new",
        "/work/app",
        "--model",
        "sonnet",
        "--message",
        "run the tests",
        "--reason",
        "needs a clean run",
        "--no-wait",
        "--json",
    ]))
    .unwrap();
    assert_eq!(a.verb, Verb::New);
    assert!(a.json && !a.flags.wait);
    assert_eq!(
        request_body(&a),
        json!({"folder": "/work/app", "model": "sonnet", "message": "run the tests",
               "consent": {"reason": "needs a clean run"}})
    );
    assert_eq!(a.verb.op(), ops::SESSION_START);
}

#[test]
fn reply_stop_interrupt_and_remove_name_a_session() {
    let reply = parse(&words(&[
        "reply",
        "abc",
        "hello there",
        "--expires-in",
        "90",
    ]))
    .unwrap();
    assert_eq!(
        request_body(&reply),
        json!({"id": "abc", "text": "hello there", "consent": {"expiresInMs": 90_000}})
    );
    assert_eq!(reply.verb.op(), ops::SESSION_SAY);
    let stop = parse(&words(&["stop", "abc"])).unwrap();
    assert_eq!(request_body(&stop)["how"], json!("stop"));
    let interrupt = parse(&words(&["interrupt", "abc"])).unwrap();
    assert_eq!(request_body(&interrupt)["how"], json!("interrupt"));
    assert_eq!(interrupt.verb.op(), ops::SESSION_HALT);
    let remove = parse(&words(&["remove", "abc", "--dry-run"])).unwrap();
    assert_eq!(remove.verb.op(), ops::SESSION_DISCARD);
    assert_eq!(request_body(&remove)["dryRun"], json!(true));
}

#[test]
fn a_double_dash_makes_the_rest_the_text() {
    let reply = parse(&words(&[
        "reply",
        "abc",
        "--no-wait",
        "--",
        "--keep",
        "going",
    ]))
    .unwrap();
    assert_eq!(reply.text.as_deref(), Some("--keep going"));
    assert!(!reply.flags.wait);
    let new = parse(&words(&["new", "/work/app", "--", "start with the tests"])).unwrap();
    assert_eq!(new.text.as_deref(), Some("start with the tests"));
    assert!(parse(&words(&["stop", "abc", "--", "now"])).is_err());
    assert!(parse(&words(&["reply", "abc", "x", "--", "y"])).is_err());
}

#[test]
fn a_missing_word_or_a_stray_option_is_usage() {
    for bad in [
        vec![],
        vec!["new"],
        vec!["reply", "abc"],
        vec!["stop"],
        vec!["stop", "a", "b"],
        vec!["fly", "abc"],
        vec!["stop", "abc", "--odd"],
        vec!["stop", "abc", "--model", "x"],
        vec!["new", "/f", "--timeout", "soon"],
    ] {
        assert!(parse(&words(&bad)).is_err(), "{bad:?}");
    }
}

#[test]
fn the_done_line_names_the_session() {
    assert_eq!(done_line(Verb::Stop, true, "s1"), "Stopped the session s1.");
    assert_eq!(
        done_line(Verb::New, false, ""),
        "Started the session (the user said yes)."
    );
}

#[test]
fn answer_command_dialog_chrome_and_options_name_a_session_and_their_text() {
    let answer = parse(&words(&[
        "answer",
        "abc",
        "--answers",
        "[[2],\"free text\"]",
        "--question",
        "[{\"question\": \"Which db?\", \"options\": [\"a\", \"b\"]}]",
        "--ask-id",
        "q1",
    ]))
    .unwrap();
    assert_eq!(answer.verb.op(), ops::SESSION_CHOOSE);
    assert_eq!(
        request_body(&answer),
        json!({"id": "abc", "answers": [[2], "free text"],
               "question": {"items": [{"question": "Which db?", "options": ["a", "b"]}]}, "askId": "q1",
               "consent": {}})
    );
    let command = parse(&words(&[
        "command", "abc", "--", "/compact", "keep", "tests",
    ]))
    .unwrap();
    assert_eq!(command.verb.op(), ops::SESSION_RUN);
    assert_eq!(
        request_body(&command)["command"],
        json!("/compact keep tests")
    );
    let spaced = parse(&words(&["command", "abc", "/model sonnet"])).unwrap();
    assert_eq!(request_body(&spaced)["command"], json!("/model sonnet"));
    let pick = parse(&words(&["dialog", "abc", "--pick", "2", "--dry-run"])).unwrap();
    assert_eq!(pick.verb.op(), ops::SESSION_PICK);
    assert_eq!(
        request_body(&pick),
        json!({"id": "abc", "number": 2, "consent": {}, "dryRun": true})
    );
    let dismiss = parse(&words(&["dialog", "abc", "--dismiss"])).unwrap();
    assert_eq!(request_body(&dismiss)["dismiss"], json!(true));
    let on = parse(&words(&["chrome", "abc", "on"])).unwrap();
    assert_eq!(on.verb.op(), ops::SESSION_BROWSE);
    assert_eq!(request_body(&on)["on"], json!(true));
    let off = parse(&words(&["chrome", "abc", "off"])).unwrap();
    assert_eq!(request_body(&off)["on"], json!(false));
    let option = parse(&words(&["options", "abc", "mode", "accept-edits"])).unwrap();
    assert_eq!(option.verb.op(), ops::SESSION_TUNE);
    assert_eq!(
        request_body(&option),
        json!({"id": "abc", "option": "mode", "value": "accept-edits", "consent": {}})
    );
}

#[test]
fn the_new_verbs_refuse_a_missing_or_clashing_part() {
    for args in [
        &["answer", "abc"][..],
        &["answer", "abc", "--answers", "not json"],
        &["resume", "abc", "--ask-id", "q1"],
        &["dialog", "abc"],
        &["dialog", "abc", "--pick", "10"],
        &["dialog", "abc", "--pick", "1", "--dismiss"],
        &["chrome", "abc", "maybe"],
        &["chrome", "abc"],
        &["options", "abc", "mode"],
        &["command", "abc"],
        &["resume"],
        &["resume", "a", "b"],
        &["resume", "abc", "--model", "sonnet"],
        &["resume", "abc", "--", "extra"],
    ] {
        assert!(parse(&words(args)).is_err(), "{args:?}");
    }
}

#[test]
fn resume_names_a_session_and_its_flags() {
    let a = parse(&words(&[
        "resume",
        "abc",
        "--reason",
        "continue work",
        "--no-wait",
        "--timeout",
        "30",
        "--expires-in",
        "120",
        "--key",
        "k1",
        "--retry-of",
        "c0",
        "--dry-run",
        "--json",
    ]))
    .unwrap();
    assert_eq!(a.verb, Verb::Resume);
    assert_eq!(a.verb.op(), ops::SESSION_RESUME);
    assert!(a.json && !a.flags.wait && a.flags.dry_run);
    assert_eq!(a.flags.timeout, Duration::from_secs(30));
    assert_eq!(
        request_body(&a),
        json!({
            "id": "abc",
            "dryRun": true,
            "consent": {
                "reason": "continue work",
                "expiresInMs": 120_000,
                "key": "k1",
                "retryOf": "c0",
            },
        })
    );
    assert_eq!(
        done_line(Verb::Resume, true, "s1"),
        "Resumed the session s1."
    );
    assert_eq!(
        done_line(Verb::Resume, false, "j1"),
        "Resumed the session j1 (the user said yes)."
    );
}

#[test]
fn new_with_the_agent_tool_takes_an_endpoint_a_model_and_a_mode() {
    let a = parse(&words(&[
        "new",
        "/work/app",
        "--tool",
        "agent",
        "--endpoint",
        "gpu",
        "--model",
        "qwen3",
        "--mode",
        "plan",
        "--dry-run",
    ]))
    .unwrap();
    assert_eq!(
        request_body(&a),
        json!({"folder": "/work/app", "model": "qwen3", "tool": "agent", "endpoint": "gpu",
               "mode": "plan", "consent": {}, "dryRun": true})
    );
    assert_eq!(a.verb.op(), ops::SESSION_START);
}

#[test]
fn the_agent_tool_needs_its_model_and_the_options_need_the_tool() {
    for bad in [
        &["new", "/w", "--tool", "agent"][..],
        &["new", "/w", "--tool", "agent", "--endpoint", "e"][..],
        &["new", "/w", "--endpoint", "e"][..],
        &["new", "/w", "--mode", "plan"][..],
        &["new", "/w", "--tool", "vim"][..],
        &["stop", "abc", "--tool", "agent"][..],
        &["stop", "abc", "--mode", "plan"][..],
    ] {
        assert!(parse(&words(bad)).is_err(), "{bad:?}");
    }
    let claude = parse(&words(&["new", "/w", "--tool", "claude"])).unwrap();
    assert_eq!(request_body(&claude)["tool"], "claude");
}

#[test]
fn the_agent_tool_leaves_the_endpoint_and_mode_to_the_defaults() {
    let a = parse(&words(&[
        "new",
        "/w",
        "--tool",
        "agent",
        "--model",
        "m",
        "--dry-run",
    ]))
    .unwrap();
    let body = request_body(&a);
    assert_eq!(body["model"], "m");
    assert!(body.get("endpoint").is_none() && body.get("mode").is_none());
}

#[test]
fn the_notchling_tool_word_and_terminal_go_with_session_new() {
    let a = parse(&words(&[
        "new",
        "/w",
        "--tool",
        "notchling",
        "--model",
        "m",
        "--terminal",
        "--dry-run",
    ]))
    .unwrap();
    let body = request_body(&a);
    assert_eq!(body["tool"], "notchling");
    assert_eq!(body["terminal"], true);
    let hosted = parse(&words(&["new", "/w", "--tool", "agent", "--model", "m"])).unwrap();
    assert!(request_body(&hosted).get("terminal").is_none());
}

#[test]
fn terminal_needs_the_agent_tool_and_session_new() {
    for bad in [
        &["new", "/w", "--terminal"][..],
        &["new", "/w", "--tool", "claude", "--terminal"][..],
        &["stop", "abc", "--terminal"][..],
    ] {
        assert!(parse(&words(bad)).is_err(), "{bad:?}");
    }
}

#[test]
fn the_usage_names_every_tool_a_session_starts_in() {
    assert!(USAGE.contains("--tool claude|codex|agy|agent|notchling"));
    assert!(USAGE.contains("[--terminal]"));
}

#[test]
fn new_starts_every_tool_with_its_first_message() {
    for tool in Tool::PROVIDERS {
        let said = [
            "new",
            "/w",
            "--tool",
            tool.name(),
            "--model",
            "m",
            "--message",
            "fix it",
        ];
        let body = request_body(&parse(&words(&said)).unwrap());
        assert_eq!(body["tool"], tool.name());
        assert_eq!(body["message"], "fix it");
    }
}

#[test]
fn new_passes_the_effort_to_a_tool_that_takes_one() {
    for word in ["codex", "agy", "agent"] {
        let said = [
            "new", "/w", "--tool", word, "--model", "m", "--effort", "high", "--", "fix", "it",
        ];
        let body = request_body(&parse(&words(&said)).unwrap());
        assert_eq!(body["effort"], "high", "{word}");
        assert_eq!(body["message"], "fix it", "{word}");
    }
    let claude = parse(&words(&["new", "/w", "--effort", "high"])).unwrap_err();
    assert!(claude.contains("not an effort"), "{claude}");
}

#[test]
fn a_tool_that_needs_a_first_message_is_refused_without_one() {
    for word in ["codex", "agy"] {
        let said = parse(&words(&["new", "/w", "--tool", word])).unwrap_err();
        assert!(said.contains("first message"), "{said}");
    }
}

#[test]
fn reply_steer_sets_the_delivery_and_only_goes_with_reply() {
    let steer = parse(&words(&["reply", "notchling:abc", "stop now", "--steer"])).unwrap();
    assert_eq!(steer.verb.op(), ops::SESSION_SAY);
    assert_eq!(
        request_body(&steer),
        json!({"id": "notchling:abc", "text": "stop now", "delivery": "steer", "consent": {}})
    );
    let plain = parse(&words(&["reply", "notchling:abc", "later"])).unwrap();
    assert!(request_body(&plain).get("delivery").is_none());
    assert!(parse(&words(&["stop", "abc", "--steer"])).is_err());
    assert!(parse(&words(&["new", "/work/app", "--steer"])).is_err());
}

#[test]
fn unsay_names_a_session_and_an_outbox_message() {
    let unsay = parse(&words(&["unsay", "notchling:abc", "ob-1", "--json"])).unwrap();
    assert_eq!(unsay.verb, Verb::Unsay);
    assert_eq!(unsay.verb.op(), ops::SESSION_UNSAY);
    assert!(unsay.json);
    assert_eq!(
        request_body(&unsay),
        json!({"id": "notchling:abc", "outbox": "ob-1"})
    );
    assert!(parse(&words(&["unsay", "notchling:abc"])).is_err());
}

#[test]
fn rename_names_a_session_and_a_name_and_an_empty_name_clears() {
    let rename = parse(&words(&["rename", "codex:019a", "Docs pass", "--json"])).unwrap();
    assert_eq!(rename.verb, Verb::Rename);
    assert_eq!(rename.verb.op(), ops::SESSION_RENAME);
    assert!(rename.json);
    assert_eq!(
        request_body(&rename),
        json!({"id": "codex:019a", "name": "Docs pass"})
    );
    let tail = parse(&words(&["rename", "agy:1", "--", "Two", "words"])).unwrap();
    assert_eq!(
        request_body(&tail),
        json!({"id": "agy:1", "name": "Two words"})
    );
    let clear = parse(&words(&["rename", "agy:1", ""])).unwrap();
    assert_eq!(request_body(&clear), json!({"id": "agy:1", "name": ""}));
    assert!(parse(&words(&["rename", "agy:1"])).is_err());
    assert_eq!(
        done_line(Verb::Rename, true, "agy:1"),
        "Renamed the session agy:1."
    );
    assert!(USAGE.contains("session rename <id> <name>"));
}

#[test]
fn the_usage_names_steer_and_unsay() {
    assert!(USAGE.contains("session reply <id> <text> [--steer]"));
    assert!(USAGE.contains("session unsay <id> <outbox>"));
}

#[test]
fn options_take_one_of_model_mode_or_effort_as_a_flag() {
    for (flag, option, value) in [
        ("--model", "model", "qwen3"),
        ("--mode", "mode", "plan"),
        ("--effort", "effort", "high"),
    ] {
        let a = parse(&words(&["options", "notchling:abc", flag, value, "--json"])).unwrap();
        assert_eq!(a.verb.op(), ops::SESSION_TUNE);
        assert_eq!(
            request_body(&a),
            json!({"id": "notchling:abc", "option": option, "value": value, "consent": {}})
        );
    }
    let positional = parse(&words(&["options", "notchling:abc", "model", "qwen3"])).unwrap();
    assert_eq!(request_body(&positional)["option"], "model");
}

#[test]
fn options_refuse_two_options_a_flag_with_words_and_flags_on_other_verbs() {
    for bad in [
        &["options", "abc", "--model", "m", "--mode", "plan"][..],
        &["options", "abc", "--model", "m", "mode", "plan"][..],
        &["options", "abc"][..],
        &["options", "abc", "--effort"][..],
        &["stop", "abc", "--effort", "high"][..],
    ] {
        assert!(parse(&words(bad)).is_err(), "{bad:?}");
    }
}

#[test]
fn an_unverified_caller_is_told_why_it_sees_no_grants() {
    let untold = grant_lines(&json!({"grants": [], "verified": false}));
    assert!(untold.contains("can't tell which session"), "{untold}");
    assert_eq!(
        grant_lines(&json!({"grants": [], "verified": true})),
        "No grants."
    );
}

#[test]
fn a_command_list_prints_one_line_a_command_with_where_it_goes() {
    let reply = json!({"commands": [
        {"name": "compact", "argumentHint": "[focus]", "description": "Summarize earlier messages",
            "route": "compact", "available": false},
        {"name": "mode", "argumentHint": null, "description": "Show or change the mode",
            "route": "option", "option": "mode", "available": true},
        {"name": "model", "description": "Pick", "route": "app", "action": "model_picker",
            "available": true},
    ]});
    assert_eq!(
        command_lines(&reply),
        "/compact [focus]  [not available]  Summarize earlier messages\n\
         /mode  [sets mode]  Show or change the mode\n\
         /model  [app: model_picker]  Pick"
    );
    let both = json!({"commands": [{"name": "effort", "description": "Set", "route": "terminal",
        "routeWithValue": "message", "available": true}]});
    assert_eq!(
        command_lines(&both),
        "/effort  [terminal, message with a value]  Set"
    );
    assert_eq!(command_lines(&json!({"commands": []})), "No commands.");
}

#[test]
fn commands_args_accept_a_session_or_tool_and_folder() {
    assert_eq!(
        commands_args(&words(&["codex:abc", "--json"])).unwrap().0,
        json!({"id": "codex:abc"})
    );
    assert_eq!(
        commands_args(&words(&[
            "--tool", "codex", "--folder", "/work/a", "--json"
        ]))
        .unwrap()
        .0,
        json!({"tool": "codex", "folder": "/work/a"})
    );
    assert_eq!(
        commands_args(&words(&[
            "--tool",
            "claude",
            "--folder",
            "/work/a",
            "--account",
            "work"
        ]))
        .unwrap()
        .0,
        json!({"tool": "claude", "folder": "/work/a", "account": "work"})
    );
    for bad in [
        &[][..],
        &["--tool", "codex"][..],
        &["--folder", "/work/a"][..],
        &["codex:abc", "--tool", "codex", "--folder", "/work/a"][..],
        &["--account", "work"][..],
    ] {
        assert!(commands_args(&words(bad)).is_err(), "{bad:?}");
    }
}
