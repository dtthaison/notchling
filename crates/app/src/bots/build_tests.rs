use notchling_engine::bots::machine::Detail;
use serde_json::json;

use super::*;
use crate::bots::renders_build::{progress_of, proof_of, STEPS};

#[test]
fn every_detail_of_the_machine_has_its_own_word() {
    let mut words: Vec<&str> = STEPS
        .iter()
        .map(|s| step_word(step_of(s).expect("detail")))
        .collect();
    assert!(words.iter().all(|w| !w.is_empty()));
    words.sort();
    words.dedup();
    assert_eq!(words.len(), STEPS.len());
    for detail in STEPS {
        assert_eq!(step_of(detail).map(Detail::as_str), Some(detail));
    }
}

#[test]
fn a_detail_the_app_does_not_know_has_no_step() {
    assert_eq!(step_of("question"), None);
    assert_eq!(step_of(""), None);
    assert_eq!(row_step(None), None);
    assert_eq!(row_step(Some("question")), None);
}

#[test]
fn the_phase_two_limit_row_stays_as_it_was() {
    assert_eq!(row_step(Some("limit")), None);
    assert_eq!(row_step(Some("budget")), Some(Detail::Budget));
}

#[test]
fn the_waiting_steps_ask_for_you_and_the_others_work() {
    for detail in [
        "ready",
        "ci_red",
        "too_big",
        "protected",
        "repro_unclear",
        "review_split",
    ] {
        assert_eq!(step_ink(step_of(detail).expect("detail")), Ink::Needs);
    }
    for detail in ["writing", "ci", "limit", "no_machine"] {
        assert_eq!(step_ink(step_of(detail).expect("detail")), Ink::Working);
    }
}

#[test]
fn only_a_parked_detail_has_a_parked_reason_and_only_a_waiting_one_a_note() {
    for detail in STEPS {
        let step = step_of(detail);
        let parked = matches!(
            detail,
            "limit"
                | "budget"
                | "wip"
                | "no_machine"
                | "low_disk"
                | "low_memory"
                | "slow_here"
                | "leftover"
                | "vault_off"
                | "needs_network"
                | "unsaved"
        );
        let waits = matches!(
            detail,
            "ready" | "ci_red" | "too_big" | "protected" | "repro_unclear" | "review_split"
        );
        assert_eq!(parked_reason(step).is_some(), parked, "{detail}");
        assert_eq!(wait_note(step).is_some(), waits, "{detail}");
    }
}

#[test]
fn progress_names_the_pull_request_the_checks_and_the_rounds() {
    let progress = Progress::from_reply(&progress_of("ci"), None).expect("progress");
    assert_eq!(progress.step, Some(Detail::Ci));
    assert_eq!(
        progress.checks,
        Checks {
            passed: 3,
            failed: 0,
            running: 1
        }
    );
    let pr = progress.pr.as_ref().expect("pr");
    assert_eq!(pr.line(), "Pull request #421, draft");
    assert_eq!(
        pr.url.as_deref(),
        Some("https://github.com/acme/notchling/pull/421")
    );
    assert_eq!(
        progress.facts(),
        vec![
            "Attempt 1",
            "Fix rounds 0 · Review rounds 1 · CI rounds 0",
            "1 writer run · 0 with a stronger model",
            "Pull request #421, draft",
            "Commit 9f3c2ab41d",
            "Checks took 4m 12s",
            "12% of the week's budget",
        ]
    );
}

#[test]
fn a_ready_pull_request_says_so_and_a_foreign_link_is_not_kept() {
    let ready = Progress::from_reply(&progress_of("ready"), None).expect("progress");
    assert_eq!(
        ready.pr.expect("pr").line(),
        "Pull request #421, ready for review"
    );
    let progress = json!({"pr": {"number": 9, "url": "https://evil.example/x", "draft": true}});
    let progress = Progress::from_reply(&progress, None).expect("progress");
    assert_eq!(progress.pr.expect("pr").url, None);
}

#[test]
fn progress_falls_back_to_the_items_detail_and_reads_a_parked_until() {
    let reply = json!({"parkedUntil": 5_000, "weekShare": 0.5});
    let progress = Progress::from_reply(&reply, Some("budget")).expect("progress");
    assert_eq!(progress.step, Some(Detail::Budget));
    assert_eq!(progress.parked_until_ms, Some(5_000));
    assert_eq!(progress.week_percent, Some(50));
    assert!(Progress::from_reply(&json!(null), Some("budget")).is_none());
}

#[test]
fn nonsense_counts_are_kept_inside_bounds() {
    let reply = json!({"fixRounds": -4, "checks": {"passed": "x", "failed": 9_999_999_999i64}});
    let progress = Progress::from_reply(&reply, None).expect("progress");
    assert_eq!(progress.fix_rounds, 0);
    assert_eq!(progress.checks.passed, 0);
    assert_eq!(progress.checks.failed, 1_000_000);
    assert!(!progress.shows() || progress.checks.any());
}

fn lines(detail: &str) -> Vec<String> {
    Proof::from_reply(&proof_of(detail).expect("proof"))
        .expect("proof")
        .lines
        .into_iter()
        .map(|l| l.text)
        .collect()
}

