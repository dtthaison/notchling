use super::models_for;
use super::quota_tests::{codex, pick, put, room, set, setup, AGY};
use crate::catalog::roles::Roles;
use crate::delegate::command::{models_listing, models_listing_json};
use crate::delegate::options::Tool;
use crate::delegate::pool::{Pool, PoolAccount};
use crate::delegate::test_support::Rig;
use crate::providers::usage::Reached;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Instant;

const REVIEW_ROLES: [&str; 4] = ["review", "review-final", "review-secrets", "spec-check"];
const SWITCH_ON: &str =
    "Turn on Codex, Antigravity or a Claude account for delegated work in Settings → Delegation.";
const BECAUSE: &str = "Claude reviews because the other tools can't.";
const FINAL_RULE: &str = "Final and secrets reviews try Opus first.";
const COST_OFF: &str =
    "Claude is off in the Cost Profile. Turn it on in Settings → Models & Costs.";
const ALL_WROTE: &str = "Every Claude model wrote this code, so none of them can review it.";

fn writes_too(writer: &str, first: &str) -> String {
    format!("The Cost Profile also writes code with {writer}, so {first} goes first.")
}

struct Fake(Vec<PoolAccount>);

impl Pool for Fake {
    fn accounts(&self, tool: Tool, _: Instant) -> Vec<PoolAccount> {
        match tool {
            Tool::Claude => self.0.clone(),
            _ => Vec::new(),
        }
    }
}

fn account(used: f64) -> PoolAccount {
    PoolAccount {
        id: "a".into(),
        label: "a@example.invalid".into(),
        reachable: true,
        session: Some(used),
        week: Some(used),
        ..PoolAccount::default()
    }
}

fn store(rig: &Rig, key: &str, value: Value) {
    let file = rig.deps.settings_file().unwrap();
    crate::settings::Settings::open(&file)
        .unwrap()
        .set(key, value)
        .unwrap();
}

fn claude_on(used: f64) -> Rig {
    let mut rig = setup();
    rig.deps.pool = Some(Arc::new(Fake(vec![account(used)])));
    store(&rig, "delegateClaudeAccounts", json!(["a"]));
    put(&rig, "antigravity", &room());
    put(&rig, "codex", &codex(None));
    rig
}

fn others_off(rig: &Rig) {
    store(rig, "delegateCodex", json!(false));
    store(rig, "delegateAgy", json!(false));
}

fn listed(rig: &Rig, role: &str) -> (i32, String) {
    let args = vec!["--for".to_string(), role.to_string()];
    let mut out = Vec::new();
    let code = models_listing(&args, &rig.deps, &mut out);
    (code, String::from_utf8(out).unwrap())
}

fn found(rig: &Rig, role: &str) -> (i32, Value) {
    let args = vec!["--for".to_string(), role.to_string()];
    let mut out = Vec::new();
    let code = models_listing_json(&args, &rig.deps, &mut out);
    (code, serde_json::from_slice(&out).unwrap())
}

fn models(v: &Value) -> Vec<(String, String, String)> {
    v["picks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            let text = |key: &str| p[key].as_str().unwrap_or_default().to_string();
            (text("tool"), text("model"), text("account"))
        })
        .collect()
}

fn claude(model: &str) -> Vec<(String, String, String)> {
    vec![("claude".to_string(), model.to_string(), "a".to_string())]
}

