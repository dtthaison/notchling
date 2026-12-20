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

struct FakeCpu {
    used: Mutex<Duration>,
    reads: Mutex<usize>,
}

impl FakeCpu {
    fn new() -> Arc<FakeCpu> {
        Arc::new(FakeCpu {
            used: Mutex::new(Duration::ZERO),
            reads: Mutex::new(0),
        })
    }

    fn burn(&self, by: Duration) {
        *self.used.lock().unwrap() += by;
    }
}

impl Cpu for FakeCpu {
    fn used(&self, _: &[u32]) -> Option<Duration> {
        *self.reads.lock().unwrap() += 1;
        Some(*self.used.lock().unwrap())
    }
}

struct TestKiller {
    group: bool,
    killed: Arc<Mutex<bool>>,
}

impl Killer for TestKiller {
    fn kill(&self) {
        *self.killed.lock().unwrap() = true;
    }

    fn group(&self) -> bool {
        self.group
    }
}

fn held(group: bool) -> (Held, Arc<Mutex<bool>>) {
    let killed = Arc::new(Mutex::new(false));
    let killer = TestKiller {
        group,
        killed: killed.clone(),
    };
    (Held::Acp(Arc::new(killer)), killed)
}

#[test]
fn nothing_counts_before_the_tool_starts() {
    let clock = FakeClock::new();
    let dog = dog(&clock, 10);
    clock.advance(MINUTE * 30);
    assert_eq!(dog.check(), None);
    dog.started(None, held(true).0);
    clock.advance(MINUTE * 9);
    assert_eq!(dog.check(), None);
    clock.advance(MINUTE);
    assert_eq!(dog.check(), Some(MINUTE * 10));
}

#[test]
fn an_open_tool_call_holds_the_timer_until_its_result() {
    let clock = FakeClock::new();
    let dog = dog(&clock, 10);
    dog.heard();
    dog.saw(vec![calls::Call::Open("call-1".into())]);
    clock.advance(MINUTE * 45);
    assert_eq!(dog.check(), None);
    assert_eq!(dog.open_calls(), 1);
    dog.heard();
    dog.saw(vec![calls::Call::Close("call-1".into())]);
    clock.advance(MINUTE * 9);
    assert_eq!(dog.check(), None);
    clock.advance(MINUTE);
    assert_eq!(dog.check(), Some(MINUTE * 10));
}

#[test]
fn the_end_of_a_turn_closes_every_call() {
    let clock = FakeClock::new();
    let dog = dog(&clock, 10);
    dog.heard();
    dog.saw(vec![
        calls::Call::Open("a".into()),
        calls::Call::Open("b".into()),
    ]);
    dog.saw(vec![calls::Call::AllClosed]);
    assert_eq!(dog.open_calls(), 0);
    clock.advance(MINUTE * 10);
    assert_eq!(dog.check(), Some(MINUTE * 10));
}

#[test]
fn cpu_used_by_the_process_tree_in_the_last_minute_holds_the_timer() {
    let clock = FakeClock::new();
    let cpu = FakeCpu::new();
    let dog = Watchdog::new(MINUTE * 10, clock.clone()).with_cpu(cpu.clone());
    dog.started(Some(4242), held(true).0);
    clock.advance(MINUTE * 11);
    cpu.burn(Duration::from_secs(5));
    assert_eq!(dog.check(), None);
    clock.advance(MINUTE * 11);
    cpu.burn(Duration::from_millis(500));
    assert_eq!(dog.check(), Some(MINUTE * 11));
    assert_eq!(*cpu.reads.lock().unwrap(), 3);
}

#[test]
fn cpu_is_read_at_most_once_a_minute() {
    let clock = FakeClock::new();
    let cpu = FakeCpu::new();
    let dog = Watchdog::new(MINUTE * 10, clock.clone()).with_cpu(cpu.clone());
    dog.started(Some(4242), held(true).0);
    for _ in 0..100 {
        clock.advance(Duration::from_millis(100));
        assert_eq!(dog.check(), None);
    }
    assert_eq!(*cpu.reads.lock().unwrap(), 1);
}

#[test]
fn ending_everything_is_clean_only_when_every_process_has_its_own_group() {
    let clock = FakeClock::new();
    let dog = dog(&clock, 10);
    assert!(!dog.end_all());
    let (first, first_killed) = held(true);
    dog.started(None, first);
    assert!(dog.end_all());
    assert!(*first_killed.lock().unwrap());
    let (second, second_killed) = held(false);
    dog.started(None, second);
    assert!(!dog.end_all());
    assert!(*second_killed.lock().unwrap());
}

