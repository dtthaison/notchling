use super::*;
use crate::delegate::test_support::{rig, Rig};
use crate::tools::acp::fake::{replaying, FakeHandle, FakeSpawner, Responder};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const RECORDING: &str = include_str!("../../tests/fixtures/notchling/acp-agy.jsonl");
const READ_RECORDING: &str = include_str!("../../tests/fixtures/notchling/acp-agy-read.jsonl");

fn config() -> Value {
    config_for(
        &["gemini-4-argon", "claude-opus-5-5"],
        &["low", "medium", "high"],
    )
}

fn config_for(models: &[&str], levels: &[&str]) -> Value {
    let options = |list: &[&str]| -> Vec<Value> {
        list.iter()
            .map(|v| json!({"value": v, "name": v}))
            .collect()
    };
    json!([
        {"id": "model", "name": "Model", "type": "select", "currentValue": models[0],
         "options": options(models)},
        {"id": "thought_level", "name": "Thinking", "type": "select", "currentValue": "medium",
         "options": options(levels)},
        {"id": "mode", "name": "Mode", "type": "select", "currentValue": "default",
         "options": [{"value": "default"}, {"value": "accept-edits"}]},
    ])
}

fn update(h: &FakeHandle, session: &str, update: Value) {
    h.push(&json!({"jsonrpc": "2.0", "method": "session/update",
        "params": {"sessionId": session, "update": update}}));
}

fn chunk(h: &FakeHandle, text: &str) {
    update(
        h,
        "sess-1",
        json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}),
    );
}

fn answer(h: &FakeHandle, message: &Value, result: Value) {
    h.push(&json!({"jsonrpc": "2.0", "id": message["id"], "result": result}));
}

type OnPrompt = Arc<dyn Fn(&FakeHandle, &Value) + Send + Sync>;

fn agent(on_prompt: OnPrompt) -> Responder {
    Arc::new(move |m: &Value, h: &FakeHandle| {
        let Some(method) = m.get("method").and_then(Value::as_str) else {
            return;
        };
        match method {
            "initialize" => answer(h, m, json!({"protocolVersion": 1})),
            "session/new" => answer(
                h,
                m,
                json!({"sessionId": "sess-1", "configOptions": config()}),
            ),
            "session/load" => {
                chunk(h, "OLD history");
                answer(
                    h,
                    m,
                    json!({"sessionId": m["params"]["sessionId"], "configOptions": config()}),
                );
            }
            "session/set_config_option" => answer(h, m, json!({})),
            "session/prompt" => on_prompt(h, m),
            _ => {}
        }
    })
}

fn plain_turn() -> OnPrompt {
    Arc::new(|h, m| {
        chunk(h, "Let me look. ");
        update(
            h,
            "sess-1",
            json!({"sessionUpdate": "tool_call", "toolCallId": "c1", "name": "read_file"}),
        );
        chunk(h, "Final ");
        chunk(h, "answer.");
        answer(
            h,
            m,
            json!({"stopReason": "end_turn", "usage": {"totalTokens": 42}}),
        );
    })
}

fn rig_with(responder: Responder) -> Rig {
    rig(FakeSpawner::with_responder(responder))
}

fn run_it(rig: &Rig, options: &Options) -> (Outcome, String) {
    let mut progress = Vec::new();
    let outcome = run(options, &rig.deps, &mut progress);
    (outcome, String::from_utf8(progress).unwrap())
}

