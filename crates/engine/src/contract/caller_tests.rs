use std::collections::HashMap;
use std::sync::Arc;

use super::caller::{self, Caller};
use super::subagents::{Roots, SessionRef};
use super::{Registry, Tool};
use crate::delegate::command::{run, Context, RecordTo};
use crate::delegate::record;
use crate::delegate::test_support::rig;
use crate::tools::acp::fake::FakeSpawner as AcpFake;
use crate::tools::codex::children::DayFolders;
use crate::tools::codex::fake::FakeRun;
use crate::transcript::util::now_secs;

const THREAD: &str = "01a1ae55-0254-7822-814c-d6aed2cc872e";
const STARTED: &str = r#"{"type":"thread.started","thread_id":"019e-s1"}"#;
const MESSAGE: &str =
    r#"{"type":"item.completed","item":{"type":"agent_message","text":"Looks fine."}}"#;
const DONE: &str = r#"{"type":"turn.completed","usage":{"input_tokens":10,"output_tokens":5}}"#;

fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: HashMap<String, String> = pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    move |name| map.get(name).cloned()
}

#[test]
fn a_codex_shell_names_its_thread_as_the_caller() {
    assert_eq!(
        caller::from_env(&env(&[("CODEX_THREAD_ID", THREAD)])),
        Some(Caller {
            tool: Tool::Codex,
            session: THREAD.into(),
        })
    );
}

#[test]
fn codex_inside_a_claude_session_is_the_inner_caller() {
    let both = env(&[
        ("CLAUDE_CODE_SESSION_ID", "claude-1"),
        ("CODEX_THREAD_ID", THREAD),
    ]);
    assert_eq!(caller::from_env(&both).map(|c| c.tool), Some(Tool::Codex));
}

#[test]
fn a_claude_session_alone_is_still_the_caller_and_blanks_are_skipped() {
    let claude = env(&[
        ("CLAUDE_CODE_SESSION_ID", " claude-1 "),
        ("CODEX_THREAD_ID", "  "),
    ]);
    assert_eq!(
        caller::from_env(&claude),
        Some(Caller {
            tool: Tool::Claude,
            session: "claude-1".into(),
        })
    );
    assert_eq!(caller::from_env(&env(&[])), None);
}

#[test]
fn every_variable_belongs_to_a_tool() {
    assert_eq!(
        caller::variables(),
        vec![
            "CLAUDE_CODE_SESSION_ID",
            "CODEX_THREAD_ID",
            "NOTCHLING_SESSION"
        ]
    );
    for name in caller::variables() {
        assert!(notchling_platform::caller_env::is_session(name), "{name}");
    }
    assert_eq!(
        caller::variable(Tool::Antigravity),
        Some("NOTCHLING_SESSION")
    );
    for tool in caller::INNERMOST_FIRST {
        assert!(caller::variable(tool).is_some(), "{}", tool.name());
    }
}

#[test]
fn antigravity_shell_names_its_session_and_wins_over_outer_tools() {
    let both = env(&[
        ("CLAUDE_CODE_SESSION_ID", "claude-1"),
        ("CODEX_THREAD_ID", THREAD),
        ("NOTCHLING_SESSION", " agy-1 "),
    ]);
    assert_eq!(
        caller::from_env(&both),
        Some(Caller {
            tool: Tool::Antigravity,
            session: "agy-1".into(),
        })
    );
    assert_eq!(
        caller::parent_session(&both, &|| Some("from-tree".into())).as_deref(),
        Some("agy-1")
    );
}

#[test]
fn antigravity_blank_variable_falls_through_to_process_tree_or_none() {
    let blank = env(&[("NOTCHLING_SESSION", "   ")]);
    assert_eq!(caller::from_env(&blank), None);
    assert_eq!(
        caller::parent_session(&blank, &|| Some("from-tree".into())).as_deref(),
        Some("from-tree")
    );
    assert_eq!(caller::parent_session(&blank, &|| None), None);
}

#[test]
fn the_process_tree_answers_only_when_no_variable_does() {
    let walked = || Some("from-tree".to_owned());
    assert_eq!(
        caller::parent_session(&env(&[("CODEX_THREAD_ID", THREAD)]), &walked).as_deref(),
        Some(THREAD)
    );
    assert_eq!(
        caller::parent_session(&env(&[]), &walked).as_deref(),
        Some("from-tree")
    );
    assert_eq!(caller::parent_session(&env(&[]), &|| None), None);
}

#[test]
fn a_job_handed_over_from_a_codex_session_is_listed_under_it() {
    let rig = rig(AcpFake::new());
    rig.codex.push(FakeRun::ok(&[STARTED, MESSAGE, DONE]));
    let parent = caller::parent_session(&env(&[("CODEX_THREAD_ID", THREAD)]), &|| None)
        .expect("a parent from the Codex shell");
    let dir = rig.root.join("data/delegations");
    let ctx = Context {
        cwd: &rig.folder,
        home: Some(&rig.root),
        depth: None,
        record: Some(RecordTo {
            dir: &dir,
            parent_session: &parent,
            parent_cwd: "/work/app",
            pid: std::process::id(),
        }),
    };
    let args: Vec<String> = ["codex", "--", "Review the diff"]
        .map(String::from)
        .to_vec();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(run(&args, &ctx, rig.deps.clone(), &mut out, &mut err), 0);
    let records = record::read_all(&dir);
    assert_eq!(records.len(), 1, "{records:?}");
    assert_eq!(records[0].parent_session, THREAD);
    let id = format!("codex:{THREAD}");
    let top = SessionRef {
        id: id.clone(),
        tool: Tool::Codex,
        transcript: None,
        name: String::new(),
        finished: Arc::default(),
        session: id.clone(),
    };
    let roots = Roots {
        codex_sessions: rig.root.join("codex-sessions"),
        delegations: dir.clone(),
        ..Roots::default()
    };
    let rows = Registry::with_sources(Arc::new(DayFolders)).subagents(&top, &roots, now_secs());
    let job = rows
        .iter()
        .find(|r| r.id.starts_with("job:"))
        .expect("the job under the Codex session");
    assert_eq!((job.parent.as_str(), job.depth), (id.as_str(), 1));
    assert_eq!(job.session, id);
}
