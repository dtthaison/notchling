use notchling_kit::Ink;
use notchling_locale as t;
use serde_json::json;

use super::assistant::{
    current_from, new_chat_request, turns, Page, SkillRow, SoulVersionRow, TurnRow,
};
use super::assistant_page::{
    brain_label, can_revert, can_save_soul, can_say, change_of, current_version, fill_line,
    gauge_ink, journal_day, journal_days, needs_fold, newer, older, reason_words, skill_ink,
    skill_toggle_word, starts_conversation, status_ink, turn_ink, turn_lines, turn_word, Tab,
    CORES,
};
use super::renders_assistant::{shown, VIEWS};

fn turn(state: &str) -> TurnRow {
    TurnRow {
        state: state.to_owned(),
        ..TurnRow::default()
    }
}

#[test]
fn tabs_round_trip_and_read_from_messages() {
    for tab in Tab::ALL {
        assert_eq!(Tab::from_key(tab.key()), tab);
    }
    assert_eq!(Tab::from_key("other"), Tab::Conversation);
    let titles: Vec<String> = Tab::options().into_iter().map(|(_, t)| t).collect();
    assert_eq!(
        titles,
        [
            "Conversation",
            "Soul",
            "Memory",
            "Skills",
            "Journal",
            "Media",
            "Actions"
        ]
    );
}

#[test]
fn status_is_a_dot_colour() {
    assert_eq!(status_ink(true, &[turn("running")]), Ink::Needs);
    assert_eq!(status_ink(false, &[turn("running")]), Ink::Working);
    assert_eq!(status_ink(false, &[turn("answered")]), Ink::Done);
    assert_eq!(turn_ink("failed"), Ink::Expired);
    assert_eq!(turn_ink("refused"), Ink::Expired);
    assert_eq!(turn_ink("parked"), Ink::Needs);
    assert_eq!(turn_word("answered"), "Answered");
    assert_eq!(turn_word("odd"), t::bots::assistant_turn_interrupted());
}

#[test]
fn the_gauge_turns_amber_at_eighty_percent() {
    let page = shown("bots-assistant-memory").unwrap().page.unwrap();
    let (user, line) = fill_line(&page.memory, CORES[0].0, CORES[0].1);
    assert!(user >= 0.8, "{user}");
    assert_eq!(gauge_ink(user), Ink::Needs);
    assert!(line.ends_with("% full"), "{line}");
    let (mem, _) = fill_line(&page.memory, CORES[1].0, CORES[1].1);
    assert!(mem < 0.8);
    assert_eq!(gauge_ink(mem), Ink::Accent);
}

#[test]
fn revert_is_offered_only_for_an_older_version() {
    let versions: Vec<SoulVersionRow> = [3, 2, 1]
        .into_iter()
        .map(|version| SoulVersionRow {
            version,
            ..SoulVersionRow::default()
        })
        .collect();
    assert_eq!(current_version(&versions), Some(3));
    assert!(!can_revert(&versions, 3));
    assert!(can_revert(&versions, 1));
    assert!(!can_revert(&[], 1));
}

#[test]
fn saving_and_sending_need_new_text() {
    assert!(!can_save_soul("same", "same"));
    assert!(!can_save_soul("  ", "old"));
    assert!(can_save_soul("new", "old"));
    assert!(!can_say(" \n"));
    assert!(can_say("hi"));
}

#[test]
fn the_undo_target_comes_from_the_reply() {
    assert_eq!(change_of(&json!({"change": "c9"})), Some("c9".to_owned()));
    assert_eq!(change_of(&json!({"dropped": true})), None);
}

#[test]
fn a_skill_shows_its_state_by_colour_and_its_toggle() {
    let mut s = SkillRow {
        enabled: true,
        ..SkillRow::default()
    };
    assert_eq!(skill_ink(&s), Ink::Done);
    assert_eq!(skill_toggle_word(&s), "Turn Off");
    s.enabled = false;
    assert_eq!(skill_ink(&s), Ink::TextFaint);
    assert_eq!(skill_toggle_word(&s), "Turn On");
    s.origin_changed = true;
    assert_eq!(skill_ink(&s), Ink::Needs);
}

