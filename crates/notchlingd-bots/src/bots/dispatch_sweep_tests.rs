use super::*;
use crate::bots_loop::{BotsLoop, Sweep, Sweeps, SWEEP_EVERY_MS};
use std::sync::atomic::AtomicI64;

#[derive(Default)]
struct Counting {
    runs: AtomicUsize,
    last: AtomicI64,
}

impl Sweep for Counting {
    fn sweep(&self, now_ms: i64) {
        self.runs.fetch_add(1, Ordering::SeqCst);
        self.last.store(now_ms, Ordering::SeqCst);
    }
}

struct Panics;

impl Sweep for Panics {
    fn sweep(&self, _now_ms: i64) {
        panic!("a sweep that fails");
    }
}

#[test]
fn a_sweep_runs_once_in_an_hour_of_ticks() {
    let sweeps = Sweeps::default();
    let counting = Arc::new(Counting::default());
    sweeps.add(counting.clone());
    let start = 5 * HOUR;
    let mut at = start;
    while at < start + SWEEP_EVERY_MS {
        sweeps.run_due(at, true);
        at += 30_000;
    }
    assert_eq!(counting.runs.load(Ordering::SeqCst), 1);
    assert_eq!(counting.last.load(Ordering::SeqCst), start);
    assert_eq!(sweeps.run_due(start + SWEEP_EVERY_MS, true), 1);
    assert_eq!(counting.runs.load(Ordering::SeqCst), 2);
}

#[test]
fn a_sweep_never_runs_while_bots_is_off_and_runs_at_once_when_it_comes_on() {
    let sweeps = Sweeps::default();
    let counting = Arc::new(Counting::default());
    sweeps.add(counting.clone());
    for n in 0..10 {
        assert_eq!(sweeps.run_due(n * HOUR, false), 0);
    }
    assert_eq!(counting.runs.load(Ordering::SeqCst), 0);
    assert_eq!(sweeps.run_due(10 * HOUR, true), 1);
}

#[test]
fn a_sweep_that_panics_does_not_stop_the_others() {
    let sweeps = Sweeps::default();
    let counting = Arc::new(Counting::default());
    sweeps.add(Arc::new(Panics));
    sweeps.add(counting.clone());
    assert_eq!(sweeps.run_due(HOUR, true), 2);
    assert_eq!(counting.runs.load(Ordering::SeqCst), 1);
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + WAIT;
    while !done() {
        assert!(std::time::Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_loop_runs_a_registered_sweep_once_and_only_while_bots_is_on() {
    let r = rig(Recipes::new());
    let counting = Arc::new(Counting::default());
    let looped = BotsLoop::with_tick(r.dispatcher.clone(), Duration::from_millis(5));
    looped.add_sweep(counting.clone());
    looped.spawn_loop();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(counting.runs.load(Ordering::SeqCst), 0);
    r.switches.bots.set(true);
    until("the sweep ran", || {
        counting.runs.load(Ordering::SeqCst) == 1
    });
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(counting.runs.load(Ordering::SeqCst), 1);
    r.clock.advance(SWEEP_EVERY_MS);
    until("the sweep ran again", || {
        counting.runs.load(Ordering::SeqCst) == 2
    });
    looped.close();
}
