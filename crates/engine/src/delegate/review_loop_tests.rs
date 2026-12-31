use super::*;
use crate::delegate::options::Tool;
use std::collections::VecDeque;

fn changes(by: &str, findings: &str) -> Option<Ended> {
    Some(Ended::Changes(Reviewed {
        by: Some(by.into()),
        findings: findings.into(),
        summary: format!("Checks failed: review failed: changes requested by {by}"),
    }))
}

fn fixed(reply: &str) -> Outcome {
    let mut o = Outcome::new(Tool::Claude);
    o.session = Some("s1".into());
    o.reply = reply.into();
    o
}

struct Fake {
    gates: VecDeque<Option<Ended>>,
    asks: Vec<GateAsk>,
    prompts: Vec<String>,
    states: u32,
    fix_fails_at: Option<usize>,
    stronger: Option<&'static str>,
    escalations: Vec<String>,
}

impl Fake {
    fn new(gates: Vec<Option<Ended>>) -> Fake {
        Fake {
            gates: gates.into(),
            asks: Vec::new(),
            prompts: Vec::new(),
            states: 0,
            fix_fails_at: None,
            stronger: None,
            escalations: Vec::new(),
        }
    }

    fn run(&mut self, rounds: u32, author: Option<&str>) -> Looped {
        let Fake {
            gates,
            asks,
            prompts,
            states,
            fix_fails_at,
            stronger,
            escalations,
        } = self;
        let mut state = || {
            *states += 1;
            Some(format!("tree{states}"))
        };
        let mut gate = |ask: &GateAsk| {
            asks.push(ask.clone());
            gates.pop_front().unwrap_or(Some(Ended::Green))
        };
        let mut fix = |prompt: String| {
            prompts.push(prompt);
            let mut o = fixed(&format!("fixed {}", prompts.len()));
            if *fix_fails_at == Some(prompts.len()) {
                o.error = Some("crashed".into());
            }
            o
        };
        let mut escalate = |left: String| {
            let model = (*stronger)?;
            escalations.push(left);
            Some((model.to_string(), fixed("escalated")))
        };
        drive(
            rounds,
            author,
            Steps {
                state: &mut state,
                gate: &mut gate,
                fix: &mut fix,
                escalate: &mut escalate,
            },
        )
    }
}

#[test]
fn the_findings_are_kept_when_the_review_asks_for_changes_and_no_round_is_left() {
    let mut fake = Fake::new(vec![changes("gemini-4-carbon", "- a.rs:3 misses a test")]);
    let looped = fake.run(0, Some("claude-opus-5-5"));
    let note = looped.note.unwrap();
    assert_eq!(note.by.as_deref(), Some("gemini-4-carbon"));
    assert_eq!(note.findings, "- a.rs:3 misses a test");
    assert_eq!(note.rounds, 0);
    assert!(!note.exhausted);
    assert!(matches!(looped.ended, Some(Ended::Changes(_))));
}

#[test]
fn zero_rounds_runs_the_gate_once_and_never_sends_a_fix() {
    let mut fake = Fake::new(vec![changes("gemini-4-carbon", "fix x")]);
    let looped = fake.run(0, Some("opus"));
    assert_eq!(fake.asks.len(), 1);
    assert!(fake.prompts.is_empty());
    assert!(looped.fixes.is_empty());
}

#[test]
fn the_loop_stops_on_a_clean_review() {
    let mut fake = Fake::new(vec![
        changes("gemini-4-carbon", "fix x"),
        Some(Ended::Green),
    ]);
    let looped = fake.run(3, Some("opus"));
    assert_eq!(looped.ended, Some(Ended::Green));
    assert_eq!(fake.prompts.len(), 1);
    assert_eq!(fake.asks.len(), 2);
    let note = looped.note.unwrap();
    assert_eq!(note.rounds, 1);
    assert!(note.findings.is_empty());
    assert!(!note.exhausted);
}

#[test]
fn a_first_round_approval_keeps_the_reviewing_model_in_a_note() {
    let mut fake = Fake::new(vec![Some(Ended::Approved("gemini-4-carbon".into()))]);
    let looped = fake.run(3, Some("opus"));
    assert!(fake.prompts.is_empty());
    let note = looped.note.unwrap();
    assert_eq!(note.by.as_deref(), Some("gemini-4-carbon"));
    assert_eq!(note.rounds, 0);
    assert!(note.findings.is_empty() && !note.needs_person);
}

#[test]
fn an_approval_by_the_model_that_wrote_the_code_is_not_kept() {
    let mut fake = Fake::new(vec![Some(Ended::Approved("claude-opus-5-5".into()))]);
    let looped = fake.run(3, Some("claude-opus-5-5"));
    assert!(looped.note.is_none());
    assert!(matches!(looped.ended, Some(Ended::Skipped(_))));
}

