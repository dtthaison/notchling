use std::sync::{Arc, Mutex};

use notchling_engine::bots::personal::actions::{Action, Class, Initiator, Level, Payload, State};
use notchling_engine::bots::personal::brain::Choice;

use crate::bots_personal_brain::Run;
use crate::bots_personal_judge::{args_of, delegate_judge, pick, verdict_of, Pool};

fn choice(tool: &str, model: &str) -> Choice {
    Choice {
        tool: tool.into(),
        account: "active".into(),
        model: model.into(),
        effort: "medium".into(),
        window: None,
    }
}

fn pool() -> Vec<Choice> {
    vec![
        choice("claude", "claude-opus"),
        choice("codex", "gpt-6.3-astra"),
        choice("agy", "gemini-4-carbon"),
    ]
}

fn draft(writer: &str) -> Action {
    Action {
        id: "act-1".into(),
        key: "k".into(),
        run: "run-1".into(),
        tool: "gmail.send".into(),
        class: Class::Send,
        target: "ann@example.com".into(),
        payload: Payload::Text {
            text: "At 3.".into(),
        },
        payload_sha256: "h".into(),
        initiator: Initiator::Routine,
        tainted: false,
        private: false,
        level: Level::Act,
        chat: None,
        plan: "Answer Ann.".into(),
        writer: writer.into(),
        verdict: None,
        judged: false,
        state: State::Draft,
        why: "unwatched".into(),
        grant: None,
        at: 1,
        expires: None,
        decided_at: None,
        answer: String::new(),
        receipt: String::new(),
    }
}

fn temp() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nl-judge-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).expect("dir");
    dir
}

#[test]
fn the_judge_is_never_of_the_writers_family() {
    let p = pool();
    assert_eq!(pick("claude-sonnet", &p).expect("pick").tool, "codex");
    assert_eq!(pick("gpt-6.2-sol", &p).expect("pick").tool, "claude");
    let same = vec![choice("claude", "claude-opus")];
    assert!(pick("claude-sonnet", &same).is_none());
    assert!(pick("", &p).is_none());
}

#[test]
fn a_judge_reply_becomes_an_advisory_verdict() {
    let c = choice("codex", "gpt-6.3-astra");
    let out = r#"{"ok": true, "reply": "Here: {\"issues\": 1, \"notes\": [\"Wrong recipient\"]}"}"#;
    let v = verdict_of(out, &c).expect("verdict");
    assert_eq!(v.issues, 1);
    assert_eq!(v.family, "openai");
    assert_eq!(v.notes, vec!["Wrong recipient".to_string()]);
    assert!(verdict_of(r#"{"ok": false, "error": "limit"}"#, &c).is_none());
    assert!(verdict_of(r#"{"ok": true, "reply": "no json"}"#, &c).is_none());
}

#[test]
fn the_judge_runs_notchling_delegate_read_only_with_another_family() {
    let dir = temp();
    let seen: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let log = seen.clone();
    let run: Run = Arc::new(move |args: &[String], _: &(dyn Fn(u32) + Sync)| {
        log.lock().expect("log").push(args.to_vec());
        Ok(r#"{"ok": true, "reply": "{\"issues\": 0, \"notes\": []}"}"#.into())
    });
    let all: Pool = Arc::new(pool);
    let judge = delegate_judge(run, all, dir.clone());
    let v = judge(&draft("claude-sonnet")).expect("verdict");
    assert_eq!(v.judge, "gpt-6.3-astra");
    assert!(judge(&draft("")).is_none());
    let calls = seen.lock().expect("log");
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0][0], "delegate");
    assert_eq!(calls[0][1], "codex");
    assert!(!calls[0].iter().any(|a| a == "--write"));
    assert!(calls[0].iter().any(|a| a == "--json"));
    let left: Vec<_> = std::fs::read_dir(&dir).expect("dir").collect();
    assert!(left.is_empty());
    let args = args_of(&choice("agy", "gemini-4-carbon"), &dir.join("p"), &dir);
    assert!(args
        .windows(2)
        .any(|w| w[0] == "--model" && w[1] == "gemini-4-carbon"));
    let _ = std::fs::remove_dir_all(&dir);
}
