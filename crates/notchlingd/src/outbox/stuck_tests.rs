#[path = "stuck_taken_tests.rs"]
mod taken;
#[path = "stuck_world_tests.rs"]
mod world;

use self::world::{Folder, StoppedBy, World, FIRST, SECOND, STEP_MS, TURN_AGAIN_MS};
use super::*;
use crate::outbox_verify::LOOK_GAP_MS;
use notchling_engine::outbox::{Tool, Why, ANSWER_HOLD_MS, GONE_AFTER_MS, UNSURE_HOLD_MS};
use notchling_engine::outbox::{VERIFY_LOOK_MS, WAKE_AFTER_MS};
use std::sync::atomic::AtomicUsize;

const LOST_AFTER_MS: i64 = GONE_AFTER_MS + VERIFY_LOOK_MS;
const WOKEN_AFTER_MS: i64 = WAKE_AFTER_MS + TURN_AGAIN_MS;
const KNOWN_WAIT_MS: i64 = LOST_AFTER_MS + UNSURE_HOLD_MS + WOKEN_AFTER_MS + 2 * VERIFY_LOOK_MS;
const SERVICE_STARTS_IT_MS: i64 = 20_000;
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DIES: i64 = T0 + MINUTE;
const COMES_BACK: i64 = T0 + 2 * MINUTE;
const NEXT_DAY: i64 = T0 + 8 * HOUR;
const TURN_LEFT_MS: i64 = GONE_AFTER_MS + 2 * VERIFY_LOOK_MS;
const LONG_STEP_MS: i64 = LOOK_GAP_MS;
const PAST_EVERY_TIMER_MS: i64 = 3 * ANSWER_HOLD_MS;
const THREADS: usize = 8;
const IN_QUEUE: Option<(State, Option<Why>)> = Some((State::InQueue, None));
const BEHIND: Option<(State, Option<Why>)> = Some((State::Queued, None));

#[derive(Debug, Clone, Copy, PartialEq)]
enum Died {
    Session,
    Notchling,
    Both,
    Mac,
}

const DEATHS: [Died; 4] = [Died::Session, Died::Notchling, Died::Both, Died::Mac];
const LEFT_BEHIND: [&str; 5] = ["working", "blocked", "failed", "done", "idle"];

#[derive(Debug, Clone, Copy)]
struct Cell {
    tool: Tool,
    state: State,
    why: Option<Why>,
    holder_known: bool,
    died: Died,
    back: bool,
    left: &'static str,
}

fn states_of(why: Why) -> &'static [State] {
    match why {
        Why::Dialog | Why::Queue | Why::Turn | Why::Retry => &[State::Waiting],
        Why::Checking | Why::Unreadable | Why::LoginNeeded => &[State::Waiting],
        Why::Wake | Why::Untrusted | Why::Waking => &[State::Waiting],
        Why::Answer => &[State::Waiting, State::Unsure],
        Why::NotFound => &[State::Gone, State::Unsure],
        Why::Restart | Why::Dropped | Why::TakenBack | Why::Lost => &[State::Unsure],
        Why::NotCleared | Why::Mixed => &[State::Box],
    }
}

fn has_a_queue(tool: Tool) -> bool {
    match tool {
        Tool::Claude | Tool::Notchling => true,
        Tool::Codex | Tool::Antigravity => false,
    }
}

fn opens_dialogs(tool: Tool) -> bool {
    match tool {
        Tool::Claude => true,
        Tool::Notchling | Tool::Codex | Tool::Antigravity => false,
    }
}

fn is_woken(tool: Tool) -> bool {
    match tool {
        Tool::Claude => true,
        Tool::Notchling | Tool::Codex | Tool::Antigravity => false,
    }
}

fn left_behind(tool: Tool, died: Died, back: bool) -> &'static [&'static str] {
    match died {
        Died::Mac if is_woken(tool) && !back => &LEFT_BEHIND,
        Died::Session | Died::Both if !back => &["failed"],
        _ => &["working"],
    }
}

fn holders(tool: Tool, state: State) -> &'static [bool] {
    match (state, tool) {
        (State::InQueue, Tool::Claude) => &[true, false],
        (State::InQueue, Tool::Codex | Tool::Antigravity) => &[],
        _ => &[true],
    }
}

