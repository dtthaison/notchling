use super::*;

fn version() -> String {
    "2.10.0".to_string()
}

#[test]
fn nothing_shows_without_an_update() {
    assert_eq!(look(&Button::Hidden, None, 0), Look::Hidden);
    assert_eq!(look(&Button::Hidden, Some("no answer"), 0), Look::Hidden);
}

#[test]
fn a_download_shows_only_a_dot() {
    let downloading = Button::Progress { version: version() };
    let Look::Dot { tip } = look(&downloading, None, 0) else {
        panic!("a dot, not a pill");
    };
    assert_eq!(tip, t::update::downloading_tip("2.10.0"));
}

#[test]
fn a_ready_update_shows_the_restart_pill() {
    let ready = Button::Update { version: version() };
    let Look::Pill { label, tip } = look(&ready, None, 0) else {
        panic!("a pill");
    };
    assert_eq!(label, t::update::button());
    assert!(label.starts_with("Restart to Update"), "{label}");
    assert_eq!(tip, t::update::button_tip("2.10.0"));
}

#[test]
fn a_failed_install_names_its_reason_in_the_tooltip() {
    let ready = Button::Update { version: version() };
    let Look::Pill { tip, .. } = look(&ready, Some("the new Notchling didn't answer"), 0) else {
        panic!("a pill");
    };
    assert_eq!(tip, t::update::failed("the new Notchling didn't answer"));
    assert!(tip.contains("didn't answer"), "{tip}");
}

#[test]
fn the_button_says_how_many_agents_the_restart_cuts_off() {
    let ready = Button::Update {
        version: "2.10.0".into(),
    };
    let tip_for = |pauses| match look(&ready, None, pauses) {
        Look::Pill { tip, .. } => tip,
        other => panic!("{other:?}"),
    };
    assert!(tip_for(1).ends_with("1 agent is working; the restart cuts off its turn."));
    assert!(tip_for(3).ends_with("3 agents are working; the restart cuts off their turns."));
    let status = serde_json::json!({"running": {"pauses": ["codex:a", "agy:b"], "jobs": 1}});
    assert_eq!(pauses_of(&status), 2);
    assert_eq!(pauses_of(&serde_json::json!({"phase": {}})), 0);
}
