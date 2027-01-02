use super::*;
use notchling_engine::reply::exec::Failure;
use notchling_local_api::{ApiError, ErrorCode};

const LATER: i64 = T0 + 1_000;
const STOPPED_SINCE: &str =
    "The session was stopped after this card appeared. Press Resume and Send to wake it.";

impl Env {
    pub(super) fn card(&self) -> Item {
        let mut open = self.open();
        assert_eq!(open.len(), 1, "one open card: {open:?}");
        open.remove(0)
    }

    pub(super) fn press(&self, action: ActionId) {
        let id = self.card().id;
        let outcome = self.inbox.ops.decide(&id, action, "mac").unwrap();
        assert!(outcome.answered);
        self.notice.drain();
    }

    fn label(&self) -> String {
        let card = self.card();
        let primary = card.actions.iter().find(|a| a.primary).unwrap();
        assert_eq!(primary.id, ActionId::Send);
        primary.label.clone()
    }

    fn stopped_again(&self) {
        let mut stops = self.r.files.stops.lock().unwrap();
        stops.insert(IDLE.into(), T0 + 5_000);
    }

    fn unsure(&self, text: &str) -> String {
        let id = self.add(IDLE, text, OLD);
        self.put(&id, State::Queued, State::Unsure, Some(Why::NotFound));
        id
    }

    fn boxed(&self, text: &str) -> String {
        let id = self.add(IDLE, text, OLD);
        self.put(&id, State::Queued, State::Box, Some(Why::NotCleared));
        id
    }

    pub(super) fn deliver(&self) {
        self.r.clock.store(T0, Ordering::SeqCst);
        self.r.postmen.postman(IDLE).pass(T0);
    }

    pub(super) fn user_stops(&self) {
        let mut states = self.r.files.states.lock().unwrap();
        states.insert(IDLE.into(), "stopped".into());
        drop(states);
        self.r.files.processes.lock().unwrap().remove(IDLE);
    }

    pub(super) fn resume_fails(&self, why: &'static str) {
        self.r.ops.set_resume(Arc::new(move |_, _| {
            Err(ApiError::new(ErrorCode::Failed, why))
        }));
    }

    pub(super) fn waits_on(&self, id: &str, shown: Why) {
        self.r
            .ops
            .store()
            .set_state(id, &[State::Queued], State::Waiting, None, None, T0)
            .unwrap();
        self.r.ops.set_shown(id, Some(shown));
    }
}

fn resume_and_send() -> &'static str {
    notchling_locale::chat::outbox_resume_send()
}

#[test]
fn a_stopped_sessions_card_says_resume_and_send_and_one_press_sends() {
    let e = env();
    e.wakes_for_real();
    let id = e.left_stopped("stopped", "later");
    e.notice.sweep(T0);
    assert_eq!(e.label(), resume_and_send());
    e.press(ActionId::Send);
    assert_eq!(e.respawns(), 1);
    assert_eq!(e.state(&id).unwrap().0, State::Queued);
    e.notice.sweep(LATER);
    assert!(e.open().is_empty(), "{:?}", e.open());
}

#[test]
fn a_stop_after_a_plain_send_card_wakes_nothing_and_the_card_is_right_now() {
    let e = env();
    e.wakes_for_real();
    let id = e.boxed("typed over");
    e.notice.sweep(T0);
    assert_eq!(e.label(), "Send");
    e.user_stops();
    e.press(ActionId::Send);
    assert_eq!(e.respawns(), 0);
    assert_eq!(e.state(&id).unwrap().0, State::Box);
    assert_eq!(e.label(), resume_and_send());
    assert!(
        e.card().detail.starts_with(STOPPED_SINCE),
        "{}",
        e.card().detail
    );
    e.press(ActionId::Discard);
    assert_eq!(e.state(&id), None);
}

