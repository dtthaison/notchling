use crate::outbox_postman::{Next, Postman, TICK_MS};
use notchling_engine::outbox::{
    backoff_ms, GONE_AFTER_MS, HOLD_LEASE_MS, UNSURE_HOLD_MS, VERIFY_LOOK_MS, WAKE_AFTER_MS,
};
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

#[path = "orders_book_tests.rs"]
mod book;
#[path = "orders_users_tests.rs"]
mod users;
#[path = "orders_world_tests.rs"]
mod world;

use book::{Fault, Rule};
use users::{Deed, Names};
use world::{Armed, By, Crash, Door, Moment, Record, Shared, Wake, JOBS};

const SEEDS: &str = "NOTCHLING_QUEUE_SEEDS";
const EACH_RUN: u64 = 60;
const RETRIED: u64 = 1_000_000;
const EACH_RETRIED: u64 = 10;
const FOUND_A_FAULT: [u64; 11] = [
    110, 340, 409, 742, 822, 860, 6_003, 15_165, 16_249, 1_000_014, 1_000_224,
];
const MOST_PASSES: usize = 30_000;
const SECOND: i64 = 1_000;
const MINUTE: i64 = 60 * SECOND;

static FOLDERS: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    Sends(usize, u8),
    Clock(i64),
    MacSleeps(i64),
    UserTypes(usize),
    TurnEnds(usize),
    TurnsTake(usize, i64),
    FallsAsleep(usize),
    Dies(usize, Option<&'static str>, bool),
    Stop(usize, Record),
    StopInTerminal(usize),
    Resume(usize),
    OpensInTerminal(usize),
    Move(usize),
    Wakes(usize, Wake),
    Doors(usize, Door),
    Drafts(usize),
    Late(usize, i64),
    Restart(bool),
    During(Moment, u8, Deed),
    Does(Deed),
    Presses(u8, bool),
    Card(u8),
}

const USUAL: [u64; 14] = [16, 11, 8, 11, 8, 6, 4, 4, 6, 2, 4, 14, 8, 8];

struct Dice {
    state: u64,
    weights: [u64; 14],
}

impl Dice {
    fn new(seed: u64) -> Dice {
        let mut dice = Dice {
            state: seed,
            weights: USUAL,
        };
        for at in 0..USUAL.len() {
            let times = match at {
                0..=2 => dice.of(&[1, 1, 3]),
                _ => dice.of(&[0, 1, 1, 4]),
            };
            dice.weights[at] *= times;
        }
        dice
    }

    fn roll(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, most: u64) -> u64 {
        self.roll() % most
    }

