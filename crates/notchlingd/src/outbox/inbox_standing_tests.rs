use super::*;
use notchling_engine::outbox::{Change, Job};
use std::collections::VecDeque;

const MINUTE: i64 = 60_000;
const NO_END: i64 = i64::MAX;

impl Env {
    fn row(&self, id: &str) -> Row {
        self.r.ops.store().get(id).unwrap().unwrap()
    }

    fn never_read(&self, id: &str, why: Why) {
        if why == Why::Lost {
            self.move_to(id, State::InQueue, None);
            self.move_to(id, State::Unsure, Some(why));
            return;
        }
        let store = self.r.ops.store();
        store.take(id, T0).unwrap().unwrap();
        assert!(store.take_back(id, T0).unwrap());
    }

    fn joined_by_a_try(&self, id: &str, count: u32) {
        let store = self.r.ops.store();
        store.take(id, T0).unwrap().unwrap();
        store.join_behind(id, T0).unwrap();
        self.move_to(id, State::Waiting, Some(Why::Retry));
        assert_eq!(self.row(id).joined, count);
    }

    fn edit(&self, id: &str, text: &str) {
        let edited = self.r.ops.store().edit(id, text, T0).unwrap();
        assert_eq!(edited, Change::Done);
    }

    fn hold(&self, id: &str, until: Option<i64>) {
        let held = self.r.ops.store().hold(id, until, T0).unwrap();
        assert_eq!(held, Change::Done);
    }

    fn sent_from_a_box(&self, tool: Tool, session: &str) -> String {
        let id = self.add_as(tool, session, "boxed", OLD);
        self.move_to(&id, State::Box, Some(Why::NotCleared));
        self.notice.sweep(T0);
        self.press(ActionId::Send);
        id
    }

    fn says(&self, start: &str, count: usize) {
        let detail = self.card().detail;
        assert!(detail.starts_with(start), "{start}: {detail}");
        counted(&detail, count);
    }
}

fn behind_note(count: usize) -> String {
    notchling_locale::inbox::outbox_behind(count as i64)
}

#[test]
fn a_message_the_session_never_read_goes_with_the_press() {
    for (tool, session) in TOOLS {
        for why in [Why::Lost, Why::TakenBack] {
            let e = env();
            let id = e.add_as(tool, session, "never read", OLD);
            e.never_read(&id, why);
            e.notice.sweep(T0);
            e.says(notchling_locale::inbox::outbox_not_read(), 1);
            let detail = e.card().detail;
            assert!(!detail.contains(&unsure_note(1)), "{tool:?}: {detail}");
            assert_eq!(e.actions(), [ActionId::Send, ActionId::Discard]);
            e.press(ActionId::Send);
            assert_eq!(e.states(&[&id]), [State::Queued], "{tool:?} {why:?}");
            assert!(e.open().is_empty(), "{tool:?}: {:?}", e.open());
        }
    }
}

#[test]
fn a_second_unread_message_does_not_keep_the_others_back() {
    for (tool, session) in TOOLS {
        let e = env();
        let unread = e.add_as(tool, session, "never read", OLD);
        e.never_read(&unread, Why::Lost);
        e.move_to(&unread, State::Queued, None);
        e.never_read(&unread, Why::Lost);
        assert_eq!(e.row(&unread).aside_at_ms, None);
        let behind = e.add_as(tool, session, "behind", OLD);
        e.notice.sweep(T0);
        assert_eq!(e.actions(), [ActionId::Send, ActionId::Discard]);
        e.press(ActionId::Send);
        let states = e.states(&[&unread, &behind]);
        assert_eq!(states, [State::Queued, State::Queued], "{tool:?}");
        assert!(e.open().is_empty(), "{tool:?}: {:?}", e.open());
    }
}

#[test]
fn an_unread_message_wakes_a_stopped_session_once() {
    let e = env();
    e.wakes_for_real();
    e.user_stops();
    let unread = e.add(IDLE, "never read", OLD);
    e.never_read(&unread, Why::Lost);
    let behind = e.add(IDLE, "behind", OLD);
    e.notice.sweep(T0);
    e.press(ActionId::Send);
    assert_eq!(e.states(&[&unread]), [State::Queued]);
    for _ in 0..4 {
        e.deliver();
    }
    for id in [&unread, &behind] {
        let state = e.state(id).map(|row| row.0);
        assert_ne!(state, Some(State::Stopped), "{id}");
    }
    assert_eq!(e.respawns(), 1);
}

