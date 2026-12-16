use super::*;

#[test]
fn decisions_cover_every_setting_trust_confidence_and_outcome() {
    for mode in [Post::Ask, Post::Off, Post::Auto] {
        for trust in [Trust::Collaborator, Trust::Stranger] {
            for confidence in [Confidence::High, Confidence::Low] {
                for outcome in Outcome::ALL {
                    let expected = if mode == Post::Off
                        || matches!(
                            outcome,
                            Outcome::Failed
                                | Outcome::Other
                                | Outcome::Unverified
                                | Outcome::NeedsMaintainer
                        ) {
                        Plan::Hold
                    } else if mode == Post::Auto
                        && trust == Trust::Collaborator
                        && confidence == Confidence::High
                        && matches!(
                            outcome,
                            Outcome::Duplicate
                                | Outcome::Fits
                                | Outcome::NeedsDetails
                                | Outcome::Reproduced
                        )
                    {
                        Plan::Auto
                    } else {
                        Plan::Card
                    };
                    assert_eq!(
                        plan(mode, trust, confidence, outcome),
                        expected,
                        "{mode:?} {trust:?} {confidence:?} {outcome:?}"
                    );
                }
            }
        }
    }
}

fn row(outcome: Outcome) -> VerdictRow {
    VerdictRow {
        project: "p".into(),
        repo: "org/repo".into(),
        number: 45,
        class: "bug".into(),
        outcome: outcome.as_str().into(),
        detail: "Useful @mention https://evil.example #123\u{202e} GH-23.".into(),
        duplicate_of: Some(7),
        missing: vec!["steps".into(), "version".into()],
        test: Some("repro_issue_45".into()),
        issue_hash: "e".repeat(64),
        trust: None,
        confidence: None,
        ran_on: None,
        posting: Posting {
            base: Some("abc12345".repeat(5)),
            ..Default::default()
        },
        created_ms: 0,
    }
}

#[test]
fn only_the_evidence_slot_changes() {
    let login = "checks[bot]";
    for (outcome, line) in [
        (Outcome::Fits, "This fits the project's goals: Useful."),
        (
            Outcome::NoFit,
            "This is outside what the project plans to do.",
        ),
        (Outcome::Duplicate, "Looks like a duplicate of #7."),
        (
            Outcome::NeedsDetails,
            "Thanks. To check this we need: steps, version.",
        ),
        (
            Outcome::Reproduced,
            "Reproduced on `abc1234` with `repro_issue_45`.",
        ),
        (
            Outcome::NotReproduced,
            "We couldn't reproduce this on `abc1234`. Could you add: steps, version?",
        ),
    ] {
        let d = draft(&row(outcome), login, None).unwrap();
        assert_eq!(d.body, format!("{line}\n\nChecked by `checks[bot]` for `org` (automated).\n<!-- notchling:verify:45:{}:{} -->","e".repeat(64),outcome.as_str()));
    }
    assert!(draft(&row(Outcome::Duplicate), login, Some("45")).is_none());
    assert!(draft(&row(Outcome::NoFit), login, Some("close")).is_none());
    let d = draft(
        &row(Outcome::Fits),
        login,
        Some("One\n\n@other #123 www.bad.test"),
    )
    .unwrap();
    assert_eq!(d.slot.as_deref(), Some("One"));
}

#[test]
fn reproduction_only_quotes_selected_runner_evidence() {
    let mut v = row(Outcome::Reproduced);
    v.detail = serde_json::json!({"failure":"thread 'repro_issue_45' panicked at tests/repro_issue_45.rs:2\nassertion failed: result\nleft: private\nnote: private"}).to_string();
    let body = draft(&v, "checks[bot]", None).unwrap().body;
    assert!(body.contains("tests/repro_issue_45.rs:2"));
    assert!(!body.contains("assertion failed: result"));
    assert!(!body.contains("private"));
    v.posting.base = None;
    assert!(draft(&v, "checks[bot]", None).is_none());
}

