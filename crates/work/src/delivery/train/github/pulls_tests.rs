use super::fake::{host, repo, Script, A, B, C};
use super::gate_tests::{bound_to, gate_check, gate_route};
use crate::delivery::config::Config;
use crate::delivery::train::host::Host;
use crate::delivery::train::ready::eligible;
use crate::delivery::train::types::{Member, ReadyPull, Standing};
use serde_json::{json, Value};

const T_REVIEW: u64 = 1_796_551_200;

fn config() -> Config {
    let mut c = Config::defaults();
    c.approvers = vec!["maint".into()];
    c.reviewer_app = Some("notchling-delivery[bot]".into());
    c.delivery_app_id = Some("4242".into());
    c.delivery_app_key = Some("notchling-agents".into());
    c.phase = 1;
    c.checks.pr = vec!["guard".into(), "rust-affected".into()];
    c
}

fn pull(number: u64, head: &str) -> Value {
    json!({
        "number": number, "title": format!("pull {number}"), "draft": false,
        "head": {"sha": head, "repo": {"full_name": "o/n"}},
        "base": {"ref": "main"}, "labels": [],
    })
}

fn approved_by(login: &str, commit: &str) -> Value {
    json!([{
        "state": "APPROVED", "commit_id": commit,
        "user": {"login": login},
        "submitted_at": "2026-12-06T10:00:00Z",
    }])
}

fn approved(commit: &str) -> Value {
    approved_by("maint", commit)
}

fn at_phase(phase: u8) -> Config {
    let mut c = config();
    c.phase = phase;
    c
}

fn with_review(script: &std::sync::Arc<Script>, rows: Value) {
    script.then("GET", "/pulls/5/reviews", vec![(200, rows)]);
}

fn passing() -> Value {
    json!({"check_runs": [
        {"id": 1, "name": "guard", "status": "completed", "conclusion": "success",
         "details_url": "https://github.com/o/n/actions/runs/5/job/1", "completed_at": "2026-12-06T08:00:00Z"},
        {"id": 2, "name": "rust-affected", "status": "completed", "conclusion": "success",
         "details_url": "https://github.com/o/n/actions/runs/5/job/2", "completed_at": "2026-12-06T08:30:00Z"},
    ]})
}

fn world(rows: Vec<Value>) -> std::sync::Arc<Script> {
    let script = Script::new();
    script.on(
        "GET",
        "/git/ref/heads/main",
        200,
        json!({"object": {"sha": A}}),
    );
    script.on("GET", "/pulls?state=open&base=main", 200, json!(rows));
    script.on(
        "GET",
        "/compare/",
        200,
        json!({"merge_base_commit": {"sha": A}}),
    );
    script.on(
        "GET",
        "/pulls/5/files",
        200,
        json!([{"filename": "src/a.rs"}]),
    );
    script.on("GET", "/pulls/5/reviews", 200, approved(B));
    script.on("GET", &format!("/commits/{B}/statuses"), 200, json!([]));
    gate_on(&script, B, 5, "T1: approved");
    script.on("GET", &format!("/commits/{B}/check-runs"), 200, passing());
    script
}

fn gate_on(script: &Script, head: &str, number: u64, title: &str) {
    let mut row = gate_check(7, "success", title, &bound_to(number, A));
    row["head_sha"] = json!(head);
    gate_route(script, head, vec![row]);
}

fn run(script: &std::sync::Arc<Script>, config: &Config) -> Vec<ReadyPull> {
    host(script).ready(&repo(), config).unwrap()
}

#[test]
fn a_pull_that_is_approved_gated_green_and_resolvable_is_ready() {
    let script = world(vec![pull(5, B)]);
    let got = run(&script, &config());
    assert_eq!(got.len(), 1);
    let p = &got[0];
    assert_eq!(
        (p.number, p.head.as_str(), p.title.as_str()),
        (5, B, "pull 5")
    );
    assert!(eligible(p).is_ok());
    assert_eq!(p.ready_at, T_REVIEW);
    assert!(!p.priority && !p.alone);
    assert!(script
        .repo_calls()
        .contains(&("GET".to_string(), format!("/compare/{A}...{B}?per_page=1"))));
}

