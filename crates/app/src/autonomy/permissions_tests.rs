use super::permissions::{parse, state_line, PermissionsState};
use super::wire;
use notchling_local_api::ops;
use serde_json::{json, Value};

fn listed(on: [bool; 6]) -> Value {
    let names = [
        ("issues", "Open Issues"),
        ("comment", "Comment"),
        ("push", "Push Branches"),
        ("pr", "Open Pull Requests"),
        ("merge", "Merge"),
        ("release", "Release"),
    ];
    let rows: Vec<Value> = names
        .iter()
        .zip(on)
        .map(|((name, title), on)| {
            json!({"name": name, "on": on, "title": title, "detail": format!("What {name} allows.")})
        })
        .collect();
    json!({"project": "octo/hello", "permissions": rows})
}

fn state(on: [bool; 6]) -> PermissionsState {
    let mut state = PermissionsState::default();
    state.loaded(Ok(listed(on)));
    state
}

#[test]
fn the_list_reads_into_six_switches_in_order() {
    let switches = parse(&listed([true, true, true, true, false, false])).expect("read");
    let names: Vec<&str> = switches.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        ["issues", "comment", "push", "pr", "merge", "release"]
    );
    assert!(switches[0].on && !switches[4].on);
    assert!(parse(&json!({"permissions": [{"name": "issues"}]})).is_none());
    assert!(parse(&json!({})).is_none());
}

#[test]
fn each_switch_says_its_state_in_plain_words() {
    let state = state([true, false, false, false, false, false]);
    assert_eq!(state_line(&state.switches[0]), "Open Issues: on");
    assert_eq!(state_line(&state.switches[1]), "Comment: off");
}

#[test]
fn a_press_turns_a_switch_on_through_a_card_and_off_without_one() {
    let mut state = state([true, false, false, false, false, false]);
    assert_eq!(state.begin("comment"), Some(false));
    assert!(state.begin("issues").is_none(), "busy");
    state.asked(Ok(json!({"state": "waiting"})));
    assert!(!state.busy);
    assert!(state.note.is_some());
    assert_eq!(state.begin("issues"), Some(true));
    state.turned_off(Err("no daemon".into()));
    assert_eq!(state.error.as_deref(), Some("no daemon"));
    assert!(state.begin("deploy").is_none());
}

#[test]
fn the_requests_name_the_project_and_the_switch() {
    let ask = wire::permission_ask("octo/hello", "release");
    assert_eq!(ask.op, ops::DELIVERY_PERMISSION_ASK);
    assert_eq!(ask.args["project"], "octo/hello");
    assert_eq!(ask.args["name"], "release");
    assert!(ask.args["reason"].as_str().is_some_and(|r| !r.is_empty()));
    let off = wire::permission_off("octo/hello", "push");
    assert_eq!(off.op, ops::DELIVERY_PERMISSION_OFF);
    assert!(off.args.get("reason").is_none());
    assert_eq!(
        wire::permissions("octo/hello").op,
        ops::DELIVERY_PERMISSION_LIST
    );
}
