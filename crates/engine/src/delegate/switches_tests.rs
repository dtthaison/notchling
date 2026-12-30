use super::*;
use crate::delegate::command::{models_listing, models_listing_json, run, Context};
use crate::delegate::test_support::{rig, Rig};
use crate::settings::keys::{frees_when_off, spec, DELEGATE_KEYS};
use crate::settings::{Access, Fallback};
use crate::tools::acp::fake::FakeSpawner as AcpFake;
use serde_json::{json, Value};
use std::sync::Arc;

const CODEX: &str = r#"{"models":[
  {"slug":"gpt-6-astra","priority":1,"visibility":"list","default_reasoning_level":"medium",
   "supported_reasoning_levels":[{"effort":"medium"},{"effort":"xhigh"}]},
  {"slug":"gpt-6-terra","priority":2,"visibility":"list"}]}"#;

const AGY: &str = "gemini-4-hydrogen-high\tH\ngemini-4-argon-high\tA\ngemini-4-flash-low\tF\n";

const CODEX_NOTE: &str =
    "note: Codex is off for delegated work in Settings → Delegation, so it is not picked.";

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn with_models() -> Rig {
    let mut rig = rig(AcpFake::new());
    std::fs::create_dir_all(&rig.deps.codex_home).unwrap();
    std::fs::write(rig.deps.codex_home.join("models_cache.json"), CODEX).unwrap();
    rig.deps.capture = Arc::new(|_, _| Some(AGY.to_string()));
    rig
}

fn turn(rig: &Rig, key: &str, on: bool) {
    let file = rig.deps.settings_file().unwrap();
    let mut store = crate::settings::Settings::open(&file).unwrap();
    store.set(key, json!(on)).unwrap();
}

fn listed(rig: &Rig, args: &[&str]) -> (i32, String) {
    let mut out = Vec::new();
    let code = models_listing(&words(args), &rig.deps, &mut out);
    (code, String::from_utf8(out).unwrap())
}

fn listed_json(rig: &Rig, args: &[&str]) -> (i32, Value) {
    let mut out = Vec::new();
    let code = models_listing_json(&words(args), &rig.deps, &mut out);
    (code, serde_json::from_slice(&out).unwrap())
}

#[test]
fn every_tool_is_on_until_its_switch_says_off() {
    let rig = with_models();
    let file = rig.deps.settings_file();
    for tool in TOOLS {
        assert!(!is_off(file.as_deref(), tool));
    }
    assert!(!is_off(None, Tool::Codex));
    assert!(off_tools(&rig.deps).is_empty());
    turn(&rig, "delegateCodex", false);
    assert_eq!(off_tools(&rig.deps), vec![Tool::Codex]);
    assert!(is_off(file.as_deref(), Tool::Codex));
    assert!(!is_off(file.as_deref(), Tool::Agy));
    turn(&rig, "delegateCodex", true);
    assert!(off_tools(&rig.deps).is_empty());
}

#[test]
fn all_tools_are_off_only_when_each_switch_says_so() {
    let rig = with_models();
    for key in ["delegateCodex", "delegateAgy", "delegateClaude"] {
        assert!(!all_off(&rig.deps), "{key}");
        turn(&rig, key, false);
    }
    assert!(all_off(&rig.deps));
}

#[test]
fn the_keys_default_on_ask_the_user_to_turn_on_and_free_a_turn_off() {
    for name in DELEGATE_KEYS {
        let key = spec(name).unwrap();
        assert_eq!(key.default, Fallback::Bool(true), "{name}");
        assert_eq!(key.access, Access::Ask, "{name}");
        assert!(key.accepts(&json!(false)));
        assert!(!key.accepts(&json!("off")));
        assert!(frees_when_off(name, &json!(false)), "{name}");
        assert!(!frees_when_off(name, &json!(true)), "{name}");
    }
    assert!(!frees_when_off("checkForUpdates", &json!(false)));
    assert_eq!(key_of(Tool::Codex), "delegateCodex");
    assert_eq!(key_of(Tool::Agy), "delegateAgy");
}