#[test]
fn the_acp_relay_ends_with_the_guard_while_the_tool_still_holds_its_pipe() {
    let clock = FakeClock::new();
    let dog = Arc::new(dog(&clock, 10));
    let fake = Arc::new(crate::tools::acp::fake::FakeSpawner::new());
    let heard = HeardAcp {
        inner: fake.clone(),
        dog: dog.clone(),
        tick: Duration::from_millis(2),
    };
    let spawned = heard.spawn("agy", &[], "/tmp").unwrap();
    let handle = fake.spawned()[0].clone();
    handle.push_line("{}");
    assert!(matches!(
        spawned.output.recv_timeout(Duration::from_secs(5)),
        Ok(Output::Line(_))
    ));
    let held = guard(
        dog.clone(),
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
        Duration::from_millis(2),
    );
    drop(held);
    assert_eq!(
        spawned.output.recv_timeout(Duration::from_secs(5)),
        Err(RecvTimeoutError::Disconnected)
    );
    drop(handle);
}

#[test]
fn tool_calls_are_read_from_codex_claude_and_acp_lines() {
    use calls::{acp_line, tool_line, Call};
    let open = |id: &str| vec![Call::Open(id.into())];
    let close = |id: &str| vec![Call::Close(id.into())];
    assert_eq!(
        tool_line(r#"{"type":"item.started","item":{"id":"item_1","type":"command_execution"}}"#),
        open("item_1")
    );
    assert_eq!(
        tool_line(r#"{"type":"item.started","item":{"id":"item_2","type":"todo_list"}}"#),
        vec![]
    );
    assert_eq!(
        tool_line(r#"{"type":"item.completed","item":{"id":"item_1","type":"command_execution"}}"#),
        close("item_1")
    );
    assert_eq!(
        tool_line(r#"{"type":"turn.completed","usage":{}}"#),
        vec![Call::AllClosed]
    );
    assert_eq!(
        tool_line(
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"x"},{"type":"tool_use","id":"toolu_1","name":"Bash"}]}}"#
        ),
        open("toolu_1")
    );
    assert_eq!(
        tool_line(
            r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"toolu_1","content":"ok"}]}}"#
        ),
        close("toolu_1")
    );
    assert_eq!(
        tool_line(r#"{"type":"result","subtype":"success"}"#),
        vec![Call::AllClosed]
    );
    assert_eq!(
        acp_line(
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"tool_call","toolCallId":"t1","status":"pending"}}}"#
        ),
        open("t1")
    );
    assert_eq!(
        acp_line(
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"tool_call_update","toolCallId":"t1","status":"in_progress"}}}"#
        ),
        vec![]
    );
    assert_eq!(
        acp_line(
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"tool_call_update","toolCallId":"t1","status":"completed"}}}"#
        ),
        close("t1")
    );
    assert_eq!(
        acp_line(r#"{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}"#),
        vec![Call::AllClosed]
    );
    assert_eq!(tool_line("not json"), vec![]);
    assert_eq!(acp_line("{broken"), vec![]);
}

#[test]
fn the_tree_counts_children_and_the_leaders_group() {
    use cpu::{tree_cpu, Proc};
    let p = |pid, ppid, pgid, ms| Proc {
        pid,
        ppid,
        pgid,
        cpu: Duration::from_millis(ms),
    };
    let all = [
        p(1, 0, 1, 9_000),
        p(100, 1, 100, 1),
        p(101, 100, 100, 10),
        p(102, 101, 102, 100),
        p(103, 1, 100, 1_000),
        p(200, 1, 200, 10_000),
    ];
    assert_eq!(tree_cpu(&[100], &all), Duration::from_millis(1_111));
    assert_eq!(tree_cpu(&[1], &all), Duration::ZERO);
    assert_eq!(tree_cpu(&[], &all), Duration::ZERO);
}

#[test]
fn quiet_for_the_stall_time_stops_the_job() {
    let clock = FakeClock::new();
    let dog = dog(&clock, 10);
    dog.heard();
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
        cpu: FakeCpu::new(),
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
    dog.heard();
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

#[test]
fn a_job_with_no_new_tokens_is_stalled_after_ten_minutes_by_default() {
    assert_eq!(DEFAULT_STALL_MINUTES, 10);
    assert_eq!(default_stall(), Some(MINUTE * 10));
}
