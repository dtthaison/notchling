use super::*;
use crate::delegate::role_models::find;
use crate::delegate::test_support::{rig, Rig};
use crate::settings::Settings;
use crate::tools::acp::fake::FakeSpawner as AcpFake;
use serde_json::{json, Value};
use std::sync::Arc;

const AGY: &str = "gemini-4-hydrogen-high\tH\ngemini-4-argon-high\tA\n";

fn set(rig: &Rig, key: &str, value: Value) {
    let file = rig.deps.settings_file().expect("a settings file");
    let mut store = Settings::open(&file).expect("settings");
    store.set(key, value).expect("saved");
}

fn setup() -> Rig {
    let mut rig = rig(AcpFake::new());
    rig.deps.agy_binary = Some("agy".into());
    rig.deps.capture = Arc::new(|_, _| Some(AGY.to_string()));
    set(&rig, "delegateClaudeAccounts", json!(["a"]));
    rig
}

fn tools_of(picks: &[(String, String, String)]) -> Vec<Option<Tool>> {
    picks.iter().map(|pick| Tool::from_name(&pick.0)).collect()
}

#[test]
fn a_tool_the_order_passes_over_still_answers_for_itself() {
    let rig = setup();
    let roles = Roles::load(None);
    let ordered = find("review", &roles, &rig.deps).picks;
    assert!(!ordered.is_empty());
    assert!(!tools_of(&ordered).contains(&Some(Tool::Claude)));
    for tool in [Tool::Agy, Tool::Claude] {
        let own = of_tool("review", &roles, &rig.deps, tool);
        assert!(!own.is_empty(), "{tool:?}");
        assert!(tools_of(&own).iter().all(|t| *t == Some(tool)), "{own:?}");
    }
}

#[test]
fn a_tool_switched_off_for_delegated_work_has_no_model() {
    let rig = setup();
    set(&rig, "delegateClaude", json!(false));
    let own = of_tool("review", &Roles::load(None), &rig.deps, Tool::Claude);
    assert!(own.is_empty(), "{own:?}");
}
