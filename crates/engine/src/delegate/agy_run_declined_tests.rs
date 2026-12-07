use super::*;

fn ask_for_shell(h: &FakeHandle, id: &str, command: &str) {
    h.push(
        &json!({"jsonrpc": "2.0", "id": id, "method": "session/request_permission",
        "params": {"sessionId": "sess-1",
            "toolCall": {"toolCallId": id, "kind": "execute", "title": command,
                "rawInput": {"CommandLine": command}},
            "options": [
                {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
                {"optionId": "deny", "name": "Deny", "kind": "reject_once"}]}}),
    );
}

fn prompt_text(m: &Value) -> String {
    m["params"]["prompt"][0]["text"]
        .as_str()
        .unwrap_or("")
        .to_string()
}

fn gives_up_after_a_declined_command(folder: PathBuf) -> OnPrompt {
    let turns = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    Arc::new(move |h, m| {
        if turns.fetch_add(1, Ordering::SeqCst) == 0 {
            ask_for_shell(h, "e1", "echo hi");
            chunk(h, "I cannot run that.");
        } else {
            std::fs::write(folder.join("new.txt"), "edited").unwrap();
            chunk(h, "Edited.");
        }
        answer(
            h,
            m,
            json!({"stopReason": "end_turn", "usage": {"totalTokens": 10}}),
        );
    })
}

fn always_asks_for_shell() -> OnPrompt {
    Arc::new(|h, m| {
        ask_for_shell(h, "e1", "echo hi");
        chunk(h, "I cannot run that.");
        answer(h, m, json!({"stopReason": "end_turn"}));
    })
}

#[test]
fn a_turn_that_ends_on_a_declined_command_gets_a_follow_up_in_the_same_session() {
    let folder = crate::delegate::test_support::scratch("declined");
    let rig = rig_with(agent(gives_up_after_a_declined_command(folder.clone())));
    let mut options = rig.options(Tool::Agy, "edit new.txt");
    options.write = true;
    options.folder = folder.to_string_lossy().into_owned();
    let (outcome, _) = run_it(&rig, &options);
    let h = rig.agy.spawned().remove(0);
    let prompts = h.requests("session/prompt");
    assert_eq!(prompts.len(), 2, "{outcome:?}");
    assert_eq!(
        prompt_text(&prompts[1]),
        "Shell commands aren't allowed in this run; use the file tools (read, edit, write) instead. Continue the task."
    );
    assert_eq!(prompts[1]["params"]["sessionId"], "sess-1");
    assert_eq!(outcome.error, None, "{outcome:?}");
    assert_eq!(outcome.code, None);
    assert_eq!(outcome.reply, "Edited.");
    assert_eq!(outcome.declined, ["echo hi"]);
    assert_eq!(outcome.tokens, Some(20));
}

#[test]
fn a_read_only_follow_up_does_not_offer_edits() {
    let rig = rig_with(agent(always_asks_for_shell()));
    let (_, _) = run_it(&rig, &rig.options(Tool::Agy, "x"));
    let h = rig.agy.spawned().remove(0);
    assert_eq!(
        prompt_text(&h.requests("session/prompt")[1]),
        "Shell commands aren't allowed in this run; use the file tools (read, search) instead. Continue the task."
    );
}

#[test]
fn the_follow_up_is_sent_at_most_twice_and_a_run_with_no_changes_then_fails() {
    let rig = rig_with(agent(always_asks_for_shell()));
    let mut options = rig.options(Tool::Agy, "x");
    options.write = true;
    let (outcome, _) = run_it(&rig, &options);
    let h = rig.agy.spawned().remove(0);
    assert_eq!(h.requests("session/prompt").len(), 3, "{outcome:?}");
    assert_eq!(
        outcome.error.as_deref(),
        Some("ended without changes after a declined command"),
        "{outcome:?}"
    );
    assert_eq!(outcome.code.as_deref(), Some("declined_no_edits"));
    assert_eq!(outcome.exit_code(), 1);
}

#[test]
fn a_read_only_run_with_a_declined_command_is_not_failed_for_having_no_changes() {
    let rig = rig_with(agent(always_asks_for_shell()));
    let (outcome, _) = run_it(&rig, &rig.options(Tool::Agy, "x"));
    assert_eq!(outcome.error, None, "{outcome:?}");
    assert_eq!(outcome.code, None);
}

#[test]
fn a_declined_command_the_model_worked_past_gets_no_follow_up() {
    let on_prompt: OnPrompt = Arc::new(|h, m| {
        ask_for_shell(h, "e1", "echo hi");
        update(
            h,
            "sess-1",
            json!({"sessionUpdate": "tool_call_update", "toolCallId": "e1", "status": "failed"}),
        );
        update(
            h,
            "sess-1",
            json!({"sessionUpdate": "tool_call", "toolCallId": "e2", "kind": "read"}),
        );
        chunk(h, "Done anyway.");
        answer(h, m, json!({"stopReason": "end_turn"}));
    });
    let rig = rig_with(agent(on_prompt));
    run_it(&rig, &rig.options(Tool::Agy, "x"));
    let h = rig.agy.spawned().remove(0);
    assert_eq!(h.requests("session/prompt").len(), 1);
}