#[test]
fn an_approval_of_an_older_commit_is_not_an_approval() {
    let script = world(vec![pull(5, B)]);
    script.then("GET", "/pulls/5/reviews", vec![(200, approved(C))]);
    let got = run(&script, &config());
    assert!(!got[0].approved_at_head);
}

#[test]
fn a_maintainers_request_for_changes_blocks_even_a_bot_approval() {
    let script = world(vec![pull(5, B)]);
    let mut rows = approved_by("notchling-delivery[bot]", B);
    rows.as_array_mut().unwrap().push(json!({
        "state": "CHANGES_REQUESTED", "commit_id": B, "user": {"login": "Maint"},
        "submitted_at": "2026-12-06T10:30:00Z",
    }));
    script.then("GET", "/pulls/5/reviews", vec![(200, rows)]);
    assert!(!run(&script, &at_phase(3))[0].approved_at_head);
}

#[test]
fn a_review_by_anyone_else_is_ignored() {
    let script = world(vec![pull(5, B)]);
    let mut rows = approved(B);
    rows[0]["user"]["login"] = json!("stranger");
    script.then("GET", "/pulls/5/reviews", vec![(200, rows)]);
    assert!(!run(&script, &config())[0].approved_at_head);
}

#[test]
fn a_t0_pull_needs_no_review_from_phase_two() {
    for (phase, ready) in [(0, false), (1, false), (2, true), (3, true)] {
        let script = world(vec![pull(5, B)]);
        with_review(&script, json!([]));
        gate_on(&script, B, 5, "T0: docs only");
        let got = run(&script, &at_phase(phase));
        assert_eq!(got[0].approved_at_head, ready, "phase {phase}");
        assert_eq!(eligible(&got[0]).is_ok(), ready, "phase {phase}");
    }
}

#[test]
fn the_users_approval_at_head_counts_at_every_phase() {
    for phase in 0..=3 {
        let script = world(vec![pull(5, B)]);
        let got = run(&script, &at_phase(phase));
        assert!(got[0].approved_at_head, "phase {phase}");
        assert!(eligible(&got[0]).is_ok(), "phase {phase}");
    }
}

#[test]
fn the_reviewer_apps_approval_counts_only_at_phase_three_and_only_for_t1() {
    for (phase, title, ready) in [
        (0, "T1: approved", false),
        (1, "T1: approved", false),
        (2, "T1: approved", false),
        (3, "T1: approved", true),
        (3, "T2: floor", false),
    ] {
        let script = world(vec![pull(5, B)]);
        with_review(&script, approved_by("notchling-delivery[bot]", B));
        gate_on(&script, B, 5, title);
        let got = run(&script, &at_phase(phase));
        assert_eq!(got[0].approved_at_head, ready, "phase {phase} {title}");
    }
}

#[test]
fn a_t0_gate_with_a_stale_approval_and_a_veto_never_counts() {
    for phase in 0..=3 {
        let script = world(vec![pull(5, B)]);
        let mut rows = approved_by("notchling-delivery[bot]", B);
        rows.as_array_mut().unwrap().push(json!({
            "state": "CHANGES_REQUESTED", "commit_id": B, "user": {"login": "maint"},
            "submitted_at": "2026-12-06T10:30:00Z",
        }));
        with_review(&script, rows);
        gate_on(&script, B, 5, "T0: docs only");
        assert!(
            !run(&script, &at_phase(phase))[0].approved_at_head,
            "phase {phase}"
        );
    }
}

#[test]
fn a_missing_required_check_is_not_green() {
    let script = world(vec![pull(5, B)]);
    let mut only = passing();
    only["check_runs"].as_array_mut().unwrap().pop();
    script.then(
        "GET",
        &format!("/commits/{B}/check-runs"),
        vec![(200, only)],
    );
    let got = run(&script, &config());
    assert!(!got[0].checks_green);
}

