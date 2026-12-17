use super::*;

fn mailbox() -> Mailbox {
    Mailbox::new(None, Masker::none())
}

#[test]
fn ids_count_up_and_arrival_order_is_kept() {
    let m = mailbox();
    assert_eq!(m.queue("a", "t", None), "q1");
    assert_eq!(m.steer("b", "t", Some("o")), "q2");
    assert_eq!(m.queue("c", "t", None), "q3");
    let ids: Vec<String> = m.pending().into_iter().map(|p| p.id).collect();
    assert_eq!(ids, ["q1", "q2", "q3"]);
    let steers = m.take_steers();
    assert_eq!(steers.len(), 1);
    assert_eq!(steers[0].outbox.as_deref(), Some("o"));
    assert_eq!(m.take_next().map(|p| p.id), Some("q1".to_string()));
    assert_eq!(m.take_next().map(|p| p.id), Some("q3".to_string()));
    assert!(m.take_next().is_none());
}

#[test]
fn has_pending_follows_the_queue() {
    let m = mailbox();
    assert!(!m.has_pending());
    let id = m.queue("a", "t", None);
    assert!(m.has_pending());
    assert!(m.take_back(&id));
    assert!(!m.has_pending());
    m.queue("b", "t", None);
    m.drop_all("x");
    assert!(!m.has_pending());
}

#[test]
fn seeding_keeps_a_resumed_session_from_reusing_an_id() {
    let m = mailbox();
    m.seed(4);
    m.seed(2);
    assert_eq!(m.queue("a", "t", None), "q5");
}

#[test]
fn full_needs_the_user_and_a_sandbox_or_an_unsandboxed_terminal() {
    let m = mailbox();
    assert!(m.set_mode(Mode::Edits, false).is_ok());
    assert!(m.set_mode(Mode::Full, false).is_err());
    assert!(m.set_mode(Mode::Full, true).is_err());
    m.set_sandbox(true, false);
    assert!(m.set_mode(Mode::Full, false).is_err());
    assert!(m.set_mode(Mode::Full, true).is_ok());
    let other = mailbox();
    other.set_sandbox(false, true);
    assert!(other.set_mode(Mode::Full, true).is_ok());
}

#[cfg(unix)]
#[test]
fn auto_needs_the_user_like_full() {
    let m = mailbox();
    m.set_sandbox(true, false);
    let refused = m.set_mode(Mode::Auto, false).unwrap_err();
    assert_eq!(refused, "Only the user can choose Auto mode.");
    assert!(m.set_mode(Mode::Auto, true).is_ok());
    let unsandboxed = mailbox();
    assert!(unsandboxed.set_mode(Mode::Auto, true).is_err());
}

#[test]
fn later_changes_win_and_are_taken_once() {
    let m = mailbox();
    m.begin_turn();
    m.set_model("a").unwrap();
    m.set_model("b").unwrap();
    m.set_effort(Effort::Low);
    let change = m.take_change();
    assert_eq!(change.model.as_deref(), Some("b"));
    assert_eq!(change.effort, Some(Effort::Low));
    assert!(m.take_change().is_empty());
}

#[test]
fn ending_a_turn_hands_back_what_was_set_during_it() {
    let m = mailbox();
    m.begin_turn();
    m.set_model("late").unwrap();
    let change = m.end_turn();
    assert_eq!(change.model.as_deref(), Some("late"));
    assert!(m.take_change().is_empty());
}