#[test]
fn messages_put_together_by_a_try_are_counted_one_by_one() {
    for (tool, session) in TOOLS {
        let e = env();
        let id = e.add_as(tool, session, "old", OLD);
        e.add_as(tool, session, "typed today", T0);
        e.add_as(tool, session, "typed today too", T0);
        e.joined_by_a_try(&id, 3);
        e.notice.sweep(T0);
        let detail = e.card().detail;
        counted(&detail, 3);
        assert!(!detail.contains("7 days"), "{tool:?}: {detail}");
    }
}

#[test]
fn discard_keeps_messages_that_joined_after_the_card_appeared() {
    for (tool, session) in TOOLS {
        let e = env();
        let id = e.add_as(tool, session, "old", OLD);
        e.notice.sweep(T0);
        counted(&e.card().detail, 1);
        e.add_as(tool, session, "typed today", T0);
        e.add_as(tool, session, "typed today too", T0);
        e.joined_by_a_try(&id, 3);
        e.press(ActionId::Discard);
        assert!(e.state(&id).is_some(), "{tool:?}: nothing is removed");
        e.says(notchling_locale::inbox::outbox_changed(), 3);
        e.press(ActionId::Discard);
        assert_eq!(e.state(&id), None, "{tool:?}");
    }
}

#[test]
fn send_leaves_a_message_whose_words_changed_since_the_card() {
    for (tool, session) in TOOLS {
        let e = env();
        let id = e.add_as(tool, session, "old words", OLD);
        e.move_to(&id, State::Box, Some(Why::NotCleared));
        e.notice.sweep(T0);
        e.edit(&id, "new words");
        e.move_to(&id, State::Box, Some(Why::NotCleared));
        e.press(ActionId::Send);
        assert_eq!(e.states(&[&id]), [State::Box], "{tool:?}");
        e.says(notchling_locale::inbox::outbox_changed(), 1);
        e.press(ActionId::Send);
        assert_eq!(e.states(&[&id]), [State::Queued], "{tool:?}");
    }
}

#[test]
fn words_changed_while_the_session_wakes_are_not_sent() {
    for (tool, session) in TOOLS {
        let e = env();
        let stop = Arc::new(AtomicUsize::new(7));
        e.everyone_stopped_at(&stop);
        let id = e.add_as(tool, session, "old words", OLD);
        e.move_to(&id, State::Stopped, None);
        let store = e.r.ops.store().clone();
        e.r.ops.set_resume(Arc::new(move |row, _| {
            store.edit(&row.id, "new words", T0).unwrap();
            let (from, to) = ([State::Queued], State::Stopped);
            store.set_state(&row.id, &from, to, None, None, T0).unwrap();
            Ok(())
        }));
        e.notice.sweep(T0);
        e.press(ActionId::Send);
        assert_eq!(e.states(&[&id]), [State::Stopped], "{tool:?}");
        counted(&e.card().detail, 1);
    }
}

#[test]
fn a_message_the_card_did_not_count_is_not_sent_by_its_button() {
    for (tool, session) in TOOLS {
        let e = env();
        let earlier = e.add_as(tool, session, "earlier", OLD);
        e.noticed_before(&earlier);
        let later = e.add_as(tool, session, "later", OLD);
        e.notice.sweep(T0);
        counted(&e.card().detail, 1);
        e.move_to(&earlier, State::Box, Some(Why::NotCleared));
        e.press(ActionId::Send);
        let states = e.states(&[&earlier, &later]);
        assert_eq!(states, [State::Box, State::Queued], "{tool:?}");
        e.says(notchling_locale::inbox::outbox_changed(), 2);
        e.press(ActionId::Send);
        let states = e.states(&[&earlier, &later]);
        assert_eq!(states, [State::Queued, State::Queued], "{tool:?}");
        assert!(e.open().is_empty(), "{tool:?}: {:?}", e.open());
    }
}

