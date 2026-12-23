use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const T0: i64 = 1_800_000_000_000;

struct Rig {
    dir: PathBuf,
    working: Arc<Mutex<Vec<String>>>,
    sent: Arc<Mutex<Vec<String>>>,
    on: Arc<AtomicBool>,
    acting: Arc<AtomicBool>,
    refuses: Arc<AtomicBool>,
}

impl Rig {
    fn new(tag: &str) -> Rig {
        let dir =
            std::env::temp_dir().join(format!("nl-restart-turns-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Rig {
            dir,
            working: Arc::default(),
            sent: Arc::default(),
            on: Arc::new(AtomicBool::new(true)),
            acting: Arc::new(AtomicBool::new(true)),
            refuses: Arc::default(),
        }
    }

    fn daemon(&self) -> RestartTurns {
        let (on, acting, refuses) = (self.on.clone(), self.acting.clone(), self.refuses.clone());
        let (all, hosted, busy, sent) = (
            self.working.clone(),
            self.working.clone(),
            self.working.clone(),
            self.sent.clone(),
        );
        RestartTurns::open(
            &self.dir,
            TurnSources {
                enabled: Box::new(move || on.load(Ordering::SeqCst)),
                can_act: Box::new(move || acting.load(Ordering::SeqCst)),
                working: Box::new(move || all.lock().unwrap().clone()),
                busy: Box::new(move |row| busy.lock().unwrap().iter().any(|id| id == row)),
                ended_with_us: Box::new(move || {
                    let mut ids = hosted.lock().unwrap().clone();
                    ids.retain(|id| id.starts_with("notchling:"));
                    ids
                }),
                send: Box::new(move |session, text| {
                    assert_eq!(text, PROMPT);
                    if refuses.load(Ordering::SeqCst) {
                        return Err("not yet".into());
                    }
                    sent.lock().unwrap().push(session.to_string());
                    Ok(())
                }),
            },
        )
    }

    fn works(&self, ids: &[&str]) {
        *self.working.lock().unwrap() = ids.iter().map(ToString::to_string).collect();
    }

    fn sent(&self) -> Vec<String> {
        self.sent.lock().unwrap().clone()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn turns_a_restart_cut_off_go_on_once() {
    let rig = Rig::new("once");
    let old = rig.daemon();
    rig.works(&["codex:c1", "notchling:n1"]);
    old.tick(T0);
    old.stopping(T0 + 1_000);
    rig.works(&[]);
    old.tick(T0 + 2_000);
    let new = rig.daemon();
    new.tick(T0 + 10_000);
    assert!(rig.sent().is_empty(), "the lists are still being read");
    new.tick(T0 + 10_000 + SETTLE_MS);
    assert_eq!(rig.sent(), ["codex:c1", "notchling:n1"]);
    new.tick(T0 + 40_000);
    new.stopping(T0 + 41_000);
    let third = rig.daemon();
    third.tick(T0 + 50_000);
    third.tick(T0 + 60_000);
    assert_eq!(rig.sent().len(), 2);
    assert!(!rig.dir.join(FILE).exists());
}

#[test]
fn a_crash_only_goes_on_with_turns_that_died_with_the_daemon() {
    let rig = Rig::new("crash");
    rig.works(&["codex:c1", "notchling:n1"]);
    rig.daemon().tick(T0);
    rig.works(&[]);
    let new = rig.daemon();
    new.tick(T0 + 1_000);
    new.tick(T0 + 1_000 + SETTLE_MS);
    assert_eq!(rig.sent(), ["notchling:n1"]);
}

#[test]
fn it_waits_until_it_may_act_and_gives_up_after_half_an_hour() {
    let rig = Rig::new("wait");
    rig.works(&["notchling:n1", "notchling:n2"]);
    rig.daemon().stopping(T0);
    rig.works(&[]);
    rig.acting.store(false, Ordering::SeqCst);
    let new = rig.daemon();
    new.tick(T0 + 1_000);
    new.tick(T0 + 60_000);
    assert!(rig.sent().is_empty());
    rig.acting.store(true, Ordering::SeqCst);
    rig.refuses.store(true, Ordering::SeqCst);
    new.tick(T0 + 70_000);
    let again = rig.daemon();
    again.tick(T0 + 80_000);
    rig.refuses.store(false, Ordering::SeqCst);
    again.tick(T0 + WINDOW_MS + 1);
    assert!(rig.sent().is_empty(), "nobody expects it any more");
    assert!(!rig.dir.join(FILE).exists());
}

#[test]
fn a_session_that_already_works_again_or_a_setting_that_is_off_sends_nothing() {
    let rig = Rig::new("off");
    rig.works(&["notchling:n1"]);
    rig.daemon().stopping(T0);
    let new = rig.daemon();
    new.tick(T0 + 1_000);
    new.tick(T0 + 1_000 + SETTLE_MS);
    assert!(rig.sent().is_empty(), "the user was faster");
    new.stopping(T0 + 20_000);
    rig.works(&[]);
    rig.on.store(false, Ordering::SeqCst);
    let off = rig.daemon();
    off.tick(T0 + 21_000);
    off.tick(T0 + 21_000 + SETTLE_MS);
    assert!(rig.sent().is_empty());
    assert!(!rig.dir.join(FILE).exists());
}

#[test]
fn an_unchanged_list_is_written_once_a_minute() {
    let rig = Rig::new("beat");
    let daemon = rig.daemon();
    rig.works(&["notchling:n1"]);
    daemon.tick(T0);
    let read = || std::fs::read_to_string(rig.dir.join(FILE)).unwrap();
    let first = read();
    daemon.tick(T0 + 1_000);
    assert_eq!(read(), first);
    daemon.tick(T0 + BEAT_MS);
    assert_ne!(read(), first);
}

#[test]
fn a_turn_that_ended_just_before_the_stop_is_not_told_to_go_on() {
    let rig = Rig::new("ended");
    let old = rig.daemon();
    rig.works(&["notchling:n1"]);
    old.tick(T0);
    rig.works(&[]);
    old.stopping(T0 + 1_000);
    assert!(!rig.dir.join(FILE).exists());
    let new = rig.daemon();
    new.tick(T0 + 2_000);
    new.tick(T0 + 2_000 + SETTLE_MS);
    assert!(rig.sent().is_empty());
}

#[test]
fn a_message_lost_in_a_dead_hosts_queue_does_not_silence_the_restart() {
    let hosted = "notchling:n1";
    assert_eq!(tell(Ahead::InQueue, hosted, false), Tell::PastTheQueue);
    assert_eq!(tell(Ahead::InQueue, hosted, true), Tell::NotNeeded);
    assert_eq!(tell(Ahead::InQueue, "codex:c1", false), Tell::NotNeeded);
    assert_eq!(tell(Ahead::Message, hosted, false), Tell::NotNeeded);
    assert_eq!(tell(Ahead::Nothing, hosted, false), Tell::Now);
    assert_eq!(tell(Ahead::Stuck, hosted, false), Tell::Later);
}
