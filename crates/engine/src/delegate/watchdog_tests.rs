use super::*;

pub struct FakeClock(pub Mutex<Duration>);

impl FakeClock {
    pub fn new() -> Arc<FakeClock> {
        Arc::new(FakeClock(Mutex::new(Duration::ZERO)))
    }

    pub fn advance(&self, by: Duration) {
        *self.0.lock().unwrap() += by;
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Duration {
        *self.0.lock().unwrap()
    }
}

const MINUTE: Duration = Duration::from_secs(60);

fn dog(clock: &Arc<FakeClock>, minutes: u64) -> Watchdog {
    Watchdog::new(MINUTE * minutes as u32, clock.clone())
}

#[test]
fn quiet_for_the_stall_time_stops_the_job() {
    let clock = FakeClock::new();
    let dog = dog(&clock, 10);
    clock.advance(MINUTE * 9);
    assert_eq!(dog.check(), None);
    clock.advance(MINUTE);
    assert_eq!(dog.check(), Some(MINUTE * 10));
    assert_eq!(dog.stalled(), Some(MINUTE * 10));
    clock.advance(MINUTE * 5);
    assert_eq!(dog.check(), Some(MINUTE * 10));
}

#[test]
fn output_resets_the_timer() {
    let clock = FakeClock::new();
    let dog = dog(&clock, 10);
    for _ in 0..5 {
        clock.advance(MINUTE * 6);
        dog.heard();
        assert_eq!(dog.check(), None);
    }
    clock.advance(MINUTE * 9);
    assert_eq!(dog.check(), None);
    assert_eq!(dog.stalled(), None);
}

#[test]
fn a_stall_of_zero_turns_the_watchdog_off() {
    let clock = FakeClock::new();
    let watch = Watch {
        stall: Some(Duration::ZERO),
        clock: clock.clone(),
        tick: Duration::from_millis(1),
    };
    assert!(watch.dog().is_none());
    let off = Watch {
        stall: None,
        ..watch
    };
    assert!(off.dog().is_none());
    let zero = dog(&clock, 0);
    clock.advance(MINUTE * 600);
    assert_eq!(zero.check(), None);
}

#[test]
fn the_guard_stops_the_attempt_when_the_job_goes_quiet() {
    let clock = FakeClock::new();
    let dog = Arc::new(dog(&clock, 10));
    let parent = Arc::new(AtomicBool::new(false));
    let attempt = Arc::new(AtomicBool::new(false));
    let held = guard(
        dog.clone(),
        parent.clone(),
        attempt.clone(),
        Duration::from_millis(2),
    );
    std::thread::sleep(Duration::from_millis(20));
    assert!(!attempt.load(Ordering::SeqCst));
    clock.advance(MINUTE * 11);
    let until = Instant::now() + Duration::from_secs(5);
    while !attempt.load(Ordering::SeqCst) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(attempt.load(Ordering::SeqCst));
    assert!(!parent.load(Ordering::SeqCst));
    drop(held);
    assert_eq!(dog.stalled(), Some(MINUTE * 11));
}

#[test]
fn the_guard_passes_the_callers_stop_on() {
    let clock = FakeClock::new();
    let dog = Arc::new(dog(&clock, 10));
    let parent = Arc::new(AtomicBool::new(false));
    let attempt = Arc::new(AtomicBool::new(false));
    let held = guard(
        dog.clone(),
        parent.clone(),
        attempt.clone(),
        Duration::from_millis(2),
    );
    parent.store(true, Ordering::SeqCst);
    let until = Instant::now() + Duration::from_secs(5);
    while !attempt.load(Ordering::SeqCst) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(2));
    }
    drop(held);
    assert!(attempt.load(Ordering::SeqCst));
    assert_eq!(dog.stalled(), None);
}

#[test]
fn a_stalled_outcome_names_the_code_and_how_long_it_was_quiet() {
    let mut o = Outcome::new(super::super::options::Tool::Codex);
    o.timed_out = true;
    mark(&mut o, MINUTE * 12 + Duration::from_secs(5));
    assert_eq!(o.code.as_deref(), Some(STALLED));
    assert!(!o.timed_out);
    assert_eq!(o.quiet_secs, Some(725));
    assert_eq!(
        o.error.as_deref(),
        Some(notchling_locale::delegate::stalled("12").as_str())
    );
    assert_eq!(o.exit_code(), 1);
}
