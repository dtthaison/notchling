use super::*;
use crate::delegate::test_support::{rig, Rig};
use crate::tools::acp::fake::FakeSpawner as AcpFake;
use std::sync::Arc;

const CODEX: &str = r#"{"models":[{"slug":"gpt-6-astra","priority":1,"visibility":"list","supported_reasoning_levels":[{"effort":"xhigh"}]}]}"#;

const AGY: &str = "gemini-4-hydrogen-high\tH\ngemini-4-argon-high\tA\n";

const ROLES: &str = r#"{"codex":{"picks":[{"model":"gpt-6-astra","effort":"xhigh","roles":["code"]}]},"antigravity":{"picks":[{"model":"gemini-4-hydrogen","effort":"high","roles":["code"]}]}}"#;

fn stocked() -> Rig {
    let mut rig = rig(AcpFake::new());
    std::fs::create_dir_all(&rig.deps.codex_home).unwrap();
    std::fs::write(rig.deps.codex_home.join("models_cache.json"), CODEX).unwrap();
    rig.deps.capture = Arc::new(|_, _| Some(AGY.to_string()));
    let file = rig.root.join("roles.json");
    std::fs::write(&file, ROLES).unwrap();
    rig.deps.catalog_file = Some(file);
    rig
}

fn writing(rig: &Rig, tool: Tool) -> Options {
    let mut options = rig.options(tool, "build this");
    options.write = true;
    options.session = Some("old".into());
    options
}

#[test]
fn a_stalled_job_with_no_other_account_moves_to_another_tool_the_role_allows() {
    let rig = stocked();
    let deadline = Instant::now() + Duration::from_secs(60);
    let (next, prepared) =
        other_tool(&writing(&rig, Tool::Agy), &rig.deps, deadline, true).expect("a move");
    assert_eq!(next.tool, Tool::Codex);
    assert_eq!(next.model.as_deref(), Some("gpt-6-astra"));
    assert_eq!(next.session, None);
    assert_eq!(next.prompt, "build this");
    assert!(!prepared.choice.no_room);
}

#[test]
fn a_job_that_could_not_be_ended_cleanly_or_is_stopped_does_not_move() {
    let rig = stocked();
    let deadline = Instant::now() + Duration::from_secs(60);
    let stalled_on = writing(&rig, Tool::Agy);
    assert!(other_tool(&stalled_on, &rig.deps, deadline, false).is_none());
    rig.deps.stop.store(true, Ordering::SeqCst);
    assert!(other_tool(&stalled_on, &rig.deps, deadline, true).is_none());
}

#[test]
fn a_role_with_only_the_stalled_tool_has_nowhere_to_move() {
    let mut rig = stocked();
    let file = rig.root.join("only-agy.json");
    std::fs::write(
        &file,
        r#"{"antigravity":{"picks":[{"model":"gemini-4-hydrogen","effort":"high","roles":["code"]}]}}"#,
    )
    .unwrap();
    rig.deps.catalog_file = Some(file);
    let deadline = Instant::now() + Duration::from_secs(60);
    assert!(other_tool(&writing(&rig, Tool::Agy), &rig.deps, deadline, true).is_none());
}

#[test]
fn a_job_that_is_neither_a_write_nor_a_review_restarts_on_another_account_only() {
    let rig = stocked();
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut options = writing(&rig, Tool::Agy);
    options.write = false;
    options.out = Some(rig.root.join("out").display().to_string());
    assert!(other_tool(&options, &rig.deps, deadline, true).is_none());
}