#[test]
fn a_session_resumed_and_stopped_again_since_the_card_is_not_woken() {
    let e = env();
    e.wakes_for_real();
    let id = e.left_stopped("stopped", "later");
    e.notice.sweep(T0);
    e.stopped_again();
    e.press(ActionId::Send);
    assert_eq!(e.respawns(), 0);
    assert_eq!(e.state(&id).unwrap().0, State::Stopped);
    assert_eq!(e.label(), resume_and_send());
    assert!(
        e.card().detail.starts_with(STOPPED_SINCE),
        "{}",
        e.card().detail
    );
    e.press(ActionId::Send);
    assert_eq!(e.respawns(), 1, "the stop the card was shown for");
    assert_eq!(e.state(&id).unwrap().0, State::Queued);
    assert!(e.open().is_empty());
}

#[test]
fn a_resume_that_fails_brings_the_card_back_with_the_reason_first() {
    let e = env();
    e.wakes_for_real();
    let first = e.left_stopped("stopped", "first");
    let behind = e.add(IDLE, "behind it", OLD);
    e.notice.sweep(T0);
    e.resume_fails("The folder is gone.");
    e.press(ActionId::Send);
    assert_eq!(e.state(&first).unwrap().0, State::Stopped);
    assert_eq!(e.state(&behind).unwrap().0, State::Queued);
    assert_eq!(
        e.card().detail,
        "The folder is gone. 2 messages to n haven't gone out for 7 days."
    );
    assert_eq!(e.label(), resume_and_send());
}

#[test]
fn a_refusal_without_a_full_stop_does_not_run_into_the_count() {
    let e = env();
    e.wakes_for_real();
    e.left_stopped("stopped", "first");
    e.notice.sweep(T0);
    e.resume_fails("No job to respawn\n  here");
    e.press(ActionId::Send);
    assert_eq!(
        e.card().detail,
        "No job to respawn here. 1 message to n hasn't gone out for 7 days."
    );
}

#[test]
fn a_wake_claude_code_refuses_brings_the_card_back_with_its_words() {
    let e = env();
    e.wakes_for_real();
    let id = e.left_stopped("stopped", "is it green?");
    e.notice.sweep(T0);
    e.r.launched.refuses.store(true, Ordering::SeqCst);
    *e.r.launched.says.lock().unwrap() = "No job to respawn".into();
    *e.r.screen.lock().unwrap() = vec![
        "Waking session 5de74ffd…".into(),
        "Couldn't wake 5de74ffd — No such directory".into(),
    ];
    e.press(ActionId::Send);
    e.notice.sweep(LATER);
    assert!(e.open().is_empty(), "nothing has failed yet");
    e.deliver();
    assert_eq!(
        e.state(&id).unwrap().0,
        State::Waiting,
        "{:?}",
        e.r.ops.note(&id)
    );
    e.notice.sweep(LATER);
    let detail = e.card().detail;
    assert!(
        detail.starts_with("Couldn't wake the session: "),
        "{detail}"
    );
    assert!(detail.contains("No such directory"), "{detail}");
    assert!(
        detail.ends_with("1 message to n hasn't gone out for 7 days."),
        "{detail}"
    );
    assert!(!detail.contains("is it green?"), "{detail}");
}

#[test]
fn a_message_left_waiting_to_be_signed_in_or_trusted_brings_the_card_back() {
    for (shown, said) in [
        (Why::LoginNeeded, "The session is signed out."),
        (Why::Untrusted, "The session's folder isn't trusted."),
    ] {
        let e = env();
        let id = e.boxed("typed over");
        e.notice.sweep(T0);
        e.press(ActionId::Send);
        e.notice.sweep(LATER);
        assert!(e.open().is_empty(), "queued is on its way");
        e.waits_on(&id, shown);
        e.notice.sweep(LATER);
        let detail = e.card().detail;
        assert!(detail.starts_with(said), "{shown:?}: {detail}");
    }
}

#[test]
fn a_switch_turned_off_after_the_press_is_said_on_the_card() {
    let e = env();
    e.boxed("typed over");
    e.notice.sweep(T0);
    let id = e.card().id;
    let outcome = e.inbox.ops.decide(&id, ActionId::Send, "mac").unwrap();
    assert!(outcome.answered);
    e.r.acting_switch().set(false);
    e.notice.drain();
    let detail = e.card().detail;
    assert!(
        detail.starts_with(notchling_locale::inbox::refused_acting_off()),
        "{detail}"
    );
}

