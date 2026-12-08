use super::*;
use std::io::Write;

fn wish<'a>(tool: Option<Tool>, account: Option<&'a str>, model: Option<&'a str>) -> Wish<'a> {
    Wish {
        tool,
        account,
        model,
    }
}

#[test]
fn nothing_chosen_is_refused() {
    assert_eq!(
        mode(Tool::Claude, &Wish::default()),
        Err(Refusal::NothingChosen)
    );
}

#[test]
fn claude_on_another_account_or_model_resumes() {
    assert_eq!(
        mode(Tool::Claude, &wish(None, Some("work"), None)),
        Ok(Mode::Resume)
    );
    assert_eq!(
        mode(Tool::Claude, &wish(Some(Tool::Claude), None, Some("opus"))),
        Ok(Mode::Resume)
    );
}

#[test]
fn another_tool_starts_a_handoff_only_into_claude() {
    assert_eq!(
        mode(Tool::Codex, &wish(Some(Tool::Claude), None, None)),
        Ok(Mode::Handoff(Tool::Claude))
    );
    assert_eq!(
        mode(Tool::Claude, &wish(Some(Tool::Codex), None, None)),
        Err(Refusal::NotBuilt)
    );
    assert_eq!(
        mode(Tool::Antigravity, &wish(Some(Tool::Claude), None, None)),
        Err(Refusal::NoHandoff)
    );
}

#[test]
fn the_same_codex_or_antigravity_conversation_is_not_built() {
    assert_eq!(
        mode(Tool::Codex, &wish(None, Some("a"), None)),
        Err(Refusal::NotBuilt)
    );
    assert_eq!(
        mode(Tool::Antigravity, &wish(None, None, Some("m"))),
        Err(Refusal::NotBuilt)
    );
}

fn claude_row(role: &str, text: &str) -> String {
    format!(
        r#"{{"type":"{role}","message":{{"role":"{role}","content":"{text}"}},"cwd":"/work"}}"#
    )
}

fn write(rows: &[String]) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nl-continue-on-{}-{}",
        std::process::id(),
        rows.len()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.jsonl");
    let mut file = std::fs::File::create(&path).unwrap();
    for row in rows {
        writeln!(file, "{row}").unwrap();
    }
    path
}

#[test]
fn the_gist_is_the_first_prompt_and_the_last_reply() {
    let path = write(&[
        claude_row("user", "build the thing"),
        claude_row("assistant", "started"),
        claude_row("user", "and the tests"),
        claude_row("assistant", "done with half"),
    ]);
    let gist = gist(Tool::Claude, &path);
    assert_eq!(gist.first_prompt.as_deref(), Some("build the thing"));
    assert_eq!(gist.last_reply.as_deref(), Some("done with half"));
}

#[test]
fn a_missing_transcript_has_no_gist() {
    assert_eq!(
        gist(Tool::Claude, Path::new("/nonexistent/none.jsonl")),
        Gist::default()
    );
}

#[test]
fn the_handoff_keeps_the_prompt_and_asks_to_check_the_folder() {
    let text = handoff(&Gist {
        first_prompt: Some("build the thing".into()),
        last_reply: Some("done with half".into()),
    });
    assert!(text.starts_with("build the thing\n\n"));
    assert!(text.contains("git status"));
    assert!(text.contains("git diff"));
    assert!(text.ends_with("done with half"));
}

#[test]
fn the_handoff_without_a_reply_has_no_said_part() {
    let text = handoff(&Gist {
        first_prompt: Some("go".into()),
        last_reply: None,
    });
    assert!(!text.contains("said last"));
}

#[test]
fn a_long_reply_keeps_its_end() {
    let long = format!("{}END", "x".repeat(5000));
    let text = handoff(&Gist {
        first_prompt: None,
        last_reply: Some(long),
    });
    assert!(text.ends_with("END"));
    assert!(text.len() < 2200);
}
