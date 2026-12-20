use super::*;
use crate::delegate::deps::{GateAsk, ReviewLoop, Reviewed};
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

const FIXED: &str =
    r#"{"type":"item.completed","item":{"type":"agent_message","text":"Fixed the test."}}"#;

fn changes(findings: &str) -> Option<Ended> {
    Some(Ended::Changes(Reviewed {
        by: Some("gemini-4-carbon".into()),
        findings: findings.into(),
        summary: "Checks failed: review failed: changes requested by gemini-4-carbon".into(),
    }))
}

fn with_review(answers: Vec<Option<Ended>>, runs: usize) -> (Rig, Arc<Mutex<Vec<GateAsk>>>) {
    let mut rig = rig(AcpFake::new());
    rig.codex.push(FakeRun::ok(&[STARTED, MESSAGE, DONE]));
    for _ in 0..runs {
        rig.codex.push(FakeRun::ok(&[STARTED, FIXED, DONE]));
    }
    let asks = Arc::new(Mutex::new(Vec::new()));
    let seen = asks.clone();
    let answers = Arc::new(Mutex::new(answers));
    let states = Arc::new(Mutex::new(0u32));
    rig.deps.review_loop = Some(ReviewLoop {
        gate: Arc::new(
            move |_folder: &std::path::Path, ask: &GateAsk, _left: Duration, _stop: &AtomicBool| {
                seen.lock().unwrap().push(ask.clone());
                let mut answers = answers.lock().unwrap();
                if answers.is_empty() {
                    Some(Ended::Green)
                } else {
                    answers.remove(0)
                }
            },
        ),
        state: Arc::new(move |_folder: &std::path::Path| {
            let mut n = states.lock().unwrap();
            *n += 1;
            Some(format!("tree{n}"))
        }),
    });
    (rig, asks)
}

fn sent(rig: &Rig) -> Vec<String> {
    rig.codex
        .specs()
        .iter()
        .map(|s| {
            format!(
                "{} {}",
                s.args.join(" "),
                s.stdin.clone().unwrap_or_default()
            )
        })
        .collect()
}

fn set_profile(rig: &Rig, pairs: &[(&str, Value)]) {
    let file = rig.deps.settings_file().unwrap();
    let mut store = crate::settings::Settings::open(&file).unwrap();
    for (key, value) in pairs {
        store.set(key, value.clone()).unwrap();
    }
}

fn failing(what: &str) -> Option<Ended> {
    Some(Ended::Failed(format!("Checks failed: {what}")))
}

#[test]
fn a_failing_check_goes_back_to_the_same_builder_and_a_green_rerun_ends_the_job_green() {
    let (rig, asks) = with_review(
        vec![failing("tests failed: 2 failed"), Some(Ended::Green)],
        1,
    );
    let ran = delegate(
        &rig,
        &["codex", "--write", "--json", "--", "fix", "it"],
        None,
    );
    assert_eq!(ran.code, 0, "{}", ran.err);
    let v: Value = serde_json::from_str(ran.out.trim()).unwrap();
    assert!(v.get("code").is_none(), "{v}");
    assert_eq!(v["review"]["rounds"], 1);
    assert_eq!(v["review"]["log"][0]["kind"], "checks");
    let sent = sent(&rig);
    assert_eq!(sent.len(), 2);
    assert!(sent[1].contains("019e-s1"), "{}", sent[1]);
    assert!(
        sent[1].contains("Checks failed: tests failed: 2 failed"),
        "{}",
        sent[1]
    );
    assert_eq!(asks.lock().unwrap()[1].since.as_deref(), Some("tree1"));
}

