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
fn plain_single_tool_variables_match_main() {
    let cases = [
        ("CLAUDE_CODE_SESSION_ID", Tool::Claude, "claude-1"),
        ("CODEX_THREAD_ID", Tool::Codex, THREAD),
        ("NOTCHLING_SESSION", Tool::Antigravity, "agy-1"),
        ("NOTCHLING_AGENT_SESSION", Tool::Notchling, "agent-1"),
    ];
    for (var, tool, id) in cases {
        let padded = format!(" {id} ");
        let alone = env(&[(var, &padded)]);
        assert_eq!(
            caller::from_env(&alone),
            Some(Caller {
                tool,
                session: id.into(),
            }),
            "{var}"
        );
    }
    assert_eq!(caller::from_env(&env(&[])), None);
}

#[test]
fn several_variables_without_a_process_tree_give_no_caller() {
    let pairs = [
        (
            "CLAUDE_CODE_SESSION_ID",
            "claude-1",
            "CODEX_THREAD_ID",
            THREAD,
        ),
        (
            "CLAUDE_CODE_SESSION_ID",
            "claude-1",
            "NOTCHLING_SESSION",
            "agy-1",
        ),
        ("CODEX_THREAD_ID", THREAD, "NOTCHLING_SESSION", "agy-1"),
        (
            "NOTCHLING_SESSION",
            "agy-1",
            "NOTCHLING_AGENT_SESSION",
            "agent-1",
        ),
    ];
    for (k1, v1, k2, v2) in pairs {
        let both = env(&[(k1, v1), (k2, v2)]);
        assert_eq!(caller::from_env(&both), None, "{k1} + {k2}");
    }
    let all_three = env(&[
        ("CLAUDE_CODE_SESSION_ID", "claude-1"),
        ("CODEX_THREAD_ID", THREAD),
        ("NOTCHLING_SESSION", "agy-1"),
    ]);
    assert_eq!(caller::from_env(&all_three), None);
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
            "NOTCHLING_SESSION",
            "NOTCHLING_AGENT_SESSION",
        ]
    );
    for name in caller::variables() {
        assert!(notchling_platform::caller_env::is_session(name), "{name}");
    }
    assert_eq!(
        caller::variable(Tool::Antigravity),
        Some("NOTCHLING_SESSION")
    );
    assert_eq!(
        caller::variable(Tool::Notchling),
        Some("NOTCHLING_AGENT_SESSION")
    );
    for tool in Tool::PROVIDERS {
        assert!(caller::variable(tool).is_some(), "{}", tool.name());
    }
}

#[test]
fn the_process_tree_answers_before_the_environment() {
    struct Stub {
        tool: Tool,
        pid: u32,
        fallback: Option<&'static str>,
    }
    impl caller::ToolSource for Stub {
        fn tool(&self) -> Tool {
            self.tool
        }
        fn matches_process(&self, pid: u32) -> bool {
            pid == self.pid
        }
        fn fallback_session(&self, _pid: u32) -> Option<String> {
            self.fallback.map(str::to_owned)
        }
    }
    let agy = Stub {
        tool: Tool::Antigravity,
        pid: 200,
        fallback: Some("agy-open"),
    };
    let sources: [&dyn caller::ToolSource; 1] = [&agy];
    let parent = |p: u32| (p == 300).then_some(200);
    assert_eq!(
        caller::resolve(
            &sources,
            &env(&[("CLAUDE_CODE_SESSION_ID", "outer")]),
            &parent,
            300,
            16,
            &|| Some("orphan".into()),
        ),
        Some(Caller {
            tool: Tool::Antigravity,
            session: "agy-open".into(),
        })
    );
    assert_eq!(
        caller::resolve(
            &sources,
            &env(&[("NOTCHLING_SESSION", "  ")]),
            &parent,
            300,
            16,
            &|| None,
        ),
        Some(Caller {
            tool: Tool::Antigravity,
            session: "agy-open".into(),
        })
    );
    assert_eq!(
        caller::resolve(&sources, &env(&[]), &|_| None, 300, 16, &|| Some(
            "orphan".into()
        )),
        Some(Caller {
            tool: Tool::Claude,
            session: "orphan".into(),
        })
    );
}

#[test]
fn a_job_handed_over_from_a_codex_session_is_listed_under_it() {
    let rig = rig(AcpFake::new());
    rig.codex.push(FakeRun::ok(&[STARTED, MESSAGE, DONE]));
    let parent = caller::from_env(&env(&[("CODEX_THREAD_ID", THREAD)]))
        .map(|c| c.session)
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
