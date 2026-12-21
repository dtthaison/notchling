use super::fake::{host, repo, Script, A, B, D};
use crate::delivery::config::Config;
use crate::delivery::train::host::Host;
use crate::delivery::train::types::ReadyPull;
use serde_json::{json, Value};
use std::sync::Arc;

pub(super) const GATE_APP: &str = "notchling-delivery";

fn config() -> Config {
    let mut c = Config::defaults();
    c.approvers = vec!["maint".into()];
    c.reviewer_app = Some("notchling-delivery[bot]".into());
    c.delivery_app_id = Some("4242".into());
    c.delivery_app_key = Some("notchling-agents".into());
    c.checks.pr = vec!["guard".into()];
    c
}

pub(super) fn gate_check(id: u64, conclusion: &str, title: &str, external_id: &str) -> Value {
    json!({
        "id": id, "name": "delivery-gate", "head_sha": B,
        "status": "completed", "conclusion": conclusion,
        "app": {"id": 4242, "slug": GATE_APP},
        "external_id": external_id,
        "output": {"title": title},
        "completed_at": "2026-12-06T09:00:00Z",
    })
}

pub(super) fn bound_to(number: u64, rules: &str) -> String {
    format!("{number}:{rules}:main")
}

pub(super) fn gate_route(script: &Script, head: &str, rows: Vec<Value>) {
    script.on(
        "GET",
        &format!("/commits/{head}/check-runs?check_name="),
        200,
        json!({"total_count": rows.len(), "check_runs": rows}),
    );
}

pub(super) fn rules_at(script: &Script, commit: &str, delivery: &str, zones: &str, guard: &str) {
    script.on(
        "GET",
        &format!("/contents/.notchling?ref={commit}"),
        200,
        json!([{"name": "delivery.json", "sha": delivery}, {"name": "quarantine.json", "sha": "q"}]),
    );
    script.on(
        "GET",
        &format!("/contents/tools/guard?ref={commit}"),
        200,
        json!([{"name": "zones.json", "sha": zones}, {"name": "guard", "type": "dir", "sha": guard}]),
    );
}

fn old_status(state: &str, at: &str) -> Value {
    json!({
        "context": "delivery-gate", "state": state, "description": "T1: approved",
        "creator": {"login": "github-actions[bot]"},
        "target_url": "https://github.com/o/n/actions/runs/77",
        "updated_at": at,
    })
}

fn old_channel(script: &Script, statuses: Vec<Value>) {
    script.on(
        "GET",
        "/actions/runs/77",
        200,
        json!({
            "path": ".github/workflows/maintainer-gate.yml", "head_sha": B,
            "status": "completed", "conclusion": "success", "event": "workflow_run",
            "created_at": "2026-12-06T08:50:00Z", "updated_at": "2026-12-06T09:00:30Z",
            "pull_requests": [],
        }),
    );
    script.on(
        "GET",
        "/commits?sha=main&path=.notchling/delivery.json",
        200,
        json!([{"commit": {"committer": {"date": "2026-12-05T00:00:00Z"}}}]),
    );
    script.on(
        "GET",
        &format!("/commits/{B}/statuses"),
        200,
        json!(statuses),
    );
}

