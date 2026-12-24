use super::config::{Caps, Config};
use super::evidence::Facts;
use super::release_config::Floor;
use super::sources::{caps_ok, fill, floor_holds, review_of, sources_of, tests_hold};
use super::tier::Rules;
use super::train::gates::Reserved;
use super::train::history::{Event, Kind};
use notchling_engine::delegate::options::{Options, Tool};
use notchling_engine::delegate::record::{Delegation, End, KeptReview};
use std::time::Duration;

const NOW: u64 = 10_000_000;
const DAY: u64 = 86_400;

fn record(branch: &str, head: &str, ended: f64, by: Option<&str>) -> Delegation {
    let options = Options {
        tool: Tool::Claude,
        prompt: "build it".into(),
        model: Some("claude-sonnet-5-5".into()),
        effort: None,
        folder: "/work".into(),
        out: None,
        write: true,
        session: None,
        timeout: Duration::from_secs(30),
        commands: Vec::new(),
        map: false,
    };
    let mut record = Delegation::new("parent", "/work", &options, 1.0, 1);
    record.outcome = Some(End::Ok);
    record.ended = Some(ended);
    record.branch = Some(branch.into());
    record.head = Some(head.into());
    record.review = Some(KeptReview {
        by: by.map(str::to_string),
        rounds: 1,
        ..KeptReview::default()
    });
    record
}

#[test]
fn a_review_is_read_from_the_record_of_the_same_branch_and_head() {
    let records = vec![record("agent/x", "aaa", 5.0, Some("gemini-4-carbon"))];
    let found = review_of(&records, "agent/x", "aaa");
    assert_eq!(found.author_model.as_deref(), Some("claude-sonnet-5-5"));
    assert_eq!(found.reviewer_model.as_deref(), Some("gemini-4-carbon"));
    assert!(found.approved);
}

#[test]
fn a_review_of_another_head_or_branch_counts_for_nothing() {
    let records = vec![record("agent/x", "aaa", 5.0, Some("gemini-4-carbon"))];
    assert_eq!(review_of(&records, "agent/x", "bbb"), Default::default());
    assert_eq!(review_of(&records, "agent/y", "aaa"), Default::default());
    assert_eq!(review_of(&records, "", ""), Default::default());
}

#[test]
fn open_findings_an_exhausted_loop_or_a_person_wanted_is_not_an_approval() {
    for edit in [
        |k: &mut KeptReview| k.findings = "- a.rs:3 misses a test".into(),
        |k: &mut KeptReview| k.exhausted = true,
        |k: &mut KeptReview| k.needs_person = true,
    ] {
        let mut one = record("agent/x", "aaa", 5.0, Some("gemini-4-carbon"));
        edit(one.review.as_mut().unwrap());
        let found = review_of(&[one], "agent/x", "aaa");
        assert!(!found.approved);
        assert_eq!(found.reviewer_model.as_deref(), Some("gemini-4-carbon"));
    }
    let mut none = record("agent/x", "aaa", 5.0, None);
    none.review = None;
    assert!(!review_of(&[none], "agent/x", "aaa").approved);
}

#[test]
fn the_latest_finished_job_on_the_head_decides_and_a_failed_job_does_not_count() {
    let mut open = record("agent/x", "aaa", 9.0, Some("gemini-4-carbon"));
    open.review.as_mut().unwrap().findings = "- left".into();
    let older = record("agent/x", "aaa", 5.0, Some("gpt-6.3-astra"));
    assert!(!review_of(&[older.clone(), open.clone()], "agent/x", "aaa").approved);
    let mut failed = open;
    failed.outcome = Some(End::Failed);
    let found = review_of(&[older, failed], "agent/x", "aaa");
    assert!(found.approved);
    assert_eq!(found.reviewer_model.as_deref(), Some("gpt-6.3-astra"));
}