#[test]
fn no_required_checks_configured_is_never_ready() {
    let script = world(vec![pull(5, B)]);
    let mut c = config();
    c.checks.pr.clear();
    assert!(!run(&script, &c)[0].checks_green);
}

#[test]
fn a_pull_with_no_common_history_is_not_resolvable() {
    let script = world(vec![pull(5, B)]);
    script.then("GET", "/compare/", vec![(404, json!({}))]);
    let got = run(&script, &config());
    assert!(!got[0].base_resolvable);
    assert!(got[0].checks_green);
}

#[test]
fn drafts_forks_held_and_other_base_pulls_are_left_out_or_marked() {
    let mut draft = pull(1, B);
    draft["draft"] = json!(true);
    let mut fork = pull(2, B);
    fork["head"]["repo"]["full_name"] = json!("evil/n");
    let mut held = pull(3, B);
    held["labels"] = json!([{"name": "notchling:hold"}]);
    let mut other = pull(4, B);
    other["base"]["ref"] = json!("release");
    let mut odd = pull(6, "nothex");
    odd["head"]["sha"] = json!("nothex");
    let script = world(vec![draft, fork, held, other, odd]);
    let got = run(&script, &config());
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].number, 1);
    assert!(got[0].draft);
    assert_eq!(
        script
            .repo_calls()
            .iter()
            .filter(|(_, t)| t.contains("/check-runs"))
            .count(),
        0
    );
}

#[test]
fn priority_counts_only_when_a_maintainer_added_the_label_and_it_stayed() {
    let mut row = pull(5, B);
    row["labels"] = json!([{"name": "notchling:priority"}]);
    let labeled = |actor: &str| json!([{"event": "labeled", "label": {"name": "notchling:priority"}, "actor": {"login": actor}}]);
    for (events, want) in [
        (labeled("maint"), true),
        (labeled("stranger"), false),
        (
            json!([
                {"event": "labeled", "label": {"name": "notchling:priority"}, "actor": {"login": "maint"}},
                {"event": "unlabeled", "label": {"name": "notchling:priority"}, "actor": {"login": "maint"}},
            ]),
            false,
        ),
    ] {
        let script = world(vec![row.clone()]);
        script.on("GET", "/issues/5/events", 200, events);
        assert_eq!(run(&script, &config())[0].priority, want);
    }
}

#[test]
fn checks_base_and_floor_are_read_for_a_pull_nobody_approved() {
    let script = world(vec![pull(5, B)]);
    with_review(&script, json!([]));
    script.then(
        "GET",
        "/pulls/5/files",
        vec![(200, json!([{"filename": ".github/workflows/rust.yml"}]))],
    );
    let got = run(&script, &config());
    let p = &got[0];
    assert!(!p.approved_at_head);
    assert!(p.checks_green && p.base_resolvable && p.alone);
    assert!(eligible(p).is_err());
    assert_eq!(p.ready_at, 0);
}

#[test]
fn a_pull_that_touches_ci_or_the_floor_goes_alone() {
    for (file, alone) in [
        (".github/workflows/rust.yml", true),
        ("crates/x/AGENTS.md", true),
        (".notchling/delivery.json", true),
        (".notchling/quarantine.json", false),
        ("crates/x/src/lib.rs", false),
    ] {
        let script = world(vec![pull(5, B)]);
        script.then(
            "GET",
            "/pulls/5/files",
            vec![(200, json!([{"filename": file}]))],
        );
        assert_eq!(run(&script, &config())[0].alone, alone, "{file}");
    }
}

#[test]
fn a_train_listing_asks_only_for_open_pulls_into_the_default_branch() {
    let script = world(vec![]);
    assert!(run(&script, &config()).is_empty());
    assert!(script.repo_calls().contains(&(
        "GET".to_string(),
        "/pulls?state=open&base=main&sort=created&direction=asc&per_page=100&page=1".to_string()
    )));
}

