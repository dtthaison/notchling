use super::fake::{host, repo, Script, A, B, C};
use super::gate_tests::{gate_check, gate_route};
use crate::delivery::config::Config;
use crate::delivery::tier::Tier;
use crate::delivery::train::gates::{GatePost, GatePull, Gates, Seen};
use crate::delivery::train::host::{Host, HostError};
use serde_json::{json, Value};
use std::sync::Arc;

fn config() -> Config {
    let mut c = Config::defaults();
    c.reviewer_app = Some("notchling-delivery[bot]".into());
    c.delivery_app_id = Some("4242".into());
    c.delivery_app_key = Some("notchling-agents".into());
    c.phase = 1;
    c
}

fn row(number: u64, head: &str, own: bool) -> Value {
    json!({
        "number": number, "draft": false,
        "head": {"sha": head, "repo": {"full_name": if own { "o/n" } else { "someone/n" }}},
        "base": {"ref": "main"},
    })
}

fn world() -> Arc<Script> {
    let script = Script::new();
    script.on(
        "GET",
        "/git/ref/heads/main",
        200,
        json!({"object": {"sha": A}}),
    );
    script
}

fn pull_of(commits: u64, head: &str) -> Value {
    json!({"commits": commits, "head": {"sha": head}})
}

fn post(number: u64, head: &str) -> GatePost {
    GatePost {
        number,
        head: head.to_string(),
        main: A.to_string(),
        branch: "main".into(),
        tier: Tier::T1,
        merge: true,
        summary: "T1 by the rules".into(),
    }
}

#[test]
fn a_waiting_gate_is_posted_in_progress_with_no_conclusion() {
    let script = world();
    script.on("POST", "/check-runs", 201, json!({"id": 9}));
    let mut waiting = post(5, B);
    waiting.merge = false;
    host(&script).post(&repo(), &waiting).unwrap();
    let body = script.bodies("POST", "/check-runs").remove(0);
    assert_eq!(body["status"], "in_progress");
    assert!(body.get("conclusion").is_none());
    assert_eq!(body["output"]["title"], "T1: waiting for evidence");
}

#[test]
fn the_open_list_is_the_main_tip_and_the_pulls_of_this_repository() {
    let script = world();
    let mut draft = row(2, C, true);
    draft["draft"] = json!(true);
    script.on(
        "GET",
        "/pulls?state=open&base=main",
        200,
        json!([row(1, B, true), draft, row(3, C, false)]),
    );
    let open = host(&script).open(&repo(), &config()).unwrap();
    assert_eq!(open.main, A);
    let got: Vec<(u64, bool)> = open.pulls.iter().map(|p| (p.number, p.draft)).collect();
    assert_eq!(got, vec![(1, false), (2, true)]);
}

#[test]
fn a_pull_with_no_gate_run_on_its_head_is_missing() {
    let script = world();
    gate_route(&script, B, vec![]);
    let pulls = [GatePull {
        number: 5,
        head: B.into(),
        draft: false,
        branch: String::new(),
        author: String::new(),
        created: None,
    }];
    let got = host(&script)
        .standing(&repo(), &config(), A, &pulls)
        .unwrap();
    assert_eq!(
        got[0].1.clone().unwrap(),
        Seen::Missing("gate_verdict_missing".into())
    );
}

#[test]
fn a_fresh_run_on_the_head_is_posted_with_its_tier() {
    let script = world();
    let mut run = gate_check(7, "success", "T0: docs only", &format!("5:{A}:main"));
    run["head_sha"] = json!(B);
    gate_route(&script, B, vec![run]);
    let pulls = [GatePull {
        number: 5,
        head: B.into(),
        draft: false,
        branch: String::new(),
        author: String::new(),
        created: None,
    }];
    let got = host(&script)
        .standing(&repo(), &config(), A, &pulls)
        .unwrap();
    assert_eq!(got[0].1.clone().unwrap(), Seen::Posted("T0".into()));
}

#[test]
fn what_the_poster_posts_is_what_the_gate_reader_accepts() {
    let script = world();
    script.on("POST", "/check-runs", 201, json!({"id": 9}));
    let host = host(&script);
    host.post(&repo(), &post(5, B)).unwrap();
    let body = script.bodies("POST", "/check-runs").remove(0);
    assert_eq!(body["name"], "delivery-gate");
    assert_eq!(body["head_sha"], B);
    assert_eq!(body["status"], "completed");
    assert_eq!(body["conclusion"], "success");
    assert_eq!(body["external_id"], format!("5:{A}:main"));
    assert!(body["output"]["title"].as_str().unwrap().starts_with("T1"));
    let mut run = gate_check(
        8,
        "success",
        body["output"]["title"].as_str().unwrap(),
        body["external_id"].as_str().unwrap(),
    );
    run["head_sha"] = json!(B);
    gate_route(&script, B, vec![run]);
    let pulls = [GatePull {
        number: 5,
        head: B.into(),
        draft: false,
        branch: String::new(),
        author: String::new(),
        created: None,
    }];
    let got = host.standing(&repo(), &config(), A, &pulls).unwrap();
    assert_eq!(got[0].1.clone().unwrap(), Seen::Posted("T1".into()));
}