    fn of<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.below(all.len() as u64) as usize]
    }

    fn session(&mut self) -> usize {
        usize::from(self.below(4) == 0)
    }

    fn pick(&mut self) -> u8 {
        self.below(4) as u8
    }

    fn names(&mut self) -> Names {
        self.of(&[Names::Id, Names::Shown, Names::First])
    }

    fn deed(&mut self) -> Deed {
        let (n, pick) = (self.session(), self.pick());
        match self.below(9) {
            0..=1 => Deed::TakeBack(n),
            2..=3 => Deed::Remove(pick, self.names()),
            4..=5 => Deed::Edit(pick, self.names()),
            6..=7 => Deed::Hold(pick, self.below(3) > 0),
            _ => Deed::Discard(n),
        }
    }

    fn deed_during(&mut self) -> Deed {
        let n = self.session();
        match self.below(12) {
            0..=1 => Deed::Crash,
            2 => Deed::Quit,
            3 => Deed::Stop(n),
            4 => Deed::Dies(n, self.below(2) == 0),
            5 => Deed::TurnEnds(n),
            6 => Deed::UserTypes(n),
            7 => Deed::Send(n),
            8 => Deed::Press(self.pick()),
            _ => self.deed(),
        }
    }

    fn kind(&mut self) -> usize {
        let mut left = self.below(self.weights.iter().sum());
        for (at, weight) in self.weights.iter().enumerate() {
            match left.checked_sub(*weight) {
                Some(rest) => left = rest,
                None => return at,
            }
        }
        0
    }

    fn event(&mut self) -> Event {
        let n = self.session();
        match self.kind() {
            0 => Event::Sends(n, self.of(&[1, 1, 2, 3])),
            1 => Event::Clock(self.of(&[SECOND, 3 * SECOND, 7 * SECOND, 15 * SECOND])),
            2 => Event::Clock(self.of(&[35 * SECOND, 70 * SECOND, 130 * SECOND])),
            3 => match self.below(3) {
                0 => Event::UserTypes(n),
                1 => Event::TurnEnds(n),
                _ => Event::TurnsTake(n, self.of(&[SECOND, 20 * SECOND, 10 * MINUTE])),
            },
            4 if self.below(2) == 0 => Event::FallsAsleep(n),
            4 => {
                let state = self.of(&[None, None, Some("failed"), Some("blocked")]);
                Event::Dies(n, state, self.below(2) == 0)
            }
            5 if self.below(4) == 0 => Event::StopInTerminal(n),
            5 => Event::Stop(n, self.of(&[Record::Now, Record::Late, Record::Never])),
            6 => self.of(&[Event::Resume(n), Event::OpensInTerminal(n), Event::Move(n)]),
            7 => Event::Wakes(
                n,
                self.of(&[
                    Wake::Works,
                    Wake::OnlyByAttach,
                    Wake::Refused,
                    Wake::Hangs,
                    Wake::HangsButStarts,
                ]),
            ),
            8 if self.below(5) == 0 => Event::Drafts(n),
            8 => Event::Doors(
                n,
                self.of(&[
                    Door::Open,
                    Door::Shut,
                    Door::NoBox,
                    Door::NeverUp,
                    Door::IgnoresEnter,
                    Door::Dialog,
                ]),
            ),
            9 => Event::Late(n, self.of(&[0, 3 * SECOND, 20 * SECOND, 45 * SECOND])),
            10 if self.below(8) == 0 => Event::MacSleeps(self.of(&[20 * MINUTE, 480 * MINUTE])),
            10 => Event::Restart(self.below(2) == 0),
            11 => {
                let at = self.of(&[
                    Moment::Looks,
                    Moment::Wakes,
                    Moment::Attaches,
                    Moment::Pastes,
                    Moment::Enters,
                    Moment::Typed,
                    Moment::Proves,
                ]);
                Event::During(at, self.below(3) as u8, self.deed_during())
            }
            12 => Event::Does(self.deed()),
            _ if self.below(8) == 0 => Event::Card(self.pick()),
            _ => Event::Presses(self.pick(), self.below(3) == 0),
        }
    }

    fn retried(&mut self) -> Vec<Event> {
        let at = self.of(&[Moment::Enters, Moment::Typed, Moment::Proves]);
        let turn = self.of(&[SECOND, 20 * SECOND, 10 * MINUTE]);
        let late = self.of(&[0, 3 * SECOND, 20 * SECOND, 45 * SECOND]);
        let door = self.of(&[
            Door::Open,
            Door::Dialog,
            Door::NeverUp,
            Door::Shut,
            Door::NoBox,
        ]);
        let mut events = vec![Event::TurnsTake(0, turn), Event::Late(0, late)];
        if self.below(2) == 0 {
            events.push(Event::UserTypes(0));
        }
        events.extend([
            Event::During(at, 0, Deed::Crash),
            Event::Sends(0, self.of(&[1, 2, 3])),
            Event::Doors(0, door),
        ]);
        let between = self.below(3);
        events.extend((0..between).map(|_| self.event()));
        events.push(Event::Presses(0, false));
        let between = self.below(3);
        events.extend((0..between).map(|_| self.event()));
        events.push(Event::Does(self.deed()));
        events
    }

    fn events_of(seed: u64) -> Vec<Event> {
        let mut dice = Dice::new(seed);
        let mut events = match seed >= RETRIED {
            true => dice.retried(),
            false => Vec::new(),
        };
        events.extend(dice.events());
        events
    }

    fn events(&mut self) -> Vec<Event> {
        let count = 4 + self.below(22);
        let mut events = Vec::new();
        for _ in 0..count {
            let event = self.event();
            let Event::During(at, ..) = event else {
                events.push(event);
                continue;
            };
            let n = self.session();
            match at {
                Moment::Wakes if self.below(3) > 0 => events.push(Event::FallsAsleep(n)),
                Moment::Proves if self.below(3) > 0 => events.push(Event::Late(n, 20 * SECOND)),
                _ => {}
            }
            events.push(event);
            if self.below(4) > 0 {
                events.push(Event::Sends(n, self.of(&[1, 2, 3])));
            }
        }
        events
    }
}

struct World {
    shared: Arc<Shared>,
    postmen: [Option<Postman>; 2],
    due: [Option<i64>; 2],
    passes: usize,
}

impl Drop for World {
    fn drop(&mut self) {
        self.postmen = [None, None];
        self.shared.forget();
    }
}

