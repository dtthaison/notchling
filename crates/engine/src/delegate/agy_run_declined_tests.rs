use super::*;
use crate::delegate::command::{self, Context};

fn ask_for_shell(h: &FakeHandle, id: &str, command: &str) {
    ask_for_shell_in(h, "sess-1", id, command);
}

fn ask_for_shell_in(h: &FakeHandle, session: &str, id: &str, command: &str) {
    h.push(
        &json!({"jsonrpc": "2.0", "id": id, "method": "session/request_permission",
        "params": {"sessionId": session,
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

fn gives_up_after_a_declined_command() -> OnPrompt {
    let turns = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    Arc::new(move |h, m| {
        if turns.fetch_add(1, Ordering::SeqCst) == 0 {
            ask_for_shell(h, "e1", "echo hi");
            chunk(h, "I cannot run that.");
        } else {
            update(
                h,
                "sess-1",
                json!({"sessionUpdate": "tool_call", "toolCallId": "w1", "kind": "edit", "status": "in_progress"}),
            );
            update(
                h,
                "sess-1",
                json!({"sessionUpdate": "tool_call_update", "toolCallId": "w1", "status": "completed"}),
            );
            chunk(h, "Edited.");
        }
        answer(
            h,
            m,
            json!({"stopReason": "end_turn", "usage": {"totalTokens": 10}}),
        );
    })
}

fn write_job(rig: &Rig, extra_args: &[&str]) -> (i32, Value) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let ctx = Context {
        cwd: &rig.folder,
        home: Some(&rig.root),
        depth: None,
        record: None,
    };
    let args = ["agy", "--write", "--json", "--timeout", "5"]
        .into_iter()
        .chain(extra_args.iter().copied())
        .chain(["--", "make the requested changes"])
        .map(String::from)
        .collect::<Vec<_>>();
    let code = command::run(&args, &ctx, rig.deps.clone(), &mut out, &mut err);
    let result = serde_json::from_slice(&out).unwrap();
    (code, result)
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
    let rig = rig_with(agent(gives_up_after_a_declined_command()));
    let (code, outcome) = write_job(&rig, &[]);
    let h = rig.agy.spawned().remove(0);
    let prompts = h.requests("session/prompt");
    assert_eq!(prompts.len(), 2, "{outcome:?}");
    assert_eq!(
        prompt_text(&prompts[1]),
        "Shell commands aren't allowed in this run; use the file tools (read, edit, write) instead. Continue the task."
    );
    assert_eq!(prompts[1]["params"]["sessionId"], "sess-1");
    assert_eq!(code, 0, "{outcome}");
    assert_eq!(outcome["reply"], "Edited.");
    assert_eq!(outcome["declined"], json!(["echo hi"]));
    assert_eq!(outcome["tokens"], 20);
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
    let (code, outcome) = write_job(&rig, &[]);
    let h = rig.agy.spawned().remove(0);
    assert_eq!(h.requests("session/prompt").len(), 3, "{outcome:?}");
    assert_eq!(
        outcome["error"], "ended without changes after a declined command",
        "{outcome}"
    );
    assert_eq!(outcome["code"], "declined_no_edits");
    assert_eq!(code, 1);
}

#[test]
fn unreadable_edit_evidence_does_not_fail_a_write_job_with_a_decline() {
    let on_prompt = first_turn_only(Arc::new(|h, m| {
        ask_for_shell(h, "e1", "echo hi");
        h.push_oversize();
        answer(h, m, json!({"stopReason": "end_turn"}));
    }));
    let rig = rig_with(agent(on_prompt));
    let (code, outcome) = write_job(&rig, &[]);
    assert_eq!(code, 0, "{outcome}");
    assert!(outcome.get("code").is_none());
}

#[test]
fn a_completion_with_no_tool_kind_leaves_edit_evidence_unknown() {
    let on_prompt = first_turn_only(Arc::new(|h, m| {
        ask_for_shell(h, "e1", "echo hi");
        update(
            h,
            "sess-1",
            json!({"sessionUpdate": "tool_call_update", "toolCallId": "unidentified", "status": "completed"}),
        );
        answer(h, m, json!({"stopReason": "end_turn"}));
    }));
    let rig = rig_with(agent(on_prompt));
    let (code, outcome) = write_job(&rig, &[]);
    assert_eq!(code, 0, "{outcome}");
    assert!(outcome.get("code").is_none());
}

#[test]
fn only_completed_file_changes_from_this_session_count_as_edits() {
    for (session, kind, status, code) in [
        ("sess-1", "write", "completed", 0),
        ("sess-1", "delete", "completed", 0),
        ("sess-1", "move", "completed", 0),
        ("sess-1", "edit", "failed", 1),
        ("sess-1", "edit", "pending", 1),
        ("sess-1", "read", "completed", 1),
        ("other", "edit", "completed", 1),
    ] {
        let on_prompt = first_turn_only(Arc::new(move |h, m| {
            ask_for_shell(h, "e1", "echo hi");
            update(
                h,
                session,
                json!({"sessionUpdate": "tool_call", "toolCallId": "file", "kind": kind, "status": status}),
            );
            answer(h, m, json!({"stopReason": "end_turn"}));
        }));
        let rig = rig_with(agent(on_prompt));
        let (actual, outcome) = write_job(&rig, &[]);
        assert_eq!(actual, code, "{session} {kind} {status}: {outcome}");
    }
}

#[test]
fn a_write_job_with_a_decline_succeeds_if_it_copies_generated_media() {
    let target = Arc::new(OnceLock::<PathBuf>::new());
    let generated = target.clone();
    let on_prompt = first_turn_only(Arc::new(move |h, m| {
        ask_for_shell(h, "e1", "echo hi");
        let folder = generated.get().unwrap();
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join("cup.png"), "image").unwrap();
        answer(h, m, json!({"stopReason": "end_turn"}));
    }));
    let rig = rig_with(agent(on_prompt));
    target.set(rig.agy_media().join("sess-1")).unwrap();
    let (code, outcome) = write_job(&rig, &["--out", "./assets"]);
    let copied = rig.folder.join("assets").join("cup.png");
    assert_eq!(std::fs::read_to_string(&copied).unwrap(), "image");
    assert_eq!(outcome["copied"], json!([copied]));
    assert_eq!(outcome["declined"], json!(["echo hi"]));
    assert_eq!(code, 0, "{outcome}");
    assert!(outcome.get("code").is_none());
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

#[test]
fn late_updates_for_declined_and_unfinished_calls_do_not_suppress_the_follow_up() {
    let on_prompt = first_turn_only(Arc::new(|h, m| {
        ask_for_shell(h, "e1", "echo first");
        update(
            h,
            "sess-1",
            json!({"sessionUpdate": "tool_call", "toolCallId": "already-done", "kind": "read", "status": "completed"}),
        );
        ask_for_shell(h, "e2", "echo second");
        for event in [
            json!({"sessionUpdate": "tool_call_update", "toolCallId": "e1", "status": "failed"}),
            json!({"sessionUpdate": "tool_call_update", "toolCallId": "e1", "status": "completed"}),
            json!({"sessionUpdate": "tool_call_update", "toolCallId": "e2", "status": "failed"}),
            json!({"sessionUpdate": "tool_call_update", "toolCallId": "read", "status": "pending"}),
            json!({"sessionUpdate": "tool_call_update", "toolCallId": "already-done", "status": "completed"}),
        ] {
            update(h, "sess-1", event);
        }
        answer(h, m, json!({"stopReason": "end_turn"}));
    }));
    let rig = rig_with(agent(on_prompt));
    run_it(&rig, &rig.options(Tool::Agy, "x"));
    assert_eq!(rig.agy.spawned()[0].requests("session/prompt").len(), 2);
}

#[test]
fn a_decline_from_another_session_does_not_hide_an_edit_with_the_same_id() {
    let on_prompt = first_turn_only(Arc::new(|h, m| {
        ask_for_shell(h, "e1", "echo first");
        ask_for_shell_in(h, "other", "file", "echo second");
        update(
            h,
            "sess-1",
            json!({"sessionUpdate": "tool_call", "toolCallId": "file", "kind": "edit", "status": "completed"}),
        );
        answer(h, m, json!({"stopReason": "end_turn"}));
    }));
    let rig = rig_with(agent(on_prompt));
    let (code, outcome) = write_job(&rig, &[]);
    assert_eq!(code, 0, "{outcome}");
    assert_eq!(rig.agy.spawned()[0].requests("session/prompt").len(), 1);
}

#[test]
fn a_non_declined_call_that_completes_after_two_declines_suppresses_the_follow_up() {
    let on_prompt = first_turn_only(Arc::new(|h, m| {
        update(
            h,
            "sess-1",
            json!({"sessionUpdate": "tool_call", "toolCallId": "read", "kind": "read", "status": "in_progress"}),
        );
        ask_for_shell(h, "e1", "echo first");
        ask_for_shell(h, "e2", "echo second");
        for id in ["e1", "read", "e2"] {
            update(
                h,
                "sess-1",
                json!({"sessionUpdate": "tool_call_update", "toolCallId": id, "status": "completed"}),
            );
        }
        answer(h, m, json!({"stopReason": "end_turn"}));
    }));
    let rig = rig_with(agent(on_prompt));
    run_it(&rig, &rig.options(Tool::Agy, "x"));
    assert_eq!(rig.agy.spawned()[0].requests("session/prompt").len(), 1);
}