#[test]
fn posting_asks_for_its_own_token_with_checks_write_and_the_train_token_does_not() {
    let script = world();
    script.on("POST", "/check-runs", 201, json!({"id": 9}));
    host(&script).post(&repo(), &post(5, B)).unwrap();
    let minted = script.minted().unwrap();
    assert_eq!(minted["permissions"]["checks"], "write");
    let train = world();
    train.on("GET", "/pulls?state=open&base=main", 200, json!([]));
    host(&train).ready(&repo(), &config()).unwrap();
    assert_eq!(train.minted().unwrap()["permissions"]["checks"], "read");
}

#[test]
fn a_bad_post_is_refused_before_anything_is_sent() {
    let script = world();
    let host = host(&script);
    let mut bad = post(5, B);
    bad.head = "nope".into();
    assert!(matches!(
        host.post(&repo(), &bad),
        Err(HostError::Refused(_))
    ));
    assert!(matches!(
        host.post(&repo(), &post(0, B)),
        Err(HostError::Refused(_))
    ));
    assert!(script.bodies("POST", "/check-runs").is_empty());
}

#[test]
fn a_refusing_host_is_a_refusal() {
    let script = world();
    script.on("POST", "/check-runs", 403, json!({}));
    assert!(matches!(
        host(&script).post(&repo(), &post(5, B)),
        Err(HostError::Refused(_))
    ));
}

#[test]
fn changes_read_the_commit_count_and_files_and_say_when_the_list_was_cut() {
    let script = world();
    script.on("GET", "/pulls/5", 200, pull_of(2, B));
    script.on(
        "GET",
        "/pulls/5/files",
        200,
        json!([
            {"filename": "a.rs", "additions": 3, "deletions": 1, "status": "added"},
            {"filename": "b.rs", "additions": 1, "deletions": 0, "status": "renamed", "previous_filename": "c.rs"},
        ]),
    );
    let got = host(&script).changes(&repo(), 5, B).unwrap();
    assert_eq!(got.commits, 2);
    assert!(!got.cut);
    assert_eq!(got.files.len(), 2);
    assert!(got.files[0].added && got.files[0].lines == 4);
    assert_eq!(got.files[1].previous.as_deref(), Some("c.rs"));
    let many: Vec<Value> = (0..300)
        .map(|n| json!({"filename": format!("f{n}"), "additions": 1, "deletions": 0, "status": "modified"}))
        .collect();
    script.on("GET", "/pulls/5/files", 200, json!(many));
    assert!(host(&script).changes(&repo(), 5, B).unwrap().cut);
}

#[test]
fn changes_mark_a_removed_file_and_a_patch_that_weakens_a_test() {
    let script = world();
    script.on("GET", "/pulls/5", 200, pull_of(1, B));
    script.on(
        "GET",
        "/pulls/5/files",
        200,
        json!([
            {"filename": "a_tests.rs", "additions": 0, "deletions": 9, "status": "removed"},
            {"filename": "b_tests.rs", "additions": 1, "deletions": 0, "status": "modified", "patch": "@@\n+#[ignore]\n"},
            {"filename": "c_tests.rs", "additions": 1, "deletions": 1, "status": "modified", "patch": "@@\n-assert_eq!(1, 1);\n+assert_eq!(1, 2);\n"},
        ]),
    );
    let got = host(&script).changes(&repo(), 5, B).unwrap();
    assert!(got.files[0].removed && !got.files[0].weakened);
    assert!(got.files[1].weakened && !got.files[1].removed);
    assert!(!got.files[2].weakened);
}

#[test]
fn files_read_after_the_head_moved_are_not_the_judged_heads_files() {
    let script = world();
    script.on("GET", "/pulls/5", 200, pull_of(1, C));
    script.on(
        "GET",
        "/pulls/5/files",
        200,
        json!([{"filename": "a.rs", "additions": 1, "deletions": 0, "status": "modified"}]),
    );
    assert!(matches!(
        host(&script).changes(&repo(), 5, B),
        Err(HostError::Unavailable(_))
    ));
    script.on("GET", "/pulls/5", 200, json!({"commits": 1}));
    assert!(host(&script).changes(&repo(), 5, B).is_err());
}

#[test]
fn an_open_pull_carries_its_branch_and_author() {
    let script = world();
    let mut named = row(1, B, true);
    named["head"]["ref"] = json!("agent/528-evidence");
    named["user"] = json!({"login": "notchling-agents[bot]"});
    script.on(
        "GET",
        "/pulls?state=open&base=main",
        200,
        json!([named, row(2, C, true)]),
    );
    let open = host(&script).open(&repo(), &config()).unwrap();
    assert_eq!(open.pulls[0].branch, "agent/528-evidence");
    assert_eq!(open.pulls[0].author, "notchling-agents[bot]");
    assert_eq!(open.pulls[1].branch, "");
    assert_eq!(open.pulls[1].author, "");
}