#[test]
fn reviews_are_read_in_time_order_so_a_later_veto_beats_an_earlier_approval_listed_after_it() {
    let script = world(vec![pull(5, B)]);
    let rows = json!([
        {"state": "APPROVED", "commit_id": B, "user": {"login": "maint"},
         "submitted_at": "2026-12-06T12:00:00Z"},
        {"state": "CHANGES_REQUESTED", "commit_id": B, "user": {"login": "maint"},
         "submitted_at": "2026-12-06T13:00:00Z"},
        {"state": "APPROVED", "commit_id": B, "user": {"login": "maint"},
         "submitted_at": "2026-12-06T09:00:00Z"},
    ]);
    script.then("GET", "/pulls/5/reviews", vec![(200, rows)]);
    assert!(!run(&script, &config())[0].approved_at_head);
}

#[test]
fn a_pull_with_more_reviews_than_are_read_is_not_ready_and_the_others_still_are() {
    let script = world(vec![pull(5, B), pull(6, C)]);
    let many: Vec<Value> = (0..100)
        .map(|i| json!({"state": "COMMENTED", "user": {"login": format!("u{i}")}}))
        .collect();
    script.then("GET", "/pulls/5/reviews", vec![(200, json!(many))]);
    script.on("GET", "/pulls/6/reviews", 200, approved(C));
    script.on("GET", &format!("/commits/{C}/statuses"), 200, json!([]));
    gate_on(&script, C, 6, "T1: approved");
    script.on("GET", &format!("/commits/{C}/check-runs"), 200, passing());
    script.on("GET", "/pulls/6/files", 200, json!([{"filename": "a.rs"}]));
    let got = run(&script, &config());
    assert_eq!(got.len(), 2);
    assert!(!got[0].approved_at_head);
}

#[test]
fn one_pull_whose_head_vanished_does_not_hide_the_rest_of_the_queue() {
    let script = world(vec![pull(5, B), pull(6, C)]);
    script.on(
        "GET",
        &format!("/commits/{B}/check-runs?check_name="),
        404,
        json!({}),
    );
    script.on("GET", "/pulls/6/reviews", 200, approved(C));
    script.on("GET", &format!("/commits/{C}/statuses"), 200, json!([]));
    gate_on(&script, C, 6, "T1: approved");
    script.on("GET", &format!("/commits/{C}/check-runs"), 200, passing());
    script.on("GET", "/pulls/6/files", 200, json!([{"filename": "a.rs"}]));
    let got = run(&script, &config());
    assert_eq!(got.len(), 2);
    assert!(eligible(&got[0]).is_err());
    assert!(eligible(&got[1]).is_ok());
}

#[test]
fn a_server_error_on_one_pull_still_stops_the_listing() {
    let script = world(vec![pull(5, B)]);
    script.on(
        "GET",
        &format!("/commits/{B}/check-runs?check_name="),
        500,
        json!({}),
    );
    assert!(host(&script).ready(&repo(), &config()).is_err());
}

#[test]
fn a_priority_pull_with_too_many_events_is_still_judged_just_not_first_in_line() {
    let mut row = pull(5, B);
    row["labels"] = json!([{"name": "notchling:priority"}]);
    let script = world(vec![row]);
    let events: Vec<Value> = (0..300)
        .map(|_| json!({"event": "labeled", "label": {"name": "notchling:priority"}, "actor": {"login": "maint"}}))
        .collect();
    script.on("GET", "/issues/5/events", 200, json!(events));
    let got = run(&script, &config());
    assert!(eligible(&got[0]).is_ok());
    assert!(!got[0].priority);
}

fn open_pull(number: u64, head: &str) -> Value {
    let mut row = pull(number, head);
    row["state"] = json!("open");
    row["mergeable"] = json!(true);
    row
}

fn recheck_world(head: &str) -> std::sync::Arc<Script> {
    let script = Script::new();
    script.on("GET", "/pulls/5", 200, open_pull(5, head));
    script.on("GET", "/pulls/5/reviews", 200, approved(B));
    script
}

fn members(head: &str) -> Vec<Member> {
    vec![Member {
        number: 5,
        head: head.to_string(),
    }]
}

fn recheck(script: &std::sync::Arc<Script>, config: &Config) -> Vec<Standing> {
    host(script).recheck(&repo(), config, &members(B)).unwrap()
}