#[test]
fn runner_evidence_after_the_first_five_lines_is_still_quoted() {
    let mut v = row(Outcome::Reproduced);
    let noise = "   Compiling app v0.1.0\n".repeat(8);
    let failure = format!(
        "{noise}running 1 test\n\nthread 'repro_issue_45' panicked at tests/repro_issue_45.rs:9:5:\n  assertion `left == right` failed\n  left: private"
    );
    v.detail = serde_json::json!({ "failure": failure }).to_string();
    let body = draft(&v, "checks[bot]", None).unwrap().body;
    assert!(body.contains("- `tests/repro_issue_45.rs:9:5`"));
    assert_eq!(body.matches("\n- `").count(), 1);
    assert!(!body.contains("Compiling") && !body.contains("private"));
}

#[test]
fn text_a_generated_test_prints_is_never_posted_only_where_it_failed() {
    let mut v = row(Outcome::Reproduced);
    let failure = [
        "thread 'repro_issue_45' panicked at tests/repro_issue_45.rs:9:5:",
        "assertion `left == right` failed: TOKEN-FROM-A-PRIVATE-FILE",
        "panicked at 'SECRET-IN-OLD-FORMAT', tests/repro_issue_45.rs:12:3",
        "see tests/repro_issue_45.rs:14 PRIVATE-AFTER-PLACE",
        "tests/repro_issue_45.rs:x",
    ]
    .join("\n");
    v.detail = serde_json::json!({ "failure": failure }).to_string();
    let body = draft(&v, "checks[bot]", None).unwrap().body;
    assert!(!body.contains("PRIVATE") && !body.contains("SECRET") && !body.contains("TOKEN"));
    for place in [
        "tests/repro_issue_45.rs:9:5",
        "tests/repro_issue_45.rs:12:3",
        "tests/repro_issue_45.rs:14",
    ] {
        assert!(body.contains(&format!("- `{place}`")), "{place}");
    }
    assert!(!body.contains("repro_issue_45.rs:x"));
}

#[test]
fn auto_queue_needs_the_setting_a_collaborator_a_confident_reproduction_and_a_small_issue() {
    use Outcome::*;
    let (c, s) = (Trust::Collaborator, Trust::Stranger);
    let (high, low) = (Confidence::High, Confidence::Low);
    assert!(auto_queue(true, c, high, Reproduced, true));
    assert!(!auto_queue(false, c, high, Reproduced, true));
    assert!(!auto_queue(true, s, high, Reproduced, true));
    assert!(!auto_queue(true, c, low, Reproduced, true));
    assert!(!auto_queue(true, c, high, Reproduced, false));
    for outcome in Outcome::ALL.into_iter().filter(|o| *o != Reproduced) {
        assert!(!auto_queue(true, c, high, outcome, true), "{outcome:?}");
    }
}

#[test]
fn a_small_issue_is_short_names_few_paths_and_no_protected_one() {
    assert!(small_issue(
        "Crash in src/a.rs",
        "It fails in src/b.rs and src/c.rs."
    ));
    assert!(!small_issue("Fix", &"x".repeat(SMALL_BODY_CHARS + 1)));
    assert!(small_issue("Fix", &"x".repeat(SMALL_BODY_CHARS)));
    let six = (0..=SMALL_PATHS)
        .map(|n| format!("src/f{n}.rs"))
        .collect::<Vec<_>>()
        .join(" ");
    assert!(!small_issue("Fix", &six));
    assert!(small_issue(
        "Fix",
        "src/a.rs src/a.rs src/A.rs src/a.rs src/a.rs src/a.rs"
    ));
    assert!(!small_issue("Edit AGENTS.md", "short"));
    assert!(!small_issue("Fix", "see ~/.claude/settings.json"));
}

#[test]
fn a_posting_without_a_label_reads_and_writes_as_before() {
    let old: Posting = serde_json::from_str(r#"{"state":"posted","changedMs":5}"#).unwrap();
    assert_eq!(old.label, None);
    let text = serde_json::to_string(&old).unwrap();
    assert!(!text.contains("label"));
}