fn notes(v: &Value) -> Vec<&str> {
    v["notes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect()
}

#[test]
fn with_codex_and_antigravity_off_every_review_role_goes_to_a_claude_account() {
    let rig = claude_on(10.0);
    others_off(&rig);
    for role in REVIEW_ROLES {
        let (code, v) = found(&rig, role);
        assert_eq!(code, 0, "{role}: {v}");
        assert_eq!(models(&v), claude("opus"), "{role}: {v}");
        assert_eq!(v["picks"][0]["effort"], "high", "{role}: {v}");
        assert_eq!(v.get("error"), None, "{role}: {v}");
        let said = format!("{BECAUSE} Code written by Opus goes to Sonnet instead.");
        assert!(notes(&v).contains(&said.as_str()), "{role}: {v}");
        let rule = match role {
            "review-final" | "review-secrets" => FINAL_RULE.to_string(),
            _ => writes_too("Sonnet", "Opus"),
        };
        assert!(notes(&v).contains(&rule.as_str()), "{role}: {v}");
    }
    let (code, text) = listed(&rig, "review");
    assert_eq!(code, 0, "{text}");
    assert!(
        text.starts_with("claude --model opus --effort high --account a\n"),
        "{text}"
    );
}

#[test]
fn the_cost_profiles_review_cell_comes_first_and_the_other_model_is_named_for_its_code() {
    let rig = claude_on(10.0);
    others_off(&rig);
    store(&rig, "costPicks", json!("review.claude=opus high"));
    let (code, v) = found(&rig, "review");
    assert_eq!(code, 0, "{v}");
    assert_eq!(models(&v), claude("opus"), "{v}");
    let said = format!("{BECAUSE} Code written by Opus goes to Sonnet instead.");
    assert!(notes(&v).contains(&said.as_str()), "{v}");
}

#[test]
fn a_review_skips_the_claude_model_that_wrote_the_code() {
    let rig = claude_on(10.0);
    others_off(&rig);
    let roles = Roles::load(rig.deps.catalog_file.as_deref());
    let by = |authors: &[&str]| {
        let authors: Vec<String> = authors.iter().map(|a| a.to_string()).collect();
        let mut out = Vec::new();
        let code = models_for("review", true, &roles, &rig.deps, &authors, &mut out);
        let v: Value = serde_json::from_slice(&out).unwrap();
        (code, v)
    };
    for (author, reviewer) in [
        ("sonnet", "opus"),
        ("claude-sonnet-5-6", "opus"),
        ("opus", "sonnet"),
        ("claude-opus-5-5", "sonnet"),
        ("gpt-6-astra", "opus"),
    ] {
        let (code, v) = by(&[author]);
        assert_eq!(code, 0, "{author}: {v}");
        assert_eq!(models(&v), claude(reviewer), "{author}: {v}");
        assert!(notes(&v).contains(&BECAUSE), "{author}: {v}");
    }
    let (code, v) = by(&["claude-sonnet-5-6", "claude-opus-5-5"]);
    assert_eq!(code, 1, "{v}");
    assert_eq!(v["picks"], json!([]), "{v}");
    assert_eq!(
        v["error"],
        format!("no model for review; run delegate-models. {ALL_WROTE}"),
        "{v}"
    );
}

#[test]
fn a_review_model_that_also_writes_code_gives_way_to_the_other_one() {
    for (picks, first, effort, rule) in [
        (
            "review.claude=opus xhigh; code.claude=opus high",
            "sonnet",
            "high",
            Some(writes_too("Opus", "Sonnet")),
        ),
        (
            "review.claude=haiku high; code.claude=haiku high",
            "opus",
            "high",
            Some(writes_too("Haiku", "Opus")),
        ),
        (
            "review.claude=sonnet medium; code.claude=opus high",
            "sonnet",
            "medium",
            None,
        ),
    ] {
        for role in ["review", "spec-check"] {
            let rig = claude_on(10.0);
            others_off(&rig);
            store(&rig, "costPicks", json!(picks));
            let (code, v) = found(&rig, role);
            assert_eq!(code, 0, "{picks} {role}: {v}");
            assert_eq!(models(&v), claude(first), "{picks} {role}: {v}");
            assert_eq!(v["picks"][0]["effort"], effort, "{picks} {role}: {v}");
            let said = notes(&v).iter().any(|n| n.contains("also writes code"));
            assert_eq!(said, rule.is_some(), "{picks} {role}: {v}");
            if let Some(rule) = &rule {
                assert!(notes(&v).contains(&rule.as_str()), "{picks} {role}: {v}");
            }
        }
    }
}

#[test]
fn final_and_secrets_reviews_try_opus_then_the_profiles_review_model() {
    let rig = claude_on(10.0);
    others_off(&rig);
    store(&rig, "costPicks", json!("review.claude=haiku medium"));
    let roles = Roles::load(rig.deps.catalog_file.as_deref());
    for role in ["review-final", "review-secrets"] {
        let (code, v) = found(&rig, role);
        assert_eq!(code, 0, "{role}: {v}");
        assert_eq!(models(&v), claude("opus"), "{role}: {v}");
        assert!(notes(&v).contains(&FINAL_RULE), "{role}: {v}");
        let authors = vec!["claude-opus-5-5".to_string()];
        let mut out = Vec::new();
        let code = models_for(role, true, &roles, &rig.deps, &authors, &mut out);
        let v: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(code, 0, "{role}: {v}");
        assert_eq!(models(&v), claude("haiku"), "{role}: {v}");
        assert!(!notes(&v).contains(&FINAL_RULE), "{role}: {v}");
    }
}

#[test]
fn final_and_secrets_reviews_keep_off_the_models_that_write_code_and_fixes() {
    for (picks, first, rule) in [
        (
            "code.claude=opus high",
            "sonnet",
            writes_too("Opus", "Sonnet"),
        ),
        (
            "code.claude=opus high; fix.claude=opus high",
            "sonnet",
            writes_too("Opus", "Sonnet"),
        ),
        (
            "code.claude=haiku high; fix.claude=opus high",
            "sonnet",
            writes_too("Opus", "Sonnet"),
        ),
        (
            "review.claude=haiku high; code.claude=opus high",
            "haiku",
            writes_too("Opus", "Haiku"),
        ),
        (
            "code.claude=sonnet xhigh; fix.claude=opus high",
            "opus",
            FINAL_RULE.to_string(),
        ),
    ] {
        for role in ["review-final", "review-secrets"] {
            let rig = claude_on(10.0);
            others_off(&rig);
            store(&rig, "costPicks", json!(picks));
            let (code, v) = found(&rig, role);
            assert_eq!(code, 0, "{picks} {role}: {v}");
            assert_eq!(models(&v), claude(first), "{picks} {role}: {v}");
            assert!(notes(&v).contains(&rule.as_str()), "{picks} {role}: {v}");
        }
    }
}

#[test]
fn claude_off_in_the_cost_profile_says_so_instead_of_asking_for_an_account() {
    let rig = claude_on(10.0);
    others_off(&rig);
    store(&rig, "costClaude", json!(false));
    let (code, v) = found(&rig, "review");
    assert_eq!(code, 1, "{v}");
    assert_eq!(
        v["error"],
        format!("no model for review; run delegate-models. {COST_OFF}"),
        "{v}"
    );
}

#[test]
fn a_role_with_a_saved_agent_endpoint_pick_does_not_fall_back_to_claude() {
    let rig = claude_on(10.0);
    others_off(&rig);
    let catalog = rig.deps.catalog_file.clone().unwrap();
    std::fs::write(
        &catalog,
        r#"{"agent":{"roles":{"review":{"endpoint":"local","model":"qwen-3"}}}}"#,
    )
    .unwrap();
    let endpoints = catalog.with_file_name("agent-endpoints.json");
    std::fs::write(&endpoints, r#"{"endpoints":[{"name":"local"}]}"#).unwrap();
    let (code, v) = found(&rig, "review");
    assert_eq!(code, 0, "{v}");
    assert_eq!(models(&v).len(), 1, "{v}");
    assert_eq!(models(&v)[0].1, "qwen-3", "{v}");
    assert!(!v.to_string().contains("Claude reviews"), "{v}");
    std::fs::write(&endpoints, r#"{"endpoints":[]}"#).unwrap();
    let (code, v) = found(&rig, "review");
    assert_eq!(code, 0, "{v}");
    assert_eq!(models(&v), claude("opus"), "{v}");
}

#[test]
fn a_usable_marked_pick_stays_and_claude_is_not_named() {
    let rig = claude_on(10.0);
    assert_eq!(
        pick(&rig, "review"),
        "agy --model gemini-4-hydrogen --effort high\n"
    );
    store(&rig, "delegateAgy", json!(false));
    let (code, v) = found(&rig, "review-final");
    assert_eq!(code, 0, "{v}");
    assert_eq!(models(&v).len(), 1, "{v}");
    assert_eq!(models(&v)[0].0, "codex", "{v}");
    assert!(!v.to_string().contains("Claude reviews"), "{v}");
}

#[test]
fn marked_picks_with_no_room_give_way_to_claude_and_say_why_they_were_passed_over() {
    let rig = claude_on(10.0);
    let mut full = room();
    set(&mut full, "Gemini Models", "Week", 100.0);
    put(&rig, "antigravity", &full);
    put(&rig, "codex", &codex(Some(Reached::Credits)));
    let (code, v) = found(&rig, "review");
    assert_eq!(code, 0, "{v}");
    assert_eq!(models(&v), claude("opus"), "{v}");
    assert!(
        notes(&v)
            .iter()
            .any(|n| n.starts_with("gemini-4-hydrogen:")),
        "{v}"
    );
}

#[test]
fn marked_models_that_are_gone_give_way_to_claude() {
    let mut rig = claude_on(10.0);
    rig.deps.capture = Arc::new(|_, _| None);
    store(&rig, "delegateCodex", json!(false));
    let (code, v) = found(&rig, "review");
    assert_eq!(code, 0, "{v}");
    assert_eq!(models(&v), claude("opus"), "{v}");
}

#[test]
fn with_no_claude_account_on_the_message_says_what_to_switch_on() {
    let rig = claude_on(10.0);
    others_off(&rig);
    store(&rig, "delegateClaudeAccounts", json!([]));
    for role in REVIEW_ROLES {
        let (code, v) = found(&rig, role);
        assert_eq!(code, 1, "{role}: {v}");
        assert_eq!(
            v["error"],
            format!("no model for {role}; run delegate-models. {SWITCH_ON}"),
            "{v}"
        );
        assert_eq!(v["picks"], json!([]), "{v}");
    }
}

#[test]
fn claude_off_for_delegated_work_is_not_used_for_a_review() {
    let rig = claude_on(10.0);
    others_off(&rig);
    store(&rig, "delegateClaude", json!(false));
    let (code, v) = found(&rig, "review");
    assert_eq!(code, 1, "{v}");
    assert_eq!(
        v["error"],
        format!("no model for review; run delegate-models. {SWITCH_ON}")
    );
}

#[test]
fn a_claude_account_with_no_room_is_named_in_the_notes_and_nothing_is_asked_to_be_switched_on() {
    let rig = claude_on(100.0);
    others_off(&rig);
    let (code, v) = found(&rig, "review");
    assert_eq!(code, 1, "{v}");
    assert_eq!(v["error"], "no model for review; run delegate-models");
    assert!(notes(&v).iter().any(|n| n.starts_with("sonnet:")), "{v}");
}

#[test]
fn a_role_that_is_not_a_review_does_not_fall_back() {
    let rig = claude_on(10.0);
    others_off(&rig);
    std::fs::write(
        rig.deps.catalog_file.clone().unwrap(),
        r#"{"antigravity":{"picks":[{"model":"gemini-4-neon","effort":"high","roles":["poetry"]}]}}"#,
    )
    .unwrap();
    let (code, v) = found(&rig, "poetry");
    assert_eq!(code, 1, "{v}");
    assert_eq!(v["error"], "no model for poetry; run delegate-models");
}

#[test]
fn a_claude_step_never_brings_another_tools_models_along_as_claudes() {
    let mut rig = claude_on(10.0);
    rig.deps.capture = Arc::new(|_, _| Some(format!("{AGY}gemini-4-neon-high\tN\n")));
    let seat = |model: &str| {
        format!(
            r#"{{"model":"{model}","effort":"high","roles":["review-final"],"then":{{"review-final":[{{"tool":"claude","model":"opus","effort":"high"}}]}}}}"#
        )
    };
    std::fs::write(
        rig.deps.catalog_file.clone().unwrap(),
        format!(
            r#"{{"antigravity":{{"picks":[{},{}]}}}}"#,
            seat("gemini-4-argon"),
            seat("gemini-4-neon")
        ),
    )
    .unwrap();
    let mut full = room();
    set(&mut full, "Gemini Models", "Week", 100.0);
    set(&mut full, "Gemini 4 Argon", "Week", 100.0);
    put(&rig, "antigravity", &full);
    let (_, v) = found(&rig, "review-final");
    let claudes: Vec<String> = models(&v)
        .into_iter()
        .filter(|(tool, _, _)| tool == "claude")
        .map(|(_, model, _)| model)
        .collect();
    assert_eq!(claudes, ["opus"], "{v}");
}

#[test]
fn a_ladder_in_the_catalog_file_may_step_to_claude() {
    let rig = claude_on(10.0);
    std::fs::write(
        rig.deps.catalog_file.clone().unwrap(),
        r#"{"antigravity":{"picks":[{"model":"gemini-4-hydrogen","effort":"high","roles":["review"],
          "then":{"review":[{"tool":"claude","model":"opus","effort":"high"}]}}]}}"#,
    )
    .unwrap();
    let mut full = room();
    set(&mut full, "Gemini Models", "Week", 100.0);
    put(&rig, "antigravity", &full);
    let (code, v) = found(&rig, "review");
    assert_eq!(code, 0, "{v}");
    assert_eq!(models(&v), claude("opus"), "{v}");
}