#[test]
fn after_the_rounds_a_stronger_model_from_the_cost_profile_takes_over_once() {
    let (rig, asks) = with_review(
        vec![
            changes("one"),
            changes("two"),
            changes("three"),
            changes("four"),
            Some(Ended::Green),
        ],
        4,
    );
    set_profile(&rig, &[("costPicks", json!("fix.codex=gpt-6-terra xhigh"))]);
    let ran = delegate(
        &rig,
        &[
            "codex",
            "--write",
            "--model",
            "gpt-6-astra",
            "--json",
            "--",
            "fix",
            "it",
        ],
        None,
    );
    assert_eq!(ran.code, 0, "{}", ran.err);
    let v: Value = serde_json::from_str(ran.out.trim()).unwrap();
    assert!(v.get("code").is_none(), "{v}");
    assert_eq!(v["review"]["escalatedTo"], "gpt-6-terra");
    assert_eq!(v["review"]["needsPerson"], false);
    assert_eq!(v["review"]["log"][3]["kind"], "escalation");
    let sent = sent(&rig);
    assert_eq!(sent.len(), 5);
    assert!(sent[4].contains("gpt-6-terra"), "{}", sent[4]);
    assert!(sent[4].contains("four"), "{}", sent[4]);
    assert_eq!(asks.lock().unwrap().len(), 5);
}

#[test]
fn a_stronger_model_that_fails_too_leaves_the_job_checks_failed_for_a_person() {
    let (rig, _) = with_review(
        vec![
            changes("one"),
            changes("two"),
            changes("three"),
            changes("four"),
            changes("five"),
        ],
        4,
    );
    set_profile(&rig, &[("costPicks", json!("fix.codex=gpt-6-terra xhigh"))]);
    let ran = delegate(
        &rig,
        &[
            "codex",
            "--write",
            "--model",
            "gpt-6-astra",
            "--json",
            "--",
            "fix",
            "it",
        ],
        None,
    );
    let v: Value = serde_json::from_str(ran.out.trim()).unwrap();
    assert_eq!(v["code"], "checks_failed");
    assert_eq!(v["review"]["needsPerson"], true);
    assert_eq!(v["review"]["escalatedTo"], "gpt-6-terra");
    assert_eq!(v["review"]["findings"], "five");
}

#[test]
fn with_no_rounds_the_findings_are_kept_in_the_result_and_the_json() {
    let (rig, asks) = with_review(vec![changes("- a.rs:3 misses a test")], 0);
    let ran = delegate(
        &rig,
        &[
            "codex",
            "--write",
            "--review-rounds",
            "0",
            "--json",
            "--",
            "fix",
            "it",
        ],
        None,
    );
    assert_eq!(ran.code, 0, "{}", ran.err);
    let v: Value = serde_json::from_str(ran.out.trim()).unwrap();
    assert_eq!(v["code"], CHECKS_FAILED);
    assert_eq!(v["needsChecks"], true);
    assert_eq!(v["review"]["findings"], "- a.rs:3 misses a test");
    assert_eq!(v["review"]["by"], "gemini-4-carbon");
    assert_eq!(v["review"]["rounds"], 0);
    assert_eq!(asks.lock().unwrap().len(), 1);
    assert_eq!(sent(&rig).len(), 1);
    let text = crate::delegate::outcome::plain_from_json(ran.out.trim()).unwrap();
    assert!(text.contains(&format!(
        "{}\n- a.rs:3 misses a test",
        notchling_locale::delegate::review_findings_by("gemini-4-carbon")
    )));
}

#[test]
fn the_findings_go_back_to_the_same_session_and_a_clean_review_ends_the_job_green() {
    let (rig, asks) = with_review(
        vec![changes("- a.rs:3 misses a test"), Some(Ended::Green)],
        1,
    );
    let ran = delegate(
        &rig,
        &["codex", "--write", "--json", "--", "fix", "it"],
        None,
    );
    assert_eq!(ran.code, 0, "{}", ran.err);
    let v: Value = serde_json::from_str(ran.out.trim()).unwrap();
    assert!(v.get("code").is_none(), "{v}");
    assert_eq!(v["reply"], "Fixed the test.");
    assert_eq!(v["review"]["rounds"], 1);
    let sent = sent(&rig);
    assert_eq!(sent.len(), 2);
    assert!(sent[1].contains("019e-s1"), "{}", sent[1]);
    assert!(sent[1].contains("- a.rs:3 misses a test"), "{}", sent[1]);
    let asks = asks.lock().unwrap();
    assert_eq!(asks[1].since.as_deref(), Some("tree1"));
}