#[test]
fn a_try_that_failed_in_passing_does_not_bring_the_card_back() {
    let e = env();
    let id = e.boxed("typed over");
    e.notice.sweep(T0);
    e.press(ActionId::Send);
    e.r.ops
        .store()
        .set_state(
            &id,
            &[State::Queued],
            State::Waiting,
            Some(Why::Retry),
            None,
            T0,
        )
        .unwrap();
    e.r.ops.set_note(&id, Some(Failure::NoInput.to_string()));
    e.notice.sweep(LATER);
    assert!(e.open().is_empty());
}

#[test]
fn three_messages_in_one_stopped_session_go_with_one_press() {
    let e = env();
    e.wakes_for_real();
    let ids = [
        e.left_stopped("stopped", "one"),
        e.add(IDLE, "two", OLD),
        e.add(IDLE, "three", OLD),
    ];
    for id in &ids[1..] {
        e.put(id, State::Queued, State::Stopped, None);
    }
    e.notice.sweep(T0);
    e.press(ActionId::Send);
    for id in &ids {
        assert_eq!(e.state(id).unwrap().0, State::Queued);
    }
    assert_eq!(e.respawns(), 1);
    e.notice.sweep(LATER);
    assert!(e.open().is_empty(), "{:?}", e.open());
}

#[test]
fn messages_noticed_at_different_times_share_one_card_and_one_press() {
    let e = env();
    e.wakes_for_real();
    let first = e.left_stopped("stopped", "first");
    e.notice.sweep(T0);
    let second = e.add(IDLE, "second", OLD);
    e.put(&second, State::Queued, State::Stopped, None);
    e.notice.sweep(T0);
    assert_eq!(
        e.card().detail,
        "2 messages to n haven't gone out for 7 days."
    );
    let replaced = format!("outbox:{IDLE}:{T0}");
    assert_ne!(e.card().id, replaced, "a card never takes a used id");
    e.press(ActionId::Send);
    assert_eq!(e.state(&first).unwrap().0, State::Queued);
    assert_eq!(e.state(&second).unwrap().0, State::Queued);
    assert!(e.open().is_empty());
}

#[test]
fn an_earlier_stopped_message_without_a_card_goes_with_the_later_one() {
    let e = env();
    e.wakes_for_real();
    let earlier = e.left_stopped("stopped", "earlier");
    let noticed = [earlier.clone()];
    e.r.ops.store().mark_noticed(&noticed, T0 - DAY).unwrap();
    let later = e.add(IDLE, "later", OLD);
    e.notice.sweep(T0);
    e.press(ActionId::Send);
    assert_eq!(e.state(&earlier).unwrap().0, State::Queued);
    assert_eq!(e.state(&later).unwrap().0, State::Queued);
    assert!(e.open().is_empty());
}

#[test]
fn one_press_also_wakes_for_messages_not_yet_marked_stopped() {
    let e = env();
    e.wakes_for_real();
    let first = e.unsure("may be in");
    e.user_stops();
    let second = e.add(IDLE, "behind it", OLD);
    e.notice.sweep(T0);
    assert_eq!(e.label(), resume_and_send());
    e.press(ActionId::Send);
    assert_eq!(e.respawns(), 1);
    e.deliver();
    for id in [&first, &second] {
        let state = e.state(id).map(|row| row.0);
        assert_ne!(state, Some(State::Stopped), "{id}");
    }
    e.notice.sweep(LATER);
    let card = e.card();
    let actions: Vec<ActionId> = card.actions.iter().map(|a| a.id).collect();
    assert_eq!(actions, [ActionId::Discard], "{}", card.detail);
    assert!(card.detail.contains("1 message to n"), "{}", card.detail);
}

#[test]
fn a_stop_after_the_press_is_the_reason_the_card_gives() {
    let e = env();
    e.wakes_for_real();
    let id = e.add(IDLE, "queued", OLD);
    e.notice.sweep(T0);
    e.press(ActionId::Send);
    e.user_stops();
    e.put(&id, State::Queued, State::Stopped, None);
    e.notice.sweep(LATER);
    assert_eq!(e.label(), resume_and_send());
    assert!(
        e.card().detail.starts_with(STOPPED_SINCE),
        "{}",
        e.card().detail
    );
}
