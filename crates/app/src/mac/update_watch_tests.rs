use super::*;

fn version() -> String {
    "2.10.0".to_string()
}

#[test]
fn nothing_shows_without_an_update() {
    assert_eq!(look(&Button::Hidden, None, Cuts::default()), Look::Hidden);
    assert_eq!(
        look(&Button::Hidden, Some("no answer"), Cuts::default()),
        Look::Hidden
    );
}

#[test]
fn a_download_shows_only_a_dot() {
    let downloading = Button::Progress { version: version() };
    let Look::Dot { tip } = look(&downloading, None, Cuts::default()) else {
        panic!("a dot, not a pill");
    };
    assert_eq!(tip, t::update::downloading_tip("2.10.0"));
}

#[test]
fn a_ready_update_shows_the_restart_pill() {
    let ready = Button::Update { version: version() };
    let Look::Pill { label, tip } = look(&ready, None, Cuts::default()) else {
        panic!("a pill");
    };
    assert_eq!(label, t::update::button());
    assert!(label.starts_with("Restart to Update"), "{label}");
    assert_eq!(tip, t::update::button_tip("2.10.0"));
}

#[test]
fn a_failed_install_names_its_reason_in_the_tooltip() {
    let ready = Button::Update { version: version() };
    let Look::Pill { tip, .. } = look(
        &ready,
        Some("the new Notchling didn't answer"),
        Cuts::default(),
    ) else {
        panic!("a pill");
    };
    assert_eq!(tip, t::update::failed("the new Notchling didn't answer"));
    assert!(tip.contains("didn't answer"), "{tip}");
}

fn cut(pauses: usize, shells: usize) -> Cuts {
    Cuts { pauses, shells }
}

#[test]
fn the_button_says_what_the_restart_cuts_off() {
    let ready = Button::Update {
        version: "2.10.0".into(),
    };
    let tip_for = |cuts| match look(&ready, None, cuts) {
        Look::Pill { tip, .. } => tip,
        other => panic!("{other:?}"),
    };
    assert_eq!(tip_for(cut(0, 0)), t::update::button_tip("2.10.0"));
    assert!(tip_for(cut(1, 0)).ends_with("1 agent is working; the restart cuts off its turn."));
    assert!(tip_for(cut(3, 0)).ends_with("3 agents are working; the restart cuts off their turns."));
    let one = "1 shell job is running; the restart stops it, and it doesn't continue.";
    let two = "2 shell jobs are running; the restart stops them, and they don't continue.";
    assert!(tip_for(cut(0, 1)).ends_with(one));
    assert!(!tip_for(cut(0, 1)).contains("agent"));
    assert!(tip_for(cut(0, 2)).ends_with(two));
    let both = tip_for(cut(1, 2));
    assert!(
        both.ends_with(&format!("the restart cuts off its turn. {two}")),
        "{both}"
    );
}

#[test]
fn an_older_daemon_that_names_no_shell_jobs_counts_none() {
    let status = serde_json::json!({"running": {
        "pauses": ["codex:a", "agy:b"], "jobs": 1, "shells": ["shell:j-1"],
    }});
    assert_eq!(Cuts::of(&status), cut(2, 1));
    let older = serde_json::json!({"running": {"pauses": ["codex:a"], "jobs": 1}});
    assert_eq!(Cuts::of(&older), cut(1, 0));
    assert_eq!(Cuts::of(&serde_json::json!({"phase": {}})), cut(0, 0));
}

#[test]
fn a_count_nobody_can_see_is_not_kept_and_so_redraws_nothing() {
    let update = || Button::Update {
        version: "2.10.0".into(),
    };
    let progress = Button::Progress {
        version: "2.10.0".into(),
    };
    let none = Cuts::default();
    assert_eq!(shown_of(update(), None, cut(3, 1)).cuts, cut(3, 1));
    assert_eq!(
        shown_of(update(), Some("busy".into()), cut(3, 1)).cuts,
        none
    );
    assert_eq!(shown_of(progress, None, cut(3, 1)).cuts, none);
    assert_eq!(shown_of(Button::Hidden, None, cut(3, 1)).cuts, none);
}

#[test]
fn a_refusal_stays_until_the_button_changes_or_a_new_reason_comes() {
    let old = || Some("busy".to_string());
    assert_eq!(kept_why(None, true, old()), old());
    assert_eq!(kept_why(None, false, old()), None);
    let new = Some("no space".to_string());
    assert_eq!(kept_why(new.clone(), true, old()), new);
}
