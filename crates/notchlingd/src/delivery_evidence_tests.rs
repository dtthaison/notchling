use super::evidence_view::{autonomy, lines};
use notchling_engine::delivery::config::{self, Config};
use notchling_engine::delivery::earned::Hold;
use notchling_engine::delivery::tier::Tier;
use serde_json::{json, Value};

fn committed() -> Config {
    config::load(Some(include_str!("../../../.notchling/delivery.json"))).config
}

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
fn the_committed_file_is_phase_three_but_ask_until_the_app_exists() {
    let config = committed();
    assert_eq!(config.phase, 3);
    assert_eq!(config.delivery_app_id, None);
    let view = autonomy(&config, &[]);
    assert_eq!(view["phase"], 3);
    assert_eq!(view["app"], false);
    assert_eq!(view["repoLevel"], "ask");
    assert_eq!(view["repoWhy"][0]["blocker"], "noApp");
    assert_eq!(view["repoWhy"].as_array().unwrap().len(), 1);
    for tier in view["tiers"].as_array().unwrap() {
        assert_eq!(tier["alone"], false);
        assert!(blockers(tier).contains(&"noApp".to_string()));
    }
}

#[test]
fn each_tier_says_which_evidence_it_has_and_lacks() {
    let view = autonomy(&committed(), &[]);
    let tiers = view["tiers"].as_array().unwrap();
    assert_eq!(tiers[0]["tier"], "T0");
    assert_eq!(
        items(&tiers[0], "missing"),
        vec!["otherReviewer", "autoRevert"]
    );
    assert!(items(&tiers[0], "have").contains(&"ciGreenOnMain".to_string()));
    assert_eq!(
        items(&tiers[1], "missing"),
        vec!["otherReviewer", "smokeOnM1", "autoRevert"]
    );
    assert!(blockers(&tiers[2]).contains(&"alwaysPerson".to_string()));
}

#[test]
fn a_held_tier_shows_needs_a_person_and_the_reset_hint() {
    let holds = [Hold {
        tier: Tier::T1,
        pull: Some(4),
        at: 1,
        by: "train".into(),
    }];
    let view = autonomy(&committed(), &holds);
    assert_eq!(view["tiers"][1]["needsPerson"], true);
    assert_eq!(view["tiers"][0]["needsPerson"], false);
    assert_eq!(view["tiers"][2]["needsPerson"], false);
    assert!(blockers(&view["tiers"][1]).contains(&"needsPerson".to_string()));
    let row = json!({"project": "octo/hello", "autonomy": view});
    let text = lines(&row).join("\n");
    assert!(
        text.contains("Autonomy from .notchling/delivery.json: Ask (phase 3)"),
        "{text}"
    );
    assert!(
        text.contains("Still Ask because: The delivery App does not exist yet"),
        "{text}"
    );
    assert!(text.contains("T2: waits for a person."), "{text}");
    assert!(text.contains("Missing evidence:"), "{text}");
    assert!(
        text.contains("notchling delivery autonomy reset --project octo/hello"),
        "{text}"
    );
}

#[test]
fn with_the_app_and_the_train_the_repo_level_is_tiered() {
    let mut config = committed();
    config.delivery_app_id = Some("42".into());
    config.delivery_app_key = Some("delivery-key".into());
    let view = autonomy(&config, &[]);
    assert_eq!(view["repoLevel"], "tiered");
    assert!(view["repoWhy"].as_array().unwrap().is_empty());
    assert_eq!(blockers(&view["tiers"][0]), vec!["evidence"]);
    let text = lines(&json!({"project": "octo/hello", "autonomy": view})).join("\n");
    assert!(!text.contains("Still Ask because"), "{text}");
    assert!(!text.contains("autonomy reset"), "{text}");
}

#[test]
fn a_row_without_a_view_prints_nothing() {
    assert!(lines(&json!({"project": "octo/hello"})).is_empty());
}