impl World {
    fn new() -> World {
        let n = FOLDERS.fetch_add(1, Ordering::SeqCst);
        let name = format!("notchling-orders-{}-{n}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        let shared = Shared::new(dir);
        shared.starts_a_daemon();
        World {
            shared,
            postmen: [None, None],
            due: [None, None],
            passes: 0,
        }
    }

    fn restarts(&mut self) {
        self.postmen = [None, None];
        self.due = [None, None];
        self.shared.quits.store(false, Ordering::SeqCst);
        self.shared.twice.store(false, Ordering::SeqCst);
        self.shared.taking.store(false, Ordering::SeqCst);
        *self.shared.presses.lock().unwrap() = None;
        for n in 0..2 {
            self.shared.with(n, |life| life.resumed = false);
        }
        self.shared.stops_without_the_daemon();
        self.shared.starts_a_daemon();
    }

    fn unless_it_dies<T>(&mut self, then: impl FnOnce(&mut World) -> T) -> Option<T> {
        self.shared.listens_for_looks();
        let done = match catch_unwind(AssertUnwindSafe(|| then(self))) {
            Ok(done) => Some(done),
            Err(why) if why.is::<Crash>() => None,
            Err(why) => resume_unwind(why),
        };
        if done.is_none() || self.shared.quits.load(Ordering::SeqCst) {
            self.restarts();
            return None;
        }
        self.shared.finishes_its_stops();
        done
    }

    fn pass(&mut self, n: usize) {
        self.passes += 1;
        self.shared.on.store(n, Ordering::SeqCst);
        self.shared.door_is_set(n);
        self.shared.notes_the_words();
        let next = self.unless_it_dies(|world| {
            let began = world.shared.now();
            let shared = world.shared.clone();
            let postman =
                world.postmen[n].get_or_insert_with(|| shared.daemon().postmen.postman(JOBS[n]));
            postman.pass(began)
        });
        match next {
            Some(Next::At(at)) => {
                let now = self.shared.now();
                self.due[n] = Some(at.clamp(now, now + TICK_MS));
            }
            Some(Next::Done) => {
                self.due[n] = None;
                self.postmen[n] = None;
            }
            None => {}
        }
    }

    fn runs_until(&mut self, target: i64) {
        while self.passes < MOST_PASSES {
            let now = self.shared.now();
            let woken = std::mem::take(&mut *self.shared.woken.lock().unwrap());
            for (due, _) in self.due.iter_mut().zip(woken).filter(|(_, woken)| *woken) {
                *due = Some(now);
            }
            let next = (0..2).filter_map(|n| self.due[n].map(|at| (at, n))).min();
            match next.filter(|(at, _)| *at <= target) {
                Some((at, n)) => {
                    self.shared.idles_until(at, false);
                    self.pass(n);
                }
                None => return self.shared.idles_until(target, false),
            }
        }
        let what = format!("{MOST_PASSES} passes");
        self.shared.book.lock().unwrap().fault(Rule::NoSpin, what);
    }

    fn happens(&mut self, event: Event) {
        let shared = self.shared.clone();
        match event {
            Event::Sends(n, count) => (0..count).for_each(|_| shared.user_sends(n)),
            Event::Clock(ms) => self.runs_until(shared.now() + ms),
            Event::MacSleeps(ms) => shared.the_mac_sleeps(ms),
            Event::UserTypes(n) => shared.takes(n, "typed in the terminal"),
            Event::TurnEnds(n) => shared.ends_the_turn(n),
            Event::TurnsTake(n, ms) => shared.turns_take(n, ms),
            Event::FallsAsleep(n) => shared.falls_asleep(n),
            Event::Dies(n, state, serviced) => shared.dies(n, state, serviced),
            Event::Stop(n, record) => {
                shared.with(n, |life| life.record = record);
                shared.user_stops(n);
            }
            Event::StopInTerminal(n) => shared.is_stopped(n, Record::Now),
            Event::Resume(n) => shared.user_resumes_the_session(n),
            Event::OpensInTerminal(n) => shared.starts(n, By::User),
            Event::Move(n) => shared.user_moves_the_session(n),
            Event::Wakes(n, wake) => shared.with(n, |life| life.wake = wake),
            Event::Doors(n, door) => shared.with(n, |life| life.door = door),
            Event::Drafts(n) => shared.drafts(n),
            Event::Late(n, ms) => shared.is_late(n, ms),
            Event::Restart(true) => shared.quits.store(true, Ordering::SeqCst),
            Event::Restart(false) => std::panic::resume_unwind(Box::new(Crash)),
            Event::During(at, skip, deed) => {
                let armed = Armed { at, skip, deed };
                shared.armed.lock().unwrap().push(armed);
            }
            Event::Does(deed) => shared.does(deed, Moment::Typed),
            Event::Presses(pick, twice) => shared.user_presses(pick, twice),
            Event::Card(pick) => shared.user_sends_from_the_card(pick),
        }
    }

    fn fault(&self) -> Option<Fault> {
        let mut book = self.shared.book.lock().unwrap();
        book.is_checked(&self.shared.store, &JOBS);
        book.found()
    }

    fn step(&mut self, event: Event) -> Option<Fault> {
        self.shared.clock.fetch_add(37, Ordering::SeqCst);
        match event {
            Event::Clock(_) => self.happens(event),
            _ => {
                self.unless_it_dies(|world| world.happens(event));
            }
        }
        self.runs_until(self.shared.now());
        self.fault()
    }

    fn ends(&mut self) -> Option<Fault> {
        self.shared.armed.lock().unwrap().clear();
        self.shared.heals();
        let rows = self.shared.store.list(None).unwrap().len() as i64;
        let each = UNSURE_HOLD_MS + GONE_AFTER_MS + 2 * VERIFY_LOOK_MS + WAKE_AFTER_MS;
        let bound = self.shared.now() + HOLD_LEASE_MS + backoff_ms(u32::MAX) + rows * each;
        while self.shared.now() < bound {
            self.runs_until(self.shared.now() + 5 * SECOND);
            let quiet =
                self.due == [None, None] && *self.shared.woken.lock().unwrap() == [false; 2];
            if self.passes >= MOST_PASSES || (quiet && self.shared.nothing_is_due()) {
                break;
            }
        }
        let mut book = self.shared.book.lock().unwrap();
        book.is_settled(&self.shared.store, &JOBS);
        drop(book);
        self.fault()
    }
}

fn fault_of(events: &[Event]) -> Option<Fault> {
    let mut world = World::new();
    for event in events {
        if let Some(fault) = world.step(*event) {
            return Some(fault);
        }
    }
    world.ends()
}

fn shortest(events: &[Event], rule: Rule) -> Vec<Event> {
    let mut kept = events.to_vec();
    let mut again = true;
    while again {
        again = false;
        let mut at = kept.len();
        while at > 0 {
            at -= 1;
            let mut fewer = kept.clone();
            fewer.remove(at);
            if fault_of(&fewer).is_some_and(|fault| fault.rule == rule) {
                kept = fewer;
                again = true;
            }
        }
    }
    kept
}

fn told(seed: u64, events: &[Event], rule: Rule) -> String {
    let kept = shortest(events, rule);
    let what = fault_of(&kept).map(|fault| fault.what).unwrap_or_default();
    format!("seed {seed}: {rule:?}: {what}\n    {kept:?}")
}

fn seeds() -> (Vec<u64>, bool) {
    let Ok(asked) = std::env::var(SEEDS) else {
        let retried = RETRIED..RETRIED + EACH_RETRIED;
        let all = (0..EACH_RUN).chain(FOUND_A_FAULT).chain(retried);
        return (all.collect(), false);
    };
    let number = |text: &str| text.trim().parse::<u64>().expect("a number of seeds");
    let range = match asked.split_once("..") {
        Some((from, to)) => number(from)..number(to),
        None => 0..number(&asked),
    };
    (range.collect(), true)
}

fn faults_in(seeds: Vec<u64>, each: usize) -> Vec<String> {
    let mut seen: std::collections::HashMap<Rule, usize> = Default::default();
    let mut found = Vec::new();
    for seed in seeds {
        let events = Dice::events_of(seed);
        let Some(fault) = fault_of(&events) else {
            continue;
        };
        let count = seen.entry(fault.rule).or_default();
        *count += 1;
        if *count <= each {
            found.push(told(seed, &events, fault.rule));
        }
    }
    let mut counts: Vec<_> = seen.into_iter().collect();
    counts.sort_unstable();
    if !counts.is_empty() {
        found.push(format!("{counts:?}"));
    }
    found
}

#[test]
fn every_message_arrives_once_in_order_or_says_why_whatever_happens_in_any_order() {
    let (seeds, long) = seeds();
    let found = faults_in(seeds, if long { 3 } else { 1 });
    assert!(found.is_empty(), "\n{}", found.join("\n"));
}
