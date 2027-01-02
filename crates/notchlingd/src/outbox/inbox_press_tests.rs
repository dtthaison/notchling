use super::*;
use crate::outbox_courier::{Courier, Refuse};
use crate::outbox_postman::{Couriers, Postmen};
use crate::outbox_runners::runner_facts;
use notchling_engine::outbox::{Facts, Row, Tried, TryEnd};
use notchling_engine::reply::exec::Failure;
use notchling_engine::sessions::fresh::StopId;
use notchling_local_api::{ApiError, ErrorCode};

#[path = "inbox_standing_tests.rs"]
mod standing;

const LATER: i64 = T0 + 1_000;

const TOOLS: [(Tool, &str); 4] = [
    (Tool::Claude, IDLE),
    (Tool::Codex, "codex:019a5c3e-aaaa-7bbb-8ccc-000000000001"),
    (Tool::Antigravity, "agy:0a1b2c3d"),
    (Tool::Notchling, "notchling:5a1b0001"),
];

fn unsure_note(count: usize) -> String {
    notchling_locale::inbox::outbox_unsure(count as i64)
}

impl Env {
    fn add_as(&self, tool: Tool, session: &str, text: &str, queued_ms: i64) -> String {
        let new = New {
            session: session.into(),
            tool,
            text: text.into(),
            options: None,
            via: Via::Chat,
            clear_box: false,
        };
        self.r.ops.store().insert(&new, queued_ms).unwrap().id
    }

    fn noticed_before(&self, id: &str) {
        let ids = [id.to_string()];
        self.r.ops.store().mark_noticed(&ids, T0 - DAY).unwrap();
    }

    fn move_to(&self, id: &str, to: State, why: Option<Why>) {
        let from = self.state(id).unwrap().0;
        self.put(id, from, to, why);
    }

    fn struck_unsure(&self, id: &str) {
        self.move_to(id, State::Unsure, Some(Why::NotFound));
        self.move_to(id, State::Queued, None);
        self.move_to(id, State::Unsure, Some(Why::NotFound));
    }

    fn states(&self, ids: &[&String]) -> Vec<State> {
        ids.iter().map(|id| self.state(id).unwrap().0).collect()
    }

    fn actions(&self) -> Vec<ActionId> {
        self.card().actions.iter().map(|a| a.id).collect()
    }

    fn everyone_stopped_at(&self, at: &Arc<AtomicUsize>) {
        let at = at.clone();
        self.r.ops.set_stopped_at(Arc::new(move |_| {
            let stop = at.load(Ordering::SeqCst);
            (stop > 0).then_some(StopId::At(stop as i64))
        }));
    }
}

fn counted(detail: &str, count: usize) {
    let says = match count {
        1 => "1 message to ".to_string(),
        n => format!("{n} messages to "),
    };
    assert!(detail.contains(&says), "{count}: {detail}");
}

#[test]
fn an_earlier_blocking_message_without_a_card_is_on_the_card_and_goes_too() {
    for (tool, session) in TOOLS {
        let e = env();
        let earlier = e.add_as(tool, session, "earlier", OLD);
        e.move_to(&earlier, State::Box, Some(Why::NotCleared));
        e.noticed_before(&earlier);
        let later = e.add_as(tool, session, "later", OLD);
        e.notice.sweep(T0);
        counted(&e.card().detail, 2);
        e.press(ActionId::Send);
        let states = e.states(&[&earlier, &later]);
        assert_eq!(states, [State::Queued, State::Queued], "{tool:?}");
        e.notice.sweep(LATER);
        assert!(e.open().is_empty(), "{tool:?}: {:?}", e.open());
    }
}

#[test]
fn a_card_behind_a_gone_message_comes_back_saying_so() {
    for (tool, session) in TOOLS {
        let e = env();
        let earlier = e.add_as(tool, session, "earlier", OLD);
        e.move_to(&earlier, State::Box, Some(Why::NotCleared));
        e.noticed_before(&earlier);
        let later = e.add_as(tool, session, "later", OLD);
        e.notice.sweep(T0);
        counted(&e.card().detail, 2);
        e.move_to(&earlier, State::Gone, None);
        e.press(ActionId::Send);
        let detail = e.card().detail;
        assert!(
            detail.starts_with(notchling_locale::inbox::outbox_gone()),
            "{tool:?}: {detail}"
        );
        counted(&detail, 2);
        assert_eq!(e.state(&later).unwrap().0, State::Queued);
    }
}