#[test]
fn a_proof_lists_the_commits_the_test_the_checks_and_the_review() {
    assert_eq!(
        lines("ready"),
        vec![
            "Spec 5c1f0a9e3b7d",
            "Commits: test a1b2c3d, fix e5f6a7b, review fix 0c9d8e7",
            "The test on main: failed. On the branch: passed.",
            "full on m1, 4m 12s",
            "docs on m1, 4s",
            "flutter on m1, 1s",
            "Zone: passed",
            "3 files, 87 lines",
            "Review by gemini-4-carbon: approved after 1 round",
            "0 must fix, 2 should fix",
            "Written by gemini-4-carbon in antigravity at high",
            "14 units, 183000 tokens",
        ]
    );
}

#[test]
fn a_proof_names_the_tests_that_were_excused_and_what_the_mac_lacks() {
    let mut proof = proof_of("ready").expect("proof");
    proof["checks"][0]["excused"] = json!(["net::port", "net::other"]);
    proof["checks"][0]["again"] = json!(["net::slow"]);
    proof["checks"][0]["missing"] = json!(["cargo-deny"]);
    let proof = Proof::from_reply(&proof).expect("proof");
    let at = proof
        .lines
        .iter()
        .position(|l| l.text.starts_with("full on"))
        .expect("check");
    assert_eq!(
        proof.lines[at + 1].text,
        "Also fail without this change: net::port, net::other"
    );
    assert_eq!(proof.lines[at + 2].text, "Passed when run again: net::slow");
    assert_eq!(proof.lines[at + 3].text, "Ran without cargo-deny");
}

#[test]
fn a_proof_says_which_tests_ran_and_that_a_long_list_goes_on() {
    let under_the_check = |part: serde_json::Value, excused: usize| -> Vec<String> {
        let mut proof = proof_of("ready").expect("proof");
        proof["checks"][0]["part"] = part;
        let names: Vec<String> = (0..excused).map(|n| format!("t{n}")).collect();
        proof["checks"][0]["excused"] = json!(names);
        let proof = Proof::from_reply(&proof).expect("proof");
        let lines = proof.lines.iter().map(|l| l.text.clone());
        lines
            .skip_while(|text| !text.starts_with("full on"))
            .skip(1)
            .collect()
    };
    let lines = under_the_check(json!({"crates": ["a", "b", "c"], "wide": false}), 21);
    let part = "The tests of 3 crates ran on m1. The other crates' tests did not run there.";
    assert_eq!(lines[0], part);
    assert!(lines[1].starts_with("Also fail without this change: t0, "));
    assert!(lines[1].ends_with(", t19, …"), "{}", lines[1]);
    let lines = under_the_check(json!({"crates": [], "wide": true}), 0);
    let none = "No crate's tests ran on m1.";
    assert_eq!(lines[0], none);
    let wide = "This change can affect every crate.";
    assert_eq!(lines[1], wide);
    let lines = under_the_check(json!({"crates": ["a"], "wide": false, "all": true}), 0);
    assert_eq!(lines[0], "The tests of 1 crate ran on m1.");
    let lines = under_the_check(json!("odd"), 20);
    assert!(lines[0].ends_with(", t19"), "{}", lines[0]);
}

#[test]
fn a_test_that_passes_on_main_is_shown_as_a_problem() {
    let mut proof = proof_of("ready").expect("proof");
    proof["repro"]["main"]["result"] = json!("pass");
    let proof = Proof::from_reply(&proof).expect("proof");
    let repro = proof
        .lines
        .iter()
        .find(|l| l.text.starts_with("The test on main"))
        .expect("repro");
    assert_eq!(repro.ink, Ink::Expired);
}

#[test]
fn protected_files_and_unknown_results_are_shown_as_data() {
    let mut proof = proof_of("ready").expect("proof");
    proof["zone"] =
        json!({"result": "weird", "protected": [".github/ci.yml\u{202e}", "AGENTS.md"]});
    proof["checks"][0]["result"] = json!("exploded");
    proof["review"]["model"] = json!("m\u{200b}odel <b>x</b>");
    let proof = Proof::from_reply(&proof).expect("proof");
    let texts: Vec<&str> = proof.lines.iter().map(|l| l.text.as_str()).collect();
    assert!(texts.contains(&"Zone: unknown"));
    assert!(texts.contains(&"Protected: .github/ci.yml, AGENTS.md"));
    assert!(texts.contains(&"Review by model <b>x</b>: approved after 1 round"));
    let check = proof
        .lines
        .iter()
        .find(|l| l.text.starts_with("full on"))
        .expect("check");
    assert_eq!(check.ink, Ink::TextMuted);
}

#[test]
fn a_long_list_of_checks_is_cut() {
    let mut proof = proof_of("ready").expect("proof");
    let one = proof["checks"][0].clone();
    proof["checks"] = json!(vec![one; 40]);
    let proof = Proof::from_reply(&proof).expect("proof");
    let shown = proof
        .lines
        .iter()
        .filter(|l| l.text.starts_with("full on"))
        .count();
    assert_eq!(shown, CHECKS_SHOWN);
}

#[test]
fn a_reply_that_is_not_a_proof_makes_none() {
    assert!(Proof::from_reply(&json!(null)).is_none());
    assert!(Proof::from_reply(&json!({})).is_none());
}
