use super::merge::{
    disagreement_line, length_line, maintainer_line, numbers_line, parse, state_line, MergeState,
};
use super::model::AutonomyModel;
use super::wire;
use notchling_local_api::ops;
use serde_json::{json, Value};

fn status(on: bool, can: bool, compared: bool) -> Value {
    let missing = if can {
        json!([])
    } else {
        json!([
            {"condition": "gatePinned", "text": "The delivery-gate check is not pinned to your GitHub App yet."},
            {"condition": "shadowCompared", "text": "The shadow week has not been compared yet."}
        ])
    };
    json!({
        "on": on,
        "canTurnOn": can,
        "missing": missing,
        "shadow": {
            "project": "all",
            "days": 9,
            "minDays": 7,
            "compared": compared,
            "counts": {"seen": 6, "wouldMerge": 2, "wouldNot": 4, "merged": 3, "closed": 1,
                "open": 2, "agree": 2, "disagree": 2},
            "disagreements": [
                {"project": "octo/hello", "pull": 12, "wouldMerge": true, "because": [], "end": "closed"},
                {"project": "octo/hello", "pull": 15, "wouldMerge": false,
                    "because": ["Reviewer approved", "Smoke test on m1"], "end": "merged"}
            ]
        }
    })
}

fn state(on: bool, can: bool) -> MergeState {
    let mut state = MergeState::default();
    state.loaded(Ok(status(on, can, can)));
    state
}

#[test]
fn the_status_reads_into_the_switch_the_numbers_and_the_missing_conditions() {
    let read = parse(&status(false, false, false)).expect("read");
    assert!(!read.on);
    assert!(!read.can_turn_on);
    assert_eq!(read.missing.len(), 2);
    assert_eq!((read.days, read.min_days, read.seen), (9, 7, 6));
    assert_eq!((read.would_merge, read.would_not), (2, 4));
    assert_eq!((read.agree, read.disagree), (2, 2));
    assert_eq!(read.disagreements.len(), 2);
    assert!(parse(&json!({"shadow": {}})).is_none());
}

#[test]
fn both_levels_are_read_from_the_record() {
    let mut reply = status(false, false, false);
    reply["shadow"]["full"] = json!({
        "compared": true,
        "counts": {"seen": 6, "wouldMerge": 5, "wouldNot": 1, "merged": 3, "closed": 1,
            "open": 2, "agree": 3, "disagree": 1},
        "disagreements": [{"project": "octo/hello", "pull": 12, "wouldMerge": true,
            "because": [], "end": "closed"}],
    });
    let read = parse(&reply).expect("read");
    let full = read.full.as_deref().expect("full");
    assert_eq!((read.would_merge, full.would_merge), (2, 5));
    assert_eq!((full.days, full.min_days), (9, 7));
    assert_eq!(full.disagreements.len(), 1);
    assert!(full.compared && !read.compared);
}

#[test]
fn the_lines_say_the_numbers_in_plain_words() {
    let read = parse(&status(false, false, false)).unwrap();
    assert_eq!(
        numbers_line(&read),
        "9 days recorded: 6 pull requests seen, 2 would have merged, 4 would not."
    );
    assert_eq!(
        maintainer_line(&read),
        "The maintainer merged 3, closed 1 and has 2 open: 2 agree, 2 disagree."
    );
    assert_eq!(
        length_line(&read),
        "Not long enough to compare yet (7 days at least)."
    );
    let long = parse(&status(false, true, true)).unwrap();
    assert_eq!(
        length_line(&long),
        "Long enough to compare (7 days at least)."
    );
    assert!(state_line(&read).contains("off"));
    assert!(state_line(&parse(&status(true, true, true)).unwrap()).contains("on"));
}

#[test]
fn every_disagreement_is_listed_with_what_the_check_and_the_maintainer_did() {
    let read = parse(&status(false, true, true)).unwrap();
    assert_eq!(
        disagreement_line(&read.disagreements[0]),
        "octo/hello #12: would merge; the maintainer closed"
    );
    assert_eq!(
        disagreement_line(&read.disagreements[1]),
        "octo/hello #15: would not, because: Reviewer approved, Smoke test on m1; the maintainer merged"
    );
}

#[test]
fn ask_is_open_only_when_off_and_nothing_is_missing_and_turn_off_only_when_on() {
    assert!(!MergeState::default().can_ask());
    assert!(!state(false, false).can_ask());
    assert!(state(false, true).can_ask());
    assert!(!state(true, true).can_ask());
    assert!(!state(false, true).can_turn_off());
    assert!(state(true, true).can_turn_off());
}

#[test]
fn one_change_runs_at_a_time_and_ask_leaves_a_note() {
    let mut ready = state(false, true);
    assert!(ready.begin_ask());
    assert!(!ready.begin_ask());
    ready.asked(Ok(json!({"state": "waiting"})));
    assert!(!ready.busy);
    assert!(ready.note.is_some());
    assert!(ready.begin_ask());
    ready.asked(Err("conditions".into()));
    assert_eq!(ready.error.as_deref(), Some("conditions"));
}

#[test]
fn turning_off_runs_once_and_a_failure_is_kept() {
    let mut on = state(true, true);
    assert!(on.begin_off());
    assert!(!on.begin_off());
    on.turned_off(Err("no".into()));
    assert_eq!(on.error.as_deref(), Some("no"));
    assert!(!on.busy);
    on.loaded(Ok(status(false, true, true)));
    assert!(!on.read.as_ref().unwrap().on);
    assert!(on.error.is_none());
}

#[test]
fn an_unreadable_reply_is_an_error_and_keeps_the_last_read() {
    let mut ready = state(false, true);
    ready.loaded(Ok(json!({})));
    assert!(ready.error.is_some());
    assert!(ready.read.is_some());
    assert!(AutonomyModel::default().merge.read.is_none());
}

#[test]
fn the_requests_name_the_merge_ops_and_the_ask_carries_a_reason() {
    assert_eq!(
        wire::merge_status("octo/hello").op,
        ops::DELIVERY_MERGE_STATUS
    );
    assert_eq!(wire::merge_off("octo/hello").op, ops::DELIVERY_MERGE_OFF);
    assert_eq!(wire::merge_off("octo/hello").args["project"], "octo/hello");
    let ask = wire::merge_ask("octo/hello");
    assert_eq!(ask.args["project"], "octo/hello");
    assert_eq!(ask.op, ops::DELIVERY_MERGE_ASK);
    assert!(ask.args["reason"].as_str().is_some_and(|r| !r.is_empty()));
}