fn cells(tool: Tool) -> Vec<Cell> {
    let mut all = Vec::new();
    for &state in State::ALL {
        let kept = Why::ALL
            .iter()
            .copied()
            .filter(|why| why.stored().is_some())
            .filter(|why| *why != Why::Answer || opens_dialogs(tool));
        let known = kept.filter(|why| states_of(*why).contains(&state));
        for why in std::iter::once(None).chain(known.map(Some)) {
            for &holder_known in holders(tool, state) {
                for died in DEATHS {
                    for back in [false, true] {
                        let files = left_behind(tool, died, back).iter();
                        all.extend(files.map(|left| Cell {
                            tool,
                            state,
                            why,
                            holder_known,
                            died,
                            back,
                            left,
                        }));
                    }
                }
            }
        }
    }
    all
}

fn holds_the_next(state: State) -> bool {
    match state {
        State::Queued | State::Waiting | State::Sending | State::InQueue => true,
        State::Box | State::Stopped | State::Gone => true,
        State::Unsure => false,
    }
}

fn rests(row: &Row) -> bool {
    match row.state {
        State::Queued | State::Sending | State::InQueue => false,
        State::Waiting => row.why == Some(Why::Retry) && row.next_ms.is_some(),
        State::Unsure | State::Box | State::Stopped | State::Gone => true,
    }
}

fn stuck(first: &Option<Row>, second: &Option<Row>) -> Option<&'static str> {
    if first.as_ref().is_some_and(|row| !rests(row)) {
        return Some("first");
    }
    let held = first.as_ref().is_some_and(|row| holds_the_next(row.state));
    let waits = second.as_ref().is_some_and(|row| !rests(row));
    (waits && !held).then_some("second")
}

fn first_ends(cell: Cell) -> Option<(State, Option<Why>)> {
    let runs = has_a_queue(cell.tool) || cell.back || cell.died == Died::Notchling;
    let held_by_another = cell.back && !cell.holder_known && cell.died != Died::Session;
    let next_day = !cell.back && cell.died != Died::Session;
    match cell.state {
        State::Waiting if cell.why == Some(Why::Answer) && next_day => {
            Some((State::Unsure, Some(Why::Answer)))
        }
        State::Queued | State::Waiting | State::Gone if runs => None,
        State::Queued | State::Waiting | State::Gone => Some((State::Waiting, Some(Why::Retry))),
        State::Sending => Some((State::Unsure, Some(Why::Restart))),
        State::InQueue if cell.died == Died::Notchling => None,
        State::InQueue if held_by_another => Some((State::Unsure, Some(Why::Dropped))),
        State::InQueue => Some((State::Unsure, Some(Why::Lost))),
        State::Unsure | State::Box | State::Stopped => Some((cell.state, cell.why)),
    }
}

fn runs_until(w: &mut World, end: i64, done: impl Fn(&World) -> bool) -> bool {
    let mut settled_at = None;
    loop {
        let next = w.pass();
        let now = w.now();
        if !done(w) {
            settled_at = None;
        } else if now - *settled_at.get_or_insert(now) >= VERIFY_LOOK_MS {
            return false;
        }
        match next {
            Next::At(at) if now <= end => w.at(at.max(now + STEP_MS)),
            Next::At(_) => return false,
            Next::Done => return true,
        }
    }
}

fn queues_the_first(w: &mut World) {
    w.busy(true);
    w.pass();
    assert_eq!(w.shows(&w.first), IN_QUEUE);
    assert_eq!((w.handed(FIRST), w.ran(FIRST)), (1, 0));
}

fn stays_queued(w: &mut World, for_ms: i64, step_ms: i64) {
    let end = w.now() + for_ms;
    while w.now() < end {
        w.at(w.now() + step_ms);
        w.pass();
        let shown = (w.shows(&w.first), w.shows(&w.second));
        assert_eq!(shown, (IN_QUEUE, BEHIND), "{} ms left", end - w.now());
    }
}

fn passes(w: &mut World, for_ms: i64) {
    let end = w.now() + for_ms;
    while w.now() < end {
        w.pass();
        w.at(w.now() + STEP_MS);
    }
}