#[test]
fn a_message_being_edited_in_chat_is_left_to_the_edit() {
    for (tool, session) in TOOLS {
        for (state, why) in [
            (State::Box, Some(Why::NotCleared)),
            (State::Stopped, None),
            (State::Waiting, Some(Why::Retry)),
        ] {
            let e = env();
            let id = e.add_as(tool, session, "old words", OLD);
            e.move_to(&id, state, why);
            e.hold(&id, Some(NO_END));
            e.add_as(tool, session, "behind", OLD);
            e.notice.sweep(T0);
            e.press(ActionId::Send);
            let row = e.row(&id);
            assert_eq!(row.hold_ms, Some(NO_END), "{tool:?} {state:?}");
            assert_eq!(row.state, state, "{tool:?}");
            e.says(notchling_locale::inbox::outbox_editing(), 2);
            e.hold(&id, None);
            e.press(ActionId::Send);
            assert_eq!(e.states(&[&id]), [State::Queued], "{tool:?} {state:?}");
        }
    }
}

#[test]
fn an_edit_of_a_message_the_card_did_not_count_is_said_on_the_next_card() {
    for (tool, session) in TOOLS {
        let e = env();
        let earlier = e.add_as(tool, session, "earlier", OLD);
        e.noticed_before(&earlier);
        e.add_as(tool, session, "later", OLD);
        e.notice.sweep(T0);
        e.move_to(&earlier, State::Box, Some(Why::NotCleared));
        e.hold(&earlier, Some(NO_END));
        e.press(ActionId::Send);
        assert_eq!(e.row(&earlier).hold_ms, Some(NO_END), "{tool:?}");
        assert_eq!(e.states(&[&earlier]), [State::Box], "{tool:?}");
        e.says(notchling_locale::inbox::outbox_editing(), 2);
    }
}

struct Scripted {
    ends: Mutex<VecDeque<TryEnd>>,
    job: Job,
}

impl Courier for Scripted {
    fn facts(&self, _row: &Row, now_ms: i64) -> Facts {
        Facts {
            job: self.job.clone(),
            ..runner_facts(now_ms, false)
        }
    }

    fn deliver(&self, _row: &Row, _guarded: bool) -> (TryEnd, Tried, Option<String>) {
        let nothing = Tried {
            pasted: false,
            entered: false,
        };
        let end = lock(&self.ends).pop_front().unwrap_or(TryEnd::AttachFailed);
        (end, nothing, Some("no answer".into()))
    }

    fn close(&self, _session: &str) {}

    fn verifies(&self) -> bool {
        false
    }
}

#[test]
fn only_tries_that_failed_count_as_failures() {
    for (tool, session) in TOOLS {
        for (excused, job) in [
            (TryEnd::NotIdle, Job::Live { status: None }),
            (TryEnd::Failed(Failure::Dialog), Job::Live { status: None }),
            (TryEnd::Failed(Failure::Timeout), Job::Done),
        ] {
            let e = env();
            let id = e.sent_from_a_box(tool, session);
            let said = format!("{tool:?} {excused:?}");
            let ends = (0..TRIES_BEFORE_THE_CARD).map(|_| excused.clone());
            let ends = Mutex::new(ends.collect());
            let postmen = delivered_by(&e, tool, Arc::new(Scripted { ends, job }));
            for _ in 0..=TRIES_BEFORE_THE_CARD {
                e.try_once(&postmen, session, &id);
            }
            let row = e.row(&id);
            assert_eq!(row.tries, TRIES_BEFORE_THE_CARD + 1, "{said}");
            assert_eq!(row.why, Some(Why::Retry), "{said}");
            e.notice.sweep(LATER);
            assert!(e.open().is_empty(), "{said}: {:?}", e.open());
            for _ in 1..TRIES_BEFORE_THE_CARD {
                e.try_once(&postmen, session, &id);
            }
            e.notice.sweep(LATER);
            e.says("Couldn't send: no answer.", 1);
        }
    }
}

#[test]
fn a_job_missing_for_a_moment_after_busy_tries_is_no_failure() {
    for (tool, session) in TOOLS {
        let e = env();
        let id = e.sent_from_a_box(tool, session);
        let ends = (0..TRIES_BEFORE_THE_CARD).map(|_| TryEnd::NotIdle);
        let courier = Scripted {
            ends: Mutex::new(ends.collect()),
            job: Job::Live { status: None },
        };
        let postmen = delivered_by(&e, tool, Arc::new(courier));
        for _ in 0..TRIES_BEFORE_THE_CARD {
            e.try_once(&postmen, session, &id);
        }
        e.move_to(&id, State::Waiting, Some(Why::Retry));
        e.notice.sweep(LATER);
        assert!(e.open().is_empty(), "{tool:?}: {:?}", e.open());
    }
}

