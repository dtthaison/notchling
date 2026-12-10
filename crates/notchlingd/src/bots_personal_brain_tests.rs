use std::path::Path;
use std::sync::{Arc, Mutex};

use notchling_engine::bots::personal::brain::Choice;
use notchling_engine::bots::personal::turns::{BrainEvent, Spawner, TurnRequest};
use serde_json::json;

use crate::bots_personal_brain::{
    args_of, choices_of, events_of, DelegateBrain, Run, ACTIVE_ACCOUNT,
};
use crate::bots_personal_wire::{pool_args, pool_from, tool_of};

fn pick(tool: &str, account: &str) -> Choice {
    Choice {
        tool: tool.into(),
        account: account.into(),
        model: "m1".into(),
        effort: "high".into(),
        window: Some(1000),
    }
}

fn req<'a>(home: &'a Path, resume: Option<&'a str>, p: Option<&'a Choice>) -> TurnRequest<'a> {
    TurnRequest {
        bot: "assistant",
        home,
        prompt: "hello",
        resume,
        config_hash: "h",
        pick: p,
    }
}

#[test]
fn a_turn_runs_through_notchling_delegate_with_the_picked_account_and_session() {
    let home = Path::new("bots").join("assistant");
    let p = pick("claude", "work");
    let args = args_of(&req(&home, Some("s1"), Some(&p)), &p);
    let at = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    assert_eq!(&args[..2], &["delegate".to_string(), "claude".to_string()]);
    assert_eq!(at("--account").as_deref(), Some("work"));
    assert_eq!(at("--session").as_deref(), Some("s1"));
    assert_eq!(at("--model").as_deref(), Some("m1"));
    assert_eq!(
        at("--folder").map(std::path::PathBuf::from),
        Some(home.clone())
    );
    assert!(args.contains(&"--json".to_string()));
    assert_eq!(args.last().map(String::as_str), Some("hello"));
    let agy = pick("agy", ACTIVE_ACCOUNT);
    let args = args_of(&req(&home, None, Some(&agy)), &agy);
    assert!(!args.contains(&"--account".to_string()));
    assert!(!args.contains(&"--session".to_string()));
}

#[test]
fn the_delegate_result_becomes_turn_events() {
    let done = json!({"ok": true, "session": "s2", "reply": "Hi.", "tokens": 42}).to_string();
    assert_eq!(
        events_of(&done, false, 0),
        vec![
            BrainEvent::Accepted {
                session: Some("s2".into())
            },
            BrainEvent::Usage { context_tokens: 42 },
            BrainEvent::Text("Hi.".into()),
            BrainEvent::Done,
        ]
    );
    let limit =
        json!({"ok": false, "error": "Claude: usage limit reached, resets in 2h"}).to_string();
    let events = events_of(&limit, false, 1_000);
    assert!(matches!(events.last(), Some(BrainEvent::Limit { .. })));
    let lost =
        json!({"ok": false, "error": "No conversation found with session ID: s1"}).to_string();
    assert_eq!(events_of(&lost, true, 0), vec![BrainEvent::Lost]);
    assert!(matches!(
        events_of(&lost, false, 0).last(),
        Some(BrainEvent::Failed { .. })
    ));
    assert!(matches!(
        events_of("not json", false, 0).as_slice(),
        [BrainEvent::Failed { .. }]
    ));
}

#[test]
fn the_runner_needs_a_pick_and_passes_its_args_to_the_process() {
    let seen: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let keep = seen.clone();
    let run: Run = Arc::new(move |args: &[String]| {
        keep.lock().expect("seen").push(args.to_vec());
        Ok(json!({"ok": true, "reply": "Yes."}).to_string())
    });
    let brain = DelegateBrain::new(run);
    let home = Path::new("h");
    assert!(brain.start(&req(home, None, None)).is_err());
    let p = pick("codex", ACTIVE_ACCOUNT);
    let mut events = brain.start(&req(home, None, Some(&p))).expect("start");
    let mut all = Vec::new();
    while let Some(e) = events.next() {
        all.push(e);
    }
    assert_eq!(all.last(), Some(&BrainEvent::Done));
    assert_eq!(seen.lock().expect("seen")[0][1], "codex");
}

#[test]
fn the_pool_comes_from_delegate_models_and_spreads_claude_over_its_accounts() {
    let seen: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let keep = seen.clone();
    let run: Run = Arc::new(move |args: &[String]| {
        keep.lock().expect("seen").push(args.to_vec());
        Ok(json!({"role": "judge", "picks": [
            {"tool": "claude", "model": "opus", "effort": "high", "account": "b"},
            {"tool": "agy", "model": "gemini", "effort": "high"},
        ]})
        .to_string())
    });
    let window = |tool: &str, _model: &str| (tool == "claude").then_some(200_000);
    let pool = pool_from(&run, "judge", &["a".into(), "b".into()], &window);
    let keys: Vec<String> = pool.iter().map(Choice::key).collect();
    assert_eq!(keys, vec!["claude:b", "claude:a", "agy:active"]);
    assert_eq!(pool[0].window, Some(200_000));
    assert_eq!(pool[2].window, None);
    assert_eq!(seen.lock().expect("seen")[0], pool_args("judge"));
    assert!(choices_of(&json!({}), &[], &window).is_empty());
    assert_eq!(tool_of("agy").map(|t| t.raw()), Some("agy"));
    let failing: Run = Arc::new(|_: &[String]| Err("gone".into()));
    assert!(pool_from(&failing, "judge", &[], &window).is_empty());
}
