use super::fake::{host, repo, Script, A, B, C};
use crate::delivery::config::Config;
use crate::delivery::train::host::Host;
use crate::delivery::train::ready::eligible;
use crate::delivery::train::types::ReadyPull;
use serde_json::{json, Value};

const T_REVIEW: u64 = 1_796_551_200;

fn config() -> Config {
    let mut c = Config::defaults();
    c.approvers = vec!["maint".into()];
    c.reviewer_app = Some("notchling-delivery[bot]".into());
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

fn gate_status(description: &str) -> Value {
    json!([{
        "context": "delivery-gate", "state": "success", "description": description,
        "creator": {"login": "github-actions[bot]"},
        "target_url": "https://github.com/o/n/actions/runs/77",
        "updated_at": "2026-12-06T09:00:00Z",
    }])
}

fn approved(commit: &str) -> Value {
    json!([{
        "state": "APPROVED", "commit_id": commit,
        "user": {"login": "notchling-delivery[bot]"},
        "submitted_at": "2026-12-06T10:00:00Z",
    }])
}

fn passing() -> Value {
    json!({"check_runs": [
        {"id": 1, "name": "guard", "status": "completed", "conclusion": "success",
         "details_url": "https://github.com/o/n/actions/runs/5/job/1", "completed_at": "2026-12-06T08:00:00Z"},
        {"id": 2, "name": "rust-affected", "status": "completed", "conclusion": "success",
         "details_url": "https://github.com/o/n/actions/runs/5/job/2", "completed_at": "2026-12-06T08:30:00Z"},
    ]})
}

fn gate_run() -> Value {
    json!({
        "path": ".github/workflows/delivery-gate.yml", "head_branch": "agent/x", "head_sha": B,
        "status": "completed", "conclusion": "success", "event": "pull_request_target",
        "created_at": "2026-12-06T08:50:00Z", "updated_at": "2026-12-06T09:00:30Z",
        "pull_requests": [],
    })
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
    script.on("GET", "/actions/runs/77", 200, gate_run());
    script.on(
        "GET",
        "/commits?sha=main&path=.notchling/delivery.json",
        200,
        json!([{"commit": {"committer": {"date": "2026-12-05T00:00:00Z"}}}]),
    );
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
    script.on(
        "GET",
        &format!("/commits/{B}/statuses"),
        200,
        gate_status("T1: approved"),
    );
    script.on("GET", &format!("/commits/{B}/check-runs"), 200, passing());
    script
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
fn a_gate_status_from_any_other_workflow_does_not_count() {
    for patch in [
        json!({"path": ".github/workflows/evil.yml"}),
        json!({"event": "pull_request"}),
        json!({"head_sha": C}),
        json!({"status": "in_progress"}),
        json!({"conclusion": "failure"}),
        json!({"conclusion": null}),
    ] {
        let mut run_json = gate_run();
        for (key, value) in patch.as_object().unwrap() {
            run_json[key] = value.clone();
        }
        let script = world(vec![pull(5, B)]);
        script.then("GET", "/actions/runs/77", vec![(200, run_json)]);
        let got = run(&script, &config());
        assert!(!got[0].gate_ok, "{patch}");
        assert!(eligible(&got[0]).is_err());
    }
}

#[test]
fn a_gate_run_of_a_pull_request_target_event_counts_whatever_branch_it_names() {
    for branch in ["main", "agent/208-foo", "fork-owner:feature"] {
        let script = world(vec![pull(5, B)]);
        let mut run_json = gate_run();
        run_json["head_branch"] = json!(branch);
        script.then("GET", "/actions/runs/77", vec![(200, run_json)]);
        assert!(run(&script, &config())[0].gate_ok, "{branch}");
    }
}

#[test]
fn a_gate_status_posted_by_anyone_but_the_actions_bot_or_the_delivery_app_is_forged() {
    for (creator, counts) in [
        ("github-actions[bot]", true),
        ("notchling-delivery[bot]", true),
        ("some-writer", false),
        ("", false),
    ] {
        let script = world(vec![pull(5, B)]);
        let mut status = gate_status("T0: forged");
        status[0]["creator"] = json!({"login": creator});
        script.then(
            "GET",
            &format!("/commits/{B}/statuses"),
            vec![(200, status)],
        );
        script.then("GET", "/pulls/5/reviews", vec![(200, json!([]))]);
        let got = run(&script, &config());
        assert_eq!(got[0].gate_ok, counts, "{creator}");
        assert_eq!(got[0].approved_at_head, counts, "{creator}");
    }
}

#[test]
fn a_gate_status_whose_link_is_not_this_repos_run_does_not_count() {
    let script = world(vec![pull(5, B)]);
    let mut status = gate_status("T1: approved");
    status[0]["target_url"] = json!("https://example.com/o/n/actions/runs/77");
    script.then(
        "GET",
        &format!("/commits/{B}/statuses"),
        vec![(200, status)],
    );
    let got = run(&script, &config());
    assert!(!got[0].gate_ok);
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
    let mut rows = approved(B);
    rows.as_array_mut().unwrap().push(json!({
        "state": "CHANGES_REQUESTED", "commit_id": B, "user": {"login": "Maint"},
        "submitted_at": "2026-12-06T10:30:00Z",
    }));
    script.then("GET", "/pulls/5/reviews", vec![(200, rows)]);
    assert!(!run(&script, &config())[0].approved_at_head);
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
fn a_t0_pull_needs_no_review() {
    let script = world(vec![pull(5, B)]);
    script.then("GET", "/pulls/5/reviews", vec![(200, json!([]))]);
    script.then(
        "GET",
        &format!("/commits/{B}/statuses"),
        vec![(200, gate_status("T0: docs only"))],
    );
    assert!(eligible(&run(&script, &config())[0]).is_ok());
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
            .filter(|(_, t)| t.contains("/statuses"))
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
    script.on(
        "GET",
        &format!("/commits/{C}/statuses"),
        200,
        gate_status("T1: approved"),
    );
    let mut other = gate_run();
    other["head_sha"] = json!(C);
    script.on("GET", "/actions/runs/77", 200, other);
    script.on("GET", &format!("/commits/{C}/check-runs"), 200, passing());
    script.on("GET", "/pulls/6/files", 200, json!([{"filename": "a.rs"}]));
    let got = run(&script, &config());
    assert_eq!(got.len(), 2);
    assert!(!got[0].approved_at_head);
}

#[test]
fn one_pull_whose_head_vanished_does_not_hide_the_rest_of_the_queue() {
    let script = world(vec![pull(5, B), pull(6, C)]);
    script.on("GET", &format!("/commits/{B}/statuses"), 404, json!({}));
    script.on("GET", "/pulls/6/reviews", 200, approved(C));
    script.on(
        "GET",
        &format!("/commits/{C}/statuses"),
        200,
        gate_status("T1: approved"),
    );
    let mut other = gate_run();
    other["head_sha"] = json!(C);
    script.on("GET", "/actions/runs/77", 200, other);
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
    script.on("GET", &format!("/commits/{B}/statuses"), 500, json!({}));
    assert!(host(&script).ready(&repo(), &config()).is_err());
}

#[test]
fn a_gate_status_posted_outside_the_runs_own_time_is_not_that_runs_verdict() {
    for (at, counts) in [
        ("2026-12-06T09:00:00Z", true),
        ("2026-12-06T09:01:00Z", true),
        ("2026-12-06T12:00:00Z", false),
        ("2026-12-06T08:00:00Z", false),
    ] {
        let script = world(vec![pull(5, B)]);
        let mut status = gate_status("T1: approved");
        status[0]["updated_at"] = json!(at);
        script.then(
            "GET",
            &format!("/commits/{B}/statuses"),
            vec![(200, status)],
        );
        assert_eq!(run(&script, &config())[0].gate_ok, counts, "{at}");
    }
}

#[test]
fn a_gate_run_that_judged_another_pull_or_another_base_does_not_count() {
    for (listed, counts) in [
        (json!([]), true),
        (json!([{"number": 5, "base": {"ref": "main"}}]), true),
        (json!([{"number": 9, "base": {"ref": "main"}}]), false),
        (json!([{"number": 5, "base": {"ref": "release"}}]), false),
        (
            json!([
                {"number": 9, "base": {"ref": "main"}},
                {"number": 5, "base": {"ref": "main"}},
            ]),
            true,
        ),
    ] {
        let script = world(vec![pull(5, B)]);
        let mut run_json = gate_run();
        run_json["pull_requests"] = listed.clone();
        script.then("GET", "/actions/runs/77", vec![(200, run_json)]);
        assert_eq!(run(&script, &config())[0].gate_ok, counts, "{listed}");
    }
}

#[test]
fn a_gate_run_older_than_the_rules_on_main_is_stale() {
    for (changed, counts) in [
        ("2026-12-06T08:40:00Z", true),
        ("2026-12-06T08:55:00Z", false),
    ] {
        let script = world(vec![pull(5, B)]);
        script.then(
            "GET",
            "/commits?sha=main&path=.notchling/delivery.json",
            vec![(200, json!([{"commit": {"committer": {"date": changed}}}]))],
        );
        assert_eq!(run(&script, &config())[0].gate_ok, counts, "{changed}");
    }
}

#[test]
fn the_newest_gate_status_decides_whatever_order_github_lists_them() {
    let mut newer_failure = gate_status("T1: approved");
    newer_failure[0]["state"] = json!("failure");
    newer_failure[0]["updated_at"] = json!("2026-12-06T09:00:20Z");
    let older_success = gate_status("T1: approved");
    for rows in [
        json!([older_success[0].clone(), newer_failure[0].clone()]),
        json!([newer_failure[0].clone(), older_success[0].clone()]),
    ] {
        let script = world(vec![pull(5, B)]);
        script.then("GET", &format!("/commits/{B}/statuses"), vec![(200, rows)]);
        assert!(!run(&script, &config())[0].gate_ok);
    }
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