#[test]
fn a_recheck_reads_the_pull_and_its_reviews_fresh() {
    let script = recheck_world(B);
    let got = recheck(&script, &config());
    assert_eq!(got.len(), 1);
    assert!(got[0].open && got[0].approved_at_head && !got[0].changes_requested);
    assert_eq!(got[0].head, B);
    assert_eq!(got[0].mergeable, Some(true));
    let calls = script.repo_calls();
    assert!(calls.contains(&("GET".to_string(), "/pulls/5".to_string())));
}

#[test]
fn a_recheck_sees_a_head_that_moved() {
    let script = recheck_world(C);
    let got = recheck(&script, &config());
    assert_eq!(got[0].head, C);
    assert!(!got[0].approved_at_head);
}

#[test]
fn a_recheck_sees_a_dismissed_approval() {
    let script = recheck_world(B);
    let mut rows = approved(B);
    rows.as_array_mut().unwrap().push(json!({
        "state": "DISMISSED", "commit_id": B, "user": {"login": "maint"},
        "submitted_at": "2026-12-06T11:00:00Z",
    }));
    script.then("GET", "/pulls/5/reviews", vec![(200, rows)]);
    let got = recheck(&script, &config());
    assert!(!got[0].approved_at_head && !got[0].changes_requested);
}

#[test]
fn a_recheck_sees_changes_requested_after_an_approval() {
    let script = recheck_world(B);
    let mut rows = approved(B);
    rows.as_array_mut().unwrap().push(json!({
        "state": "CHANGES_REQUESTED", "commit_id": B, "user": {"login": "maint"},
        "submitted_at": "2026-12-06T11:00:00Z",
    }));
    script.then("GET", "/pulls/5/reviews", vec![(200, rows)]);
    let got = recheck(&script, &config());
    assert!(got[0].changes_requested && !got[0].approved_at_head);
}

#[test]
fn a_recheck_of_a_closed_or_deleted_pull_says_so() {
    let script = recheck_world(B);
    let mut row = open_pull(5, B);
    row["state"] = json!("closed");
    script.then("GET", "/pulls/5", vec![(200, row)]);
    assert!(!recheck(&script, &config())[0].open);
    script.then(
        "GET",
        "/pulls/5",
        vec![(404, json!({"message": "Not Found"}))],
    );
    assert!(!recheck(&script, &config())[0].open);
}

#[test]
fn a_recheck_never_trusts_a_gate_verdict_instead_of_the_users_approval_at_phase_one() {
    let script = recheck_world(B);
    script.then("GET", "/pulls/5/reviews", vec![(200, json!([]))]);
    gate_on(&script, B, 5, "T0: docs only");
    let got = recheck(&script, &at_phase(1));
    assert!(!got[0].approved_at_head);
}

#[test]
fn a_recheck_that_cannot_reach_the_host_is_an_error_not_a_pass() {
    let script = recheck_world(B);
    script.then("GET", "/pulls/5", vec![(500, json!({}))]);
    assert!(host(&script)
        .recheck(&repo(), &config(), &members(B))
        .is_err());
}

#[test]
fn a_pull_end_tells_merged_from_closed_and_open() {
    use super::pulls::ended;
    use crate::delivery::shadow::End;
    assert_eq!(ended(&json!({"state": "open"})), End::Open);
    assert_eq!(
        ended(&json!({"state": "closed", "merged": true})),
        End::Merged
    );
    assert_eq!(
        ended(&json!({"state": "closed", "merged_at": "2026-12-06T10:00:00Z"})),
        End::Merged
    );
    assert_eq!(
        ended(&json!({"state": "closed", "merged": false, "merged_at": null})),
        End::Closed
    );
}

#[test]
fn a_pull_end_reads_the_pull() {
    use crate::delivery::shadow::End;
    let script = world(vec![]);
    script.then(
        "GET",
        "/pulls/5",
        vec![(200, json!({"state": "closed", "merged": true}))],
    );
    assert_eq!(host(&script).pull_end(&repo(), 5), Ok(End::Merged));
}