fn wrong_in(cell: Cell, folder: &Folder, name: &str) -> Option<String> {
    let mut w = World::new(cell.tool, folder, name);
    if cell.state == State::InQueue {
        queues_the_first(&mut w);
        if !cell.holder_known {
            w.forgets_who_held_it();
        }
        w.sends_the_second();
        stays_queued(&mut w, DIES - T0 - 10_000, STEP_MS);
    } else {
        w.puts(cell.state, cell.why);
        w.sends_the_second();
    }
    let typed_before = w.ran(FIRST);
    w.at(DIES);
    if cell.died != Died::Notchling {
        w.session_dies(cell.left);
    }
    if cell.died != Died::Session {
        w.at(if cell.back { COMES_BACK } else { NEXT_DAY });
    } else if cell.back {
        passes(&mut w, SERVICE_STARTS_IT_MS);
    }
    if cell.back {
        w.session_comes_back();
    }
    if cell.died != Died::Session {
        w.notchling_starts_again();
    }
    if cell.state == State::InQueue && cell.died == Died::Notchling {
        stays_queued(&mut w, TURN_LEFT_MS, STEP_MS);
        w.ends_the_turn();
    }
    let end = w.now() + KNOWN_WAIT_MS;
    let rested = |w: &World| stuck(&w.row(&w.first), &w.row(&w.second)).is_none();
    let asleep = runs_until(&mut w, end, rested);
    let (one, two) = (w.row(&w.first), w.row(&w.second));
    let both = format!(
        "{:?} | {:?} (asleep: {asleep})",
        w.shows(&w.first),
        w.shows(&w.second)
    );
    if let Some(which) = stuck(&one, &two) {
        return Some(format!("the {which} is stuck: {both}"));
    }
    if w.shows(&w.first) != first_ends(cell) {
        return Some(format!("not {:?}: {both}", first_ends(cell)));
    }
    let ran = match one {
        Some(_) => typed_before,
        None => 1,
    };
    if w.ran(FIRST) != ran {
        return Some(format!("ran {} times, not {ran}: {both}", w.ran(FIRST)));
    }
    let carries_both = one.as_ref().is_some_and(|row| row.text.contains(SECOND));
    let ran = ran + usize::from(carries_both);
    if one.is_some() && !carries_both {
        if let Err(refused) = w.remove(&w.first) {
            return Some(format!("no Remove: {both}: {}", refused.message));
        }
    }
    if !is_woken(cell.tool) {
        w.session_comes_back();
    }
    let end = w.now() + HOUR;
    let gone = |w: &World| w.row(&w.first).is_none() && w.row(&w.second).is_none();
    runs_until(&mut w, end, gone);
    let times = (w.handed(SECOND), w.ran(SECOND), w.ran(FIRST));
    if times != (1, 1, ran) || !gone(&w) {
        let left = w.shows(&w.second);
        return Some(format!("the second: {left:?}, {times:?} after {both}"));
    }
    let woken = usize::from(is_woken(cell.tool) && !cell.back && cell.died != Died::Notchling);
    if w.respawns() != woken {
        let times = w.respawns();
        return Some(format!("woken {times} times, not {woken}: {both}"));
    }
    w.overtaken()
        .then(|| format!("the second went before the first was settled: {both}"))
}

fn all_wrong<T: Sync + std::fmt::Debug>(
    tag: &str,
    cells: &[T],
    wrong_in: impl Fn(&T, &Folder, &str) -> Option<String> + Sync,
) {
    let folder = Folder::new(tag);
    let (next, wrong) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| loop {
                let n = next.fetch_add(1, Ordering::SeqCst);
                let Some(cell) = cells.get(n) else {
                    return;
                };
                let found =
                    std::panic::AssertUnwindSafe(|| wrong_in(cell, &folder, &n.to_string()));
                let why = match std::panic::catch_unwind(found) {
                    Ok(None) => continue,
                    Ok(Some(why)) => why,
                    Err(said) => said
                        .downcast_ref::<String>()
                        .cloned()
                        .unwrap_or_else(|| "it panicked".into()),
                };
                wrong.lock().unwrap().push(format!("{cell:?}: {why}"));
            });
        }
    });
    let wrong = wrong.into_inner().unwrap();
    assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn no_message_is_stuck_lost_or_sent_twice_whatever_died_and_whether_it_came_back() {
    let cells: Vec<Cell> = Tool::ALL.iter().flat_map(|tool| cells(*tool)).collect();
    all_wrong("died", &cells, |cell, folder, name| {
        wrong_in(*cell, folder, name)
    });
}

const STOPPERS: [StoppedBy; 4] = [
    StoppedBy::Client(ClientKind::App),
    StoppedBy::Client(ClientKind::Cli),
    StoppedBy::Client(ClientKind::Node),
    StoppedBy::Bot,
];

