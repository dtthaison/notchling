use super::tests::{setup, SESSION};
use super::*;

fn reason(error: &ApiError) -> String {
    error.data.as_ref().map_or_else(String::new, |data| {
        data["reason"].as_str().unwrap_or_default().to_string()
    })
}

#[test]
fn a_command_is_never_a_prompt_for_a_new_or_a_resumed_session() {
    let s = setup("command-text", true);
    let prompts = s.dir.0.join("home/codex/prompts");
    std::fs::create_dir_all(&prompts).expect("prompts");
    std::fs::write(prompts.join("triage.md"), "Triage the issue.\n").expect("prompt");
    for (text, why) in [
        ("/review", "needs_terminal"),
        ("/new", "app_action"),
        ("/triage", "needs_terminal"),
        ("/prompts:triage 12", "needs_terminal"),
    ] {
        for args in [
            json!({"id": format!("codex:{SESSION}"), "text": text}),
            json!({"draft_folder": s.work(), "text": text}),
        ] {
            let refused = s.call(ops::CODEX_SEND, args).expect_err(text);
            assert_eq!(reason(&refused), why, "{text}: {}", refused.message);
        }
    }
    assert!(s.spawner.specs().is_empty());
}
