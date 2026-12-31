use notchling_engine::bots::machine::Detail;
use serde_json::json;

use super::items::RowAction;
use super::items::{Shown, WorkBoard};
use super::renders_build::*;
use super::room::{outputs_request, proof_request, room_request, steer_request, Room, TaskStatus};

fn room(detail: &str) -> Room {
    Room::from_reply(&room_of(detail), None)
        .expect("room")
        .with_proof(proof_of(detail).as_ref())
}

#[test]
fn every_named_view_has_a_page_and_every_page_a_view() {
    for spec in VIEWS {
        assert!(page(spec.name).is_some(), "{}", spec.name);
    }
    assert_eq!(page("bots-step-nothing"), None);
    assert_eq!(page("bots-room"), None);
    for detail in STEPS {
        let name = format!("bots-step-{}", detail.replace('_', "-"));
        assert!(VIEWS.iter().any(|v| v.name == name), "{name}");
    }
}

#[test]
fn the_board_lists_a_row_for_every_detail_and_names_the_step() {
    let board = WorkBoard::from_reply(&list_of(&STEPS));
    assert_eq!(board.rows.len(), STEPS.len());
    for (row, detail) in board.rows.iter().zip(STEPS) {
        let expected = match detail {
            "limit" => None,
            other => Detail::parse(other),
        };
        assert_eq!(row.step, expected, "{detail}");
        assert_eq!(
            row.shown,
            Shown::of_state(shown_of(detail).1).expect("shown")
        );
    }
    assert_eq!(board.rows[3].step_line(), Some("Preparing this Mac"));
    assert_eq!(board.rows[4].step_line(), Some("Fixing"));
    assert_eq!(board.rows[11].step_line(), None);
    assert_eq!(board.rows[14].step_line(), Some("No machine free"));
}

#[test]
fn the_two_boards_between_them_hold_every_detail_once() {
    let first = WorkBoard::from_reply(&build_list());
    let second = WorkBoard::from_reply(&stuck_list());
    assert_eq!(first.rows.len() + second.rows.len(), STEPS.len());
    assert!(first
        .rows
        .iter()
        .all(|r| matches!(r.shown, Shown::Building | Shown::Review)));
    assert!(second
        .rows
        .iter()
        .all(|r| matches!(r.shown, Shown::WaitingForYou | Shown::Parked)));
}

#[test]
fn a_room_at_each_detail_shows_its_step_and_its_reason() {
    for detail in STEPS {
        let room = room(detail);
        assert_eq!(room.step, Detail::parse(detail), "{detail}");
        assert!(room.shows_progress(), "{detail}");
        let parked = room.shown == Shown::Parked;
        assert_eq!(room.parked_reason.is_some(), parked, "{detail}");
        assert_eq!(
            room.wait_note.is_some(),
            room.shown == Shown::WaitingForYou,
            "{detail}"
        );
        if parked {
            let text = room.parked_text(super::renders::NOW_MS).expect("parked");
            assert!(text.contains("Resumes in 2h 5m"), "{text}");
        }
    }
}

#[test]
fn a_room_with_a_draft_pull_request_has_its_link_and_its_proof() {
    let room = room("ci");
    assert_eq!(
        room.pr_url(),
        Some("https://github.com/acme/notchling/pull/421")
    );
    assert!(room.proof.is_some());
    assert!(room
        .progress_facts()
        .iter()
        .any(|f| f.starts_with("Pull request #421")));
    let building = self::room("fixing");
    assert!(building.pr_url().is_none() && building.proof.is_none());
}

#[test]
fn a_room_without_progress_is_the_phase_two_room() {
    let mut get = room_of("fixing");
    get.as_object_mut().expect("object").remove("progress");
    let room = Room::from_reply(&get, None).expect("room");
    assert_eq!(room.step, Some(Detail::Fixing));
    assert!(room.progress.is_none() && room.progress_facts().is_empty());
    get["detail"] = json!("limit");
    get["shown"] = json!("parked");
    get["state"] = json!("parked:building");
    let room = Room::from_reply(&get, None).expect("room");
    assert_eq!(room.step, None);
    assert!(!room.shows_progress());
    assert_eq!(room.parked_reason, Some("the limit was reached"));
}

#[test]
fn the_parked_until_of_the_progress_wins_over_the_events() {
    let mut get = room_of("budget");
    get["events"] = json!([{"n": 1, "atMs": super::renders::NOW_MS - 1_000, "kind": "transitioned",
        "from": "building", "to": "parked:building", "by": "code", "count": super::renders::NOW_MS + 60_000}]);
    let room = Room::from_reply(&get, None).expect("room");
    assert_eq!(
        room.resets_ms,
        Some(super::renders::NOW_MS + 2 * 3_600_000 + 5 * 60_000)
    );
}

#[test]
fn the_steps_are_logged_in_the_timeline_as_data() {
    let room = room("fixing");
    assert_eq!(room.timeline.len(), 1);
    assert_eq!(room.timeline[0].line, "Step: Fixing, by Notchling");
    assert_eq!(room.tasks[0].status, TaskStatus::Done);
}

#[test]
fn the_room_only_asks_the_daemon_about_work_and_never_messages_a_session() {
    let requests = [
        room_request("w1", 50),
        outputs_request("w1"),
        proof_request("w1"),
        steer_request("w1", "text", false, "k"),
    ];
    for request in requests {
        assert!(request.op.starts_with("work."), "{}", request.op);
    }
    for action in [
        RowAction::Approve,
        RowAction::Reject,
        RowAction::Park,
        RowAction::Retry,
        RowAction::Stop,
    ] {
        assert!(action
            .request("w1")
            .expect("request")
            .op
            .starts_with("work."));
    }
    assert_eq!(proof_request("w1").op, "work.proof");
}