#[test]
fn a_clean_review_after_a_fix_keeps_the_model_that_asked_for_it() {
    let mut fake = Fake::new(vec![
        changes("gemini-4-carbon", "fix x"),
        Some(Ended::Green),
    ]);
    let looped = fake.run(3, Some("opus"));
    assert_eq!(looped.note.unwrap().by.as_deref(), Some("gemini-4-carbon"));
}

#[test]
fn the_findings_go_back_to_the_builder_in_the_followup() {
    let mut fake = Fake::new(vec![changes("gpt-6.3-astra", "- b.rs:9 unwrap on None")]);
    fake.run(3, Some("opus"));
    let prompt = &fake.prompts[0];
    assert!(prompt.starts_with(&crate::words::delegate::review_fix("1", "3")));
    assert!(prompt.ends_with("- b.rs:9 unwrap on None"));
}

#[test]
fn the_loop_stops_after_three_rounds_and_says_the_next_step() {
    let mut fake = Fake::new(vec![
        changes("gemini-4-carbon", "one"),
        changes("gemini-4-carbon", "two"),
        changes("gemini-4-carbon", "three"),
        changes("gemini-4-carbon", "four"),
        Some(Ended::Green),
    ]);
    let looped = fake.run(3, Some("opus"));
    assert_eq!(fake.prompts.len(), 3);
    assert_eq!(fake.asks.len(), 4);
    assert_eq!(looped.fixes.len(), 3);
    let note = looped.note.unwrap();
    assert_eq!(note.rounds, 3);
    assert!(note.exhausted);
    assert_eq!(note.findings, "four");
    assert!(fake.prompts[2].ends_with("three"));
}

#[test]
fn each_re_review_covers_only_the_fix_since_the_state_that_was_reviewed() {
    let mut fake = Fake::new(vec![
        changes("gemini-4-carbon", "one"),
        changes("gemini-4-carbon", "two"),
        Some(Ended::Green),
    ]);
    fake.run(3, Some("opus"));
    let since: Vec<Option<&str>> = fake.asks.iter().map(|a| a.since.as_deref()).collect();
    assert_eq!(since, vec![None, Some("tree1"), Some("tree2")]);
}

#[test]
fn every_gate_is_told_the_model_that_wrote_the_code() {
    let mut fake = Fake::new(vec![changes("gemini-4-carbon", "one"), Some(Ended::Green)]);
    fake.run(3, Some("claude-opus-5-5"));
    assert!(fake.asks.iter().all(|a| a.not_by == ["claude-opus-5-5"]));
}

#[test]
fn a_review_by_the_model_that_wrote_the_code_is_never_sent_back_or_kept() {
    let mut fake = Fake::new(vec![changes("claude-opus-5-5", "looks off")]);
    let looped = fake.run(3, Some("claude-opus-5-5"));
    assert!(fake.prompts.is_empty());
    assert!(looped.note.is_none());
    assert_eq!(
        looped.ended,
        Some(Ended::Skipped(
            crate::words::delegate::review_by_author().into()
        ))
    );
}

#[test]
fn same_model_matches_a_family_suffix_but_not_another_model() {
    assert!(same_model("gpt-6.3-astra", "GPT-6.3-astra"));
    assert!(same_model("gemini-4-carbon-high", "gemini-4-carbon"));
    assert!(same_model("opus", "opus-5"));
    assert!(same_model("opus", "claude-opus-5-6"));
    assert!(same_model("claude-sonnet-5-6", "sonnet"));
    assert!(!same_model("opus", "claude-sonnet-5-6"));
    assert!(!same_model("claude-opus-5-5", "claude-opus-5-6"));
    assert!(!same_model("gemini-4-carbon", "claude-opus-5-5"));
    assert!(!same_model("", "opus"));
}

#[test]
fn a_failed_fix_ends_the_loop_with_the_last_findings_and_no_next_step() {
    let mut fake = Fake::new(vec![changes("gemini-4-carbon", "one")]);
    fake.fix_fails_at = Some(1);
    let looped = fake.run(3, Some("opus"));
    assert_eq!(fake.asks.len(), 1);
    let note = looped.note.unwrap();
    assert_eq!(note.findings, "one");
    assert!(!note.exhausted);
}

#[test]
fn a_green_or_unanswered_first_gate_never_loops() {
    for first in [Some(Ended::Green), None] {
        let mut fake = Fake::new(vec![first.clone()]);
        let looped = fake.run(3, Some("opus"));
        assert_eq!(looped.ended, first);
        assert!(fake.prompts.is_empty());
        assert!(looped.note.is_none());
    }
}

fn failed(what: &str) -> Option<Ended> {
    Some(Ended::Failed(format!("Checks failed: {what}")))
}

