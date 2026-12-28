use super::*;

#[derive(Default)]
struct Barging {
    events: Events,
    runner: OnceLock<Runner>,
    sent: Mutex<Option<&'static str>>,
}

impl Sink for Barging {
    fn changed(&self, session: &str, change: Change) {
        let closed = change == Change::Closed;
        self.events.changed(session, change);
        let other = if session == "a" { "b" } else { "a" };
        if closed && self.sent.lock().unwrap().replace(other).is_none() {
            let runner = self.runner.get().unwrap();
            runner.prompt(other, "go on", "/work").unwrap();
        }
    }
}

#[test]
fn a_turn_that_starts_while_idle_sessions_are_closed_is_not_cut() {
    let sink = Arc::new(Barging::default());
    let clock = Arc::new(AtomicU64::new(1_000));
    let c = clock.clone();
    let runner = Runner::new(
        Arc::new(FakeSpawner::with_responder(holding(true))),
        Some("/fake/agy".into()),
        sink.clone(),
        Arc::new(move || c.load(Ordering::SeqCst) as f64),
        Timing::default(),
    );
    assert!(sink.runner.set(runner.clone()).is_ok());
    for id in ["a", "b"] {
        runner.open(id, "/work", false).unwrap();
    }
    let end = Instant::now() + Duration::from_secs(60);
    while sink.events.count(|c| *c == Change::Loaded) < 2 {
        assert!(Instant::now() < end, "timed out waiting for the loads");
        std::thread::sleep(Duration::from_millis(5));
    }
    clock.fetch_add(601, Ordering::SeqCst);
    runner.reap();
    let sent = sink.sent.lock().unwrap().expect("one was closed");
    assert!(runner.is_open(sent) && runner.is_working(sent));
    let ended = sink.events.count(|c| matches!(c, Change::TurnEnded(_)));
    assert_eq!(ended, 0, "{:?}", sink.events.all());
}
