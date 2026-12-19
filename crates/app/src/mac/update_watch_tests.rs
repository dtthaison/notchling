use super::*;

fn version() -> String {
    "2.10.0".to_string()
}

#[test]
fn nothing_shows_without_an_update() {
    assert_eq!(look(&Button::Hidden, None), Look::Hidden);
    assert_eq!(look(&Button::Hidden, Some("no answer")), Look::Hidden);
}

#[test]
fn a_download_shows_only_a_dot() {
    let downloading = Button::Progress { version: version() };
    let Look::Dot { tip } = look(&downloading, None) else {
        panic!("a dot, not a pill");
    };
    assert_eq!(tip, t::update::downloading_tip("2.10.0"));
}

#[test]
fn a_ready_update_shows_the_restart_pill() {
    let ready = Button::Update { version: version() };
    let Look::Pill { label, tip } = look(&ready, None) else {
        panic!("a pill");
    };
    assert_eq!(label, t::update::button());
    assert!(label.starts_with("Restart to Update"), "{label}");
    assert_eq!(tip, t::update::button_tip("2.10.0"));
}

#[test]
fn a_failed_install_names_its_reason_in_the_tooltip() {
    let ready = Button::Update { version: version() };
    let Look::Pill { tip, .. } = look(&ready, Some("the new Notchling didn't answer")) else {
        panic!("a pill");
    };
    assert_eq!(tip, t::update::failed("the new Notchling didn't answer"));
    assert!(tip.contains("didn't answer"), "{tip}");
}