#[test]
fn a_failing_check_goes_back_to_the_builder_like_a_finding() {
    let mut fake = Fake::new(vec![failed("tests failed: 2 failed"), Some(Ended::Green)]);
    let looped = fake.run(3, Some("opus"));
    assert_eq!(looped.ended, Some(Ended::Green));
    assert_eq!(fake.prompts.len(), 1);
    assert!(fake.prompts[0].starts_with(&crate::words::delegate::checks_fix("1", "3")));
    assert!(fake.prompts[0].ends_with("Checks failed: tests failed: 2 failed"));
    assert_eq!(looped.note.unwrap().rounds, 1);
}

#[test]
fn checks_and_findings_share_the_three_rounds() {
    let mut fake = Fake::new(vec![
        failed("tests failed"),
        changes("gemini-4-carbon", "one"),
        failed("fmt failed"),
        failed("still failing"),
    ]);
    let looped = fake.run(3, Some("opus"));
    assert_eq!(fake.prompts.len(), 3);
    assert!(fake.prompts[0].starts_with(&crate::words::delegate::checks_fix("1", "3")));
    assert!(fake.prompts[1].starts_with(&crate::words::delegate::review_fix("2", "3")));
    assert!(fake.prompts[2].starts_with(&crate::words::delegate::checks_fix("3", "3")));
    let note = looped.note.unwrap();
    assert_eq!(note.rounds, 3);
    assert!(note.exhausted);
    assert_eq!(note.findings, "Checks failed: still failing");
    assert!(matches!(looped.ended, Some(Ended::Failed(_))));
}

#[test]
fn failing_checks_with_no_round_are_left_to_the_caller() {
    let mut fake = Fake::new(vec![failed("tests failed")]);
    let looped = fake.run(0, Some("opus"));
    assert!(fake.prompts.is_empty());
    assert!(looped.note.is_none());
    assert!(matches!(looped.ended, Some(Ended::Failed(_))));
}

#[test]
fn a_fixed_check_is_re_run_with_the_state_since_the_last_one() {
    let mut fake = Fake::new(vec![failed("tests failed"), Some(Ended::Green)]);
    fake.run(3, Some("opus"));
    let since: Vec<Option<&str>> = fake.asks.iter().map(|a| a.since.as_deref()).collect();
    assert_eq!(since, vec![None, Some("tree1")]);
}

fn spent() -> Vec<Option<Ended>> {
    vec![
        changes("gemini-4-carbon", "one"),
        changes("gemini-4-carbon", "two"),
        changes("gemini-4-carbon", "three"),
        changes("gemini-4-carbon", "four"),
    ]
}

#[test]
fn after_the_rounds_run_out_a_stronger_model_gets_one_more_try() {
    let mut gates = spent();
    gates.push(Some(Ended::Green));
    let mut fake = Fake::new(gates);
    fake.stronger = Some("claude-fable-5-2");
    let looped = fake.run(3, Some("claude-opus-5-5"));
    assert_eq!(fake.escalations, vec!["four".to_string()]);
    assert_eq!(looped.ended, Some(Ended::Green));
    assert_eq!(looped.fixes.len(), 4);
    let note = looped.note.unwrap();
    assert_eq!(note.escalated_to.as_deref(), Some("claude-fable-5-2"));
    assert!(!note.needs_person);
    assert_eq!(fake.asks.len(), 5);
    assert_eq!(fake.asks[4].since.as_deref(), Some("tree4"));
}

#[test]
fn a_stronger_model_that_also_fails_leaves_it_to_a_person() {
    let mut gates = spent();
    gates.push(changes("gemini-4-carbon", "five"));
    let mut fake = Fake::new(gates);
    fake.stronger = Some("claude-fable-5-2");
    let looped = fake.run(3, Some("claude-opus-5-5"));
    assert_eq!(fake.escalations.len(), 1);
    let note = looped.note.unwrap();
    assert_eq!(note.escalated_to.as_deref(), Some("claude-fable-5-2"));
    assert!(note.needs_person);
    assert_eq!(note.findings, "five");
    assert_eq!(note.rounds, 3);
}

#[test]
fn an_unanswered_or_skipped_gate_after_the_escalation_still_needs_a_person() {
    for last in [None, Some(Ended::Skipped("no_daemon".into()))] {
        let mut gates = spent();
        gates.push(last);
        let mut fake = Fake::new(gates);
        fake.stronger = Some("claude-fable-5-2");
        let looped = fake.run(3, Some("claude-opus-5-5"));
        assert!(looped.note.unwrap().needs_person);
    }
}