#[test]
fn a_record_fills_the_facts_the_other_reviewer_item_reads() {
    let records = vec![record("agent/x", "aaa", 5.0, Some("gemini-4-carbon"))];
    let mut facts = Facts::default();
    fill(&mut facts, &review_of(&records, "agent/x", "aaa"));
    assert!(!super::evidence::missing(&facts).contains(&super::evidence::Item::OtherReviewer));
    let mut own = record("agent/x", "aaa", 5.0, Some("claude-sonnet-5-5"));
    own.model = Some("claude-sonnet-5-5".into());
    let mut facts = Facts::default();
    fill(&mut facts, &review_of(&[own], "agent/x", "aaa"));
    assert!(super::evidence::missing(&facts).contains(&super::evidence::Item::OtherReviewer));
}

fn landed(at: u64, prs: &[u64], lines: u64) -> Event {
    Event {
        at,
        project: "octo/hello".into(),
        kind: Kind::Landed,
        prs: prs.to_vec(),
        sha: Some("abc".into()),
        reason: None,
        waited: Vec::new(),
        lines,
        unattended: false,
    }
}

fn caps(merges: u32, lines: u32) -> Caps {
    Caps {
        merges_per_day: merges,
        lines_per_day: lines,
        ..Caps::default()
    }
}

#[test]
fn caps_that_are_not_set_are_not_a_source() {
    assert!(!caps_ok(&Caps::default(), &[], NOW, 0, Reserved::default()));
}

#[test]
fn the_merge_cap_counts_the_pulls_landed_in_the_last_day() {
    let events = vec![
        landed(NOW - 2 * DAY, &[1, 2, 3], 0),
        landed(NOW - 100, &[4], 0),
    ];
    assert!(caps_ok(&caps(2, 0), &events, NOW, 0, Reserved::default()));
    assert!(!caps_ok(&caps(1, 0), &events, NOW, 0, Reserved::default()));
    let more = vec![landed(NOW - 50, &[5, 6], 0), landed(NOW - 100, &[4], 0)];
    assert!(!caps_ok(&caps(3, 0), &more, NOW, 0, Reserved::default()));
}

#[test]
fn the_lines_cap_adds_this_pull_to_the_lines_landed_today() {
    let events = vec![
        landed(NOW - 100, &[4], 300),
        landed(NOW - 3 * DAY, &[1], 9_000),
    ];
    assert!(caps_ok(
        &caps(0, 500),
        &events,
        NOW,
        200,
        Reserved::default()
    ));
    assert!(!caps_ok(
        &caps(0, 500),
        &events,
        NOW,
        201,
        Reserved::default()
    ));
}

fn floor() -> Floor {
    Floor {
        paths: vec![
            ".notchling/delivery.json".into(),
            "crates/engine/src/delivery/tier.rs".into(),
        ],
        test_sample: Some("crates/engine/src/sample_tests.rs".into()),
        golden_sample: Some("crates/engine/tests/goldens/sample.json".into()),
        ..Floor::default()
    }
}

#[test]
fn the_built_in_rules_hold_the_floor_and_the_test_rule() {
    let rules = Rules::from_text(None);
    assert!(floor_holds(&rules, &floor()));
    assert!(tests_hold(&rules, &floor()));
}

#[test]
fn a_file_that_cannot_be_read_holds_everything_at_t2() {
    let rules = Rules::from_text(Some("{"));
    assert!(floor_holds(&rules, &floor()));
    assert!(tests_hold(&rules, &floor()));
}

#[test]
fn a_project_that_names_no_floor_or_samples_has_neither_source() {
    let rules = Rules::from_text(None);
    assert!(!floor_holds(&rules, &Floor::default()));
    assert!(!tests_hold(&rules, &Floor::default()));
    let config = Config::defaults();
    let none = sources_of(&config, &rules, true);
    assert!(!none.floor_t2 && !none.tests_t2);
}

#[test]
fn the_sources_read_caps_from_the_file_and_keep_the_rest_as_given() {
    let rules = Rules::from_text(None);
    let mut config = Config::defaults();
    config.floor = floor();
    let none = sources_of(&config, &rules, false);
    assert!(none.floor_t2 && none.tests_t2);
    assert!(!none.caps && !none.verified_issue && !none.beta_first);
    config.caps = caps(5, 0);
    config.release_feed = Some("https://example.test/appcast.xml".into());
    let some = sources_of(&config, &rules, true);
    assert!(some.caps && some.verified_issue && some.beta_first);
}