#[test]
fn every_render_has_its_state() {
    for spec in VIEWS {
        let s = shown(spec.name).unwrap_or_else(|| panic!("{} has no state", spec.name));
        assert_eq!(s.page.is_none(), spec.name == "bots-assistant-none");
    }
    let none = shown("bots-assistant-none").unwrap();
    assert_eq!(none.personal.broken.len(), 1);
    assert_eq!(none.personal.problems.len(), 1);
    assert!(
        shown("bots-assistant-paused")
            .unwrap()
            .page
            .unwrap()
            .bot
            .paused
    );
    assert_eq!(shown("bots-board"), None);
}

#[test]
fn a_long_fact_folds_and_a_short_one_does_not() {
    assert!(!needs_fold("Prefers short answers."));
    assert!(needs_fold(&"word ".repeat(60)));
    assert!(needs_fold("a\nb\nc\nd"));
}

#[test]
fn the_day_picker_steps_through_the_days_kept() {
    let v = json!({"day": "2026-11-05", "days": ["2026-11-06", "2026-11-05", "2026-11-03"]});
    let days = journal_days(&v);
    assert_eq!(journal_day(&v).as_deref(), Some("2026-11-05"));
    assert_eq!(older(&days, "2026-11-05").as_deref(), Some("2026-11-03"));
    assert_eq!(newer(&days, "2026-11-05").as_deref(), Some("2026-11-06"));
    assert_eq!(older(&days, "2026-11-03"), None);
    assert_eq!(newer(&days, "2026-11-06"), None);
    assert_eq!(older(&days, "2026-01-01"), None);
    assert!(journal_days(&json!({})).is_empty());
}

#[test]
fn a_turn_stopped_by_its_guard_says_so_in_words() {
    for (reason, words) in [
        ("guard_unsaved", t::bots::assistant_guard_unsaved()),
        ("guard_unset", t::bots::assistant_guard_unset()),
        ("guard_no_tool", t::bots::assistant_guard_no_tool()),
    ] {
        assert_eq!(reason_words(reason), words);
    }
    assert_eq!(reason_words("limit"), "limit");
}

#[test]
fn turns_read_their_notes_and_the_current_conversation() {
    let v = json!({"currentFrom": "t2", "turns": [
        {"id": "t1", "state": "answered", "note": "rebuilt"},
        {"id": "t2", "state": "answered", "brain": "codex:a", "movedFrom": "claude:work", "movedUntil": 7_200_000},
        {"id": "t3", "state": "answered", "brain": "claude:work", "back": true},
        {"id": "t4", "state": "answered", "note": "renewed"},
        {"id": "t5", "state": "parked", "reason": "limit", "signedOut": ["home", "spare"]},
    ]});
    let rows = turns(&v);
    let clock = |at: i64| format!("at {at}");
    assert_eq!(
        turn_lines(&rows[0], &clock),
        vec![t::bots::assistant_rebuilt().to_owned()]
    );
    assert_eq!(
        turn_lines(&rows[1], &clock),
        vec![t::bots::assistant_moved(
            &brain_label("claude:work"),
            "at 7200000"
        )]
    );
    assert_eq!(
        turn_lines(&rows[2], &clock),
        vec![t::bots::assistant_back(&brain_label("claude:work"))]
    );
    assert_eq!(
        turn_lines(&rows[3], &clock),
        vec![t::bots::assistant_renewed().to_owned()]
    );
    assert_eq!(
        turn_lines(&rows[4], &clock),
        vec![
            t::delegate::seat_signed_out("home"),
            t::delegate::seat_signed_out("spare")
        ]
    );
    assert!(turn_lines(&turn("answered"), &clock).is_empty());
    let page = Page {
        turns: rows.clone(),
        current_from: current_from(&v),
        ..Page::default()
    };
    assert!(starts_conversation(&page, &rows[1]));
    assert!(!starts_conversation(&page, &rows[0]));
    assert_eq!(current_from(&json!({"currentFrom": null})), None);
    assert_eq!(
        new_chat_request(&page.bot).op,
        notchling_local_api::ops::BOTS_CHAT_NEW
    );
}
