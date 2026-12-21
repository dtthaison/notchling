use super::*;
fn temp(name: &str) -> std::path::PathBuf {
    let dir = crate::test_tmp::sweep_at_exit(
        std::env::temp_dir().join(format!("nl-checks-gate-{name}-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).ok();
    dir
}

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

fn run(verdict: Verdict, steps: Vec<StepResult>) -> RunResult {
    RunResult {
        set: "fast".to_string(),
        verdict,
        ms: 5,
        sandboxed: true,
        network: false,
        steps,
    }
}

fn failed(line: &str) -> RunResult {
    run(
        Verdict::Fail,
        vec![
            step("fmt", Verdict::Pass, ""),
            step("test", Verdict::Fail, &format!("running\n{line}\n\n")),
        ],
    )
}

#[test]
fn only_a_run_whose_failures_all_timed_out_can_be_skipped_when_busy() {
    let timed_out = run(
        Verdict::Timeout,
        vec![
            step("fmt", Verdict::Pass, ""),
            step("guard-lint", Verdict::Timeout, ""),
        ],
    );
    assert!(only_timed_out(&timed_out));
    let mixed = run(
        Verdict::Fail,
        vec![
            step("guard-lint", Verdict::Timeout, ""),
            step("test", Verdict::Fail, "boom"),
        ],
    );
    assert!(!only_timed_out(&mixed));
    assert!(!only_timed_out(&failed("error: x")));
    assert!(!only_timed_out(&run(Verdict::Timeout, Vec::new())));
    assert_eq!(PassReason::MachineBusy.as_str(), "machine_busy");
    assert_eq!(PassReason::Queued.as_str(), "queued");
}

#[test]
fn summary_names_failing_steps_and_their_last_line() {
    let text = summary(&failed("test result: FAILED. 2 failed"));
    assert_eq!(
        text,
        "Checks failed: test failed: test result: FAILED. 2 failed"
    );
}

#[test]
fn summary_is_capped_on_a_char_boundary() {
    let long = "é".repeat(MAX_REASON);
    let text = summary(&failed(&long));
    assert!(text.len() <= MAX_REASON + '…'.len_utf8());
    assert!(text.ends_with('…'));
}

#[test]
fn fingerprint_ignores_numbers_but_not_names() {
    let a = fingerprint(&failed("parse::tests::empty took 12 ms"));
    let b = fingerprint(&failed("parse::tests::empty took 98 ms"));
    let c = fingerprint(&failed("parse::tests::full took 12 ms"));
    assert_eq!(a, b);
    assert_ne!(a, c);
}

#[test]
fn green_run_passes_and_clears_the_chain() {
    let mut book = GateBook::default();
    assert_eq!(book.begin("s", false, 3), None);
    assert!(matches!(
        book.record("s", &failed("x"), 3),
        Outcome::Block { attempt: 1, .. }
    ));
    assert_eq!(
        book.record("s", &run(Verdict::Pass, vec![]), 3),
        Outcome::Pass(PassReason::Green)
    );
    assert_eq!(book.chain("s").map(|c| c.attempts), Some(0));
}

#[test]
fn three_failures_in_a_chain_give_up_with_one_card() {
    let mut book = GateBook::default();
    assert_eq!(book.begin("s", false, 3), None);
    assert!(matches!(
        book.record("s", &failed("a"), 3),
        Outcome::Block { attempt: 1, .. }
    ));
    assert_eq!(book.begin("s", true, 3), None);
    assert!(matches!(
        book.record("s", &failed("b"), 3),
        Outcome::Block { attempt: 2, .. }
    ));
    assert_eq!(book.begin("s", true, 3), None);
    assert!(matches!(
        book.record("s", &failed("c"), 3),
        Outcome::GaveUp {
            attempts: 3,
            card: true,
            ..
        }
    ));
    assert_eq!(book.begin("s", true, 3), Some(PassReason::RetriesSpent));
}

#[test]
fn a_new_chain_with_a_new_failure_starts_over() {
    let mut book = GateBook::default();
    for _ in 0..3 {
        book.begin("s", true, 3);
        book.record("s", &failed("a"), 3);
    }
    assert_eq!(book.begin("s", false, 3), None);
    assert!(matches!(
        book.record("s", &failed("other"), 3),
        Outcome::Block { attempt: 1, .. }
    ));
}

#[test]
fn the_same_fingerprint_across_chains_keeps_counting_and_cards_once() {
    let mut book = GateBook::default();
    book.begin("s", false, 3);
    book.record("s", &failed("same 1"), 3);
    book.begin("s", true, 3);
    book.record("s", &failed("same 2"), 3);
    book.begin("s", true, 3);
    assert!(matches!(
        book.record("s", &failed("same 3"), 3),
        Outcome::GaveUp { card: true, .. }
    ));
    assert_eq!(book.begin("s", false, 3), None);
    assert!(matches!(
        book.record("s", &failed("same 4"), 3),
        Outcome::GaveUp {
            attempts: 4,
            card: false,
            ..
        }
    ));
}

#[test]
fn sessions_count_apart() {
    let mut book = GateBook::default();
    book.begin("a", false, 3);
    book.record("a", &failed("x"), 3);
    book.begin("b", false, 3);
    assert!(matches!(
        book.record("b", &failed("x"), 3),
        Outcome::Block { attempt: 1, .. }
    ));
}

#[test]
fn a_paused_session_passes() {
    let mut book = GateBook::default();
    book.pause("s", true);
    assert_eq!(book.begin("s", false, 3), Some(PassReason::Paused));
    book.pause("s", false);
    assert_eq!(book.begin("s", false, 3), None);
}

#[test]
fn an_unchanged_tree_passes_only_before_any_failure() {
    let mut book = GateBook::default();
    assert!(!book.unchanged("s", "t1"));
    book.passed_at("s", "t1");
    assert!(book.unchanged("s", "t1"));
    book.record("s", &failed("x"), 3);
    assert!(!book.unchanged("s", "t1"));
}

#[test]
fn timeout_passes_by_default_and_blocks_when_asked() {
    let mut book = GateBook::default();
    assert_eq!(
        book.timed_out("s", OnTimeout::Pass, 60, 3),
        Outcome::Pass(PassReason::Timeout)
    );
    assert!(matches!(
        book.timed_out("s", OnTimeout::Block, 60, 3),
        Outcome::Block { attempt: 1, .. }
    ));
}

#[test]
fn the_book_forgets_the_oldest_session() {
    let mut book = GateBook::default();
    for i in 0..=MAX_SESSIONS {
        book.pause(&format!("s{i}"), true);
    }
    assert!(book.chain("s0").is_none());
    assert!(book.chain(&format!("s{MAX_SESSIONS}")).is_some());
}

#[test]
fn budget_is_clamped() {
    assert_eq!(budget_seconds(None), 60);
    assert_eq!(budget_seconds(Some(1)), 10);
    assert_eq!(budget_seconds(Some(9_000)), 240);
}

#[test]
fn settings_are_off_by_default_and_kept_per_project() {
    let dir = temp("settings");
    let settings = GateSettings::new(&dir);
    assert!(!settings.get("/p").on);
    settings
        .put(
            "/p",
            ProjectGate {
                on: true,
                ..ProjectGate::default()
            },
        )
        .unwrap();
    assert!(settings.get("/p").on);
    assert!(!settings.get("/q").on);
    settings.put("/p", ProjectGate::default()).unwrap();
    assert!(settings.all().is_empty());
}

#[test]
fn retries_are_clamped() {
    let gate = ProjectGate {
        max_retries: 99,
        ..ProjectGate::default()
    };
    assert_eq!(gate.retries(), 5);
    let gate = ProjectGate {
        max_retries: 0,
        ..ProjectGate::default()
    };
    assert_eq!(gate.retries(), 1);
}

#[test]
fn block_json_is_claude_codes_stop_shape() {
    assert_eq!(
        block_json("Checks failed: x"),
        serde_json::json!({"decision": "block", "reason": "Checks failed: x"})
    );
}

#[test]
fn a_tree_counts_as_unchanged_only_after_it_passed() {
    let mut book = GateBook::default();
    book.begin("s", false, 3);
    assert!(!book.unchanged("s", "t1"));
    book.begin("s", false, 3);
    assert!(!book.unchanged("s", "t1"));
    book.passed_at("s", "t1");
    assert!(book.unchanged("s", "t1"));
    assert!(!book.unchanged("s", "t2"));
}

#[test]
fn feedback_is_opt_in_per_tool_and_kept_with_the_gate_off() {
    use crate::checks::turn_end::TurnTool;
    let dir = temp("feedback");
    let settings = GateSettings::new(&dir);
    assert!(settings.get("/p").feedback.is_empty());
    let gate = ProjectGate {
        feedback: [TurnTool::Codex].into_iter().collect(),
        ..ProjectGate::default()
    };
    settings.put("/p", gate.clone()).unwrap();
    assert_eq!(settings.get("/p"), gate);
    assert!(!settings.get("/p").feedback.contains(&TurnTool::Antigravity));
    let old: ProjectGate = serde_json::from_str(r#"{"on":true}"#).unwrap();
    assert!(old.feedback.is_empty());
    let text = serde_json::to_string(&ProjectGate::default()).unwrap();
    assert!(!text.contains("feedback"));
}

#[test]
fn restore_if_puts_back_only_when_nothing_else_changed_the_gate() {
    let dir = temp("restore-if");
    let settings = GateSettings::new(&dir);
    let on = ProjectGate {
        on: true,
        ..ProjectGate::default()
    };
    settings.put("/p", on.clone()).unwrap();
    assert!(settings
        .restore_if("/p", &on, ProjectGate::default())
        .unwrap());
    assert!(!settings.get("/p").on);

    settings.put("/p", on.clone()).unwrap();
    let changed = ProjectGate {
        on: true,
        max_retries: 5,
        ..ProjectGate::default()
    };
    settings.put("/p", changed.clone()).unwrap();
    assert!(!settings
        .restore_if("/p", &on, ProjectGate::default())
        .unwrap());
    assert_eq!(settings.get("/p"), changed);
}

#[test]
fn a_failed_step_with_an_exit_code_is_summed_up_by_it_not_its_last_line() {
    let mut python = step("python", Verdict::Fail, "Ran 3 tests\n\nOK\n");
    python.exit = Some(1);
    let text = summary(&run(Verdict::Fail, vec![python]));
    assert_eq!(text, "Checks failed: python failed (exit 1)");
}

#[test]
fn a_failed_step_keeps_the_line_that_names_the_failure() {
    let mut python = step(
        "python",
        Verdict::Fail,
        "Ran 9 tests\nFAILED (errors=2)\nRan 3 tests\n\nOK\n",
    );
    python.exit = Some(1);
    let text = summary(&run(Verdict::Fail, vec![python]));
    assert_eq!(
        text,
        "Checks failed: python failed (exit 1): FAILED (errors=2)"
    );
    let mut ls = step(
        "no",
        Verdict::Fail,
        "ls: nothing-here: No such file or directory\n",
    );
    ls.exit = Some(1);
    let text = summary(&run(Verdict::Fail, vec![ls]));
    assert_eq!(
        text,
        "Checks failed: no failed (exit 1): ls: nothing-here: No such file or directory"
    );
}

#[test]
fn a_set_whose_failing_steps_all_could_not_run_is_named_as_not_run() {
    let errors = run(
        Verdict::Error,
        vec![
            step("fmt", Verdict::Pass, ""),
            step("clippy", Verdict::Error, "couldn't run: gone"),
            step("python", Verdict::Error, "couldn't run: no such file"),
        ],
    );
    assert_eq!(
        could_not_run(&errors).as_deref(),
        Some("Checks couldn't run: clippy, python. Run them by hand.")
    );
    assert_eq!(could_not_run(&failed("x")), None);
    let mixed = run(
        Verdict::Error,
        vec![
            step("a", Verdict::Error, ""),
            step("b", Verdict::Fail, "boom"),
        ],
    );
    assert_eq!(could_not_run(&mixed), None);
    assert_eq!(could_not_run(&run(Verdict::Pass, vec![])), None);
    let changed = run(
        Verdict::Error,
        vec![
            step(
                "fmt",
                Verdict::Error,
                "The set changed since it was approved",
            ),
            step("clippy", Verdict::Skipped, ""),
        ],
    );
    assert_eq!(could_not_run(&changed), None);
}

#[test]
fn holding_the_agent_longer_is_stricter_and_letting_it_go_is_looser() {
    let before = ProjectGate {
        on: true,
        max_retries: 3,
        on_timeout: OnTimeout::Pass,
        headless: false,
        feedback: [TurnTool::Codex].into_iter().collect(),
        warm: false,
        turned_off: false,
        from: None,
    };
    assert!(changes(&before, &before).is_empty());
    let stricter = ProjectGate {
        max_retries: 5,
        on_timeout: OnTimeout::Block,
        feedback: TurnTool::ALL.into_iter().collect(),
        warm: true,
        ..before.clone()
    };
    let up = changes(&before, &stricter);
    let fields: Vec<&str> = up.iter().map(|c| c.field).collect();
    assert_eq!(fields, ["maxRetries", "onTimeout", "feedback", "warmStart"]);
    assert_eq!(
        up.iter().map(|c| c.stricter).collect::<Vec<_>>(),
        [true, true, false, false],
        "feedback and warm start never hold the agent harder"
    );
    assert_eq!(up[2].tool, Some(TurnTool::Antigravity));
    assert_eq!((up[0].from.as_str(), up[0].to.as_str()), ("3", "5"));
    let down = changes(&stricter, &before);
    assert_eq!(down.len(), 4);
    assert!(down.iter().all(|c| !c.stricter), "{down:?}");
    assert_eq!(
        (down[1].from.as_str(), down[1].to.as_str()),
        ("block", "pass")
    );
    let fewer = ProjectGate {
        max_retries: 1,
        warm: true,
        ..before.clone()
    };
    let mixed = changes(&before, &fewer);
    assert_eq!(
        mixed
            .iter()
            .map(|c| (c.field, c.stricter))
            .collect::<Vec<_>>(),
        [("maxRetries", false), ("warmStart", false)]
    );
}

fn not_started(id: &str, reason: &str) -> StepResult {
    step(
        id,
        Verdict::Error,
        &notchling_locale::inbox::checks_gate_spawn_failed(reason),
    )
}

#[test]
fn steps_that_were_never_started_do_not_block() {
    let mut book = GateBook::default();
    let missing = run(
        Verdict::Error,
        vec![
            not_started("fmt", "cargo is not on the PATH"),
            not_started("clippy", "cargo is not on the PATH"),
        ],
    );
    let outcome = book.record("s", &missing, 3);
    let Outcome::NotRun { note } = outcome else {
        panic!("{outcome:?}");
    };
    assert!(note.contains("fmt"), "{note}");
    assert!(note.contains("clippy"), "{note}");
    assert!(note.contains("cargo is not on the PATH"), "{note}");
    assert_eq!(book.chain("s").map(|c| c.attempts), Some(0));
}

#[test]
fn a_real_failure_still_blocks_beside_steps_that_were_never_started() {
    let mut book = GateBook::default();
    let mixed = run(
        Verdict::Error,
        vec![
            not_started("fmt", "cargo is not on the PATH"),
            step("test", Verdict::Fail, "boom"),
        ],
    );
    assert!(matches!(
        book.record("s", &mixed, 3),
        Outcome::Block { attempt: 1, .. }
    ));
}

#[test]
fn a_step_that_timed_out_blocks_even_beside_one_that_was_never_started() {
    let mut book = GateBook::default();
    let slow = run(
        Verdict::Timeout,
        vec![step("guard-lint", Verdict::Timeout, "")],
    );
    assert!(matches!(
        book.record("s", &slow, 3),
        Outcome::Block { attempt: 1, .. }
    ));
    let mixed = run(
        Verdict::Error,
        vec![
            not_started("fmt", "cargo is not on the PATH"),
            step("guard-lint", Verdict::Timeout, ""),
        ],
    );
    assert!(matches!(
        GateBook::default().record("t", &mixed, 3),
        Outcome::Block { .. }
    ));
}

#[test]
fn busy_stops_in_a_row_never_use_up_the_retries() {
    let mut book = GateBook::default();
    for _ in 0..5 {
        assert_eq!(book.busy("s"), Outcome::Pass(PassReason::MachineBusy));
    }
    assert_eq!(book.chain("s").map(|c| c.attempts), Some(0));
    assert!(matches!(
        book.record("s", &failed("x"), 3),
        Outcome::Block { attempt: 1, .. }
    ));
}

#[test]
fn any_other_error_blocks() {
    let mut book = GateBook::default();
    let refused = run(
        Verdict::Error,
        vec![step("fmt", Verdict::Error, "writes can't name ../x")],
    );
    assert!(matches!(
        book.record("s", &refused, 3),
        Outcome::Block { attempt: 1, .. }
    ));
}

#[test]
fn resuming_an_unknown_session_makes_no_chain() {
    let mut book = GateBook::default();
    book.pause("nobody", false);
    assert!(book.chain("nobody").is_none());
    book.pause("s1", true);
    assert!(book.chain("s1").is_some_and(|c| c.paused));
    book.pause("s1", false);
    assert!(book.chain("s1").is_some_and(|c| !c.paused));
}