fn set_options(h: &FakeHandle) -> Vec<(String, String)> {
    h.requests("session/set_config_option")
        .iter()
        .map(|r| {
            (
                r["params"]["configId"].as_str().unwrap().to_string(),
                r["params"]["value"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

#[test]
fn a_read_only_turn_picks_the_model_and_level_and_keeps_the_text_after_the_last_tool_call() {
    let rig = rig_with(agent(plain_turn()));
    let mut options = rig.options(Tool::Agy, "review this");
    options.model = Some("claude-opus-5-5-high".into());
    let (outcome, progress) = run_it(&rig, &options);

    assert_eq!(outcome.error, None);
    assert_eq!(outcome.exit_code(), 0);
    assert_eq!(outcome.reply, "Final answer.");
    assert_eq!(outcome.session.as_deref(), Some("sess-1"));
    assert_eq!(outcome.tokens, Some(42));
    assert_eq!(outcome.model.as_deref(), Some("claude-opus-5-5"));
    assert_eq!(outcome.effort.as_deref(), Some("high"));
    assert!(progress.is_empty());

    let h = rig.agy.spawned().remove(0);
    let init = &h.requests("initialize")[0];
    assert_eq!(init["params"]["clientCapabilities"]["terminal"], false);
    assert_eq!(
        init["params"]["clientCapabilities"]["fs"]["writeTextFile"],
        false
    );
    let new = &h.requests("session/new")[0];
    assert_eq!(new["params"]["cwd"], options.folder);
    assert_eq!(
        set_options(&h),
        [
            ("model".into(), "claude-opus-5-5".into()),
            ("thought_level".into(), "high".into())
        ],
        "no accept-edits without --write"
    );
    let prompt = &h.requests("session/prompt")[0];
    assert_eq!(prompt["params"]["prompt"][0]["text"], "review this");
    assert!(h.killed(), "the process is closed at the end");
    let (program, args, folder) = rig.agy.calls().remove(0);
    assert_eq!(
        (program.as_str(), args, folder.as_str()),
        (
            "/fake/agy",
            vec!["acp".to_string()],
            options.folder.as_str()
        )
    );
}

#[test]
fn the_defaults_are_reported_when_nothing_was_picked() {
    let rig = rig_with(agent(plain_turn()));
    let (outcome, _) = run_it(&rig, &rig.options(Tool::Agy, "x"));
    assert_eq!(outcome.model.as_deref(), Some("gemini-4-argon"));
    assert_eq!(outcome.effort.as_deref(), Some("medium"));
    assert!(set_options(&rig.agy.spawned()[0]).is_empty());
}

fn asking(kind: &'static str, title: &'static str, id: Value) -> OnPrompt {
    Arc::new(move |h, m| {
        h.push(
            &json!({"jsonrpc": "2.0", "id": id, "method": "session/request_permission",
            "params": {"sessionId": "sess-1",
                "toolCall": {"toolCallId": "c", "kind": kind, "title": title},
                "options": [
                    {"optionId": "always", "name": "Always", "kind": "allow_always"},
                    {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
                    {"optionId": "deny", "name": "Deny", "kind": "reject_once"}]}}),
        );
        chunk(h, "Done.");
        answer(h, m, json!({"stopReason": "end_turn"}));
    })
}

fn replies_to(h: &FakeHandle, id: &Value) -> Vec<Value> {
    h.written()
        .into_iter()
        .filter(|m| m.get("id") == Some(id) && m.get("method").is_none())
        .collect()
}

#[test]
fn with_write_an_edit_is_allowed_and_accept_edits_is_set() {
    let rig = rig_with(agent(asking("edit", "File a.txt", json!("p1"))));
    let mut options = rig.options(Tool::Agy, "change it");
    options.write = true;
    let (outcome, _) = run_it(&rig, &options);
    let h = rig.agy.spawned().remove(0);
    assert_eq!(set_options(&h), [("mode".into(), "accept-edits".into())]);
    assert_eq!(
        replies_to(&h, &json!("p1")),
        [json!({"jsonrpc": "2.0", "id": "p1", "result":
            {"outcome": {"outcome": "selected", "optionId": "allow"}}})],
        "the allow_once option, with the id as it came"
    );
    assert!(outcome.declined.is_empty());
    assert_eq!(outcome.reply, "Done.");
}

#[test]
fn without_write_even_an_edit_is_declined_and_listed() {
    let rig = rig_with(agent(asking("edit", "File a.txt", json!(7))));
    let (outcome, _) = run_it(&rig, &rig.options(Tool::Agy, "x"));
    let h = rig.agy.spawned().remove(0);
    assert_eq!(
        replies_to(&h, &json!(7))[0]["result"]["outcome"]["optionId"],
        "deny"
    );
    assert_eq!(outcome.declined, ["File a.txt"]);
}

fn asking_to_ask() -> OnPrompt {
    Arc::new(|h, m| {
        h.push(
            &json!({"jsonrpc": "2.0", "id": "a1", "method": "session/request_permission",
            "params": {"sessionId": "sess-1",
                "toolCall": {"toolCallId": "c", "kind": "execute", "title": "ask",
                    "rawInput": {"CommandLine": "/fake/notchling ask --wait -- 'Merge it?'"}},
                "options": [
                    {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
                    {"optionId": "deny", "name": "Deny", "kind": "reject_once"}]}}),
        );
        chunk(h, "Done.");
        answer(h, m, json!({"stopReason": "end_turn"}));
    })
}

#[test]
fn an_ask_command_is_allowed_unless_tools_are_off() {
    let rig = rig_with(agent(asking_to_ask()));
    let (outcome, _) = run_it(&rig, &rig.options(Tool::Agy, "x"));
    let h = rig.agy.spawned().remove(0);
    assert_eq!(
        replies_to(&h, &json!("a1"))[0]["result"]["outcome"]["optionId"],
        "allow"
    );
    assert!(outcome.declined.is_empty());

    let mut off = rig_with(agent(asking_to_ask()));
    off.deps.tools_off = true;
    let (outcome, _) = run_it(&off, &off.options(Tool::Agy, "x"));
    let h = off.agy.spawned().remove(0);
    assert_eq!(
        replies_to(&h, &json!("a1"))[0]["result"]["outcome"]["optionId"],
        "deny"
    );
    assert_eq!(outcome.declined, ["ask"]);
}

#[test]
fn tools_off_never_accepts_edits_even_with_write() {
    let mut rig = rig_with(agent(asking("edit", "File a.txt", json!("p1"))));
    rig.deps.tools_off = true;
    let mut options = rig.options(Tool::Agy, "x");
    options.write = true;
    let (outcome, _) = run_it(&rig, &options);
    let h = rig.agy.spawned().remove(0);
    assert_eq!(
        replies_to(&h, &json!("p1"))[0]["result"]["outcome"]["optionId"],
        "deny"
    );
    assert_eq!(outcome.declined, ["File a.txt"]);
}

#[test]
fn with_write_only_edits_are_allowed_other_requests_are_declined() {
    let rig = rig_with(agent(asking("execute", "Run rm -rf", json!("p2"))));
    let mut options = rig.options(Tool::Agy, "x");
    options.write = true;
    let (outcome, _) = run_it(&rig, &options);
    let h = rig.agy.spawned().remove(0);
    assert_eq!(
        replies_to(&h, &json!("p2"))[0]["result"]["outcome"]["optionId"],
        "deny"
    );
    assert_eq!(outcome.declined, ["Run rm -rf"]);
}

#[test]
fn a_request_with_no_reject_option_is_cancelled_and_other_calls_are_refused() {
    let on_prompt: OnPrompt = Arc::new(|h, m| {
        h.push(
            &json!({"jsonrpc": "2.0", "id": 3, "method": "session/request_permission",
            "params": {"toolCall": {"kind": "execute"}, "options": []}}),
        );
        h.push(
            &json!({"jsonrpc": "2.0", "id": "fs1", "method": "fs/read_text_file",
            "params": {"path": "/etc/passwd"}}),
        );
        answer(h, m, json!({"stopReason": "end_turn"}));
    });
    let rig = rig_with(agent(on_prompt));
    let (outcome, _) = run_it(&rig, &rig.options(Tool::Agy, "x"));
    let h = rig.agy.spawned().remove(0);
    assert_eq!(
        replies_to(&h, &json!(3))[0]["result"]["outcome"]["outcome"],
        "cancelled"
    );
    let refused = &replies_to(&h, &json!("fs1"))[0];
    assert_eq!(refused["error"]["code"], -32601);
    assert_eq!(
        outcome.declined,
        ["execute"],
        "the kind stands in for a missing title"
    );
}

#[test]
fn continuing_a_session_loads_it_and_ignores_the_replayed_history() {
    let on_prompt: OnPrompt = Arc::new(|h, m| {
        answer(h, m, json!({"stopReason": "end_turn"}));
    });
    let rig = rig_with(agent(on_prompt));
    let mut options = rig.options(Tool::Agy, "and then?");
    options.session = Some("conv-9".into());
    let (outcome, _) = run_it(&rig, &options);
    let h = rig.agy.spawned().remove(0);
    let load = &h.requests("session/load")[0];
    assert_eq!(load["params"]["sessionId"], "conv-9");
    assert_eq!(load["params"]["cwd"], options.folder);
    assert!(h.requests("session/new").is_empty());
    assert_eq!(outcome.session.as_deref(), Some("conv-9"));
    assert_eq!(outcome.reply, "", "the old history is not the reply");
}

#[test]
fn a_model_that_is_not_offered_fails_before_prompting() {
    let rig = rig_with(agent(plain_turn()));
    let mut options = rig.options(Tool::Agy, "x");
    options.model = Some("nope".into());
    let (outcome, _) = run_it(&rig, &options);
    assert_eq!(
        outcome.error.as_deref(),
        Some("--model nope isn't offered. Choices: gemini-4-argon, claude-opus-5-5.")
    );
    assert_eq!(outcome.exit_code(), 1);
    let h = rig.agy.spawned().remove(0);
    assert!(h.requests("session/prompt").is_empty());
    assert!(h.killed());

    let mut options = rig.options(Tool::Agy, "x");
    options.model = Some("gemini-4-argon-xhigh".into());
    let (outcome, _) = run_it(&rig, &options);
    assert_eq!(
        outcome.error.as_deref(),
        Some("--effort xhigh isn't offered. Choices: low, medium, high.")
    );

    let mut options = rig.options(Tool::Agy, "x");
    options.effort = Some("medium".into());
    options.effort = Some("turbo".into());
    let (outcome, _) = run_it(&rig, &options);
    assert!(outcome
        .error
        .unwrap()
        .starts_with("--effort turbo isn't offered. Choices: low, medium, high."));
}

fn per_model_levels() -> Responder {
    let models = ["gemini-4-argon", "gemini-4-hydrogen"];
    Arc::new(move |m: &Value, h: &FakeHandle| {
        let Some(method) = m.get("method").and_then(Value::as_str) else {
            return;
        };
        match method {
            "initialize" => answer(h, m, json!({"protocolVersion": 1})),
            "session/new" => answer(
                h,
                m,
                json!({"sessionId": "sess-1", "configOptions": config_for(&models, &["low", "medium", "high"])}),
            ),
            "session/set_config_option" => {
                let hydrogen = m["params"]["configId"] == "model"
                    && m["params"]["value"] == "gemini-4-hydrogen";
                if hydrogen {
                    answer(
                        h,
                        m,
                        json!({"configOptions": config_for(&models, &["high", "xhigh"])}),
                    );
                } else {
                    answer(h, m, json!({}));
                }
            }
            "session/prompt" => plain_turn()(h, m),
            _ => {}
        }
    })
}

#[test]
fn xhigh_is_taken_where_the_chosen_model_offers_it_and_refused_where_it_does_not() {
    let rig = rig_with(per_model_levels());
    let mut options = rig.options(Tool::Agy, "review");
    options.model = Some("gemini-4-hydrogen".into());
    options.effort = Some("xhigh".into());
    let (outcome, _) = run_it(&rig, &options);
    assert_eq!(outcome.error, None);
    assert_eq!(outcome.model.as_deref(), Some("gemini-4-hydrogen"));
    assert_eq!(outcome.effort.as_deref(), Some("xhigh"));
    let h = rig.agy.spawned().remove(0);
    assert_eq!(
        set_options(&h),
        [
            ("model".into(), "gemini-4-hydrogen".into()),
            ("thought_level".into(), "xhigh".into())
        ]
    );

    let rig = rig_with(per_model_levels());
    let mut options = rig.options(Tool::Agy, "review");
    options.model = Some("gemini-4-hydrogen-xhigh".into());
    let (outcome, _) = run_it(&rig, &options);
    assert_eq!(outcome.error, None);
    assert_eq!(outcome.effort.as_deref(), Some("xhigh"));

    let rig = rig_with(per_model_levels());
    let mut options = rig.options(Tool::Agy, "review");
    options.model = Some("gemini-4-argon".into());
    options.effort = Some("xhigh".into());
    let (outcome, _) = run_it(&rig, &options);
    assert_eq!(
        outcome.error.as_deref(),
        Some("--effort xhigh isn't offered. Choices: low, medium, high.")
    );
    let h = rig.agy.spawned().remove(0);
    assert!(h.requests("session/prompt").is_empty());
    assert!(h.killed());
}

#[test]
fn a_turn_that_does_not_end_normally_fails_with_its_reason() {
    let on_prompt: OnPrompt = Arc::new(|h, m| answer(h, m, json!({"stopReason": "refusal"})));
    let rig = rig_with(agent(on_prompt));
    let (outcome, _) = run_it(&rig, &rig.options(Tool::Agy, "x"));
    assert_eq!(
        outcome.error.as_deref(),
        Some("Antigravity stopped (refusal).")
    );
}

#[test]
fn the_timeout_cancels_the_turn_and_exits_124() {
    let on_prompt: OnPrompt = Arc::new(|h, _| chunk(h, "partial"));
    let rig = rig_with(agent(on_prompt));
    let mut options = rig.options(Tool::Agy, "slow");
    options.timeout = Duration::from_millis(200);
    let (outcome, _) = run_it(&rig, &options);
    assert!(outcome.timed_out);
    assert_eq!(outcome.exit_code(), 124);
    assert_eq!(outcome.error.as_deref(), Some("Stopped after 0 s."));
    let h = rig.agy.spawned().remove(0);
    let cancel = &h.requests("session/cancel")[0];
    assert_eq!(cancel["params"]["sessionId"], "sess-1");
    assert!(cancel.get("id").is_none(), "a notification");
    assert!(h.killed());
    assert_eq!(outcome.reply, "partial", "what it said so far");
}

#[test]
fn a_stop_signal_cancels_the_turn_and_says_so() {
    let on_prompt: OnPrompt = Arc::new(|_, _| {});
    let rig = rig_with(agent(on_prompt));
    let stop = rig.deps.stop.clone();
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        stop.store(true, Ordering::SeqCst);
    });
    let (outcome, _) = run_it(&rig, &rig.options(Tool::Agy, "slow"));
    stopper.join().unwrap();
    assert!(!outcome.timed_out);
    assert_eq!(outcome.error.as_deref(), Some("Stopped."));
    assert_eq!(outcome.exit_code(), 1);
    assert_eq!(rig.agy.spawned()[0].requests("session/cancel").len(), 1);
}

#[test]
fn a_process_that_dies_mid_turn_fails_the_run_with_its_last_line() {
    let on_prompt: OnPrompt = Arc::new(|h, _| h.die(Some("panic: out of memory")));
    let rig = rig_with(agent(on_prompt));
    let (outcome, _) = run_it(&rig, &rig.options(Tool::Agy, "x"));
    assert_eq!(outcome.error.as_deref(), Some("panic: out of memory"));
    assert_eq!(outcome.exit_code(), 1);
}

#[test]
fn framing_faults_do_not_stop_the_turn() {
    let on_prompt: OnPrompt = Arc::new(|h, m| {
        h.push_line("this is not json");
        h.push_oversize();
        h.push(&json!({"jsonrpc": "2.0", "id": 999, "result": {}}));
        chunk(h, "Fine.");
        answer(h, m, json!({"stopReason": "end_turn"}));
    });
    let rig = rig_with(agent(on_prompt));
    let (outcome, _) = run_it(&rig, &rig.options(Tool::Agy, "x"));
    assert_eq!(outcome.error, None);
    assert_eq!(outcome.reply, "Fine.");
}

#[test]
fn without_the_binary_or_when_it_will_not_start_it_fails_at_once() {
    let mut rig = rig_with(agent(plain_turn()));
    rig.agy.refuse_with("permission denied");
    let (outcome, _) = run_it(&rig, &rig.options(Tool::Agy, "x"));
    assert_eq!(outcome.error.as_deref(), Some("permission denied"));
    rig.deps.agy_binary = None;
    let (outcome, _) = run_it(&rig, &rig.options(Tool::Agy, "x"));
    assert_eq!(
        outcome.error.as_deref(),
        Some("Couldn't find the agy command. Install Antigravity CLI first.")
    );
    assert_eq!(outcome.session, None);
}

fn brain_session(media_root: &Path) -> PathBuf {
    media_root.join("sess-1")
}

fn subagent_files(media_root: &Path, answered: bool) {
    let system = brain_session(media_root).join(".system_generated");
    for sub in ["subagents", "messages", "logs"] {
        std::fs::create_dir_all(system.join(sub)).unwrap();
    }
    std::fs::write(
        system.join("subagents/sub1.json"),
        r#"{"conversationId":"sub1"}"#,
    )
    .unwrap();
    std::fs::write(system.join("messages/m1.json"), r#"{"sender":"sub1"}"#).unwrap();
    let mut log = String::from(
        r#"{"type":"PLANNER_RESPONSE","status":"DONE","content":"I asked the generator."}"#,
    );
    log.push('\n');
    log.push_str(r#"{"type":"SYSTEM_MESSAGE","status":"DONE","content":"x"}"#);
    if answered {
        log.push('\n');
        log.push_str(
            r#"{"type":"PLANNER_RESPONSE","status":"DONE","content":"Saved: /x/teapot.jpg"}"#,
        );
    }
    std::fs::write(system.join("logs/transcript.jsonl"), log).unwrap();
}

#[cfg(unix)]
#[test]
fn the_parents_answer_after_its_subagents_is_the_reply_and_their_media_is_picked_up() {
    let root_for_agent = Arc::new(Mutex::new(PathBuf::new()));
    let seen = root_for_agent.clone();
    let on_prompt: OnPrompt = Arc::new(move |h, m| {
        chunk(h, "Asked the generator.");
        let media_root = seen.lock().unwrap().clone();
        subagent_files(&media_root, true);
        for (dir, name) in [("sess-1", "main.png"), ("sub1", "teapot.jpg")] {
            let folder = media_root.join(dir);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(name), "x").unwrap();
        }
        answer(h, m, json!({"stopReason": "end_turn"}));
    });
    let rig = rig_with(agent(on_prompt));
    *root_for_agent.lock().unwrap() = rig.agy_media();
    let (outcome, progress) = run_it(&rig, &rig.options(Tool::Agy, "draw a teapot"));
    assert_eq!(outcome.error, None);
    assert_eq!(outcome.reply, "Saved: /x/teapot.jpg");
    assert!(progress.is_empty(), "answered at once: nothing to wait for");
    let mut media = outcome.media.clone();
    media.sort();
    assert_eq!(
        media,
        [
            rig.agy_media().join("sess-1/main.png").to_string_lossy(),
            rig.agy_media().join("sub1/teapot.jpg").to_string_lossy(),
        ]
    );
}

#[test]
fn the_run_waits_for_a_subagent_that_is_still_working() {
    let root_for_agent = Arc::new(Mutex::new(PathBuf::new()));
    let seen = root_for_agent.clone();
    let on_prompt: OnPrompt = Arc::new(move |h, m| {
        let media_root = seen.lock().unwrap().clone();
        let system = brain_session(&media_root).join(".system_generated");
        for sub in ["subagents", "messages", "logs"] {
            std::fs::create_dir_all(system.join(sub)).unwrap();
        }
        std::fs::write(
            system.join("subagents/sub1.json"),
            r#"{"conversationId":"sub1"}"#,
        )
        .unwrap();
        let later = media_root.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            subagent_files(&later, true);
        });
        answer(h, m, json!({"stopReason": "end_turn"}));
    });
    let rig = rig_with(agent(on_prompt));
    *root_for_agent.lock().unwrap() = rig.agy_media();
    let (outcome, progress) = run_it(&rig, &rig.options(Tool::Agy, "draw"));
    assert_eq!(outcome.error, None);
    assert_eq!(outcome.reply, "Saved: /x/teapot.jpg");
    assert_eq!(progress, "Waiting for Antigravity's subagents (1)…\n");
}

#[test]
fn the_timeout_also_ends_the_wait_for_subagents() {
    let root_for_agent = Arc::new(Mutex::new(PathBuf::new()));
    let seen = root_for_agent.clone();
    let on_prompt: OnPrompt = Arc::new(move |h, m| {
        let system = brain_session(&seen.lock().unwrap()).join(".system_generated");
        std::fs::create_dir_all(system.join("subagents")).unwrap();
        std::fs::write(
            system.join("subagents/sub1.json"),
            r#"{"conversationId":"sub1"}"#,
        )
        .unwrap();
        answer(h, m, json!({"stopReason": "end_turn"}));
    });
    let rig = rig_with(agent(on_prompt));
    *root_for_agent.lock().unwrap() = rig.agy_media();
    let mut options = rig.options(Tool::Agy, "draw");
    options.timeout = Duration::from_millis(400);
    let (outcome, progress) = run_it(&rig, &options);
    assert!(outcome.timed_out, "{outcome:?}");
    assert_eq!(outcome.exit_code(), 124);
    assert!(progress.contains("Waiting for Antigravity's subagents (1)"));
}

fn recorded() -> Responder {
    recorded_of(RECORDING)
}

fn recorded_of(recording: &str) -> Responder {
    let replay = replaying(recording);
    Arc::new(move |m: &Value, h: &FakeHandle| {
        if m.get("method").and_then(Value::as_str) == Some("session/set_config_option") {
            answer(h, m, json!({}));
        } else {
            replay(m, h);
        }
    })
}

#[test]
fn it_runs_against_the_real_recording_allowing_the_edit_only_with_write() {
    let rig = rig_with(recorded());
    let mut options = rig.options(Tool::Agy, "Change the text in hello.txt");
    options.session = Some("d67413c2-a0f3-4381-8a8e-e98b541d6d76".into());
    options.write = true;
    let (outcome, _) = run_it(&rig, &options);
    assert_eq!(outcome.error, None, "{outcome:?}");
    assert_eq!(outcome.reply, "ok", "not the history's earlier replies");
    assert_eq!(outcome.tokens, Some(16605));
    assert!(outcome.declined.is_empty());
    let h = rig.agy.spawned().remove(0);
    assert_eq!(
        replies_to(&h, &json!("1"))[0]["result"]["outcome"]["optionId"],
        "allow"
    );
    assert_eq!(set_options(&h), [("mode".into(), "accept-edits".into())]);

    let read_only = rig_with(recorded());
    let mut options = read_only.options(Tool::Agy, "Change the text in hello.txt");
    options.session = Some("d67413c2-a0f3-4381-8a8e-e98b541d6d76".into());
    let (outcome, _) = run_it(&read_only, &options);
    assert_eq!(outcome.reply, "ok");
    assert_eq!(outcome.declined, ["File hello.txt"]);
    let h = read_only.agy.spawned().remove(0);
    assert_eq!(
        replies_to(&h, &json!("1"))[0]["result"]["outcome"]["optionId"],
        "deny"
    );
}

#[test]
fn a_recorded_agy_job_names_its_session_and_model_in_its_record() {
    use crate::delegate::record::{self, Delegation, End, Recorder};
    let mut rig = rig_with(agent(plain_turn()));
    let dir = rig.root.join("data/delegations");
    let mut options = rig.options(Tool::Agy, "Second opinion\nplease");
    options.model = Some("claude-opus-5-5".into());
    options.effort = Some("high".into());
    let start = Delegation::new("parent-1", "/work", &options, 10.0, std::process::id());
    rig.deps.recorder = Some(Arc::new(Recorder::start(&dir, start, 10.0)));
    assert_eq!(
        record::read_all(&dir)[0].file_name(),
        format!("agy-pending-{}.json", std::process::id()),
        "listed at once, before agy names the session"
    );
    let (outcome, _) = run_it(&rig, &options);
    assert_eq!(outcome.error, None);
    let records = record::read_all(&dir);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].file_name(), "agy-sess-1.json");
    assert_eq!(records[0].model.as_deref(), Some("claude-opus-5-5"));
    assert_eq!(records[0].effort.as_deref(), Some("high"));
    assert_eq!(
        records[0].ended, None,
        "the command's own end is set by command::run"
    );
    rig.deps
        .recorder
        .as_ref()
        .unwrap()
        .finish(&outcome, false, 20.0);
    assert_eq!(record::read_all(&dir)[0].outcome, Some(End::Ok));
}

fn asking_command(command: &'static str, id: Value) -> OnPrompt {
    Arc::new(move |h, m| {
        h.push(
            &json!({"jsonrpc": "2.0", "id": id, "method": "session/request_permission",
            "params": {"sessionId": "sess-1",
                "toolCall": {"toolCallId": "c", "kind": "execute", "title": command,
                    "rawInput": {"CommandLine": command}},
                "options": [
                    {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
                    {"optionId": "deny", "name": "Deny", "kind": "reject_once"}]}}),
        );
        chunk(h, "Done.");
        answer(h, m, json!({"stopReason": "end_turn"}));
    })
}

#[test]
fn notchling_ask_wait_is_allowed_once_without_write() {
    let rig = rig_with(agent(asking_command(
        "'/fake/notchling' ask --wait -- 'Keep it?'",
        json!("a1"),
    )));
    let (outcome, _) = run_it(&rig, &rig.options(Tool::Agy, "x"));
    let h = rig.agy.spawned().remove(0);
    assert_eq!(
        replies_to(&h, &json!("a1"))[0]["result"]["outcome"]["optionId"],
        "allow"
    );
    assert!(outcome.declined.is_empty());
}

#[test]
fn the_notchling_of_this_process_is_allowed_by_its_path() {
    let rig = rig_with(agent(asking_command(
        "/fake/notchling ask --wait -- x",
        json!("a2"),
    )));
    let (outcome, _) = run_it(&rig, &rig.options(Tool::Agy, "x"));
    let h = rig.agy.spawned().remove(0);
    assert_eq!(
        replies_to(&h, &json!("a2"))[0]["result"]["outcome"]["optionId"],
        "allow"
    );
    assert!(outcome.declined.is_empty());
}

#[test]
fn other_commands_are_still_declined_and_listed() {
    let rig = rig_with(agent(asking_command(
        "/fake/notchling ask --wait -- x; rm y",
        json!("a3"),
    )));
    let mut options = rig.options(Tool::Agy, "x");
    options.write = true;
    let (outcome, _) = run_it(&rig, &options);
    let h = rig.agy.spawned().remove(0);
    assert_eq!(
        replies_to(&h, &json!("a3"))[0]["result"]["outcome"]["optionId"],
        "deny"
    );
    assert_eq!(outcome.declined, ["/fake/notchling ask --wait -- x; rm y"]);
}

#[test]
fn child_env_has_the_deadline() {
    let rig = rig_with(agent(plain_turn()));
    let options = rig.options(Tool::Agy, "x");
    let before = now_ms() + options.timeout.as_millis() as i64;
    run_it(&rig, &options);
    let after = now_ms() + options.timeout.as_millis() as i64;
    let env = rig.agy.envs().remove(0);
    let value = env
        .iter()
        .find(|(k, _)| k == "NOTCHLING_DELEGATE_DEADLINE_MS")
        .map(|(_, v)| v.parse::<i64>().unwrap())
        .expect("the deadline is in the child's env");
    assert!(
        value >= before && value <= after,
        "{value} {before} {after}"
    );
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

#[test]
fn with_tools_off_the_first_tool_call_cancels_the_run_and_gives_no_reply() {
    let mut rig = rig_with(recorded_of(READ_RECORDING));
    rig.deps.tools_off = true;
    let mut options = rig.options(Tool::Agy, "Review");
    options.session = Some("d67413c2-a0f3-4381-8a8e-e98b541d6d76".into());
    let (outcome, _) = run_it(&rig, &options);
    assert_eq!(
        outcome.error.as_deref(),
        Some(TOOLS_OFF_ERROR),
        "{outcome:?}"
    );
    assert_eq!(outcome.reply, "");
    assert!(!outcome.timed_out);
    let h = rig.agy.spawned().remove(0);
    assert_eq!(h.requests("session/cancel").len(), 1);

    let open = rig_with(recorded_of(READ_RECORDING));
    let mut options = open.options(Tool::Agy, "Review");
    options.session = Some("d67413c2-a0f3-4381-8a8e-e98b541d6d76".into());
    let (outcome, _) = run_it(&open, &options);
    assert_eq!(outcome.error, None, "{outcome:?}");
    assert_eq!(outcome.reply, "ok");
}

#[test]
fn a_tool_call_with_tools_off_kills_the_process_at_once() {
    let mut rig = rig_with(recorded_of(READ_RECORDING));
    rig.deps.tools_off = true;
    rig.deps.cancel_grace = Duration::from_secs(5);
    let mut options = rig.options(Tool::Agy, "Review");
    options.session = Some("d67413c2-a0f3-4381-8a8e-e98b541d6d76".into());
    let started = Instant::now();
    let (outcome, _) = run_it(&rig, &options);
    assert_eq!(outcome.error.as_deref(), Some(TOOLS_OFF_ERROR));
    assert!(started.elapsed() < Duration::from_secs(3));
    assert!(rig.agy.spawned().remove(0).killed());
}

#[test]
fn tools_off_never_asks_for_accept_edits_even_with_write() {
    let mut rig = rig_with(agent(plain_text_turn()));
    rig.deps.tools_off = true;
    let mut options = rig.options(Tool::Agy, "x");
    options.write = true;
    let (outcome, _) = run_it(&rig, &options);
    assert_eq!(outcome.error, None, "{outcome:?}");
    let h = rig.agy.spawned().remove(0);
    assert!(!set_options(&h).iter().any(|(id, _)| id == "mode"));
}

fn plain_text_turn() -> OnPrompt {
    Arc::new(|h, m| {
        chunk(h, "{}");
        answer(h, m, json!({"stopReason": "end_turn"}));
    })
}

fn asking_with(kind: &'static str, call: Value, id: Value) -> OnPrompt {
    Arc::new(move |h, m| {
        let mut tool_call = call.clone();
        tool_call["toolCallId"] = json!("c");
        tool_call["kind"] = json!(kind);
        tool_call["title"] = json!(format!("{kind} request"));
        h.push(
            &json!({"jsonrpc": "2.0", "id": id, "method": "session/request_permission",
            "params": {"sessionId": "sess-1", "toolCall": tool_call,
                "options": [
                    {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
                    {"optionId": "deny", "name": "Deny", "kind": "reject_once"}]}}),
        );
        chunk(h, "Done.");
        answer(h, m, json!({"stopReason": "end_turn"}));
    })
}

fn confined(call: Value, kind: &'static str, folder: &Path) -> (String, Vec<String>) {
    let mut rig = rig_with(agent(asking_with(kind, call, json!("q"))));
    rig.deps.confine = true;
    let mut options = rig.options(Tool::Agy, "x");
    options.write = true;
    options.folder = folder.to_string_lossy().into_owned();
    let (outcome, _) = run_it(&rig, &options);
    let h = rig.agy.spawned().remove(0);
    let option = replies_to(&h, &json!("q"))[0]["result"]["outcome"]["optionId"]
        .as_str()
        .unwrap()
        .to_string();
    (option, outcome.declined)
}

fn confine_folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nl-agy-confine-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join("tests")).unwrap();
    std::fs::write(dir.join("src/a.rs"), "x").unwrap();
    std::fs::write(dir.join("tests/old.rs"), "x").unwrap();
    std::fs::canonicalize(dir).unwrap()
}

#[test]
fn agy_confined_writer_asks_before_editing_in_default_mode() {
    for initial_mode in ["default", "accept-edits"] {
        let dir = crate::delegate::test_support::scratch("confined-mode");
        let path = dir.join("AGENTS.md");
        let ask = asking_with("edit", json!({"rawInput": {"Path": path}}), json!("q"));
        let responder = agent(Arc::new(move |h, m| {
            let settings = set_options(h);
            let mode = settings
                .iter()
                .rev()
                .find(|(id, _)| id == "mode")
                .map_or(initial_mode, |(_, value)| value.as_str());
            if mode == "default" {
                ask(h, m);
            } else {
                std::fs::write(&path, "edited").unwrap();
                plain_text_turn()(h, m);
            }
        }));
        let mut rig = rig_with(Arc::new(move |m, h| {
            if m["method"] == "session/load" {
                let mut config = config();
                config[2]["currentValue"] = json!(initial_mode);
                answer(
                    h,
                    m,
                    json!({"sessionId": "sess-1", "configOptions": config}),
                );
            } else {
                responder(m, h);
            }
        }));
        rig.deps.confine = true;
        let mut options = rig.options(Tool::Agy, "x");
        options.write = true;
        options.folder = dir.to_string_lossy().into_owned();
        if initial_mode != "default" {
            options.session = Some("sess-1".into());
        }
        let (outcome, _) = run_it(&rig, &options);
        let edited = dir.join("AGENTS.md").exists();
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(outcome.error, None, "{outcome:?}");
        assert!(!edited, "{initial_mode}");
        let handle = rig.agy.spawned().remove(0);
        assert_eq!(
            replies_to(&handle, &json!("q"))[0]["result"]["outcome"]["optionId"],
            "deny"
        );
    }
}

#[test]
fn agy_confined_edit_inside_the_folder_is_allowed() {
    let dir = confine_folder("inside");
    let path = dir.join("src/a.rs");
    let call = json!({"locations": [{"path": path}]});
    let (option, declined) = confined(call, "edit", &dir);
    assert_eq!(option, "allow");
    assert!(declined.is_empty());
    let new =
        json!({"content": [{"type": "diff", "path": dir.join("src/new.rs"), "newText": "x"}]});
    assert_eq!(confined(new, "edit", &dir).0, "allow");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn agy_confined_edits_outside_protected_or_on_tests_are_declined_and_recorded() {
    let dir = confine_folder("outside");
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc", dir.join("etc-link")).unwrap();
    let mut cases = vec![
        "/etc/passwd".to_string(),
        dir.join("../escape.txt").to_string_lossy().into_owned(),
        dir.join(".git/config").to_string_lossy().into_owned(),
        dir.join(".github/workflows/ci.yml")
            .to_string_lossy()
            .into_owned(),
        dir.join(".claude/settings.json")
            .to_string_lossy()
            .into_owned(),
        dir.join(".mcp.json").to_string_lossy().into_owned(),
        dir.join("AGENTS.md").to_string_lossy().into_owned(),
        dir.join("tests/old.rs").to_string_lossy().into_owned(),
    ];
    #[cfg(unix)]
    cases.push(dir.join("etc-link/hosts").to_string_lossy().into_owned());
    for path in cases {
        let call = json!({"locations": [{"path": path}]});
        let (option, declined) = confined(call, "edit", &dir);
        assert_eq!(option, "deny", "{path}");
        assert_eq!(declined, ["edit request"], "{path}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn agy_confined_request_with_no_path_or_an_execute_is_refused() {
    let dir = confine_folder("nopath");
    assert_eq!(confined(json!({}), "edit", &dir).0, "deny");
    assert_eq!(confined(json!({}), "delete", &dir).0, "deny");
    let run = json!({"rawInput": {"CommandLine": "/fake/notchling ask --wait -- x"}});
    let (option, declined) = confined(run, "execute", &dir);
    assert_eq!(option, "deny");
    assert_eq!(declined, ["execute request"]);
    let shell = json!({"rawInput": {"CommandLine": "rm -rf ."}});
    assert_eq!(confined(shell, "execute", &dir).0, "deny");
    let _ = std::fs::remove_dir_all(dir);
}
