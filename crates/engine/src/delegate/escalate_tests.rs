use super::*;
use crate::delegate::test_support::{rig, Rig};
use crate::tools::acp::fake::FakeSpawner as AcpFake;
use serde_json::json;

fn picks(text: &str) -> Rig {
    let rig = rig(AcpFake::new());
    let file = rig.deps.settings_file().unwrap();
    let mut store = crate::settings::Settings::open(&file).unwrap();
    store.set("costPicks", json!(text)).unwrap();
    rig
}

#[test]
fn the_next_role_up_names_the_stronger_model() {
    let rig = picks("code.claude=sonnet high; fix.claude=opus xhigh; judge.claude=fable max");
    assert_eq!(
        stronger(&rig.deps, Tool::Claude, Some("sonnet")),
        Some(("opus".into(), "xhigh".into()))
    );
}

#[test]
fn a_role_that_picks_the_same_model_is_skipped() {
    let rig = picks("fix.claude=sonnet high; judge.claude=fable max");
    assert_eq!(
        stronger(&rig.deps, Tool::Claude, Some("sonnet")),
        Some(("fable".into(), "max".into()))
    );
}

#[test]
fn a_tool_switched_off_in_the_profile_has_no_stronger_model() {
    let rig = picks("fix.claude=opus xhigh");
    let file = rig.deps.settings_file().unwrap();
    let mut store = crate::settings::Settings::open(&file).unwrap();
    store.set("costClaude", json!(false)).unwrap();
    assert_eq!(stronger(&rig.deps, Tool::Claude, Some("sonnet")), None);
}

#[test]
fn no_settings_file_means_no_stronger_model() {
    let mut rig = picks("fix.claude=opus xhigh");
    rig.deps.catalog_file = None;
    assert_eq!(stronger(&rig.deps, Tool::Claude, Some("sonnet")), None);
}

#[test]
fn an_unknown_author_has_no_stronger_model() {
    let rig = picks("fix.claude=opus xhigh; judge.claude=fable max");
    assert_eq!(stronger(&rig.deps, Tool::Claude, None), None);
}
