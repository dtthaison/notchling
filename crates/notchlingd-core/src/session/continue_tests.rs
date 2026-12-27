use super::*;

fn codex_row(id: &str) -> Target {
    Target {
        tool: "codex",
        state: TargetState::Ended,
        ..target(id, "/work/a")
    }
}

fn args_of(r: &Rig, op: &str) -> Value {
    r.calls
        .lock()
        .unwrap()
        .iter()
        .find(|(name, _)| name == op)
        .map(|(_, args)| args.clone())
        .expect("the op ran")
}

fn nothing_ran() -> Vec<String> {
    Vec::new()
}

#[test]
fn continuing_an_ended_child_on_a_lane_and_model_is_free_and_resumes_there() {
    let r = rig("continue-free");
    r.dir
        .sessions
        .lock()
        .unwrap()
        .insert("ended-kid".to_string(), ended("ended-kid", "/work/a"));
    r.make_child("ended-kid", "parent");
    let done = r
        .call(
            ops::SESSION_CONTINUE,
            json!({"id": "ended-kid", "account": "work", "model": "opus"}),
        )
        .unwrap();
    assert_eq!(done["free"], json!(true));
    assert_eq!(done["action"], "continue");
    assert_eq!(done["result"], json!({"jobId": "job-resumed"}));
    assert_eq!(r.cards(), 0);
    assert_eq!(r.ops_run(), [ops::SESSION_RESUME]);
    let sent = args_of(&r, ops::SESSION_RESUME);
    assert_eq!(sent["id"], "ended-kid");
    assert_eq!(sent["config_dir"], "/lanes/work");
    assert_eq!(sent["model"], "opus");
}

#[test]
fn the_main_login_is_a_null_config_dir() {
    let r = rig("continue-main");
    r.dir
        .sessions
        .lock()
        .unwrap()
        .insert("ended-kid".to_string(), ended("ended-kid", "/work/a"));
    r.make_child("ended-kid", "parent");
    r.call(
        ops::SESSION_CONTINUE,
        json!({"id": "ended-kid", "account": "main"}),
    )
    .unwrap();
    let sent = args_of(&r, ops::SESSION_RESUME);
    assert!(sent.get("config_dir").is_some());
    assert_eq!(sent["config_dir"], Value::Null);
}

#[test]
fn another_session_asks_on_a_card_that_names_the_account_and_model() {
    let r = rig("continue-card");
    r.dir
        .sessions
        .lock()
        .unwrap()
        .insert("ended-other".to_string(), ended("ended-other", "/work/a"));
    let asked = r
        .call(
            ops::SESSION_CONTINUE,
            json!({"id": "ended-other", "account": "work", "model": "opus"}),
        )
        .unwrap();
    let card = r.card_of(&asked);
    let facts = asked["request"]["facts"].as_array().unwrap();
    let lines: Vec<&str> = facts.iter().filter_map(|f| f["line"].as_str()).collect();
    assert_eq!(
        lines,
        [
            "consent-session-continue",
            "consent-session-model",
            "consent-session-continue-account"
        ]
    );
    assert_eq!(r.ops_run(), nothing_ran());
    assert_eq!(r.allow(&card, "mac").state.as_str(), "applied");
    assert_eq!(r.ops_run(), [ops::SESSION_RESUME]);
}

#[test]
fn a_dry_run_says_apply_for_a_child_and_ask_for_another_and_runs_nothing() {
    let r = rig("continue-dry");
    {
        let mut sessions = r.dir.sessions.lock().unwrap();
        sessions.insert("ended-kid".to_string(), ended("ended-kid", "/work/a"));
        sessions.insert("ended-other".to_string(), ended("ended-other", "/work/a"));
    }
    r.make_child("ended-kid", "parent");
    let kid = r
        .call(
            ops::SESSION_CONTINUE,
            json!({"id": "ended-kid", "model": "opus", "dryRun": true}),
        )
        .unwrap();
    assert_eq!(kid["would"], "apply");
    assert_eq!(kid["change"]["mode"], "resume");
    let other = r
        .call(
            ops::SESSION_CONTINUE,
            json!({"id": "ended-other", "model": "opus", "dryRun": true}),
        )
        .unwrap();
    assert_eq!(other["would"], "ask");
    assert_eq!(r.ops_run(), nothing_ran());
    assert_eq!(r.cards(), 0);
}

