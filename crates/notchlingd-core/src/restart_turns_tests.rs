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
                    Ok(true)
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
    rig.works(&["codex:c1", "notchling:n1"]);
    new.tick(T0 + 30_000);
    rig.works(&[]);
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

#[derive(Default)]
struct Processes(Mutex<BTreeMap<u32, u64>>);

impl notchling_engine::delegate::claude_jobs::Pids for Processes {
    fn start_of(&self, pid: u32) -> Option<u64> {
        self.0.lock().unwrap().get(&pid).copied()
    }

    fn group_alive(&self, _pgid: u32) -> bool {
        false
    }

    fn parent_of(&self, _pid: u32) -> Option<u32> {
        None
    }

    fn scan(&self) -> Option<Vec<notchling_engine::delegate::claude_jobs::Seen>> {
        None
    }
}

struct Apart {
    rig: Rig,
    pids: Arc<Processes>,
    end: Arc<Mutex<Left>>,
    signals: Arc<Mutex<Vec<(u32, End)>>>,
    held: Arc<crate::left_turns::LeftTurns>,
    booted_ms: Option<i64>,
}

const C1: &str = "codex:c1";

impl Apart {
    fn new(tag: &str) -> Apart {
        let apart = Apart {
            rig: Rig::new(tag),
            pids: Arc::default(),
            end: Arc::new(Mutex::new(Left::CutOff)),
            signals: Arc::default(),
            held: Arc::default(),
            booted_ms: Some(0),
        };
        apart.pids.0.lock().unwrap().insert(77, 5);
        apart.rig.works(&[C1]);
        apart
    }

    fn daemon(&self) -> RestartTurns {
        let (working, end) = (self.rig.working.clone(), self.end.clone());
        let signals = self.signals.clone();
        self.rig.daemon().with_apart(ApartSources {
            working: Box::new(move || {
                let rows = working.lock().unwrap().clone();
                rows.into_iter().map(|row| (row, 77)).collect()
            }),
            look: Box::new(move |_, _, alive| match alive {
                true => Left::Running,
                false => *end.lock().unwrap(),
            }),
            pids: self.pids.clone(),
            signal: Box::new(move |pid, how| signals.lock().unwrap().push((pid, how))),
            held: self.held.clone(),
            booted_ms: self.booted_ms,
        })
    }

    fn crashes(&self) -> RestartTurns {
        self.daemon().tick(T0);
        self.rig.works(&[]);
        self.daemon()
    }

    fn process_ends(&self) {
        self.pids.0.lock().unwrap().clear();
    }

    fn works_and_ends(&self, daemon: &RestartTurns, at: i64) {
        self.rig.works(&[C1]);
        daemon.tick(at - 1_000);
        self.rig.works(&[]);
        daemon.tick(at);
    }

    fn crashes_again(&self, daemon: &RestartTurns, at: i64) -> RestartTurns {
        self.rig.works(&[C1]);
        self.pids.0.lock().unwrap().insert(77, 5);
        daemon.tick(at);
        self.rig.works(&[]);
        self.process_ends();
        let next = self.daemon();
        next.tick(at + 1_000);
        next.tick(at + 1_000 + SETTLE_MS);
        next
    }

    fn signals(&self) -> Vec<(u32, End)> {
        self.signals.lock().unwrap().clone()
    }

    fn note(&self) -> Option<String> {
        self.note_on(notchling_engine::sessions::AgentGroup::Completed, 0)
    }

    fn note_on(
        &self,
        group: notchling_engine::sessions::AgentGroup,
        written_ms: i64,
    ) -> Option<String> {
        use notchling_engine::sessions::{Agent, AgentTarget};
        let row = Agent {
            id: C1.into(),
            name: String::new(),
            project: String::new(),
            cwd: String::new(),
            group,
            label: String::new(),
            detail: None,
            since_ms: written_ms,
            target: AgentTarget::Job(C1.into()),
            suggested_reply: None,
            transcript_path: None,
            host: String::new(),
            headless: false,
            config_dir: None,
            command: None,
            resume_session_id: None,
            at_prompt: false,
            node: None,
            worktree_path: None,
            blocker: None,
        };
        self.held.mark(vec![row]).remove(0).detail
    }
}