const ENDS_NOW: [Died; 3] = [Died::Session, Died::Notchling, Died::Mac];

fn wrong_after_a_stop(
    (by, left, then): (StoppedBy, &'static str, Died),
    folder: &Folder,
    name: &str,
) -> Option<String> {
    let mut w = World::new(Tool::Claude, folder, name);
    w.at(DIES);
    w.is_stopped(by, left);
    w.sends_the_second();
    match then {
        Died::Session => {}
        Died::Notchling | Died::Both => w.notchling_starts_again(),
        Died::Mac => {
            w.at(NEXT_DAY);
            w.notchling_starts_again();
        }
    }
    let end = w.now() + KNOWN_WAIT_MS;
    runs_until(&mut w, end, |_| false);
    let shown = (w.shows(&w.first), w.shows(&w.second));
    let started = (w.respawns() - 1, w.handed(FIRST), w.handed(SECOND));
    if shown != (Some((State::Stopped, None)), BEHIND) || started != (0, 0, 0) {
        return Some(format!("the stop didn't hold: {shown:?}, {started:?}"));
    }
    w.resumes_and_sends(&w.first).unwrap();
    let end = w.now() + HOUR;
    let gone = |w: &World| w.row(&w.first).is_none() && w.row(&w.second).is_none();
    runs_until(&mut w, end, gone);
    let ran = (w.respawns() - 1, w.ran(FIRST), w.ran(SECOND));
    let wrong = ran != (1, 1, 1) || !gone(&w) || w.overtaken();
    wrong.then(|| {
        let shown = (w.shows(&w.first), w.shows(&w.second));
        format!("after the press: {shown:?}, {ran:?}")
    })
}

#[test]
fn a_session_stopped_through_notchling_waits_for_the_press_whoever_stopped_it() {
    let mut cells = Vec::new();
    for by in STOPPERS {
        for left in LEFT_BEHIND.into_iter().chain(["stopped"]) {
            cells.extend(ENDS_NOW.map(|then| (by, left, then)));
        }
    }
    all_wrong("stopped", &cells, |cell, folder, name| {
        wrong_after_a_stop(*cell, folder, name)
    });
}

fn seconds_until(w: &mut World, most_ms: i64, done: impl Fn(&World) -> bool) {
    let end = w.now() + most_ms;
    while !done(w) {
        assert!(w.now() < end, "not within {most_ms} ms");
        w.at(w.now() + 1_000);
        w.pass();
    }
}

#[test]
fn after_a_restart_of_the_mac_the_next_message_wakes_the_session_once_the_lost_one_lets_go() {
    let folder = Folder::new("restart");
    for removed in [false, true] {
        let mut w = World::new(Tool::Claude, &folder, &format!("removed-{removed}"));
        queues_the_first(&mut w);
        w.at(DIES);
        w.session_dies("working");
        w.at(DIES + 2_500);
        w.notchling_starts_again();
        w.sends_the_second();
        let lost = Some((State::Unsure, Some(Why::Lost)));
        seconds_until(&mut w, LOST_AFTER_MS, |w| w.shows(&w.first) == lost);
        let hold = match removed {
            true => WAKE_AFTER_MS + 1_000,
            false => UNSURE_HOLD_MS - 1_000,
        };
        let let_go = w.now() + hold;
        seconds_until(&mut w, hold, |w| {
            assert_eq!((w.shows(&w.second), w.respawns()), (BEHIND, 0));
            w.now() >= let_go
        });
        if removed {
            w.remove(&w.first).unwrap();
        }
        seconds_until(&mut w, 3_000, |w| w.respawns() == 1);
        let landed = |w: &World| w.row(&w.second).is_none();
        seconds_until(&mut w, TURN_AGAIN_MS + VERIFY_LOOK_MS, landed);
        let ran = [FIRST, SECOND].map(|text| w.ran(text));
        assert_eq!((ran, w.handed(SECOND), w.respawns()), ([0, 1], 1, 1));
    }
}

#[derive(Debug, Clone, Copy)]
enum Healthy {
    BusyForHours,
    Compaction,
    OpenQuestion,
    BackgroundCommand,
    Slept,
    Clock { by_ms: i64, start_moves: bool },
}

const HEALTHY: [Healthy; 9] = [
    Healthy::BusyForHours,
    Healthy::Compaction,
    Healthy::OpenQuestion,
    Healthy::BackgroundCommand,
    Healthy::Slept,
    Healthy::Clock {
        by_ms: HOUR,
        start_moves: true,
    },
    Healthy::Clock {
        by_ms: -HOUR,
        start_moves: true,
    },
    Healthy::Clock {
        by_ms: HOUR,
        start_moves: false,
    },
    Healthy::Clock {
        by_ms: -HOUR,
        start_moves: false,
    },
];

fn lives(w: &mut World, healthy: Healthy) {
    match healthy {
        Healthy::BusyForHours => {
            for _ in 0..3 {
                w.writes_a_lot();
                stays_queued(w, PAST_EVERY_TIMER_MS, LONG_STEP_MS);
            }
        }
        Healthy::Compaction => {
            stays_queued(w, 10 * MINUTE, LONG_STEP_MS);
            w.compacts();
        }
        Healthy::OpenQuestion | Healthy::BackgroundCommand => {
            w.status(match healthy {
                Healthy::OpenQuestion => "waiting",
                _ => "shell",
            });
            stays_queued(w, PAST_EVERY_TIMER_MS, LONG_STEP_MS);
            w.busy(true);
        }
        Healthy::Slept => {
            w.status("idle");
            stays_queued(w, STEP_MS, STEP_MS);
            stays_queued(w, 8 * HOUR, 8 * HOUR);
            stays_queued(w, STEP_MS, STEP_MS);
            w.busy(true);
        }
        Healthy::Clock { by_ms, start_moves } => {
            w.clock_steps(by_ms, start_moves);
        }
    }
    stays_queued(w, TURN_LEFT_MS, STEP_MS);
}

fn wrong_in_health(
    (tool, healthy, again): (Tool, Healthy, bool),
    folder: &Folder,
    name: &str,
) -> Option<String> {
    let mut w = World::new(tool, folder, name);
    if let Healthy::Clock {
        start_moves: true, ..
    } = healthy
    {
        w.counts_ticks();
    }
    queues_the_first(&mut w);
    w.sends_the_second();
    stays_queued(&mut w, MINUTE, STEP_MS);
    lives(&mut w, healthy);
    if again {
        w.notchling_starts_again();
        lives(&mut w, healthy);
    }
    w.ends_the_turn_slowly(|w| {
        if let Healthy::Slept = healthy {
            stays_queued(w, STEP_MS, STEP_MS);
            stays_queued(w, 8 * HOUR, 8 * HOUR);
        }
    });
    let end = w.now() + MINUTE;
    let gone = |w: &World| w.row(&w.first).is_none() && w.row(&w.second).is_none();
    runs_until(&mut w, end, gone);
    let (one, two) = (w.shows(&w.first), w.shows(&w.second));
    let times = [FIRST, SECOND].map(|text| (w.handed(text), w.ran(text)));
    let right = one.is_none() && two.is_none() && times == [(1, 1); 2] && !w.overtaken();
    (!right).then(|| format!("{one:?} | {two:?}: {times:?}"))
}

#[test]
fn a_healthy_session_never_gives_lost_or_unsure() {
    let with_a_queue = Tool::ALL.iter().filter(|tool| has_a_queue(**tool));
    let cells: Vec<(Tool, Healthy, bool)> = with_a_queue
        .flat_map(|tool| HEALTHY.map(|healthy| (*tool, healthy)))
        .flat_map(|(tool, healthy)| [false, true].map(|again| (tool, healthy, again)))
        .collect();
    all_wrong("healthy", &cells, |cell, folder, name| {
        wrong_in_health(*cell, folder, name)
    });
}

#[test]
fn codex_and_antigravity_take_a_message_at_once_and_have_no_queue_of_their_own() {
    let folder = Folder::new("runners");
    for tool in Tool::ALL.iter().filter(|tool| !has_a_queue(**tool)) {
        let mut w = World::new(*tool, &folder, tool.as_str());
        w.sends_the_second();
        w.pass();
        let end = w.now() + MINUTE;
        runs_until(&mut w, end, |w| w.row(&w.second).is_none());
        assert_eq!((w.shows(&w.first), w.shows(&w.second)), (None, None));
        assert_eq!((w.ran(FIRST), w.ran(SECOND)), (1, 1), "{tool:?}");
    }
}
