use super::*;
use crate::bots_ops::tests::{reason, rig, Rig};
use crate::op_group::OpGroup;
use notchling_local_api::{ops, OpSpec};
use notchling_work::bots::outputs::{NewOutput, OutputStore, Trust};
use notchling_work::bots::review::{report, Findings, ReportInput};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct Dir(pub PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir() -> Dir {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!("nl-bots-reviews-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("temp dir");
    Dir(path)
}

fn findings(claim: &str, count: usize) -> Findings {
    let one = format!(
        r#"{{"file":"src/a.rs","line":12,"claim":{},"evidence":"+ x","severity":"high"}}"#,
        serde_json::to_string(claim).unwrap()
    );
    let list = vec![one; count].join(",");
    notchling_work::bots::review::parse(&format!(r#"{{"verdict":"changes","findings":[{list}]}}"#))
        .unwrap()
}

fn saved(r: &Rig, outputs: &OutputStore, pull: u64, head: &str, found: &Findings) {
    let bytes = report(
        &ReportInput {
            repo: "o/r",
            number: pull,
            head_sha: head,
            model: "m",
            truncated: false,
        },
        found,
    );
    let sha = outputs
        .put(
            &r.store,
            &NewOutput {
                kind: "review_report",
                mime: "application/json",
                run: "run-1",
                item: None,
                bot: "reviewer",
                project: "p",
                trust: Trust::Bot,
                created_ms: 5,
            },
            &bytes,
        )
        .unwrap();
    r.store
        .add_review(&ReviewRow {
            project: "p".into(),
            repo: "o/r".into(),
            pull,
            head_sha: head.into(),
            run: "run-1".into(),
            output: sha,
            verdict: found.verdict.as_str().into(),
            total: found.findings.len() as u32,
            high: found.findings.len() as u32,
            medium: 0,
            low: 0,
            too_large: false,
            created_ms: 5 + pull as i64,
            model: None,
        })
        .unwrap();
}

fn rig_with_outputs(tag: &str) -> (Rig, Arc<OutputStore>, Dir) {
    let r = rig(tag, true);
    let d = dir();
    let outputs = Arc::new(OutputStore::new(&d.0));
    r.ops.bind_outputs(outputs.clone());
    (r, outputs, d)
}

#[test]
fn text_is_flattened_stripped_of_invisible_characters_and_capped() {
    assert_eq!(shown("a\nb\tc", 20), "a b c");
    assert_eq!(shown("a\u{202E}b\u{200B}c\u{0007}d", 20), "abcd");
    let long = "x".repeat(400);
    let cut = shown(&long, CLAIM_CHARS);
    assert_eq!(cut.chars().count(), CLAIM_CHARS);
    assert!(cut.ends_with('\u{2026}'));
    assert_eq!(shown("  tidy  ", 20), "tidy");
}

#[test]
fn tag_characters_bidi_marks_and_soft_hyphens_are_stripped_too() {
    assert_eq!(shown("a\u{061C}b\u{00AD}c\u{180E}d", 20), "abcd");
    let hidden: String = ('\u{E0000}'..='\u{E007F}').collect();
    assert_eq!(shown(&format!("x{hidden}y"), 20), "xy");
    let variation: String = ('\u{E0100}'..='\u{E01EF}').collect();
    assert_eq!(shown(&format!("x{variation}y"), 20), "xy");
}

#[test]
fn findings_are_capped_and_a_bad_severity_is_dropped() {
    let report = json!({"findings": [
        {"claim": "a", "severity": "high", "file": "f", "line": 3},
        {"claim": "b", "severity": "scary", "file": "f", "line": 4},
        {"severity": "low", "file": "f"},
    ]});
    let (shown_findings, total) = findings_of(&report);
    assert_eq!(total, 1);
    assert_eq!(shown_findings[0]["claim"], "a");
    let many = json!({"findings": (0..30).map(|n| json!(
        {"claim": format!("c{n}"), "severity": "low", "file": "f", "line": 1}
    )).collect::<Vec<_>>()});
    let (cut, total) = findings_of(&many);
    assert_eq!((cut.len(), total), (FINDINGS_SHOWN, 30));
    assert_eq!(findings_of(&json!({})).1, 0);
}

#[test]
fn reviews_list_the_latest_head_with_findings_marked_as_model_text() {
    let (r, outputs, _dir) = rig_with_outputs("rv-list");
    r.install("review-only", "p");
    saved(&r, &outputs, 1, "h1", &findings("old", 1));
    saved(&r, &outputs, 1, "h2", &findings("new\nline", 2));
    saved(&r, &outputs, 2, "h3", &findings("other", 1));
    let out = r.agent(ops::BOTS_REVIEWS, json!({"project": "p"})).unwrap();
    let reviews = out["reviews"].as_array().unwrap();
    assert_eq!(reviews.len(), 2);
    assert_eq!(reviews[0]["head"], "h3");
    assert_eq!(reviews[1]["head"], "h2");
    assert_eq!(reviews[1]["pull"], 1);
    assert_eq!(reviews[1]["trust"], "model");
    assert_eq!(reviews[1]["total"], 2);
    assert_eq!(reviews[1]["findings"][0]["claim"], "new line");
    assert_eq!(reviews[1]["findings"][0]["file"], "src/a.rs");
    assert_eq!(reviews[1]["findings"][0]["line"], 12);
    assert_eq!(reviews[1]["feedback"], Value::Null);
    assert_eq!(reviews[1]["reportRead"], true);
    assert_eq!(out["precision"], json!({"useful": 0, "notUseful": 0}));
    let one = r
        .agent(ops::BOTS_REVIEWS, json!({"project": "p", "limit": 1}))
        .unwrap();
    assert_eq!(one["reviews"].as_array().unwrap().len(), 1);
}

#[test]
fn a_missing_report_still_lists_the_counts() {
    let r = rig("rv-missing", true);
    r.install("review-only", "p");
    let d = dir();
    r.ops.bind_outputs(Arc::new(OutputStore::new(&d.0)));
    r.store
        .add_review(&ReviewRow {
            project: "p".into(),
            repo: "o/r".into(),
            pull: 1,
            head_sha: "h1".into(),
            run: "run-1".into(),
            output: "0".repeat(64),
            verdict: "changes".into(),
            total: 2,
            high: 2,
            medium: 0,
            low: 0,
            too_large: false,
            created_ms: 1,
            model: None,
        })
        .unwrap();
    let out = r.agent(ops::BOTS_REVIEWS, json!({"project": "p"})).unwrap();
    assert_eq!(out["reviews"][0]["reportRead"], false);
    assert_eq!(out["reviews"][0]["findings"], json!([]));
    assert_eq!(out["reviews"][0]["total"], 2);
}

#[test]
fn feedback_is_the_apps_counts_the_findings_once_and_the_latest_rating_wins() {
    let (r, outputs, _dir) = rig_with_outputs("rv-fb");
    r.install("review-only", "p");
    saved(&r, &outputs, 1, "h1", &findings("a", 3));
    assert_eq!(r.ops.spec(ops::BOTS_FEEDBACK), Some(OpSpec::APP));
    assert_eq!(r.ops.spec(ops::BOTS_REVIEWS), Some(OpSpec::AGENT_READ));
    let args = json!({"project": "p", "repo": "o/r", "pull": 1, "head": "h1", "useful": true});
    let first = r.app(ops::BOTS_FEEDBACK, args.clone()).unwrap();
    assert_eq!(first["recorded"], true);
    assert_eq!(first["feedback"], "useful");
    assert_eq!(first["precision"], json!({"useful": 3, "notUseful": 0}));
    let again = r.app(ops::BOTS_FEEDBACK, args.clone()).unwrap();
    assert_eq!(again["recorded"], false);
    assert_eq!(again["precision"], json!({"useful": 3, "notUseful": 0}));
    let changed = r
        .app(
            ops::BOTS_FEEDBACK,
            json!({"project": "p", "repo": "o/r", "pull": 1, "head": "h1", "useful": false}),
        )
        .unwrap();
    assert_eq!(changed["recorded"], true);
    assert_eq!(changed["feedback"], "not_useful");
    assert_eq!(changed["precision"], json!({"useful": 0, "notUseful": 3}));
    let listed = r.agent(ops::BOTS_REVIEWS, json!({"project": "p"})).unwrap();
    assert_eq!(listed["reviews"][0]["feedback"], "not_useful");
    assert_eq!(listed["precision"], json!({"useful": 0, "notUseful": 3}));
}

#[test]
fn feedback_needs_a_review_with_findings() {
    let (r, outputs, _dir) = rig_with_outputs("rv-fb-bad");
    r.install("review-only", "p");
    saved(&r, &outputs, 1, "h1", &findings("a", 0));
    let rate = |head: &str| {
        r.app(
            ops::BOTS_FEEDBACK,
            json!({"project": "p", "repo": "o/r", "pull": 1, "head": head, "useful": true}),
        )
        .unwrap_err()
    };
    assert_eq!(reason(rate("h1")), "no_findings");
    assert_eq!(reason(rate("h9")), "no_review");
    assert!(r.app(ops::BOTS_FEEDBACK, json!({"project": "p"})).is_err());
}

#[test]
fn another_organizations_reviews_are_not_visible() {
    let (r, outputs, _dir) = rig_with_outputs("rv-org");
    r.app(
        ops::BOTS_INSTALL,
        json!({"template": "review-only", "project": "theirs", "organization": "org-b"}),
    )
    .unwrap();
    saved(&r, &outputs, 1, "h1", &findings("a", 1));
    r.c.who.lock().unwrap().organization = Some("org-a".to_string());
    assert!(r
        .agent(ops::BOTS_REVIEWS, json!({"project": "theirs"}))
        .is_err());
    assert!(r.agent(ops::BOTS_REVIEWS, json!({})).is_err());
}