#[test]
fn nothing_chosen_an_unknown_account_and_other_tools_are_refused_before_any_card() {
    let r = rig("continue-refused");
    {
        let mut sessions = r.dir.sessions.lock().unwrap();
        sessions.insert("ended-kid".to_string(), ended("ended-kid", "/work/a"));
        sessions.insert("codex:1".to_string(), codex_row("codex:1"));
    }
    let none = r
        .call(ops::SESSION_CONTINUE, json!({"id": "ended-kid"}))
        .unwrap_err();
    assert_eq!(reason(&none), "usage");
    let nobody = r
        .call(
            ops::SESSION_CONTINUE,
            json!({"id": "ended-kid", "account": "nobody"}),
        )
        .unwrap_err();
    assert_eq!(reason(&nobody), "bad_value");
    let to_codex = r
        .call(
            ops::SESSION_CONTINUE,
            json!({"id": "ended-kid", "tool": "codex"}),
        )
        .unwrap_err();
    assert_eq!(reason(&to_codex), "not_yet");
    let same_codex = r
        .call(
            ops::SESSION_CONTINUE,
            json!({"id": "codex:1", "model": "gpt"}),
        )
        .unwrap_err();
    assert_eq!(reason(&same_codex), "not_yet");
    let odd = r
        .call(
            ops::SESSION_CONTINUE,
            json!({"id": "ended-kid", "tool": "bash"}),
        )
        .unwrap_err();
    assert_eq!(odd.code, ErrorCode::BadRequest);
    let gone = r
        .call(ops::SESSION_CONTINUE, json!({"id": "nope", "model": "x"}))
        .unwrap_err();
    assert_eq!(reason(&gone), "no_session");
    assert_eq!(r.cards(), 0);
    assert_eq!(r.ops_run(), nothing_ran());
}

#[test]
fn it_is_refused_while_acting_is_off() {
    let r = rig("continue-off");
    r.dir
        .sessions
        .lock()
        .unwrap()
        .insert("ended-kid".to_string(), ended("ended-kid", "/work/a"));
    r.acting.store(false, Ordering::SeqCst);
    let off = r
        .call(
            ops::SESSION_CONTINUE,
            json!({"id": "ended-kid", "model": "opus"}),
        )
        .unwrap_err();
    assert_eq!(off.code, ErrorCode::Forbidden);
    assert_eq!(r.ops_run(), nothing_ran());
}

#[test]
fn a_codex_session_hands_over_to_a_new_claude_session_with_the_handoff() {
    let r = rig("continue-handoff");
    r.dir
        .sessions
        .lock()
        .unwrap()
        .insert("codex:1".to_string(), codex_row("codex:1"));
    let asked = r
        .call(
            ops::SESSION_CONTINUE,
            json!({"id": "codex:1", "tool": "claude", "account": "work", "model": "opus"}),
        )
        .unwrap();
    let lines: Vec<String> = asked["request"]["facts"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["line"].as_str().map(str::to_string))
        .collect();
    assert!(lines.contains(&"consent-session-continue-tool".to_string()));
    let card = r.card_of(&asked);
    let row = r.allow(&card, "mac");
    assert_eq!(row.state.as_str(), "applied");
    assert_eq!(r.ops_run(), [ops::SESSION_NEW, ops::SESSION_SEND]);
    let started = args_of(&r, ops::SESSION_NEW);
    assert_eq!(started["folder"], "/work/a");
    assert_eq!(started["config_dir"], "/lanes/work");
    assert_eq!(started["flags"], json!(["--model", "opus"]));
    let sent = args_of(&r, ops::SESSION_SEND);
    assert_eq!(sent["id"], "job-new");
    let text = sent["text"].as_str().unwrap();
    assert!(text.starts_with("fix the billing tests"));
    assert!(text.contains("git status"));
    assert!(text.ends_with("half of them pass"));
    let result = row.result.as_ref().unwrap();
    assert_eq!(result["continuedFrom"], "codex:1");
}

#[test]
fn a_continued_codex_child_stays_the_agents_child() {
    let r = rig("continue-handoff-child");
    r.dir
        .sessions
        .lock()
        .unwrap()
        .insert("codex:1".to_string(), codex_row("codex:1"));
    r.make_child("codex:1", "parent");
    let asked = json!({"id": "codex:1", "tool": "claude"});
    let done = r.call(ops::SESSION_CONTINUE, asked).unwrap();
    assert_eq!(done["free"], json!(true));
    let kid = r.asks.children().get("job-new").expect("recorded");
    assert_eq!(
        (kid.started_by.as_str(), kid.tool.as_str()),
        ("parent", "claude")
    );
}