fn world() -> Arc<Script> {
    let script = Script::new();
    script.on(
        "GET",
        "/git/ref/heads/main",
        200,
        json!({"object": {"sha": A}}),
    );
    script.on(
        "GET",
        "/pulls?state=open&base=main",
        200,
        json!([{
            "number": 5, "title": "pull 5", "draft": false,
            "head": {"sha": B, "repo": {"full_name": "o/n"}},
            "base": {"ref": "main"}, "labels": [],
        }]),
    );
    script.on(
        "GET",
        "/pulls/5/reviews",
        200,
        json!([{
            "state": "APPROVED", "commit_id": B,
            "user": {"login": "maint"}, "submitted_at": "2026-12-06T10:00:00Z",
        }]),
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
    script.on("GET", &format!("/commits/{B}/statuses"), 200, json!([]));
    rules_at(&script, A, "r1", "z1", "g1");
    script
}

fn checks_route(script: &Script) {
    script.on(
        "GET",
        &format!("/commits/{B}/check-runs"),
        200,
        json!({"check_runs": [
            {"id": 1, "name": "guard", "status": "completed", "conclusion": "success",
             "details_url": "https://github.com/o/n/actions/runs/5/job/1",
             "completed_at": "2026-12-06T08:00:00Z"},
        ]}),
    );
}

fn judged(script: &Arc<Script>, config: &Config) -> ReadyPull {
    checks_route(script);
    let mut got = host(script).ready(&repo(), config).unwrap();
    assert_eq!(got.len(), 1);
    got.remove(0)
}

#[test]
fn a_gate_commit_status_is_not_a_verdict_even_with_a_matching_actions_run() {
    let script = world();
    old_channel(&script, vec![old_status("success", "2026-12-06T09:00:00Z")]);
    gate_route(
        &script,
        B,
        vec![gate_check(7, "success", "T1: approved", &bound_to(6, A))],
    );
    assert!(!judged(&script, &config()).gate_ok);
}

#[test]
fn a_verdict_judged_under_rules_since_changed_on_main_is_stale() {
    let script = world();
    old_channel(&script, vec![old_status("success", "2026-12-06T09:00:00Z")]);
    gate_route(
        &script,
        B,
        vec![gate_check(7, "success", "T1: approved", &bound_to(5, D))],
    );
    rules_at(&script, D, "r1", "z0", "g1");
    assert!(!judged(&script, &config()).gate_ok);
}

#[test]
fn the_newest_verdict_decides_whatever_order_github_lists_them() {
    for newest_first in [false, true] {
        let script = world();
        let statuses = vec![
            old_status("success", "2026-12-06T09:00:00Z"),
            old_status("failure", "2026-12-06T09:00:00Z"),
        ];
        let mut checks = vec![
            gate_check(7, "success", "T1: approved", &bound_to(5, A)),
            gate_check(9, "failure", "T1: needs the maintainer", &bound_to(5, A)),
        ];
        if newest_first {
            checks.reverse();
        }
        old_channel(&script, statuses);
        gate_route(&script, B, checks);
        assert!(!judged(&script, &config()).gate_ok, "{newest_first}");
    }
}

#[test]
fn a_verdict_judged_at_an_older_main_with_the_same_rules_still_counts() {
    let script = world();
    gate_route(
        &script,
        B,
        vec![gate_check(7, "success", "T1: approved", &bound_to(5, D))],
    );
    rules_at(&script, D, "r1", "z1", "g1");
    assert!(judged(&script, &config()).gate_ok);
}

#[test]
fn any_rules_file_or_the_guard_code_changing_makes_the_verdict_stale() {
    for (delivery, zones, guard) in [("r0", "z1", "g1"), ("r1", "z0", "g1"), ("r1", "z1", "g0")] {
        let script = world();
        gate_route(
            &script,
            B,
            vec![gate_check(7, "success", "T1: approved", &bound_to(5, D))],
        );
        rules_at(&script, D, delivery, zones, guard);
        assert!(
            !judged(&script, &config()).gate_ok,
            "{delivery} {zones} {guard}"
        );
    }
}

fn why(script: &Arc<Script>, config: &Config) -> (bool, Option<String>) {
    let got = judged(script, config);
    (got.gate_ok, got.gate_why)
}

#[test]
fn a_passing_verdict_of_the_gate_app_for_this_pull_head_and_base_counts() {
    let script = world();
    gate_route(
        &script,
        B,
        vec![gate_check(7, "success", "T1: approved", &bound_to(5, A))],
    );
    let got = judged(&script, &config());
    assert!(got.gate_ok && got.gate_why.is_none());
    assert!(crate::delivery::train::ready::eligible(&got).is_ok());
    assert!(!script
        .repo_calls()
        .iter()
        .any(|(_, tail)| tail.starts_with("/contents/")));
}

#[test]
fn a_verdict_the_train_cannot_bind_says_why_it_does_not_count() {
    let mut other_app = gate_check(7, "success", "T0", &bound_to(5, A));
    other_app["app"]["slug"] = json!("github-actions");
    other_app["app"]["id"] = json!(15368);
    let mut running = gate_check(7, "success", "T1", &bound_to(5, A));
    running["status"] = json!("in_progress");
    let mut other_head = gate_check(7, "success", "T1", &bound_to(5, A));
    other_head["head_sha"] = json!(A);
    let mut no_time = gate_check(7, "success", "T1", &bound_to(5, A));
    no_time["completed_at"] = json!("2026-12-06T09:00:00.5Z");
    let mut no_id = gate_check(7, "success", "T1", &bound_to(5, A));
    no_id["id"] = Value::Null;
    let cases = [
        (vec![], "gate_verdict_missing"),
        (vec![other_app], "gate_verdict_missing"),
        (vec![running], "gate_verdict_missing"),
        (
            vec![gate_check(7, "failure", "T1", &bound_to(5, A))],
            "gate_verdict_not_passed",
        ),
        (
            vec![gate_check(7, "neutral", "T1", &bound_to(5, A))],
            "gate_verdict_not_passed",
        ),
        (
            vec![gate_check(7, "success", "T1", &bound_to(6, A))],
            "gate_verdict_for_another_pull",
        ),
        (
            vec![gate_check(7, "success", "T1", &format!("5:{A}:release"))],
            "gate_verdict_for_another_pull",
        ),
        (
            vec![gate_check(7, "success", "T1", "")],
            "gate_verdict_unreadable",
        ),
        (
            vec![gate_check(7, "success", "T1", &format!("5:{A}"))],
            "gate_verdict_unreadable",
        ),
        (
            vec![gate_check(7, "success", "T1", "5:nothex:main")],
            "gate_verdict_unreadable",
        ),
        (vec![other_head], "gate_verdict_unreadable"),
        (vec![no_time], "gate_verdict_unreadable"),
        (vec![no_id], "gate_verdict_unreadable"),
    ];
    for (rows, want) in cases {
        let script = world();
        gate_route(&script, B, rows);
        assert_eq!(
            why(&script, &config()),
            (false, Some(want.to_string())),
            "{want}"
        );
    }
}

#[test]
fn without_a_gate_app_no_verdict_is_trusted() {
    let script = world();
    gate_route(
        &script,
        B,
        vec![gate_check(7, "success", "T0", &bound_to(5, A))],
    );
    let mut c = config();
    c.delivery_app_id = None;
    c.delivery_app_key = None;
    assert_eq!(why(&script, &c), (false, Some("gate_app_not_set".into())));
}

#[test]
fn the_dropped_reviewer_app_name_does_not_pin_the_gate() {
    let script = world();
    gate_route(
        &script,
        B,
        vec![gate_check(7, "success", "T0", &bound_to(5, A))],
    );
    let mut c = config();
    c.delivery_app_id = None;
    c.delivery_app_key = None;
    c.reviewer_app = Some(format!("{GATE_APP}[bot]"));
    assert_eq!(why(&script, &c), (false, Some("gate_app_not_set".into())));
}

#[test]
fn a_gate_with_the_right_name_and_slug_from_another_app_id_is_not_a_verdict() {
    let script = world();
    let mut other = gate_check(7, "success", "T0", &bound_to(5, A));
    other["app"]["id"] = json!(9999);
    gate_route(&script, B, vec![other]);
    assert_eq!(
        why(&script, &config()),
        (false, Some("gate_verdict_missing".into()))
    );
}

#[test]
fn a_gate_from_the_pinned_app_id_counts_whatever_its_slug_says() {
    let script = world();
    let mut renamed = gate_check(7, "success", "T0", &bound_to(5, A));
    renamed["app"]["slug"] = json!("renamed-app");
    gate_route(&script, B, vec![renamed]);
    assert_eq!(why(&script, &config()), (true, None));
}

#[test]
fn a_stale_verdict_says_the_rules_changed_after_reading_both_folders_on_main() {
    let script = world();
    gate_route(
        &script,
        B,
        vec![gate_check(7, "success", "T1", &bound_to(5, D))],
    );
    rules_at(&script, D, "r0", "z1", "g1");
    assert_eq!(
        why(&script, &config()),
        (false, Some("gate_rules_changed".into()))
    );
    let reads = script
        .repo_calls()
        .iter()
        .filter(|(_, tail)| tail.starts_with("/contents/") && tail.contains(A))
        .count();
    assert_eq!(reads, 2);
}

fn commit_at(script: &Script, commit: &str) {
    script.on(
        "GET",
        &format!("/git/commits/{commit}"),
        200,
        json!({"sha": commit}),
    );
}

fn no_rules_at(script: &Script, commit: &str) {
    for folder in [".notchling", "tools/guard"] {
        script.on(
            "GET",
            &format!("/contents/{folder}?ref={commit}"),
            404,
            json!({"message": "Not Found"}),
        );
    }
}

#[test]
fn a_verdict_judged_at_a_commit_github_does_not_have_never_matches_a_main_without_rule_files() {
    let script = world();
    no_rules_at(&script, A);
    commit_at(&script, A);
    gate_route(
        &script,
        B,
        vec![gate_check(7, "success", "T1", &bound_to(5, D))],
    );
    assert_eq!(
        why(&script, &config()),
        (false, Some("gate_verdict_unreadable".into()))
    );
    assert!(script
        .repo_calls()
        .contains(&("GET".to_string(), format!("/git/commits/{D}"))));
}

#[test]
fn rule_files_missing_at_both_commits_github_has_are_the_same_rules() {
    let script = world();
    no_rules_at(&script, A);
    commit_at(&script, A);
    commit_at(&script, D);
    gate_route(
        &script,
        B,
        vec![gate_check(7, "success", "T1", &bound_to(5, D))],
    );
    assert!(judged(&script, &config()).gate_ok);
}

#[test]
fn a_commit_answer_naming_another_commit_is_not_proof_the_judged_one_exists() {
    let script = world();
    no_rules_at(&script, A);
    commit_at(&script, A);
    script.on("GET", &format!("/git/commits/{D}"), 200, json!({"sha": A}));
    gate_route(
        &script,
        B,
        vec![gate_check(7, "success", "T1", &bound_to(5, D))],
    );
    assert_eq!(
        why(&script, &config()),
        (false, Some("gate_verdict_unreadable".into()))
    );
}

#[test]
fn a_main_commit_github_no_longer_has_judges_no_pull_ready() {
    let script = world();
    no_rules_at(&script, A);
    commit_at(&script, D);
    gate_route(
        &script,
        B,
        vec![gate_check(7, "success", "T1", &bound_to(5, D))],
    );
    let got = judged(&script, &config());
    assert!(!got.gate_ok && !got.approved_at_head);
}

#[test]
fn another_pulls_newer_verdict_on_the_same_head_does_not_hide_this_pulls_pass() {
    let mut running = gate_check(8, "success", "T1", &bound_to(6, A));
    running["status"] = json!("in_progress");
    let mut no_id = gate_check(8, "success", "T1", &bound_to(6, A));
    no_id["id"] = Value::Null;
    for newer in [
        gate_check(8, "success", "T1", &format!("6:{A}:release")),
        gate_check(8, "success", "T1", &format!("5:{A}:release")),
        gate_check(8, "failure", "T1", &bound_to(6, A)),
        running,
        no_id,
    ] {
        let script = world();
        gate_route(
            &script,
            B,
            vec![
                gate_check(7, "success", "T1: approved", &bound_to(5, A)),
                newer.clone(),
            ],
        );
        assert_eq!(why(&script, &config()), (true, None), "{newer}");
    }
}

#[test]
fn another_pulls_pass_never_stands_in_for_this_pulls_own_newest_verdict() {
    let mut other_head = gate_check(8, "success", "T1", &bound_to(5, A));
    other_head["head_sha"] = json!(A);
    let mut no_id = gate_check(8, "success", "T1", "");
    no_id["id"] = Value::Null;
    let pass = gate_check(7, "success", "T1", &bound_to(5, A));
    let cases = [
        (
            vec![
                gate_check(7, "failure", "T1", &bound_to(5, A)),
                gate_check(8, "success", "T1", &bound_to(6, A)),
            ],
            "gate_verdict_not_passed",
        ),
        (
            vec![pass.clone(), gate_check(8, "success", "T1", "")],
            "gate_verdict_unreadable",
        ),
        (
            vec![
                pass.clone(),
                gate_check(8, "success", "T1", "5:nothex:main"),
            ],
            "gate_verdict_unreadable",
        ),
        (vec![pass.clone(), other_head], "gate_verdict_unreadable"),
        (vec![pass, no_id], "gate_verdict_unreadable"),
    ];
    for (rows, want) in cases {
        let script = world();
        gate_route(&script, B, rows);
        assert_eq!(
            why(&script, &config()),
            (false, Some(want.to_string())),
            "{want}"
        );
    }
}

#[test]
fn rules_missing_at_the_judged_commit_are_not_the_rules_on_main() {
    let script = world();
    commit_at(&script, D);
    gate_route(
        &script,
        B,
        vec![gate_check(7, "success", "T1", &bound_to(5, D))],
    );
    assert_eq!(
        why(&script, &config()),
        (false, Some("gate_rules_changed".into()))
    );
}

#[test]
fn a_t0_verdict_stands_in_for_a_review_but_not_for_a_veto() {
    let script = world();
    gate_route(
        &script,
        B,
        vec![gate_check(7, "success", "T0: docs only", &bound_to(5, A))],
    );
    script.on(
        "GET",
        "/pulls/5/reviews",
        200,
        json!([{"state": "CHANGES_REQUESTED", "commit_id": B,
                "user": {"login": "maint"}, "submitted_at": "2026-12-06T10:00:00Z"}]),
    );
    let got = judged(&script, &config());
    assert!(got.gate_ok && !got.approved_at_head);
}
