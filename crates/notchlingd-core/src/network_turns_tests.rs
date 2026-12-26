use super::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;

const ROW: &str = "codex:one";
const SECOND: i64 = 1000;

#[derive(Clone)]
struct Switches {
    on: Arc<AtomicBool>,
    connected: Arc<AtomicBool>,
    can_act: Arc<AtomicBool>,
    busy: Arc<AtomicBool>,
    refuses: Arc<AtomicBool>,
    mark: Arc<AtomicU64>,
    sent: Arc<Mutex<Vec<String>>>,
}

fn setup() -> (NetworkTurns, Switches) {
    let flag = |on: bool| Arc::new(AtomicBool::new(on));
    let all = Switches {
        on: flag(true),
        connected: flag(true),
        can_act: flag(true),
        busy: flag(false),
        refuses: flag(false),
        mark: Arc::new(AtomicU64::new(1)),
        sent: Arc::default(),
    };
    let read = |flag: &Arc<AtomicBool>| {
        let flag = flag.clone();
        move || flag.load(Ordering::SeqCst)
    };
    let mark = all.mark.clone();
    let (busy, refuses, sent) = (read(&all.busy), read(&all.refuses), all.sent.clone());
    let turns = NetworkTurns::new(NetworkSources {
        connected: Box::new(read(&all.connected)),
        mark: Box::new(move |_| Some(mark.load(Ordering::SeqCst))),
        turns: TurnSources {
            enabled: Box::new(read(&all.on)),
            ended_with_us: Box::new(Vec::new),
            working: Box::new(Vec::new),
            busy: Box::new(move |_| busy()),
            can_act: Box::new(read(&all.can_act)),
            send: Box::new(move |session, text| {
                if refuses() {
                    return Err("not now".into());
                }
                assert_eq!(text, PROMPT);
                sent.lock().unwrap().push(session.to_string());
                Ok(true)
            }),
        },
    });
    (turns, all)
}

impl Switches {
    fn count(&self) -> usize {
        self.sent.lock().unwrap().len()
    }
}

#[test]
fn a_turn_the_network_cut_off_goes_on_once_the_network_is_back() {
    let (turns, all) = setup();
    all.connected.store(false, Ordering::SeqCst);
    turns.heard(ROW, Turn::CutOff, 0);
    turns.tick(600 * SECOND);
    assert_eq!(all.count(), 0);
    all.connected.store(true, Ordering::SeqCst);
    turns.tick(601 * SECOND);
    turns.tick(620 * SECOND);
    assert_eq!(all.count(), 0, "the network gets a moment to settle");
    turns.tick(621 * SECOND);
    turns.tick(900 * SECOND);
    assert_eq!(*all.sent.lock().unwrap(), [ROW]);
}

#[test]
fn it_waits_longer_each_time_and_gives_up() {
    let (turns, all) = setup();
    let mut now = 0;
    for wait in WAITS_MS {
        turns.heard(ROW, Turn::CutOff, now);
        let before = all.count();
        turns.tick(now + wait - 1);
        assert_eq!(all.count(), before);
        now += wait;
        turns.tick(now);
        assert_eq!(all.count(), before + 1);
        now += SECOND;
    }
    turns.heard(ROW, Turn::CutOff, now);
    turns.tick(now + 60 * 60 * SECOND);
    assert_eq!(all.count(), WAITS_MS.len());
}

#[test]
fn a_turn_that_ended_well_or_worked_for_a_while_starts_the_count_again() {
    for well in [true, false] {
        let (turns, all) = setup();
        turns.heard(ROW, Turn::CutOff, 0);
        turns.tick(20 * SECOND);
        assert_eq!(all.count(), 1);
        turns.heard(ROW, Turn::Started, 21 * SECOND);
        let mut now = 25 * SECOND;
        if well {
            turns.heard(ROW, Turn::Ended, now);
        } else {
            now += WORKED_MS;
        }
        turns.heard(ROW, Turn::CutOff, now);
        turns.tick(now + 20 * SECOND);
        assert_eq!(all.count(), 2, "ended well: {well}");
    }
}

