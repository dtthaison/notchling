use super::*;
use crate::checks::gate::{fingerprint, summary, PassReason};
use crate::checks::runner::{StepResult, Verdict};
use crate::checks::turn_end::TurnTool;
use crate::checks::turn_gate::*;

fn step(id: &str, verdict: Verdict, output: &str) -> StepResult {
    StepResult {
        id: id.to_string(),
        layer: None,
        verdict,
        exit: None,
        ms: 1,
        output: output.to_string(),
        output_cut: false,
    }
}

fn failing() -> RunResult {
    RunResult {
        set: "fast".to_string(),
        verdict: Verdict::Fail,
        ms: 5,
        sandboxed: true,
        network: false,
        steps: vec![
            step("fmt", Verdict::Pass, ""),
            step(
                "test",
                Verdict::Fail,
                "running\ntest result: FAILED. 2 failed\n",
            ),
        ],
    }
}

fn end(provider: GateTool, session: &str, retry: bool) -> TurnEnd {
    TurnEnd {
        provider,
        session: session.to_string(),
        project: "/p".to_string(),
        changed_files: vec!["src/lib.rs".to_string()],
        retry,
    }
}

#[test]
fn an_agent_turn_end_fails_with_the_chain_and_fingerprint_of_a_claude_stop() {
    let result = failing();
    let mut claude_book = GateBook::default();
    assert_eq!(claude_book.begin("s", false, 3), None);
    let claude = claude_book.record("s", &result, 3);
    let mut agent_book = GateBook::default();
    let (agent, verdict) = judge(
        &mut agent_book,
        &end(GateTool::Notchling, "s", false),
        &result,
        3,
    );
    assert_eq!(agent, claude);
    assert_eq!(agent_book.chain("s"), claude_book.chain("s"));
    let Outcome::Block {
        fingerprint: print,
        attempt,
        ..
    } = &agent
    else {
        panic!("a failing set blocks: {agent:?}");
    };
    assert_eq!(print, &fingerprint(&result));
    assert_eq!(*attempt, 1);
    assert_eq!(
        verdict,
        TurnVerdict::Fail {
            feedback: summary(&result),
            attempt: 1,
            max: 3
        }
    );
    assert_eq!(verdict.again(), Some(summary(&result).as_str()));
}

#[test]
fn retries_run_out_into_a_pass() {
    let result = failing();
    let mut book = GateBook::default();
    let agent = |retry| end(GateTool::Notchling, "s", retry);
    let (_, first) = judge(&mut book, &agent(false), &result, 2);
    assert!(first.again().is_some());
    let (outcome, second) = judge(&mut book, &agent(true), &result, 2);
    assert!(matches!(outcome, Outcome::GaveUp { attempts: 2, .. }));
    assert_eq!(second, TurnVerdict::Pass);
    let (outcome, third) = judge(&mut book, &agent(true), &result, 2);
    assert_eq!(outcome, Outcome::Pass(PassReason::RetriesSpent));
    assert_eq!(third, TurnVerdict::Pass);
}

#[test]
fn each_tool_declares_its_mode() {
    assert_eq!(
        GateTool::of("fee7356b-b891-4f6f-b4e7-35f7093b251c"),
        Some(GateTool::Claude)
    );
    assert_eq!(GateTool::of("abc-123"), None);
    assert_eq!(GateTool::of("zz:abc"), None);
    assert_eq!(GateTool::of("notchling:abc"), Some(GateTool::Notchling));
    assert_eq!(GateTool::of("codex:abc"), Some(GateTool::Codex));
    assert_eq!(GateTool::of("agy:abc"), Some(GateTool::Antigravity));
    assert_eq!(GateTool::Notchling.row_prefix(), "notchling:");
    let shown = modes(None);
    assert_eq!(shown["claude"], "blocking");
    assert_eq!(shown["notchling"], "blocking");
    assert_eq!(shown["codex"], "after_turn");
    assert_eq!(shown["antigravity"], "after_turn");
    let mut gate = ProjectGate::default();
    gate.feedback.insert(TurnTool::Codex);
    let shown = modes(Some(&gate));
    assert_eq!(shown["codex"], "after_turn");
    assert_eq!(shown["antigravity"], "none");
    assert_eq!(shown["notchling"], "blocking");
}

#[test]
fn the_verdict_goes_over_the_wire_and_reads_back() {
    let fail = TurnVerdict::Fail {
        feedback: "Checks failed: test".to_string(),
        attempt: 1,
        max: 3,
    };
    let value = serde_json::to_value(&fail).unwrap_or_default();
    assert_eq!(value["verdict"], "fail");
    assert_eq!(TurnVerdict::parse(&value), fail);
    assert_eq!(
        TurnVerdict::parse(&serde_json::json!({"verdict": "pass"})),
        TurnVerdict::Pass
    );
    assert_eq!(
        TurnVerdict::parse(&serde_json::json!({"odd": 1})),
        TurnVerdict::Pass
    );
    let sent = end(GateTool::Notchling, "s", true);
    let value = serde_json::to_value(&sent).unwrap_or_default();
    assert_eq!(value["changedFiles"][0], "src/lib.rs");
    assert_eq!(serde_json::from_value::<TurnEnd>(value).ok(), Some(sent));
}
