use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use super::*;

#[derive(Default)]
struct Daemon {
    trusted: bool,
    broken: Option<Area>,
    turned: Mutex<Vec<Area>>,
    answers: AtomicUsize,
    turned_off: Mutex<Vec<Area>>,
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

    fn turn_off(&self, area: Area) -> Result<(), String> {
        self.turned_off.lock().unwrap().push(area);
        Ok(())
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
    notice.hears(&[]);
    notice.remember(Loaded {
        on: areas.iter().copied().collect(),
        ask: None,
    });
    for area in areas {
        notice.observe(*area, Said::Off);
    }
    notice
}

fn asks(notice: &RestartNotice, ask: Ask) {
    notice.remember(Loaded {
        ask: Some(ask),
        ..Loaded::default()
    });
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
    notice.observe(Area::Vault, Said::Off);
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
    notice.hears(&[]);
    asks(&notice, Ask::Moved);
    assert!(!notice.state().shows(), "no daemon yet");
    notice.observe(Area::Vault, Said::Off);
    notice.observe(Area::Machines, Said::Off);
    assert!(notice.state().shows());
    assert_eq!(notice.state().due(), []);
    assert_eq!(notice.state().picked(), []);
    notice.pick(Area::Vault);
    let daemon = Arc::new(Daemon {
        trusted: true,
        ..Daemon::default()
    });
    turn_on_picked(
        &notice.state().picked(),
        daemon.clone(),
        &notice,
        APPLY_WAIT,
    );
    assert_eq!(*daemon.turned.lock().unwrap(), [Area::Vault]);
    assert_eq!(daemon.answers.load(Ordering::SeqCst), 1);
    assert!(!notice.state().shows());
}

#[test]
fn not_now_ends_the_question() {
    let notice = RestartNotice::default();
    notice.observe(Area::Vault, Said::Off);
    asks(&notice, Ask::Unreadable("why".into()));
    notice.dismiss();
    assert!(!notice.state().shows());
    notice.observe(Area::Vault, Said::Off);
    assert!(!notice.state().shows());
}
fn asking_with(areas: &[Area]) -> RestartNotice {
    let notice = RestartNotice::default();
    for area in areas {
        notice.observe(*area, Said::Off);
    }
    asks(&notice, Ask::Moved);
    for area in areas {
        notice.pick(*area);
    }
    notice
}

#[test]
fn a_pick_the_daemon_never_got_keeps_the_sheet_and_saves_nothing() {
    let notice = asking_with(&[Area::Vault, Area::Bots]);
    let daemon = Arc::new(Daemon::default());
    turn_on_picked(
        &notice.state().picked(),
        daemon.clone(),
        &notice,
        APPLY_WAIT,
    );
    let state = notice.state();
    assert!(state.shows() && state.stalled());
    assert_eq!(state.picked(), [Area::Vault, Area::Bots]);
    assert_eq!(daemon.answers.load(Ordering::SeqCst), 0);
}

#[test]
fn losing_the_daemon_keeps_an_open_question_and_its_picks() {
    let notice = asking_with(&[Area::Vault]);
    notice.lost();
    assert!(notice.state().shows());
    assert_eq!(notice.state().picked(), [Area::Vault]);
}

struct Silent(Mutex<std::sync::mpsc::Receiver<()>>);

impl TurnOn for Silent {
    fn turn_on(&self, _: Area) -> Result<(), String> {
        let _ = self.0.lock().unwrap().recv_timeout(Duration::from_secs(20));
        Ok(())
    }
}

#[test]
fn a_daemon_that_never_answers_gives_the_sheet_back() {
    let notice = asking_with(&[Area::Vault]);
    let (release, wait) = std::sync::mpsc::channel();
    let started = std::time::Instant::now();
    turn_on_picked(
        &notice.state().picked(),
        Arc::new(Silent(Mutex::new(wait))),
        &notice,
        Duration::from_millis(50),
    );
    assert!(started.elapsed() < Duration::from_secs(10));
    drop(release);
    let state = notice.state();
    assert!(state.shows() && state.stalled());
    assert_eq!(state.picked(), [Area::Vault]);
}

#[test]
fn a_pick_that_lands_after_not_now_is_turned_off_again() {
    let notice = asking_with(&[Area::Vault, Area::Bots]);
    let daemon = Arc::new(Daemon::default());
    turn_on_picked(
        &notice.state().picked(),
        daemon.clone(),
        &notice,
        APPLY_WAIT,
    );
    notice.chose(Area::Bots, true);
    assert_eq!(notice.state().undo(), [], "the yes still stands");
    notice.dismiss();
    for heard in ["the reply", "the event"] {
        notice.chose(Area::Vault, true);
        assert_eq!(notice.state().undo(), [Area::Vault], "{heard}");
    }
    undo_late(daemon.as_ref(), &notice);
    assert_eq!(*daemon.turned_off.lock().unwrap(), [Area::Vault]);
    assert_eq!(notice.state().undo(), []);
    notice.hears(&[]);
    notice.observe(Area::Vault, Said::Off);
    assert_eq!(notice.state().due(), []);
}

#[test]
fn a_new_yes_after_not_now_stays_on() {
    let notice = asking_with(&[Area::Vault]);
    notice.applying(&[Area::Vault]);
    notice.stall();
    notice.dismiss();
    notice.wants(Area::Vault);
    notice.chose(Area::Vault, true);
    assert_eq!(notice.state().undo(), []);
}

#[test]
fn a_restore_that_lands_after_an_off_is_turned_off_again() {
    let notice = remembered(&[Area::Vault]);
    notice.chose(Area::Vault, false);
    notice.restored(Area::Vault);
    assert_eq!(notice.state().undo(), [Area::Vault]);
}

#[test]
fn a_pick_seen_on_before_its_reply_stays_on() {
    let notice = asking_with(&[Area::Acting]);
    notice.applying(&[Area::Acting]);
    notice.observe(Area::Acting, Said::On);
    notice.chose(Area::Acting, true);
    assert_eq!(notice.state().undo(), []);
}

struct OffMeanwhile(Arc<RestartNotice>);

impl TurnOn for OffMeanwhile {
    fn turn_on(&self, area: Area) -> Result<(), String> {
        self.0.changed(area, true, false);
        if area == Area::Bots {
            self.0.chose(Area::Vault, false);
        }
        Ok(())
    }
}

#[test]
fn an_off_while_the_other_picks_are_applied_stays_off() {
    let notice = Arc::new(asking_with(&[Area::Vault, Area::Bots]));
    turn_on_picked(
        &notice.state().picked(),
        Arc::new(OffMeanwhile(notice.clone())),
        &notice,
        APPLY_WAIT,
    );
    notice.hears(&[]);
    notice.observe(Area::Vault, Said::Off);
    notice.observe(Area::Bots, Said::Off);
    assert_eq!(notice.state().due(), [Area::Bots]);
}

struct Gone;

impl TurnOn for Gone {
    fn turn_on(&self, _: Area) -> Result<(), String> {
        Err("not running".into())
    }

    fn reached(&self) -> bool {
        false
    }

    fn gone(&self) -> bool {
        true
    }
}

#[test]
fn a_later_yes_is_not_undone_when_the_pick_could_not_have_landed() {
    let notice = asking_with(&[Area::Vault]);
    turn_on_picked(
        &notice.state().picked(),
        Arc::new(Gone),
        &notice,
        APPLY_WAIT,
    );
    notice.dismiss();
    notice.chose(Area::Vault, true);
    assert_eq!(notice.state().undo(), []);
}