#[test]
fn a_turn_in_a_process_that_died_with_the_daemon_goes_on_after_a_crash() {
    let apart = Apart::new("apart-dies");
    let new = apart.crashes();
    apart.process_ends();
    new.tick(T0 + 1_000);
    assert!(!apart.held.holds(C1));
    new.tick(T0 + 1_000 + SETTLE_MS);
    assert_eq!(apart.rig.sent(), [C1]);
    apart.works_and_ends(&new, T0 + 60_000);
    assert_eq!(apart.rig.sent().len(), 1);
    assert!(!apart.rig.dir.join(FILE).exists());
}

#[test]
fn the_saved_file_names_the_turns_held_for_chat_and_no_others() {
    let apart = Apart::new("apart-saved");
    let saved = || notchling_engine::tools::held_turns::read(&apart.rig.dir);
    apart.daemon().tick(T0);
    assert!(saved().is_empty(), "a running turn isn't held");
    apart.rig.works(&[]);
    let new = apart.daemon();
    new.tick(T0 + 1_000);
    assert_eq!(saved().into_iter().collect::<Vec<_>>(), [C1]);
    apart.process_ends();
    new.tick(T0 + 9_000);
    assert!(saved().is_empty());
}

#[test]
fn a_turn_whose_process_lives_on_is_held_until_it_ends() {
    let apart = Apart::new("apart-lives");
    let new = apart.crashes();
    assert!(apart.held.holds(C1), "held before the first look");
    new.tick(T0 + 1_000);
    new.tick(T0 + WINDOW_MS * 2);
    assert!(apart.held.holds(C1) && apart.rig.sent().is_empty());
    new.stopping(T0 + WINDOW_MS * 2 + 1_000);
    let third = apart.daemon();
    third.tick(T0 + WINDOW_MS * 2 + 2_000);
    assert!(apart.held.holds(C1) && apart.rig.sent().is_empty());
    apart.process_ends();
    third.tick(T0 + WINDOW_MS * 2 + 9_000);
    assert!(!apart.held.holds(C1));
    assert_eq!(apart.rig.sent(), [C1]);
}

#[test]
fn a_turn_kept_from_before_this_boot_is_never_signalled() {
    for (tag, booted_ms) in [("apart-reboot", Some(T0 + 500)), ("apart-no-boot", None)] {
        let mut apart = Apart::new(tag);
        apart.daemon().tick(T0);
        apart.rig.works(&[]);
        apart.booted_ms = booted_ms;
        let new = apart.daemon();
        assert!(!new.let_go(C1, T0 + 1_000));
        assert!(apart.signals().is_empty() && !apart.held.holds(C1));
    }
}

#[test]
fn a_turn_that_ended_by_itself_is_not_continued() {
    let apart = Apart::new("apart-ended");
    let new = apart.crashes();
    apart.process_ends();
    *apart.end.lock().unwrap() = Left::Finished;
    new.tick(T0 + 1_000);
    new.tick(T0 + 1_000 + SETTLE_MS);
    assert!(apart.rig.sent().is_empty() && !apart.held.holds(C1));
}

#[test]
fn another_process_with_the_same_id_is_not_the_turn() {
    let apart = Apart::new("apart-reused");
    let new = apart.crashes();
    apart.pids.0.lock().unwrap().insert(77, 6);
    new.tick(T0 + 1_000);
    new.tick(T0 + 1_000 + SETTLE_MS);
    assert_eq!(apart.rig.sent(), [C1]);
}

#[test]
fn a_crash_longer_ago_than_half_an_hour_is_let_go() {
    let apart = Apart::new("apart-old");
    let new = apart.crashes();
    apart.process_ends();
    new.tick(T0 + WINDOW_MS + 1);
    new.tick(T0 + WINDOW_MS + 1 + SETTLE_MS);
    assert!(apart.rig.sent().is_empty());
}

#[test]
fn a_quit_waits_for_a_process_that_would_not_stop() {
    let apart = Apart::new("apart-quit");
    let old = apart.daemon();
    old.tick(T0);
    old.stopping(T0 + 1_000);
    apart.rig.works(&[]);
    let new = apart.daemon();
    new.tick(T0 + 2_000);
    new.tick(T0 + 2_000 + SETTLE_MS);
    assert!(apart.rig.sent().is_empty() && apart.held.holds(C1));
    apart.process_ends();
    new.tick(T0 + 9_000);
    assert_eq!(apart.rig.sent(), [C1]);
}