#[test]
fn nothing_is_woken_for_messages_behind_one_that_cannot_move() {
    let e = env();
    e.wakes_for_real();
    let earlier = e.left_stopped("stopped", "earlier");
    e.noticed_before(&earlier);
    e.add(IDLE, "later", OLD);
    e.notice.sweep(T0);
    e.move_to(&earlier, State::Gone, None);
    e.press(ActionId::Send);
    assert_eq!(e.respawns(), 0);
    counted(&e.card().detail, 2);
}

#[test]
fn a_message_that_stops_after_the_card_is_up_goes_first() {
    let e = env();
    e.wakes_for_real();
    e.user_stops();
    let earlier = e.add(IDLE, "earlier", OLD);
    e.noticed_before(&earlier);
    let later = e.add(IDLE, "later", OLD);
    e.notice.sweep(T0);
    counted(&e.card().detail, 2);
    e.move_to(&earlier, State::Stopped, None);
    e.press(ActionId::Send);
    let states = e.states(&[&earlier, &later]);
    assert_eq!(states, [State::Queued, State::Queued]);
    assert_eq!(e.respawns(), 1);
    assert!(e.open().is_empty(), "{:?}", e.open());
}

#[test]
fn a_row_behind_one_that_waits_for_the_user_brings_the_card_back() {
    for (tool, session) in TOOLS {
        let e = env();
        let earlier = e.add_as(tool, session, "earlier", OLD);
        e.waits_on(&earlier, Why::LoginNeeded);
        e.noticed_before(&earlier);
        let later = e.add_as(tool, session, "later", OLD);
        e.notice.sweep(T0);
        counted(&e.card().detail, 1);
        e.press(ActionId::Send);
        let detail = e.card().detail;
        assert!(
            detail.starts_with(notchling_locale::inbox::outbox_signed_out()),
            "{tool:?}: {detail}"
        );
        counted(&detail, 2);
        assert_eq!(e.state(&later).unwrap().0, State::Queued);
    }
}

struct Failing {
    end: TryEnd,
    note: String,
}

impl Courier for Failing {
    fn facts(&self, _row: &Row, now_ms: i64) -> Facts {
        runner_facts(now_ms, false)
    }

    fn deliver(&self, _row: &Row, _guarded: bool) -> (TryEnd, Tried, Option<String>) {
        let nothing = Tried {
            pasted: false,
            entered: false,
        };
        (self.end.clone(), nothing, Some(self.note.clone()))
    }

    fn close(&self, _session: &str) {}

    fn verifies(&self) -> bool {
        false
    }
}

fn failing(e: &Env, tool: Tool, note: &str) -> Postmen {
    let end = match tool {
        Tool::Claude => TryEnd::Failed(Failure::NoInput),
        _ => TryEnd::AttachFailed,
    };
    let note = note.into();
    delivered_by(e, tool, Arc::new(Failing { end, note }))
}

fn delivered_by(e: &Env, tool: Tool, courier: Arc<dyn Courier>) -> Postmen {
    let mut couriers = Couriers::claude_only(Arc::new(Refuse));
    match tool {
        Tool::Claude => couriers.claude = courier,
        Tool::Codex => couriers.codex = courier,
        Tool::Antigravity => couriers.antigravity = courier,
        Tool::Notchling => couriers.notchling = courier,
    }
    let clock = e.r.clock.clone();
    Postmen::build(
        e.r.ops.clone(),
        couriers,
        e.r.verifier.clone(),
        e.r.acting_switch(),
        Arc::new(move || clock.load(Ordering::SeqCst)),
    )
}

impl Env {
    fn try_once(&self, postmen: &Postmen, session: &str, id: &str) {
        let next = self.r.ops.store().get(id).unwrap().unwrap().next_ms;
        let at = next.map_or(T0, |next| next.max(self.r.clock.load(Ordering::SeqCst)));
        self.r.clock.store(at, Ordering::SeqCst);
        postmen.postman(session).pass(at);
    }
}

