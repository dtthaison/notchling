use super::*;
use crate::cost_profile::render::{claude_rule, Features};
use crate::cost_profile::resolve::Available;
use crate::delegate::command::models_listing;
use crate::delegate::test_support::{rig, Rig};
use crate::tools::acp::fake::FakeSpawner as AcpFake;
use std::sync::Arc;

const CODEX: &str = r#"{"models":[
  {"slug":"gpt-6-luna","priority":1,"visibility":"list"},
  {"slug":"gpt-6-sol","priority":2,"visibility":"list"},
  {"slug":"gpt-6.3-astra","priority":3,"visibility":"list","default_reasoning_level":"medium",
   "supported_reasoning_levels":[{"effort":"medium"},{"effort":"high"},{"effort":"xhigh"}]}]}"#;

const AGY: &str = "gemini-4-hydrogen-low\tH\ngemini-4-hydrogen-medium\tH\ngemini-4-hydrogen-high\tH\ngemini-4-argon-high\tA\ngemini-4-argon-xhigh\tA\n";

fn live() -> Rig {
    let mut rig = rig(AcpFake::new());
    std::fs::create_dir_all(&rig.deps.codex_home).unwrap();
    std::fs::write(rig.deps.codex_home.join("models_cache.json"), CODEX).unwrap();
    rig.deps.capture = Arc::new(|_, _| Some(AGY.to_string()));
    rig
}

fn rendered_roles(profile: &Profile) -> Vec<String> {
    let text = claude_rule(profile, &Available::default(), Features::default());
    let mut roles: Vec<String> = Vec::new();
    for part in text.split("delegate-models --for ").skip(1) {
        let role: String = part
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect();
        if !role.is_empty() && !roles.contains(&role) {
            roles.push(role);
        }
    }
    roles
}

fn answer(rig: &Rig, role: &str) -> (i32, String) {
    let mut out = Vec::new();
    let args = vec!["--for".to_string(), role.to_string()];
    let code = models_listing(&args, &rig.deps, &mut out);
    (code, String::from_utf8(out).unwrap())
}

fn set(rig: &Rig, key: &str, value: Value) {
    let file = rig.deps.settings_file().unwrap();
    let mut store = crate::settings::Settings::open(&file).unwrap();
    store.set(key, value).unwrap();
}

#[test]
fn delegate_models_answers_for_every_role_the_rule_renders() {
    for preset in ["saver", "balanced", "quality"] {
        let rig = live();
        set(&rig, "costPreset", json!(preset));
        let file = rig.deps.settings_file().unwrap();
        let roles = rendered_roles(&Profile::load(&file));
        for want in ["read", "code", "fix", "judge", "hardest", "review"] {
            assert!(roles.iter().any(|r| r == want), "{preset}: {want}");
        }
        for role in roles {
            let (code, text) = answer(&rig, &role);
            assert_eq!(code, 0, "{preset} {role}: {text}");
            assert!(
                text.starts_with("agy --model") || text.starts_with("codex --model"),
                "{preset} {role}: {text}"
            );
        }
    }
}

#[test]
fn an_edited_pick_for_read_judge_or_hardest_wins_over_the_preset() {
    let rig = live();
    set(
        &rig,
        "costPicks",
        json!("read.agy=gemini-4-argon high; hardest.agy=gemini-4-argon high"),
    );
    assert_eq!(
        answer(&rig, "read"),
        (0, "agy --model gemini-4-argon --effort high\n".into())
    );
    assert_eq!(
        answer(&rig, "hardest"),
        (0, "agy --model gemini-4-argon --effort high\n".into())
    );
}

#[test]
fn a_role_falls_to_codex_when_antigravity_is_off() {
    let rig = live();
    set(&rig, "delegateAgy", json!(false));
    for role in ["read", "judge", "hardest"] {
        let (code, text) = answer(&rig, role);
        assert_eq!(code, 0, "{role}: {text}");
        assert!(text.starts_with("codex --model"), "{role}: {text}");
    }
}