#[test]
fn three_rounds_of_changes_end_checks_failed_with_the_next_step() {
    let (rig, asks) = with_review(
        vec![
            changes("one"),
            changes("two"),
            changes("three"),
            changes("four"),
        ],
        3,
    );
    set_profile(&rig, &[("costCodex", json!(false))]);
    let ran = delegate(&rig, &["codex", "--write", "--", "fix", "it"], None);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(asks.lock().unwrap().len(), 4);
    assert_eq!(sent(&rig).len(), 4);
    assert!(ran.out.contains("Code: checks_failed"), "{}", ran.out);
    assert!(ran
        .out
        .contains(&notchling_locale::delegate::review_exhausted("3")));
    assert!(ran.out.contains("\nfour"), "{}", ran.out);
}

#[test]
fn the_review_rounds_flag_takes_0_to_3_and_survives_the_round_trip() {
    for bad in ["4", "-1", "x"] {
        let parsed = options::parse(
            &words(&["codex", "--write", "--review-rounds", bad, "--", "go"]),
            Path::new("/"),
            None,
        );
        assert!(parsed.is_err(), "{bad}");
    }
    let parsed = options::parse(
        &words(&["codex", "--write", "--review-rounds", "1", "--", "go"]),
        Path::new("/"),
        None,
    )
    .unwrap();
    assert_eq!(parsed.review_rounds, 1);
    let args = options::to_args(&parsed);
    let again = options::parse(&args, Path::new("/"), None).unwrap();
    assert_eq!(again.review_rounds, 1);
    let default = options::parse(&words(&["codex", "--", "go"]), Path::new("/"), None).unwrap();
    assert_eq!(default.review_rounds, options::MAX_REVIEW_ROUNDS);
}

type Seen = Arc<Mutex<Vec<(String, bool, Option<String>)>>>;

fn watch_escalations(rig: &mut Rig) -> Seen {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    rig.deps.escalated = Some(Arc::new(
        move |folder: &std::path::Path, note: &crate::delegate::outcome::ReviewNote| {
            sink.lock().unwrap().push((
                folder.display().to_string(),
                note.needs_person,
                note.escalated_to.clone(),
            ));
        },
    ));
    seen
}

#[test]
fn an_escalation_that_ends_green_is_reported_once_without_needing_a_person() {
    let (mut rig, _) = with_review(
        vec![
            changes("one"),
            changes("two"),
            changes("three"),
            changes("four"),
            Some(Ended::Green),
        ],
        4,
    );
    set_profile(&rig, &[("costPicks", json!("fix.codex=gpt-6-terra xhigh"))]);
    let seen = watch_escalations(&mut rig);
    let ran = delegate(
        &rig,
        &[
            "codex",
            "--write",
            "--model",
            "gpt-6-astra",
            "--json",
            "--",
            "fix",
            "it",
        ],
        None,
    );
    assert_eq!(ran.code, 0, "{}", ran.err);
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert!(!seen[0].1);
    assert_eq!(seen[0].2.as_deref(), Some("gpt-6-terra"));
}

#[test]
fn a_job_left_for_a_person_is_reported_and_a_green_job_is_not() {
    let (mut rig, _) = with_review(
        vec![
            changes("one"),
            changes("two"),
            changes("three"),
            changes("four"),
            changes("five"),
        ],
        4,
    );
    set_profile(&rig, &[("costPicks", json!("fix.codex=gpt-6-terra xhigh"))]);
    let seen = watch_escalations(&mut rig);
    delegate(
        &rig,
        &[
            "codex",
            "--write",
            "--model",
            "gpt-6-astra",
            "--json",
            "--",
            "fix",
            "it",
        ],
        None,
    );
    assert_eq!(seen.lock().unwrap().len(), 1);
    assert!(seen.lock().unwrap()[0].1);

    let (mut green, _) = with_review(vec![Some(Ended::Green)], 0);
    let quiet = watch_escalations(&mut green);
    delegate(
        &green,
        &["codex", "--write", "--json", "--", "fix", "it"],
        None,
    );
    assert!(quiet.lock().unwrap().is_empty());
}
