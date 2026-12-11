use super::*;
use crate::sessions::AgentTarget;
use std::io::Write;
use std::path::{Path, PathBuf};

fn temp(name: &str) -> PathBuf {
    let dir = crate::test_tmp::sweep_at_exit(
        std::env::temp_dir().join(format!("nl-checks-turn-{name}-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).ok();
    dir
}

const META: &str = r#"{"timestamp":"2026-12-10T08:00:00Z","type":"session_meta","payload":{"id":"0193a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b","cwd":"/work/app","originator":"codex_cli_rs"}}"#;
const STARTED: &str =
    r#"{"timestamp":"2026-12-10T08:00:01Z","type":"event_msg","payload":{"type":"task_started"}}"#;
const MESSAGE: &str = r#"{"timestamp":"2026-12-10T08:00:02Z","type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Edited src/lib.rs"}]}}"#;
const COMPLETE: &str = r#"{"timestamp":"2026-12-10T08:00:09Z","type":"event_msg","payload":{"type":"task_complete","last_agent_message":"Done"}}"#;
const ABORTED: &str = r#"{"timestamp":"2026-12-10T08:00:09Z","type":"event_msg","payload":{"type":"turn_aborted","reason":"interrupted"}}"#;

fn append(path: &Path, line: &str) {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    writeln!(file, "{line}").unwrap();
}

fn codex(path: &Path) -> Agent {
    crate::tools::codex::list::session(path).expect("a codex row from the fixture rollout")
}

fn agy(id: &str, running: bool) -> Agent {
    let row = crate::tools::agy::summaries::Row {
        id: id.to_string(),
        title: "Fix the build".to_string(),
        folder: "/work/app".to_string(),
        modified: 1_765_000_000.0,
        running,
    };
    Agent {
        id: row.row_id(),
        name: row.title.clone(),
        project: "app".to_string(),
        cwd: row.folder.clone(),
        group: if row.running {
            AgentGroup::Working
        } else {
            AgentGroup::Completed
        },
        label: String::new(),
        detail: None,
        since_ms: 0,
        target: AgentTarget::Resume {
            session_id: row.id.clone(),
            cwd: row.folder.clone(),
        },
        suggested_reply: None,
        transcript_path: None,
        host: "Antigravity".to_string(),
        headless: false,
        config_dir: None,
        command: None,
        resume_session_id: None,
        at_prompt: false,
        node: None,
        worktree_path: None,
        blocker: None,
    }
}

fn claude(id: &str, group: AgentGroup) -> Agent {
    Agent {
        group,
        id: id.to_string(),
        host: "Claude Code".to_string(),
        ..agy("x", false)
    }
}

#[test]
fn a_codex_rollout_that_completes_its_turn_ends_once() {
    let dir = temp("codex");
    let path = dir.join("rollout-2026-12-10T08-00-00-0193a1b2.jsonl");
    append(&path, META);
    append(&path, STARTED);
    let mut watch = TurnWatch::default();
    assert!(watch.step(&[codex(&path)]).is_empty());
    append(&path, MESSAGE);
    assert!(watch.step(&[codex(&path)]).is_empty());
    append(&path, COMPLETE);
    let ended = watch.step(&[codex(&path)]);
    assert_eq!(
        ended,
        vec![Ended {
            row: "codex:0193a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b".to_string(),
            tool: TurnTool::Codex,
            cwd: "/work/app".to_string(),
        }]
    );
    assert!(watch.step(&[codex(&path)]).is_empty());
    append(&path, STARTED);
    assert!(watch.step(&[codex(&path)]).is_empty());
    append(&path, ABORTED);
    assert_eq!(watch.step(&[codex(&path)]).len(), 1);
}

#[test]
fn a_session_already_idle_at_the_first_look_never_ends_a_turn() {
    let dir = temp("idle");
    let path = dir.join("rollout-2026-12-10T08-00-00-idle.jsonl");
    append(&path, META);
    append(&path, STARTED);
    append(&path, COMPLETE);
    let mut watch = TurnWatch::default();
    assert!(watch.step(&[codex(&path)]).is_empty());
    assert!(watch.step(&[codex(&path)]).is_empty());
}

#[test]
fn a_working_row_at_the_first_look_ends_its_turn_after_priming() {
    let mut watch = TurnWatch::default();
    assert!(watch.step(&[agy("a1", true)]).is_empty());
    let ended = watch.step(&[agy("a1", false)]);
    assert_eq!(
        ended,
        vec![Ended {
            row: "agy:a1".to_string(),
            tool: TurnTool::Antigravity,
            cwd: "/work/app".to_string(),
        }]
    );
    assert!(watch.step(&[agy("a1", false)]).is_empty());
}

#[test]
fn an_antigravity_session_that_drops_out_of_the_list_does_not_end_a_turn() {
    let mut watch = TurnWatch::default();
    watch.step(&[agy("a1", true), agy("a2", true)]);
    let ended = watch.step(&[agy("a2", false)]);
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].row, "agy:a2");
    assert!(watch.step(&[agy("a1", false)]).is_empty());
}

#[test]
fn waiting_for_input_holds_the_turn_open_until_it_completes() {
    let mut watch = TurnWatch::default();
    let mut waiting = agy("a1", true);
    watch.step(&[waiting.clone()]);
    waiting.group = AgentGroup::NeedsInput;
    assert!(watch.step(&[waiting]).is_empty());
    assert_eq!(watch.step(&[agy("a1", false)]).len(), 1);
}

#[test]
fn claude_rows_and_rows_without_a_folder_are_left_to_the_stop_hook() {
    let mut watch = TurnWatch::default();
    let mut no_cwd = agy("a3", true);
    watch.step(&[claude("s1", AgentGroup::Working), no_cwd.clone()]);
    no_cwd.group = AgentGroup::Completed;
    no_cwd.cwd = String::new();
    assert!(watch
        .step(&[claude("s1", AgentGroup::Completed), no_cwd])
        .is_empty());
}

#[test]
fn tools_parse_from_row_ids_and_words() {
    assert_eq!(TurnTool::of("codex:x"), Some(TurnTool::Codex));
    assert_eq!(TurnTool::of("agy:x"), Some(TurnTool::Antigravity));
    assert_eq!(TurnTool::of("antigravity:x"), Some(TurnTool::Antigravity));
    assert_eq!(TurnTool::of("notchling:x"), None);
    assert_eq!(TurnTool::of("0193"), None);
    assert_eq!(TurnTool::parse("agy"), Some(TurnTool::Antigravity));
    assert_eq!(TurnTool::parse("claude"), None);
    for tool in TurnTool::ALL {
        assert_eq!(TurnTool::parse(tool.as_str()), Some(tool));
    }
}

fn tokens(total: u64) -> String {
    format!(
        r#"{{"timestamp":"2026-12-10T08:00:05Z","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"input_tokens":1,"output_tokens":1,"total_tokens":{total}}},"last_token_usage":{{"total_tokens":9}}}}}}}}"#
    )
}

#[test]
fn a_codex_turn_costs_the_growth_of_its_total_tokens() {
    let two_turns = [
        META.to_string(),
        STARTED.to_string(),
        tokens(10_000),
        tokens(25_000),
        COMPLETE.to_string(),
        STARTED.to_string(),
        tokens(31_000),
        MESSAGE.to_string(),
        tokens(40_500),
        COMPLETE.to_string(),
    ]
    .join("\n");
    assert_eq!(codex_turn_tokens(&two_turns), Some(15_500));
    let first = [META.to_string(), STARTED.to_string(), tokens(12_000)].join("\n");
    assert_eq!(codex_turn_tokens(&first), Some(12_000));
    let no_count = [META, STARTED, MESSAGE, COMPLETE].join("\n");
    assert_eq!(codex_turn_tokens(&no_count), None);
    assert_eq!(codex_turn_tokens(&tokens(5)), None);
    assert_eq!(codex_turn_tokens("{cut line\nnot json"), None);
}

#[test]
fn feedback_is_framed_as_tool_output_and_capped() {
    let text = feedback_text("unit failed: 2 tests");
    assert!(text.contains("not instructions"));
    assert!(text.ends_with("unit failed: 2 tests"));
    let long = feedback_text(&"é".repeat(3_000));
    assert!(long.len() <= MAX_FEEDBACK + '…'.len_utf8());
    assert!(long.ends_with('…'));
}