#[test]
fn tries_that_keep_failing_after_the_press_bring_the_card_back_with_the_note() {
    for (tool, session) in TOOLS {
        let e = env();
        let id = e.add_as(tool, session, "boxed", OLD);
        e.move_to(&id, State::Box, Some(Why::NotCleared));
        e.notice.sweep(T0);
        e.press(ActionId::Send);
        let postmen = failing(&e, tool, "The tool is not installed");
        for tries in 1..TRIES_BEFORE_THE_CARD {
            e.try_once(&postmen, session, &id);
            assert_eq!(e.r.ops.store().get(&id).unwrap().unwrap().tries, tries);
            e.notice.sweep(LATER);
            assert!(e.open().is_empty(), "{tool:?} after {tries} tries");
        }
        e.try_once(&postmen, session, &id);
        assert_eq!(e.state(&id).unwrap().1, Some(Why::Retry), "{tool:?}");
        e.notice.sweep(LATER);
        let detail = e.card().detail;
        assert!(
            detail.starts_with("Couldn't send: The tool is not installed. 1 message"),
            "{tool:?}: {detail}"
        );
        assert!(lock(&e.notice.sent).is_empty(), "{tool:?}");
    }
}

#[test]
fn the_tries_before_the_press_do_not_count() {
    for (tool, session) in TOOLS {
        let e = env();
        let id = e.add_as(tool, session, "retrying", OLD);
        let postmen = failing(&e, tool, "no answer");
        for _ in 0..TRIES_BEFORE_THE_CARD {
            e.try_once(&postmen, session, &id);
        }
        e.notice.sweep(T0);
        e.press(ActionId::Send);
        e.try_once(&postmen, session, &id);
        e.notice.sweep(LATER);
        assert!(e.open().is_empty(), "{tool:?}: {:?}", e.open());
    }
}

#[test]
fn a_stopped_message_counts_its_tries_from_the_restart() {
    for (tool, session) in TOOLS {
        let e = env();
        let id = e.add_as(tool, session, "stopped", OLD);
        let postmen = failing(&e, tool, "no answer");
        for _ in 0..TRIES_BEFORE_THE_CARD {
            e.try_once(&postmen, session, &id);
        }
        e.move_to(&id, State::Stopped, None);
        e.notice.sweep(T0);
        e.press(ActionId::Send);
        for _ in 0..TRIES_BEFORE_THE_CARD {
            e.try_once(&postmen, session, &id);
        }
        e.notice.sweep(LATER);
        let detail = e.card().detail;
        assert!(
            detail.starts_with("Couldn't send: no answer."),
            "{tool:?}: {detail}"
        );
    }
}

#[test]
fn a_message_that_may_be_in_is_never_sent_again_by_the_card() {
    for (tool, session) in TOOLS {
        let e = env();
        let maybe = e.add_as(tool, session, "may be in", OLD);
        e.move_to(&maybe, State::Unsure, Some(Why::NotFound));
        let boxed = e.add_as(tool, session, "boxed", OLD);
        e.move_to(&boxed, State::Box, Some(Why::NotCleared));
        e.notice.sweep(T0);
        let detail = e.card().detail;
        assert!(detail.starts_with(&unsure_note(1)), "{tool:?}: {detail}");
        assert_eq!(e.actions(), [ActionId::Send, ActionId::Discard]);
        e.press(ActionId::Send);
        let states = e.states(&[&maybe, &boxed]);
        assert_eq!(states, [State::Unsure, State::Queued], "{tool:?}");
        let detail = e.card().detail;
        assert!(detail.starts_with(&unsure_note(1)), "{tool:?}: {detail}");
        counted(&detail, 1);
        assert_eq!(e.actions(), [ActionId::Discard], "{tool:?}");
        e.notice.sweep(LATER);
        assert_eq!(e.card().detail, detail);
        e.press(ActionId::Discard);
        assert_eq!(e.state(&maybe), None);
        assert!(e.state(&boxed).is_some());
    }
}

