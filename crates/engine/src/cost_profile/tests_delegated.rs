use super::action::Options;
use super::model::{parse_picks, Cell, Profile, Role};
use super::plan::ID_RULE;
use super::render::{claude_rule, Features};
use super::service::Service;
use super::tests::{avail, Fake, Rig};
use crate::catalog::{Catalog, Tool};
use crate::install::ToolRoots;
use std::sync::Arc;

fn with_picks(spec: &str) -> Profile {
    Profile {
        picks: parse_picks(spec),
        ..Profile::default()
    }
}

fn service(rig: &Rig) -> Service {
    Service {
        roots: ToolRoots {
            claude: rig.roots.claude.clone(),
            codex: rig.roots.codex.clone(),
            antigravity: rig.roots.antigravity.clone(),
        },
        data_dir: rig.data.clone(),
        catalog: Arc::new(Catalog::built_in()),
        live: Arc::new(Vec::new),
        probe: Arc::new(Fake::all()),
        codex_snapshot: None,
        roles_file: None,
    }
}

#[test]
fn the_rule_names_no_order_of_tools_and_sends_the_agent_to_delegate_models() {
    let have = avail();
    let text = claude_rule(&Profile::default(), &have, Features::default());
    assert!(text.contains(
        "- Code and fixes: run `notchling delegate-models --for code` (or `--for fix`) and take what it names."
    ));
    for order in ["Delegation order", "then Codex", "then Antigravity"] {
        assert!(!text.contains(order), "{order}");
    }
    assert!(text.contains("Antigravity can't run commands"));
    assert!(text.contains(
        "Use a notchling-builder only when delegation fails or is out of quota, and say so.\n"
    ));
}

#[test]
fn picks_never_change_the_rule_file() {
    let have = avail();
    let base = claude_rule(&Profile::default(), &have, Features::default());
    for spec in [
        "code.agy=gemini-4-carbon high; fix.agy=gemini-4-carbon high",
        "code.codex=gpt-6-sol high",
        "code.claude=opus high; fix.claude=opus xhigh",
    ] {
        let text = claude_rule(&with_picks(spec), &have, Features::default());
        let strip = |t: &str| {
            t.lines()
                .filter(|l| !l.starts_with("<!--"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        assert_eq!(strip(&text), strip(&base), "{spec}");
    }
}

#[test]
fn a_chosen_order_of_tools_is_not_written_into_the_rule() {
    let have = avail();
    let mut profile = Profile {
        delegation: vec![Tool::Codex, Tool::Antigravity],
        ..Profile::default()
    };
    let text = claude_rule(&profile, &have, Features::default());
    let plain = claude_rule(&Profile::default(), &have, Features::default());
    let bullet = |text: &str| {
        text.lines()
            .find(|line| line.starts_with("- Code and fixes:"))
            .map(str::to_string)
    };
    assert!(bullet(&text).is_some());
    assert_eq!(bullet(&text), bullet(&plain));
    profile.delegation = vec![Tool::Codex];
    let text = claude_rule(&profile, &have, Features::default());
    assert!(!text.contains("Antigravity can't run commands"));
}

#[test]
fn the_delegation_order_round_trips_through_the_stored_profile() {
    let mut profile = Profile::default();
    assert!(!profile.is_custom());
    profile.delegation = vec![Tool::Codex, Tool::Antigravity];
    assert!(profile.is_custom());
    let back = Profile::from_stored(&profile.to_stored());
    assert_eq!(back.delegation, vec![Tool::Codex, Tool::Antigravity]);
}

#[test]
fn check_marks_the_claude_rule_outdated_after_its_text_changes_until_setup_applies() {
    let rig = Rig::new("del-check").claude();
    let svc = service(&rig);
    let mut initial = Profile::default();
    initial.habit_edits.insert("parallelCap".into(), 4);
    svc.save_profile(&initial).expect("save");
    let (_, applied, err) = svc.apply(&Options::default(), 1).expect("apply");
    assert!(!applied.failed() && err.is_none());
    let before = svc.check().expect("check");
    assert!(before.iter().all(|r| r.state == "in_step"), "{before:?}");
    let mut updated = svc.profile();
    let cell = Cell::new("gemini-4-carbon", "high");
    updated.picks.insert((Role::Code, Tool::Antigravity), cell);
    svc.save_profile(&updated).expect("save");
    let after_pick = svc.check().expect("check");
    assert!(
        after_pick.iter().all(|r| r.state == "in_step"),
        "{after_pick:?}"
    );
    updated.delegation = vec![Tool::Codex];
    svc.save_profile(&updated).expect("save");
    let drifted = svc.check().expect("check");
    let rule = drifted.iter().find(|r| r.id == ID_RULE).expect("rule row");
    assert_eq!(rule.state, "outdated");
    let (_, applied, err) = svc.apply(&Options::default(), 2).expect("apply");
    assert!(!applied.failed() && err.is_none());
    let after = svc.check().expect("check");
    assert!(after.iter().all(|r| r.state == "in_step"), "{after:?}");
    let written = rig.read(&rig.rule("notchling-cost.md"));
    assert!(!written.contains("Antigravity can't run commands"));
}

#[test]
fn a_tool_off_in_settings_delegation_is_not_written_about() {
    let have = avail().with_off(vec![Tool::Codex]);
    let text = claude_rule(&Profile::default(), &have, Features::default());
    assert!(text.contains("Antigravity can't run commands"));
    assert!(!text.contains("Codex"));
    let both = avail().with_off(vec![Tool::Codex, Tool::Antigravity]);
    let text = claude_rule(&Profile::default(), &both, Features::default());
    assert!(text.contains("delegate-models --for code"));
    assert!(!text.contains("Antigravity can't run commands"));
}

#[test]
fn a_chosen_tool_keeps_its_note_whatever_settings_delegation_says() {
    let have = avail().with_off(vec![Tool::Antigravity]);
    let profile = Profile {
        delegation: vec![Tool::Codex, Tool::Antigravity],
        ..Profile::default()
    };
    let text = claude_rule(&profile, &have, Features::default());
    assert!(text.contains("Antigravity can't run commands"));
}

#[test]
fn turning_a_tool_off_makes_the_rule_out_of_date_only_when_its_text_changes() {
    let rig = Rig::new("del-off").claude();
    let svc = service(&rig);
    let (_, applied, err) = svc.apply(&Options::default(), 1).expect("apply");
    assert!(!applied.failed() && err.is_none());
    assert!(rig
        .read(&rig.rule("notchling-cost.md"))
        .contains("Antigravity can't run commands"));
    let before = svc.check().expect("check");
    assert!(before.iter().all(|r| r.state == "in_step"), "{before:?}");
    let mut store = crate::settings::Settings::open(&svc.settings_file()).expect("open");
    store
        .set("delegateCodex", serde_json::Value::from(false))
        .expect("set");
    let same = svc.check().expect("check");
    assert!(same.iter().all(|r| r.state == "in_step"), "{same:?}");
    store
        .set("delegateAgy", serde_json::Value::from(false))
        .expect("set");
    let drifted = svc.check().expect("check");
    let rule = drifted.iter().find(|r| r.id == ID_RULE).expect("rule row");
    assert_eq!(rule.state, "outdated");
    let (_, applied, err) = svc.apply(&Options::default(), 2).expect("apply");
    assert!(!applied.failed() && err.is_none());
    let written = rig.read(&rig.rule("notchling-cost.md"));
    assert!(!written.contains("Antigravity can't run commands"));
}