#[test]
fn the_escalated_model_is_kept_from_reviewing_its_own_fix() {
    let mut gates = spent();
    gates.push(changes("claude-fable-5-2", "looks off"));
    let mut fake = Fake::new(gates);
    fake.stronger = Some("claude-fable-5-2");
    let looped = fake.run(3, Some("claude-opus-5-5"));
    assert_eq!(
        fake.asks[4].not_by,
        [
            "claude-opus-5-5".to_string(),
            "claude-fable-5-2".to_string()
        ]
    );
    assert!(matches!(looped.ended, Some(Ended::Skipped(_))));
    assert!(looped.note.is_none() || looped.note.unwrap().needs_person);
}

#[test]
fn with_no_stronger_model_a_person_is_asked_at_once() {
    let mut fake = Fake::new(spent());
    let looped = fake.run(3, Some("claude-opus-5-5"));
    assert!(fake.escalations.is_empty());
    let note = looped.note.unwrap();
    assert!(note.escalated_to.is_none());
    assert!(note.needs_person);
}

#[test]
fn a_failed_fix_never_escalates() {
    let mut fake = Fake::new(vec![changes("gemini-4-carbon", "one")]);
    fake.fix_fails_at = Some(1);
    fake.stronger = Some("claude-fable-5-2");
    let looped = fake.run(3, Some("opus"));
    assert!(fake.escalations.is_empty());
    assert!(!looped.note.unwrap().needs_person);
}

#[test]
fn a_clean_loop_never_escalates() {
    let mut fake = Fake::new(vec![changes("gemini-4-carbon", "one"), Some(Ended::Green)]);
    fake.stronger = Some("claude-fable-5-2");
    let looped = fake.run(3, Some("opus"));
    assert!(fake.escalations.is_empty());
    assert!(!looped.note.unwrap().needs_person);
}

#[test]
fn the_escalation_prompt_names_the_model_and_carries_what_is_left() {
    let prompt = escalate_prompt("claude-fable-5-2", "four");
    assert!(prompt.starts_with(&crate::words::delegate::review_escalate("claude-fable-5-2")));
    assert!(prompt.ends_with("four"));
}

#[test]
fn changes_in_reads_the_reviewer_from_the_review_line() {
    assert_eq!(
        changes_in("review: failure: changes requested by gemini-4-carbon\n"),
        Some(Some("gemini-4-carbon".into()))
    );
    assert_eq!(
        changes_in("ok\nReview: failure: Changes requested (this commit was reviewed before)"),
        Some(None)
    );
    assert_eq!(changes_in("all good"), None);
    assert_eq!(
        changes_in("AssertionError: 'review: failure: changes requested by m' != ''"),
        None
    );
    assert_eq!(
        changes_in(r#"(("changes", "failure", "changes requested"),"#),
        None
    );
}

#[test]
fn merge_fix_keeps_the_latest_reply_and_adds_up_the_time() {
    let mut first = fixed("first");
    first.seconds = 10.0;
    first.tokens = Some(5);
    let mut fix = fixed("second");
    fix.session = Some("s2".into());
    fix.seconds = 4.0;
    fix.tokens = Some(3);
    merge_fix(&mut first, &fix);
    assert_eq!(first.reply, "second");
    assert_eq!(first.session.as_deref(), Some("s2"));
    assert_eq!(first.seconds, 14.0);
    assert_eq!(first.tokens, Some(8));
}

#[test]
fn a_fix_round_stopped_by_a_limit_does_not_excuse_the_jobs_own_failure() {
    let mut first = fixed("first");
    let mut fix = fixed("second");
    fix.limit_used_up = true;
    merge_fix(&mut first, &fix);
    assert!(!first.limit_used_up);
}

#[test]
fn long_findings_are_cut_on_a_character_boundary() {
    let review = Reviewed {
        by: None,
        findings: "é".repeat(MAX_FINDINGS_BYTES),
        summary: String::new(),
    };
    let text = findings_of(&review);
    assert!(text.len() <= MAX_FINDINGS_BYTES);
    assert!(text.chars().all(|c| c == 'é'));
}

#[test]
fn only_a_review_that_ends_approved_marks_the_note_approved() {
    let approved = Some(Ended::Approved("gemini-4-carbon".into()));
    for (next, expected) in [
        (approved, true),
        (Some(Ended::Skipped("by the author".into())), false),
        (Some(Ended::Green), false),
        (None, false),
        (changes("gemini-4-carbon", "- still"), false),
    ] {
        let mut fake = Fake::new(vec![changes("gemini-4-carbon", "- fix"), next.clone()]);
        let note = fake.run(1, Some("opus")).note.unwrap();
        assert_eq!(note.approved, expected, "{next:?}");
    }
    let mut fake = Fake::new(vec![changes("gemini-4-carbon", "")]);
    fake.fix_fails_at = Some(1);
    assert!(!fake.run(3, Some("opus")).note.unwrap().approved);
}