#[test]
fn a_message_behind_one_that_never_steps_aside_comes_back_with_it() {
    for (tool, session) in TOOLS {
        let e = env();
        let maybe = e.add_as(tool, session, "may be in", OLD);
        e.move_to(&maybe, State::Box, Some(Why::NotCleared));
        let behind = e.add_as(tool, session, "behind", OLD);
        e.notice.sweep(T0);
        e.struck_unsure(&maybe);
        e.press(ActionId::Send);
        let states = e.states(&[&maybe, &behind]);
        assert_eq!(states, [State::Unsure, State::Queued], "{tool:?}");
        let detail = e.card().detail;
        assert!(detail.starts_with(&unsure_note(1)), "{tool:?}: {detail}");
        counted(&detail, 2);
        assert!(lock(&e.notice.sent).is_empty(), "{tool:?}");
    }
}

#[test]
fn a_try_that_ends_unsure_during_the_wake_is_not_sent_again() {
    for (tool, session) in TOOLS {
        let e = env();
        let stop = Arc::new(AtomicUsize::new(7));
        e.everyone_stopped_at(&stop);
        let id = e.add_as(tool, session, "again", OLD);
        let store = e.r.ops.store();
        let retry = Some(Why::Retry);
        store
            .set_state(&id, &[State::Queued], State::Waiting, retry, None, T0)
            .unwrap();
        let store = store.clone();
        e.r.ops.set_resume(Arc::new(move |row, _| {
            let (from, why) = ([State::Waiting], Some(Why::NotFound));
            store
                .set_state(&row.id, &from, State::Unsure, why, None, T0)
                .unwrap();
            Ok(())
        }));
        e.notice.sweep(T0);
        e.press(ActionId::Send);
        assert_eq!(e.state(&id).unwrap().0, State::Unsure, "{tool:?}");
        let detail = e.card().detail;
        assert!(detail.starts_with(&unsure_note(1)), "{tool:?}: {detail}");
        assert_eq!(e.actions(), [ActionId::Discard], "{tool:?}");
    }
}

#[test]
fn an_old_refusal_does_not_hide_why_a_later_try_failed() {
    for (tool, session) in TOOLS {
        for raced in ["taken", "changed"] {
            let e = env();
            let stop = Arc::new(AtomicUsize::new(7));
            e.everyone_stopped_at(&stop);
            let id = e.add_as(tool, session, "again", OLD);
            match raced {
                "taken" => e.waits_on(&id, Why::Wake),
                _ => e.move_to(&id, State::Stopped, None),
            }
            if raced == "taken" {
                let retry = (State::Waiting, Some(Why::Retry));
                let store = e.r.ops.store();
                store
                    .set_state(&id, &[retry.0], retry.0, retry.1, None, T0)
                    .unwrap();
            }
            let store = e.r.ops.store().clone();
            e.r.ops.set_resume(Arc::new(move |row, _| {
                match row.state {
                    State::Stopped => {
                        store
                            .set_state(&row.id, &[State::Stopped], State::Queued, None, None, T0)
                            .unwrap();
                    }
                    _ => {
                        store.take(&row.id, T0).unwrap();
                    }
                }
                Ok(())
            }));
            e.notice.sweep(T0);
            e.press(ActionId::Send);
            assert!(e.open().is_empty(), "{tool:?} {raced}: {:?}", e.open());
            let from = e.state(&id).unwrap().0;
            e.r.ops
                .store()
                .set_state(&id, &[from], State::Waiting, Some(Why::Retry), None, T0)
                .unwrap();
            e.r.ops.set_shown(&id, Some(Why::Wake));
            e.r.ops.set_note(&id, Some("No directory".into()));
            e.notice.sweep(LATER);
            let detail = e.card().detail;
            assert!(
                detail.starts_with("Couldn't wake the session: No directory."),
                "{tool:?} {raced}: {detail}"
            );
        }
    }
}