#[test]
fn a_long_turn_and_a_mac_asleep_are_not_time_spent_waiting() {
    for (tool, session) in TOOLS {
        for why in [Why::Turn, Why::Queue] {
            let e = env();
            let id = e.sent_from_a_box(tool, session);
            e.move_to(&id, State::Waiting, Some(why));
            let mut now = LATER;
            for _ in 0..90 {
                e.notice.sweep(now);
                now += MINUTE;
            }
            assert!(e.open().is_empty(), "{tool:?} {why:?}: {:?}", e.open());
            e.move_to(&id, State::Waiting, Some(Why::Dialog));
            now += 9 * 60 * MINUTE;
            e.notice.sweep(now);
            assert!(e.open().is_empty(), "{tool:?}, asleep: {:?}", e.open());
        }
    }
}

#[test]
fn send_is_not_offered_behind_a_message_that_cannot_go() {
    for (tool, session) in TOOLS {
        for gone in [true, false] {
            let e = env();
            let blocker = e.add_as(tool, session, "in the way", OLD);
            match gone {
                true => e.move_to(&blocker, State::Gone, None),
                false => e.struck_unsure(&blocker),
            }
            e.notice.sweep(T0);
            assert_eq!(e.actions(), [ActionId::Discard], "{tool:?} {gone}");
            let detail = e.card().detail;
            assert!(!detail.contains(&behind_note(1)), "{tool:?}: {detail}");
            e.add_as(tool, session, "behind", OLD);
            e.add_as(tool, session, "behind too", OLD);
            e.notice.sweep(LATER);
            assert_eq!(e.actions(), [ActionId::Discard], "{tool:?} {gone}");
            let first = match gone {
                true => notchling_locale::inbox::outbox_gone().to_string(),
                false => unsure_note(1),
            };
            e.says(&format!("{first} {}", behind_note(2)), 3);
        }
    }
}

#[test]
fn send_is_offered_again_once_the_message_in_the_way_can_go() {
    for (tool, session) in TOOLS {
        let e = env();
        let blocker = e.add_as(tool, session, "in the way", OLD);
        e.move_to(&blocker, State::Gone, None);
        let behind = e.add_as(tool, session, "behind", OLD);
        e.notice.sweep(T0);
        assert_eq!(e.actions(), [ActionId::Discard], "{tool:?}");
        e.move_to(&blocker, State::Stopped, None);
        e.notice.sweep(LATER);
        assert_eq!(e.actions(), [ActionId::Send, ActionId::Discard]);
        let card = e.card().id;
        e.notice.sweep(LATER + MINUTE);
        assert_eq!(e.card().id, card, "{tool:?}: it comes back once");
        e.press(ActionId::Send);
        let states = e.states(&[&blocker, &behind]);
        assert_eq!(states, [State::Queued, State::Queued], "{tool:?}");
    }
}

#[test]
fn a_message_lost_from_the_tools_own_queue_brings_a_card() {
    for (tool, session) in TOOLS {
        let e = env();
        let id = e.sent_from_a_box(tool, session);
        e.move_to(&id, State::InQueue, None);
        for minute in 0..60 {
            e.notice.sweep(LATER + minute * MINUTE);
            assert!(e.open().is_empty(), "{tool:?}: {:?}", e.open());
        }
        e.move_to(&id, State::Unsure, Some(Why::Lost));
        e.notice.sweep(LATER + 60 * MINUTE);
        e.says(notchling_locale::inbox::outbox_not_read(), 1);
        assert_eq!(e.actions(), [ActionId::Send, ActionId::Discard]);
    }
}

#[test]
fn a_message_the_tools_own_queue_delivered_brings_no_card() {
    for (tool, session) in TOOLS {
        let e = env();
        let id = e.sent_from_a_box(tool, session);
        e.move_to(&id, State::InQueue, None);
        e.notice.sweep(LATER);
        e.r.ops.store().sent(&id).unwrap();
        e.notice.sweep(LATER + MINUTE);
        assert!(e.open().is_empty(), "{tool:?}: {:?}", e.open());
        assert!(lock(&e.notice.sent).is_empty(), "{tool:?}");
    }
}

#[test]
fn the_words_for_a_message_that_may_be_in_name_retry_and_no_send_button() {
    for count in [1, 2] {
        let said = unsure_note(count);
        let retry = notchling_locale::chat::outbox_retry_send();
        assert!(said.contains(retry), "{said}");
        assert!(!said.contains("Send"), "{said}");
    }
}
