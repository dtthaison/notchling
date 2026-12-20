use super::evidence_view::{autonomy, autonomy_reply, lines};
use notchling_engine::delivery::autonomy::Conditions;
use notchling_engine::delivery::config::{self, Config};
use serde_json::{json, Value};

fn committed() -> Config {
    config::load(Some(include_str!("../../../../.notchling/delivery.json"))).config
}

const MET: Conditions = Conditions {
    gate_pinned: true,
    merge_switch_on: true,
    shadow_compared: true,
};

fn blockers(tier: &Value) -> Vec<String> {
    tier["blockers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["blocker"].as_str().unwrap().to_string())
        .collect()
}

fn items(tier: &Value, field: &str) -> Vec<String> {
    tier[field]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["item"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn the_committed_file_is_phase_three_but_ask_until_the_point_five_conditions_are_met() {
    let config = committed();
    assert_eq!(config.phase, 3);
    let view = autonomy(&config, &Conditions::default());
    assert_eq!(view["phase"], 3);
    assert_eq!(view["repoLevel"], "ask");
    let why: Vec<String> = view["repoWhy"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["blocker"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(why, vec!["gatePinned", "mergeSwitchOn", "shadowCompared"]);
    for tier in view["tiers"].as_array().unwrap() {
        assert_eq!(tier["alone"], false);
        assert!(blockers(tier).contains(&"mergeSwitchOn".to_string()));
    }
}

#[test]
fn each_tier_says_which_evidence_it_has_and_lacks() {
    let view = autonomy(&committed(), &Conditions::default());
    let tiers = view["tiers"].as_array().unwrap();
    assert_eq!(tiers[0]["tier"], "T0");
    let all = vec![
        "ciGreenOnMain",
        "otherReviewer",
        "verifierRepro",
        "smokeOnM1",
        "mergeQueue",
        "autoRevert",
        "verifiedIssue",
        "betaFirst",
        "caps",
    ];
    for tier in tiers {
        let have = items(tier, "have");
        for item in ["ciGreenOnMain", "verifierRepro", "mergeQueue"] {
            assert!(!have.contains(&item.to_string()), "{item}");
        }
    }
    assert_eq!(
        items(&tiers[0], "missing"),
        all.iter()
            .filter(|i| **i != "smokeOnM1")
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
    );
    assert_eq!(items(&tiers[1], "missing"), all);
    assert!(blockers(&tiers[2]).contains(&"alwaysPerson".to_string()));
}

#[test]
fn status_names_each_missing_condition() {
    let view = autonomy(&committed(), &Conditions::default());
    let text = lines(&json!({"project": "octo/hello", "autonomy": view})).join("\n");
    assert!(
        text.contains("Autonomy from .notchling/delivery.json: Ask (phase 3)"),
        "{text}"
    );
    assert!(text.contains("Still Ask because: The delivery-gate check is not pinned to your GitHub App yet. The merge switch is off. The shadow week has not been compared yet."), "{text}");
    assert!(text.contains("T2: waits for a person."), "{text}");
    assert!(text.contains("Missing evidence:"), "{text}");
    assert!(!text.contains("delivery App"), "{text}");
}

#[test]
fn with_every_condition_met_the_repo_level_is_tiered() {
    let mut config = committed();
    config.delivery_app_id = None;
    let view = autonomy(&config, &MET);
    assert_eq!(view["repoLevel"], "tiered");
    assert!(view["repoWhy"].as_array().unwrap().is_empty());
    assert_eq!(blockers(&view["tiers"][0]), vec!["evidence"]);
    let text = lines(&json!({"project": "octo/hello", "autonomy": view})).join("\n");
    assert!(!text.contains("Still Ask because"), "{text}");
}

#[test]
fn a_revert_reply_says_the_level_it_dropped_to() {
    let change = json!({"project": "octo/hello", "pr": 12, "from": "tiered", "to": "ask"});
    let done = autonomy_reply(&json!({"recorded": true, "change": change}));
    assert_eq!(
        done,
        "Revert of #12 recorded: octo/hello went from Tiered to Ask until you raise it again."
    );
    let dry = autonomy_reply(&json!({"dryRun": true, "change": change}));
    assert!(dry.contains("from Tiered to Ask"), "{dry}");
    let same = json!({"project": "octo/hello", "pr": 3, "from": "ask", "to": "ask"});
    assert_eq!(
        autonomy_reply(&json!({"recorded": true, "change": same})),
        "Revert of #3 recorded: octo/hello is already at Ask."
    );
}

#[test]
fn a_row_without_a_view_prints_nothing() {
    assert!(lines(&json!({"project": "octo/hello"})).is_empty());
}