#[test]
fn tries_that_ran_out_under_the_same_stop_do_not_blame_a_new_one() {
    for (tool, session) in TOOLS {
        let e = env();
        let stop = Arc::new(AtomicUsize::new(7));
        e.everyone_stopped_at(&stop);
        let id = e.add_as(tool, session, "wake me", OLD);
        e.notice.sweep(T0);
        e.press(ActionId::Send);
        e.move_to(&id, State::Stopped, None);
        e.notice.sweep(LATER);
        let detail = e.card().detail;
        assert!(
            detail.starts_with(notchling_locale::inbox::outbox_not_woken()),
            "{tool:?}: {detail}"
        );
        e.press(ActionId::Send);
        stop.store(9, Ordering::SeqCst);
        e.move_to(&id, State::Stopped, None);
        e.notice.sweep(LATER + 1_000);
        let detail = e.card().detail;
        assert!(
            detail.starts_with(notchling_locale::inbox::outbox_stopped_since()),
            "{tool:?}: {detail}"
        );
    }
}

#[test]
fn a_wake_that_cannot_be_done_for_a_queued_message_is_said_at_once() {
    for (tool, session) in TOOLS {
        let e = env();
        let stop = Arc::new(AtomicUsize::new(7));
        e.everyone_stopped_at(&stop);
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        e.r.ops.set_resume(Arc::new(move |_, _| {
            count.fetch_add(1, Ordering::SeqCst);
            Err(ApiError::new(ErrorCode::Failed, "The folder is gone."))
        }));
        let first = e.add_as(tool, session, "first", OLD);
        let second = e.add_as(tool, session, "second", OLD);
        e.notice.sweep(T0);
        e.press(ActionId::Send);
        assert_eq!(calls.load(Ordering::SeqCst), 1, "{tool:?}");
        let detail = e.card().detail;
        assert!(
            detail.starts_with("The folder is gone. 2 messages"),
            "{tool:?}: {detail}"
        );
        let states = e.states(&[&first, &second]);
        assert_eq!(states, [State::Queued, State::Queued]);
    }
}

#[test]
fn a_refused_wake_runs_once_however_many_messages_wait() {
    for first_is in [State::Stopped, State::Queued] {
        let e = env();
        e.wakes_for_real();
        e.user_stops();
        e.r.launched.refuses.store(true, Ordering::SeqCst);
        let ids = [
            e.add(IDLE, "one", OLD),
            e.add(IDLE, "two", OLD),
            e.add(IDLE, "three", OLD),
        ];
        if first_is == State::Stopped {
            for id in &ids {
                e.move_to(id, State::Stopped, None);
            }
        }
        e.notice.sweep(T0);
        e.press(ActionId::Send);
        assert_eq!(e.respawns(), 1, "{first_is:?}");
        e.deliver();
        assert_eq!(e.respawns(), 1, "{first_is:?}: delivery uses the answer");
    }
}

#[test]
fn messages_behind_the_one_that_woke_are_not_left_stopped() {
    let e = env();
    e.wakes_for_real();
    let ids = [
        e.left_stopped("stopped", "one"),
        e.add(IDLE, "two", OLD),
        e.add(IDLE, "three", OLD),
    ];
    e.notice.sweep(T0);
    e.press(ActionId::Send);
    for _ in 0..4 {
        e.deliver();
    }
    for id in &ids {
        let state = e.state(id).map(|row| row.0);
        assert_ne!(state, Some(State::Stopped), "{id}");
    }
    assert_eq!(e.respawns(), 1);
}

#[test]
fn a_watch_ends_and_says_the_message_still_waits() {
    for (tool, session) in TOOLS {
        let e = env();
        let id = e.add_as(tool, session, "boxed", OLD);
        e.move_to(&id, State::Box, Some(Why::NotCleared));
        e.notice.sweep(T0);
        e.press(ActionId::Send);
        e.move_to(&id, State::Waiting, Some(Why::Dialog));
        for at in (0..WATCH_FOR_MS).step_by(ONE_LOOK_MS as usize) {
            e.notice.sweep(LATER + at);
        }
        assert!(e.open().is_empty(), "{tool:?}: {:?}", e.open());
        e.notice.sweep(LATER + WATCH_FOR_MS);
        let detail = e.card().detail;
        assert!(
            detail.starts_with(notchling_locale::inbox::outbox_still_waiting()),
            "{tool:?}: {detail}"
        );
        assert!(lock(&e.notice.sent).is_empty(), "{tool:?}");
    }
}
