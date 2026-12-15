use super::*;
use crate::acting_ops_tests::app;
use crate::consent_testkit::agent_caller;
use notchling_engine::bots::evals::{pick, REVIEWER, VERIFIER};
use notchling_local_api::ErrorCode;
use std::sync::mpsc;
use std::time::Duration;

const DEADLINE: Duration = Duration::from_secs(60);

fn within<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(DEADLINE)
        .expect("finished before the deadline")
}

fn failures(out: &Value) -> Vec<String> {
    out["sets"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|s| s["cases"].as_array().cloned().unwrap_or_default())
        .filter(|c| c["passed"] != json!(true))
        .map(|c| format!("{} got {}", c["id"], c["got"]))
        .collect()
}

#[test]
fn the_verifier_set_pins_todays_verdicts() {
    let out = within(|| run_sets(&pick(Some(VERIFIER), None).expect("verifier"), None));
    assert_eq!(failures(&out), Vec::<String>::new());
    assert!(out["total"].as_u64().unwrap_or(0) >= 10);
}

#[test]
fn the_reviewer_set_pins_todays_verdicts() {
    let out = within(|| run_sets(&pick(Some(REVIEWER), None).expect("reviewer"), None));
    assert_eq!(failures(&out), Vec::<String>::new());
}

#[test]
fn every_set_passes_over_its_recorded_brain_and_the_json_has_its_shape() {
    let eval = BotsEval::new();
    let out =
        within(move || eval.call(&agent_caller(), ops::BOTS_EVAL_RUN, &json!({}))).expect("run");
    assert_eq!(failures(&out), Vec::<String>::new());
    for key in ["brain", "live", "total", "passed", "failed", "ok", "sets"] {
        assert!(out.get(key).is_some(), "{key}");
    }
    assert_eq!(out["brain"], "recorded");
    assert_eq!(out["ok"], true);
    let set = &out["sets"][0];
    for key in ["bot", "skill", "passed", "total", "cases"] {
        assert!(set.get(key).is_some(), "{key}");
    }
    let case = &set["cases"][0];
    for key in ["id", "passed", "expected", "got"] {
        assert!(case.get(key).is_some(), "{key}");
    }
    let bots: Vec<&str> = out["sets"]
        .as_array()
        .expect("sets")
        .iter()
        .filter_map(|s| s["bot"].as_str())
        .collect();
    assert!(
        bots.contains(&"assistant") && bots.contains(&"verifier") && bots.contains(&"reviewer")
    );
}

#[test]
fn one_skill_runs_alone() {
    let eval = BotsEval::new();
    let out = eval
        .call(
            &agent_caller(),
            ops::BOTS_EVAL_RUN,
            &json!({"bot": "assistant", "skill": "morning-brief"}),
        )
        .expect("run");
    assert_eq!(out["sets"].as_array().map(Vec::len), Some(1));
    assert_eq!(out["sets"][0]["skill"], "morning-brief");
}

#[test]
fn an_unknown_bot_or_skill_is_a_bad_request_that_exits_2() {
    let eval = BotsEval::new();
    for args in [
        json!({"bot": "nobody"}),
        json!({"bot": "assistant", "skill": "juggle"}),
        json!({"skill": "juggle"}),
    ] {
        let e = eval
            .call(&agent_caller(), ops::BOTS_EVAL_RUN, &args)
            .expect_err("refused");
        assert_eq!(e.code, ErrorCode::BadRequest);
        let failure = crate::contract::Failure::from_api(Some(ops::BOTS_EVAL_RUN), e);
        assert_eq!(failure.exit, crate::contract::BAD_REQUEST);
    }
}

#[test]
fn no_one_can_start_a_live_run_yet() {
    let eval = BotsEval::new();
    let e = eval
        .call(&agent_caller(), ops::BOTS_EVAL_RUN, &json!({"live": true}))
        .expect_err("refused");
    assert_eq!(e.code, ErrorCode::Forbidden);
    assert_eq!(reason(&e), Some("app_only"));
    let e = eval
        .call(&app(), ops::BOTS_EVAL_RUN, &json!({"live": true}))
        .expect_err("live runs are not available yet");
    assert_eq!(e.code, ErrorCode::Forbidden);
    assert_eq!(reason(&e), Some("not_yet"));
    assert_eq!(
        e.message,
        notchling_locale::bots::assistant_eval_no_live_brain()
    );
}

fn reason(e: &ApiError) -> Option<&str> {
    e.data.as_ref().and_then(|d| d["reason"].as_str())
}