#[test]
fn the_switches_round_trip_through_the_settings_store() {
    let rig = with_models();
    let file = rig.deps.settings_file().unwrap();
    turn(&rig, "delegateAgy", false);
    let store = crate::settings::Settings::open(&file).unwrap();
    assert_eq!(store.get_bool("delegateAgy"), Some(false));
    assert_eq!(store.get_bool("delegateCodex"), Some(true));
    assert_eq!(store.get_bool("delegateClaude"), Some(true));
}

#[test]
fn a_job_for_a_tool_that_is_off_is_refused_and_nothing_runs() {
    let rig = rig(AcpFake::new());
    turn(&rig, "delegateAgy", false);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let ctx = Context {
        cwd: &rig.folder,
        home: Some(&rig.root),
        depth: None,
        record: None,
    };
    let code = run(
        &words(&["agy", "--json", "--", "hello"]),
        &ctx,
        rig.deps.clone(),
        &mut out,
        &mut err,
    );
    assert_eq!(code, 1);
    let value: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(value["ok"], false);
    assert_eq!(
        value["error"],
        "Antigravity is off for delegated work in Settings → Delegation."
    );
    assert!(value.get("session").is_none());
}

#[test]
fn picks_for_a_role_never_name_a_tool_that_is_off_and_a_note_says_so() {
    let rig = with_models();
    let (_, before) = listed(&rig, &["--for", "review-secrets"]);
    assert!(before.contains("codex --model"), "{before}");
    turn(&rig, "delegateCodex", false);
    let (_, text) = listed(&rig, &["--for", "review-secrets"]);
    assert!(!text.contains("codex --model"), "{text}");
    assert!(text.contains("agy --model"), "{text}");
    assert!(text.lines().any(|l| l == CODEX_NOTE), "{text}");
    let (code, text) = listed(&rig, &["--for", "review-final"]);
    assert!(!text.contains("codex --model"), "{text}");
    if code != 0 {
        assert!(text.lines().any(|l| l == CODEX_NOTE), "{text}");
    }
    let (_, json) = listed_json(&rig, &["--for", "review-secrets"]);
    let picks = json["picks"].as_array().unwrap();
    assert!(picks.iter().all(|p| p["tool"] != "codex"), "{json}");
    assert!(json["notes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|n| n == &CODEX_NOTE["note: ".len()..]));
}

#[test]
fn nothing_is_left_to_pick_when_every_tool_is_off() {
    let rig = with_models();
    turn(&rig, "delegateCodex", false);
    turn(&rig, "delegateAgy", false);
    let (code, text) = listed(&rig, &["--for", "review"]);
    assert_eq!(code, 1);
    assert!(text.starts_with("no model for review; run delegate-models"));
    assert!(text.contains("note: Antigravity is off for delegated work"));
    assert!(text.contains(CODEX_NOTE));
}

#[test]
fn the_model_listing_leaves_out_a_tool_that_is_off() {
    let rig = with_models();
    let (_, all) = listed(&rig, &[]);
    assert!(all.contains("codex (--model") && all.contains("agy (--model"));
    turn(&rig, "delegateCodex", false);
    let (code, text) = listed(&rig, &[]);
    assert_eq!(code, 0);
    assert!(!text.contains("gpt-6-astra") && !text.contains("codex (--model"));
    assert!(text.contains("agy (--model") && text.contains("gemini-4-hydrogen"));
    assert!(text.lines().any(|l| l == CODEX_NOTE), "{text}");
    let (_, only) = listed(&rig, &["codex"]);
    assert_eq!(only.trim(), CODEX_NOTE);
    let (_, agy_only) = listed(&rig, &["agy"]);
    assert!(!agy_only.contains("note:"), "{agy_only}");
}

#[test]
fn the_json_listing_marks_a_tool_that_is_off() {
    let rig = with_models();
    turn(&rig, "delegateAgy", false);
    let (code, json) = listed_json(&rig, &[]);
    assert_eq!(code, 0);
    assert_eq!(json["agy"]["off"], true);
    assert_eq!(json["agy"]["models"], json!([]));
    assert!(json["agy"]["note"]
        .as_str()
        .unwrap()
        .starts_with("Antigravity is off for delegated work"));
    assert!(json["codex"]["off"].is_null());
    assert!(!json["codex"]["models"].as_array().unwrap().is_empty());
}