#[test]
fn a_session_that_moved_on_or_is_working_is_left_alone() {
    let (turns, all) = setup();
    for next in [Turn::Started, Turn::Ended] {
        turns.heard(ROW, Turn::CutOff, 0);
        turns.heard(ROW, next, SECOND);
        turns.tick(60 * SECOND);
    }
    turns.heard(ROW, Turn::CutOff, 0);
    all.busy.store(true, Ordering::SeqCst);
    turns.tick(60 * SECOND);
    all.busy.store(false, Ordering::SeqCst);
    turns.tick(120 * SECOND);
    assert_eq!(all.count(), 0);
}

#[test]
fn the_setting_and_the_window_end_it_and_acting_off_only_waits() {
    let (turns, all) = setup();
    turns.heard(ROW, Turn::CutOff, 0);
    all.on.store(false, Ordering::SeqCst);
    turns.tick(60 * SECOND);
    all.on.store(true, Ordering::SeqCst);
    turns.tick(120 * SECOND);
    assert_eq!(all.count(), 0);
    turns.heard(ROW, Turn::CutOff, 0);
    turns.tick(WINDOW_MS + 1);
    assert_eq!(all.count(), 0);
    turns.heard(ROW, Turn::CutOff, 0);
    all.can_act.store(false, Ordering::SeqCst);
    turns.tick(60 * SECOND);
    all.can_act.store(true, Ordering::SeqCst);
    turns.tick(61 * SECOND);
    assert_eq!(all.count(), 1);
}

#[test]
fn a_message_that_didnt_go_out_is_tried_again_a_little_later() {
    let (turns, all) = setup();
    turns.heard(ROW, Turn::CutOff, 0);
    all.refuses.store(true, Ordering::SeqCst);
    turns.tick(20 * SECOND);
    all.refuses.store(false, Ordering::SeqCst);
    turns.tick(30 * SECOND);
    assert_eq!(all.count(), 0);
    turns.tick(40 * SECOND);
    assert_eq!(all.count(), 1);
}

#[test]
fn a_session_that_went_on_somewhere_else_is_left_alone() {
    let (turns, all) = setup();
    turns.heard(ROW, Turn::CutOff, 0);
    all.mark.store(2, Ordering::SeqCst);
    turns.tick(6 * SECOND);
    assert_eq!(turns.waiting(), [ROW], "the end of the cut turn itself");
    all.mark.store(3, Ordering::SeqCst);
    turns.tick(20 * SECOND);
    turns.tick(60 * SECOND);
    assert_eq!((all.count(), turns.waiting().len()), (0, 0));
}

#[test]
fn a_turn_that_is_cut_off_again_while_the_message_goes_out_is_not_lost() {
    let turns: Arc<OnceLock<NetworkTurns>> = Arc::default();
    let (again, sent) = (turns.clone(), Arc::new(Mutex::new(0)));
    let count = sent.clone();
    let made = NetworkTurns::new(NetworkSources {
        connected: Box::new(|| true),
        mark: Box::new(|_| None),
        turns: TurnSources {
            enabled: Box::new(|| true),
            ended_with_us: Box::new(Vec::new),
            working: Box::new(Vec::new),
            busy: Box::new(|_| false),
            can_act: Box::new(|| true),
            send: Box::new(move |session, _| {
                *count.lock().unwrap() += 1;
                let turns = again.get().unwrap();
                turns.heard(session, Turn::Started, 20 * SECOND);
                turns.heard(session, Turn::CutOff, 20 * SECOND);
                Ok(true)
            }),
        },
    });
    let _ = turns.set(made);
    let turns = turns.get().unwrap();
    turns.heard(ROW, Turn::CutOff, 0);
    turns.tick(20 * SECOND);
    assert_eq!(turns.waiting(), [ROW]);
    turns.tick(20 * SECOND + WAITS_MS[1] - 1);
    assert_eq!(*sent.lock().unwrap(), 1, "the second wait is longer");
    turns.tick(20 * SECOND + WAITS_MS[1]);
    assert_eq!(*sent.lock().unwrap(), 2);
}