#[test]
fn stop_ends_a_turn_from_before_and_nothing_continues_it() {
    let apart = Apart::new("apart-stop");
    let new = apart.crashes();
    new.tick(T0 + 1_000);
    assert!(new.let_go(C1, T0 + 2_000));
    assert_eq!(apart.signals(), [(77, End::Ask)]);
    new.tick(T0 + 3_000);
    assert!(apart.held.holds(C1), "messages wait until it has ended");
    let third = apart.daemon();
    third.tick(T0 + 2_000 + FORCE_MS);
    assert_eq!(apart.signals().last(), Some(&(77, End::Force)));
    apart.process_ends();
    third.tick(T0 + 9_000);
    assert!(!apart.held.holds(C1));
    third.tick(T0 + 9_000 + SETTLE_MS);
    assert!(apart.rig.sent().is_empty());
    assert!(!apart.rig.dir.join(FILE).exists());
}

#[test]
fn stop_never_signals_another_process_with_the_same_id() {
    let apart = Apart::new("apart-stop-reused");
    let new = apart.crashes();
    apart.pids.0.lock().unwrap().insert(77, 6);
    assert!(!new.let_go(C1, T0 + 1_000));
    assert!(apart.signals().is_empty() && !apart.held.holds(C1));
    new.tick(T0 + 2_000);
    new.tick(T0 + 2_000 + SETTLE_MS);
    assert!(apart.rig.sent().is_empty(), "the user stopped it");
}

#[test]
fn a_quit_continues_an_aborted_turn_but_not_one_that_finished_meanwhile() {
    for (end, continued) in [(Left::Finished, 0), (Left::Ended, 1)] {
        let apart = Apart::new(&format!("apart-quit-{continued}"));
        let old = apart.daemon();
        old.tick(T0);
        old.stopping(T0 + 1_000);
        apart.rig.works(&[]);
        apart.process_ends();
        *apart.end.lock().unwrap() = end;
        let new = apart.daemon();
        new.tick(T0 + 2_000);
        new.tick(T0 + 2_000 + SETTLE_MS);
        assert_eq!(apart.rig.sent().len(), continued, "{end:?}");
    }
}

#[test]
fn one_turn_is_continued_twice_in_a_row_and_then_says_it_was_not() {
    use notchling_engine::sessions::AgentGroup;
    let apart = Apart::new("apart-loop");
    let mut daemon = apart.daemon();
    for round in 0..4 {
        assert_eq!(apart.note(), None);
        daemon = apart.crashes_again(&daemon, T0 + round * 60_000);
        if apart.rig.sent().len() < usize::try_from(round).unwrap() + 1 {
            break;
        }
    }
    assert_eq!(apart.rig.sent().len(), 2);
    let said = notchling_locale::chat::session_not_continued();
    assert_eq!(apart.note().as_deref(), Some(said));
    assert_eq!(apart.daemon().state().continued.len(), 1);
    assert_eq!(apart.note().as_deref(), Some(said), "after a restart too");
    let later = T0 + 500_000;
    for group in [AgentGroup::Working, AgentGroup::Completed] {
        assert_eq!(apart.note_on(group, later), None, "a terminal wrote it");
    }
    let left_open = apart.note_on(AgentGroup::Working, T0);
    assert_eq!(left_open.as_deref(), Some(said), "a cut off rollout");
    apart.works_and_ends(&daemon, T0 + 600_000);
    assert_eq!(apart.note(), None, "a new turn runs");
}

#[test]
fn a_turn_that_ends_or_a_message_from_the_user_starts_the_count_again() {
    for by_user in [false, true] {
        let apart = Apart::new(&format!("apart-count-{by_user}"));
        let mut daemon = apart.daemon();
        for round in 0..2 {
            daemon = apart.crashes_again(&daemon, T0 + round * 60_000);
        }
        assert_eq!(apart.rig.sent().len(), 2);
        if by_user {
            daemon.user_said(C1);
        } else {
            apart.works_and_ends(&daemon, T0 + 200_000);
        }
        let _last = apart.crashes_again(&daemon, T0 + 300_000);
        assert_eq!(apart.rig.sent().len(), 3, "by the user: {by_user}");
        assert_eq!(apart.note(), None);
    }
}
