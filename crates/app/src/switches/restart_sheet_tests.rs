use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use super::*;

#[derive(Default)]
struct Daemon {
    trusted: bool,
    broken: Option<Area>,
    turned: Mutex<Vec<Area>>,
    answers: AtomicUsize,
}

impl TurnOn for Daemon {
    fn turn_on(&self, area: Area) -> Result<(), String> {
        self.turned.lock().unwrap().push(area);
        if !self.trusted || self.broken == Some(area) {
            Err("it said no".into())
        } else {
            Ok(())
        }
    }

    fn reached(&self) -> bool {
        self.trusted
    }

    fn answered(&self) {
        self.answers.fetch_add(1, Ordering::SeqCst);
    }
}

fn remembered(areas: &[Area]) -> RestartNotice {
    let notice = RestartNotice::default();
    for area in areas {
        notice.observe(*area, Said::Off, true);
    }
    notice
}

#[test]
fn nothing_shows_before_a_restore_was_tried() {
    let notice = remembered(&[Area::Vault]);
    assert!(!notice.state().shows());
    assert_eq!(notice.state().due(), [Area::Vault]);
}

#[test]
fn a_restore_no_trusted_daemon_answered_stays_hidden_and_is_tried_again_later() {
    let notice = remembered(&[Area::Vault]);
    let daemon = Daemon::default();
    restore(&notice.state().due(), &daemon, &notice);
    assert!(!notice.state().shows());
    assert_eq!(notice.state().due(), []);
    notice.observe(Area::Vault, Said::Off, true);
    assert_eq!(notice.state().due(), [Area::Vault]);
}

#[test]
fn a_restore_a_trusted_daemon_refused_shows_with_the_reason_and_is_not_retried() {
    let notice = remembered(&[Area::Vault, Area::Accounts]);
    let daemon = Daemon {
        trusted: true,
        broken: Some(Area::Vault),
        ..Daemon::default()
    };
    restore(&notice.state().due(), &daemon, &notice);
    let state = notice.state();
    assert!(state.shows());
    assert_eq!(state.offer(), [Area::Vault]);
    assert_eq!(state.reasons(), ["Vault: it said no"]);
    assert_eq!(state.due(), []);
    notice.observe(Area::Vault, Said::Off, true);
    assert_eq!(notice.state().due(), []);
}

#[test]
fn losing_the_daemon_hides_the_sheet() {
    let notice = remembered(&[Area::Vault]);
    notice.fail(Area::Vault, "it said no".into());
    notice.lost();
    assert!(!notice.state().shows());
    assert_eq!(notice.state().offer(), []);
}

#[test]
fn the_one_question_waits_for_a_daemon_and_turns_on_only_what_was_picked() {
    let notice = RestartNotice::default();
    assert!(!notice.state().wants_ask());
    notice.observe(Area::Vault, Said::Off, false);
    notice.observe(Area::Machines, Said::Off, false);
    assert!(notice.state().wants_ask());
    notice.set_ask(Some(Ask::Moved));
    assert!(!notice.state().wants_ask());
    assert!(notice.state().shows());
    assert_eq!(notice.state().due(), []);
    assert_eq!(notice.state().picked(), []);
    notice.pick(Area::Vault);
    let daemon = Daemon {
        trusted: true,
        ..Daemon::default()
    };
    turn_on_picked(&notice.state().picked(), &daemon, &notice);
    assert_eq!(*daemon.turned.lock().unwrap(), [Area::Vault]);
    assert_eq!(daemon.answers.load(Ordering::SeqCst), 1);
    assert!(!notice.state().shows());
}

#[test]
fn not_now_ends_the_question() {
    let notice = RestartNotice::default();
    notice.observe(Area::Vault, Said::Off, false);
    notice.set_ask(Some(Ask::Unreadable("why".into())));
    notice.dismiss();
    assert!(!notice.state().shows());
    notice.observe(Area::Vault, Said::Off, false);
    assert!(!notice.state().wants_ask());
    assert!(!notice.state().shows());
}
