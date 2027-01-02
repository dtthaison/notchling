use super::checks_evals_tests::{rig, Rig, SUBJECT};
use crate::git_testkit::git;
use crate::op_group::OpGroup;
use notchling_local_api::{ops, Tier};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::Ordering;

fn lane(r: &Rig) -> PathBuf {
    let project = PathBuf::from(r.project());
    git(&project, &["init", "-q", "-b", "main"]);
    git(&project, &["add", "."]);
    git(&project, &["commit", "-q", "-m", "first"]);
    let lane = r.dir.join("lane");
    let at = lane.display().to_string();
    git(&project, &["worktree", "add", "-q", "-b", "lane", &at]);
    std::fs::canonicalize(lane).unwrap()
}

fn start(r: &Rig, tier: Tier, folder: &str, eval: &str) -> Value {
    let args = json!({"path": folder, "eval": eval});
    let reply = r.call(tier, ops::CHECKS_EVALS_RUN, args);
    reply.expect("started")
}

#[test]
fn an_eval_from_a_worktree_tests_the_rule_file_the_worktree_has() {
    let r = rig("lane-files", true);
    let lane = lane(&r);
    let at = lane.display().to_string();
    std::fs::write(lane.join(SUBJECT), "Borrow only when it helps.").unwrap();
    let fresh = lane.join(".notchling/evals/fresh");
    std::fs::create_dir_all(&fresh).unwrap();
    let old = lane.join(".notchling/evals/no-borrow/eval.json");
    std::fs::copy(old, fresh.join("eval.json")).unwrap();

    let from_main = start(&r, Tier::Agent, &r.project(), "no-borrow");
    r.now.fetch_add(1, Ordering::SeqCst);
    let from_lane = start(&r, Tier::Agent, &at, "no-borrow");
    assert!(from_lane["existing"].is_null(), "{from_lane}");
    assert_ne!(from_main["run"]["evalHash"], from_lane["run"]["evalHash"]);
    assert_eq!(from_lane["run"]["project"], r.project().as_str());
    assert_eq!(from_lane["run"]["folder"], at.as_str());
    assert!(from_main["run"]["folder"].is_null(), "{from_main}");
    let again = start(&r, Tier::Agent, &at, "no-borrow");
    assert_eq!(again["existing"], true, "{again}");

    let list = r
        .call(Tier::Agent, ops::CHECKS_EVALS_LIST, json!({"path": at}))
        .unwrap();
    let ids: Vec<&str> = list["evals"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["id"].as_str())
        .collect();
    assert_eq!(ids, ["fresh", "no-borrow"], "{list}");
    assert_eq!(list["runs"].as_array().unwrap().len(), 2, "{list}");

    let run = start(&r, Tier::App, &at, "fresh")["run"]["run"].clone();
    r.wait();
    let shown = r
        .call(Tier::Agent, ops::CHECKS_EVALS_SHOW, json!({"run": run}))
        .unwrap();
    assert_eq!(shown["run"]["state"], "done", "{shown}");
}

#[test]
fn a_grade_set_approved_for_what_the_worktree_has_is_ready() {
    let r = rig("lane-grade", true);
    let lane = lane(&r);
    let set = |run: &str| {
        format!(
            r#"{{"version":1,"sets":{{"fast":{{"budgetSeconds":20,"steps":[{{"id":"ok","run":["/bin/echo","{run}"]}}]}}}}}}"#
        )
    };
    std::fs::write(lane.join(".notchling/checks.json"), set("lane")).unwrap();
    let main = PathBuf::from(r.project());
    std::fs::write(main.join(".notchling/checks.json"), set("main")).unwrap();
    let grader = r.checks.own_grader();
    assert!(grader.ready(&lane, "fast").is_err());
    let args = json!({"path": lane.display().to_string()});
    let config = r
        .checks
        .call(
            &crate::consent_testkit::app_caller(),
            ops::CHECKS_CONFIG_GET,
            &args,
        )
        .unwrap();
    let mut args = args;
    args["set"] = json!("fast");
    args["hash"] = config["sets"][0]["hash"].clone();
    r.call(Tier::App, ops::CHECKS_CONFIG_APPROVE, args).unwrap();
    assert_eq!(grader.ready(&lane, "fast"), Ok(()));
    assert!(grader.ready(&main, "fast").is_err());
}
