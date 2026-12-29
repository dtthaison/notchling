use super::super::fake::{FakeProcess, FakeRun, FakeSpawner};
use super::super::plan::ExitInfo;
use super::*;
use std::time::Instant;

#[derive(Default)]
struct Collect(Mutex<Vec<TurnEvent>>);

impl TurnSink for Collect {
    fn event(&self, event: TurnEvent) {
        self.0.lock().unwrap().push(event);
    }
}

impl Collect {
    fn all(&self) -> Vec<TurnEvent> {
        self.0.lock().unwrap().clone()
    }

    fn wait_for(&self, n: usize) -> Vec<TurnEvent> {
        let until = Instant::now() + Duration::from_secs(10);
        while Instant::now() < until {
            let all = self.all();
            if all.len() >= n {
                return all;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("waited for {n} events, got {:?}", self.all());
    }
}

fn setup() -> (CodexRuns, Arc<FakeSpawner>, Arc<Collect>) {
    let spawner = Arc::new(FakeSpawner::new());
    let sink = Arc::new(Collect::default());
    let runs = CodexRuns::new(
        spawner.clone(),
        PathBuf::from("/bin/codex"),
        Some("/usr/bin".into()),
        sink.clone(),
    );
    (runs, spawner, sink)
}

fn request(text: &str, session: Option<&str>) -> Request {
    Request {
        text: text.into(),
        session: session.map(String::from),
        folder: "/work".into(),
        pick: Pick::default(),
        chrome: None,
        draft: None,
        start_account: None,
    }
}

const STARTED: &str = r#"{"type":"thread.started","thread_id":"sess-1"}"#;
const TURN_STARTED: &str = r#"{"type":"turn.started"}"#;
const DONE: &str = r#"{"type":"turn.completed","usage":{}}"#;

fn has_chrome(spec: &TurnSpec) -> bool {
    spec.args
        .iter()
        .any(|a| a.contains("mcp_servers.notchling_chrome"))
}

#[test]
fn a_turn_has_no_chrome_server_by_default() {
    let (runs, spawner, sink) = setup();
    spawner.push(FakeRun::ok(&[DONE]));
    runs.send(request("hi", Some("abc"))).expect("sends");
    sink.wait_for(2);
    idle(&runs);
    assert!(!has_chrome(&spawner.specs()[0]));
    assert!(!runs.chrome_on("abc"));
}

#[test]
fn the_setting_puts_the_chrome_server_on_every_turn() {
    let (runs, spawner, sink) = setup();
    runs.set_chrome(true);
    spawner.push(FakeRun::ok(&[DONE]));
    runs.send(request("hi", Some("abc"))).expect("sends");
    sink.wait_for(2);
    idle(&runs);
    assert!(has_chrome(&spawner.specs()[0]));
    assert!(runs.chrome_on("abc"));
}

#[test]
fn a_new_session_started_with_chrome_keeps_it_for_its_next_turn() {
    let (runs, spawner, sink) = setup();
    spawner.push(FakeRun::ok(&[STARTED, DONE]));
    let mut first = request("hi", None);
    first.chrome = Some(true);
    runs.send(first).expect("sends");
    sink.wait_for(2);
    idle(&runs);
    assert!(has_chrome(&spawner.specs()[0]));
    assert!(runs.chrome_on("sess-1"));
    assert!(!runs.chrome_on("other"));
    spawner.push(FakeRun::ok(&[DONE]));
    runs.send(request("more", Some("sess-1"))).expect("sends");
    sink.wait_for(4);
    idle(&runs);
    assert!(has_chrome(&spawner.specs()[1]));
}

#[test]
fn no_saved_choice_reads_as_none_and_follows_the_setting_at_read_time() {
    let (runs, _spawner, _sink) = setup();
    assert_eq!(runs.chrome_choice("abc"), None);
    assert!(!runs.chrome_on("abc"));
    runs.set_chrome(true);
    assert!(runs.chrome_on("abc"));
    runs.set_session_chrome("abc", false);
    assert_eq!(runs.chrome_choice("abc"), Some(false));
    assert!(!runs.chrome_on("abc"));
}

#[test]
fn a_session_continued_under_a_new_id_keeps_its_chrome_choice() {
    let (runs, spawner, sink) = setup();
    runs.set_session_chrome("old-1", true);
    spawner.push(FakeRun::ok(&[STARTED, DONE]));
    runs.send(request("go on", Some("old-1"))).expect("sends");
    sink.wait_for(2);
    idle(&runs);
    assert_eq!(runs.chrome_choice("sess-1"), Some(true));
    assert_eq!(runs.chrome_choice("old-1"), Some(true));
}

#[test]
fn a_session_with_no_choice_carries_nothing_to_its_new_id() {
    let (runs, _spawner, _sink) = setup();
    runs.carry_chrome("old-1", "new-1");
    assert_eq!(runs.chrome_choice("new-1"), None);
    runs.set_session_chrome("old-1", false);
    runs.carry_chrome("old-1", "new-1");
    assert_eq!(runs.chrome_choice("new-1"), Some(false));
}

fn ended(session: &str, failure: Option<&str>) -> TurnEvent {
    TurnEvent::Ended {
        session: Some(session.into()),
        failure: failure.map(String::from),
    }
}

fn started(session: &str) -> TurnEvent {
    TurnEvent::Started {
        session: session.into(),
    }
}

fn idle(runs: &CodexRuns) {
    let until = Instant::now() + Duration::from_secs(10);
    while runs.active() > 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(runs.active(), 0);
}

#[test]
fn a_new_session_is_named_by_thread_started() {
    let (runs, spawner, sink) = setup();
    spawner.push(FakeRun::ok(&[STARTED, DONE]));
    let sent = runs.send(request("hello", None)).expect("sends");
    assert_eq!(
        sent,
        Sent::Started {
            session: "sess-1".into()
        }
    );
    assert_eq!(sink.wait_for(2), [started("sess-1"), ended("sess-1", None)]);
    idle(&runs);
    let spec = &spawner.specs()[0];
    assert_eq!(spec.program, PathBuf::from("/bin/codex"));
    assert_eq!(spec.cwd, "/work");
    assert_eq!(&spec.args[spec.args.len() - 3..], ["-C", "/work", "hello"]);
    assert_eq!(spec.args[0], "exec");
    assert!(runs.running().is_empty());
}

#[test]
fn the_next_turn_of_a_session_resumes_it() {
    let (runs, spawner, sink) = setup();
    spawner.push(FakeRun::ok(&[DONE]));
    let sent = runs.send(request("more", Some("abc"))).expect("sends");
    assert_eq!(
        sent,
        Sent::Started {
            session: "abc".into()
        }
    );
    assert_eq!(sink.wait_for(2), [started("abc"), ended("abc", None)]);
    let args = &spawner.specs()[0].args;
    assert_eq!(&args[..2], ["exec", "resume"]);
    assert_eq!(&args[args.len() - 2..], ["abc", "more"]);
}

#[test]
fn send_if_idle_refuses_busy_without_queueing() {
    let (runs, spawner, sink) = setup();
    spawner.push(FakeRun::held(&[DONE]));
    runs.send(request("first", Some("abc"))).expect("sends");
    assert_eq!(
        runs.send_if_idle(request("second", Some("abc"))),
        Err(SendError::Busy)
    );
    assert_eq!(runs.waiting("abc"), 0);
    assert_eq!(spawner.specs().len(), 1);
    assert_eq!(sink.all(), [started("abc")]);
    spawner.processes()[0].release();
    assert_eq!(sink.wait_for(2), [started("abc"), ended("abc", None)]);
    idle(&runs);
}

#[test]
fn send_if_idle_starts_a_turn_on_an_idle_session() {
    let (runs, spawner, sink) = setup();
    spawner.push(FakeRun::ok(&[STARTED, TURN_STARTED, DONE]));
    let sent = runs
        .send_if_idle(request("more", Some("abc")))
        .expect("starts");
    assert_eq!(
        sent,
        Sent::Started {
            session: "abc".into()
        }
    );
    assert_eq!(sink.wait_for(2), [started("abc"), ended("abc", None)]);
    idle(&runs);
}

#[test]
fn send_if_idle_reports_an_exit_before_turn_started() {
    let (runs, spawner, sink) = setup();
    runs.set_announce_wait(Duration::from_secs(2));
    let why = "Error: thread is open in another process";
    spawner.push(FakeRun::ok(&[STARTED]).stderr(why).exiting(1));
    let sent = runs.send_if_idle(request("more", Some("sess-1")));
    assert_eq!(
        sink.wait_for(2),
        [started("sess-1"), ended("sess-1", Some(why))]
    );
    assert_eq!(sent, Err(SendError::NotStarted(why.into())));
}

#[test]
fn send_if_idle_interrupts_when_turn_started_never_arrives() {
    let (runs, spawner, sink) = setup();
    runs.set_announce_wait(Duration::from_millis(50));
    spawner.push(FakeRun::held(&[STARTED]));
    let sent = runs.send_if_idle(request("more", Some("sess-1")));
    let process = &spawner.processes()[0];
    let interrupts = process.interrupts();
    process.release();
    sink.wait_for(2);
    assert_eq!(sent, Err(SendError::Cut));
    assert_eq!(interrupts, 1);
}

const REFUSED: &str = r#"{"type":"error","message":"no such thread"}"#;

fn later(process: Arc<FakeProcess>, after: Duration) {
    std::thread::spawn(move || {
        std::thread::sleep(after);
        process.release();
    });
}

fn spawned(spawner: &FakeSpawner) -> Arc<FakeProcess> {
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until {
        if let Some(process) = spawner.processes().first() {
            return process.clone();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("nothing was started");
}

fn resumed_late(
    runs: &CodexRuns,
    spawner: &FakeSpawner,
    then: impl FnOnce(&CodexRuns, Arc<FakeProcess>),
) -> Result<Sent, SendError> {
    let sending = runs.clone();
    let sent = std::thread::spawn(move || sending.send_if_idle(request("more", Some("sess-1"))));
    then(runs, spawned(spawner));
    sent.join().unwrap()
}

fn went_out() -> Result<Sent, SendError> {
    Ok(Sent::Started {
        session: "sess-1".into(),
    })
}

#[test]
fn a_slow_start_is_waited_for_while_its_process_lives() {
    assert_eq!(ANNOUNCE_WAIT, Duration::from_secs(180));
    let (runs, spawner, sink) = setup();
    spawner.push(FakeRun::gated(&[STARTED, TURN_STARTED, DONE]));
    let sent = resumed_late(&runs, &spawner, |_, process| later(process, LOOK_EVERY * 2));
    sink.wait_for(2);
    assert_eq!(sent, went_out());
    assert_eq!(spawner.processes()[0].interrupts(), 0);
}

#[test]
fn a_turn_that_starts_as_we_stop_it_is_not_called_sent() {
    let (runs, spawner, sink) = setup();
    runs.set_announce_wait(Duration::from_millis(50));
    spawner.push(FakeRun::gated(&[STARTED, TURN_STARTED]));
    let sent = runs.send_if_idle(request("more", Some("sess-1")));
    assert_eq!(sent, Err(SendError::Cut));
    assert_eq!(sink.wait_for(2)[1], ended("sess-1", Some(GAVE_UP)));
    assert_eq!(spawner.processes()[0].interrupts(), 1);
    assert_eq!(spawner.processes()[0].kills(), 0);
    idle(&runs);
}

fn exits_after_a_stop() -> [ExitInfo; 4] {
    let exit = |code, signaled| ExitInfo { code, signaled };
    [
        exit(None, true),
        exit(Some(130), false),
        exit(Some(0), false),
        exit(Some(1), false),
    ]
}

#[test]
fn a_new_session_named_as_we_stop_it_is_kept_and_says_its_turn_was_stopped() {
    for exit in exits_after_a_stop() {
        let (runs, spawner, sink) = setup();
        runs.set_announce_wait(Duration::from_millis(50));
        let mut run = FakeRun::gated(&[STARTED, TURN_STARTED]);
        run.on_interrupt = exit;
        spawner.push(run);
        assert_eq!(runs.send(request("hello", None)), went_out(), "{exit:?}");
        let events = sink.wait_for(2);
        assert_eq!(events[1], ended("sess-1", Some(GAVE_UP)), "{exit:?}");
        assert_eq!(spawner.processes()[0].interrupts(), 1);
        idle(&runs);
    }
}

#[test]
fn a_turn_that_completes_as_we_stop_it_was_not_stopped() {
    for exit in exits_after_a_stop().into_iter().take(3) {
        let (runs, spawner, sink) = setup();
        runs.set_announce_wait(Duration::from_millis(50));
        let mut run = FakeRun::gated(&[STARTED, TURN_STARTED, DONE]);
        run.on_interrupt = exit;
        spawner.push(run);
        assert_eq!(runs.send(request("hello", None)), went_out(), "{exit:?}");
        assert_eq!(sink.wait_for(2)[1], ended("sess-1", None), "{exit:?}");
        idle(&runs);
    }
}

#[test]
fn a_start_we_stop_before_its_turn_is_unsure_however_it_exits() {
    for exit in exits_after_a_stop() {
        let (runs, spawner, _sink) = setup();
        runs.set_announce_wait(Duration::from_millis(50));
        let mut run = FakeRun::held(&[STARTED]);
        run.on_interrupt = exit;
        spawner.push(run);
        let sent = runs.send_if_idle(request("more", Some("sess-1")));
        assert_eq!(sent, Err(SendError::Cut), "{exit:?}");
        idle(&runs);
    }
}

#[test]
fn a_late_turn_that_ignores_the_stop_goes_on_and_is_not_called_unsent() {
    let (runs, spawner, sink) = setup();
    runs.set_announce_wait(Duration::from_millis(50));
    let mut run = FakeRun::stubborn(&[STARTED, TURN_STARTED, DONE]);
    run.gated = true;
    run.held = false;
    spawner.push(run);
    let sent = resumed_late(&runs, &spawner, |_, process| {
        later(process, Duration::from_millis(400))
    });
    assert_eq!(sent, Err(SendError::Cut));
    assert_eq!(sink.wait_for(2)[1], ended("sess-1", None));
    assert_eq!(spawner.processes()[0].interrupts(), 1);
    assert_eq!(spawner.processes()[0].kills(), 0);
}

#[test]
fn a_turn_the_user_stops_ends_without_an_error() {
    let (runs, spawner, sink) = setup();
    spawner.push(FakeRun::held(&[STARTED, TURN_STARTED]));
    assert_eq!(
        runs.send_if_idle(request("more", Some("sess-1"))),
        went_out()
    );
    assert!(runs.stop("sess-1"));
    assert_eq!(sink.wait_for(2)[1], ended("sess-1", None));
}

#[test]
fn a_turn_the_user_stops_has_no_reason_however_it_exits() {
    for exit in exits_after_a_stop() {
        let (runs, spawner, sink) = setup();
        let mut run = FakeRun::held(&[STARTED, TURN_STARTED]).stderr("error: interrupted");
        run.on_interrupt = exit;
        spawner.push(run);
        assert_eq!(
            runs.send_if_idle(request("more", Some("sess-1"))),
            went_out()
        );
        assert!(runs.stop("sess-1"));
        assert_eq!(sink.wait_for(2)[1], ended("sess-1", None), "{exit:?}");
        idle(&runs);
    }
}

#[test]
fn an_error_before_the_turn_ends_the_start_at_once() {
    for session in [Some("sess-1"), None] {
        let (runs, spawner, _sink) = setup();
        runs.set_announce_wait(Duration::from_secs(20));
        spawner.push(FakeRun::held(&[REFUSED]));
        let began = Instant::now();
        let sent = runs.send_if_idle(request("more", session));
        assert_eq!(sent, Err(SendError::NotStarted("no such thread".into())));
        assert!(began.elapsed() < Duration::from_secs(10), "{session:?}");
        assert_eq!(spawner.processes()[0].interrupts(), 1);
    }
}

#[test]
fn a_start_that_never_settles_is_ended_and_not_called_unsent() {
    let (runs, spawner, _sink) = setup();
    runs.set_announce_wait(Duration::from_millis(50));
    runs.set_settle_wait(Duration::from_millis(50));
    spawner.push(FakeRun::stubborn(&[STARTED]));
    let sent = runs.send_if_idle(request("more", Some("sess-1")));
    assert_eq!(sent, Err(SendError::Cut));
    assert_eq!(spawner.processes()[0].kills(), 1);
    idle(&runs);
}

#[test]
fn a_start_the_user_stops_is_not_called_unsent() {
    let (runs, spawner, _sink) = setup();
    spawner.push(FakeRun::held(&[STARTED]));
    let sent = resumed_late(&runs, &spawner, |runs, _| {
        let until = Instant::now() + Duration::from_secs(10);
        while !runs.stop("sess-1") {
            assert!(Instant::now() < until, "nothing to stop");
            std::thread::sleep(Duration::from_millis(5));
        }
    });
    assert_eq!(sent, Err(SendError::Cut));
    idle(&runs);
}

#[test]
fn closing_lets_go_of_a_start_at_once() {
    let (runs, spawner, _sink) = setup();
    spawner.push(FakeRun::held(&[STARTED]));
    let began = Instant::now();
    let sent = resumed_late(&runs, &spawner, |runs, _| runs.stop_waiting());
    assert_eq!(sent, Err(SendError::Cut));
    assert!(began.elapsed() < Duration::from_secs(10));
    assert_eq!(spawner.processes()[0].interrupts(), 1);
    idle(&runs);
}

#[test]
fn a_message_sent_mid_turn_waits_and_goes_out_next() {
    let (runs, spawner, sink) = setup();
    spawner.push(FakeRun::held(&[DONE]));
    spawner.push(FakeRun::ok(&[DONE]));
    runs.send(request("first", Some("abc"))).expect("sends");
    assert!(runs.is_running("abc"));
    let queued = runs.send(request("second", Some("abc"))).expect("queues");
    assert_eq!(
        queued,
        Sent::Queued {
            session: "abc".into(),
            waiting: 1
        }
    );
    assert_eq!(runs.waiting("abc"), 1);
    assert_eq!(spawner.specs().len(), 1, "one turn at a time");
    spawner.processes()[0].release();
    assert_eq!(
        sink.wait_for(5),
        [
            started("abc"),
            TurnEvent::Queued {
                session: "abc".into(),
                waiting: 1
            },
            ended("abc", None),
            started("abc"),
            ended("abc", None),
        ]
    );
    idle(&runs);
    let specs = spawner.specs();
    assert_eq!(specs.len(), 2);
    assert_eq!(specs[1].args.last().map(String::as_str), Some("second"));
    assert_eq!(runs.waiting("abc"), 0);
}

#[test]
fn stop_interrupts_and_a_stop_is_not_a_failure() {
    let (runs, spawner, sink) = setup();
    spawner.push(FakeRun::held(&[]));
    runs.send(request("go", Some("abc"))).expect("sends");
    assert!(runs.stop("abc"));
    assert_eq!(spawner.processes()[0].interrupts(), 1);
    assert_eq!(sink.wait_for(2), [started("abc"), ended("abc", None)]);
    assert!(!runs.stop("abc"), "nothing running now");
    assert!(!runs.stop("other"));
}

#[test]
fn stop_leaves_the_waiting_messages_to_go_out() {
    let (runs, spawner, sink) = setup();
    spawner.push(FakeRun::held(&[]));
    spawner.push(FakeRun::ok(&[DONE]));
    runs.send(request("first", Some("abc"))).expect("sends");
    runs.send(request("second", Some("abc"))).expect("queues");
    runs.stop("abc");
    sink.wait_for(5);
    idle(&runs);
    assert_eq!(spawner.specs().len(), 2);
}

#[test]
fn forget_drops_the_waiting_messages_too() {
    let (runs, spawner, sink) = setup();
    spawner.push(FakeRun::held(&[]));
    runs.send(request("first", Some("abc"))).expect("sends");
    runs.send(request("second", Some("abc"))).expect("queues");
    assert!(runs.forget("abc"));
    sink.wait_for(3);
    idle(&runs);
    assert_eq!(spawner.specs().len(), 1);
}

#[test]
fn a_failed_turn_reports_what_it_printed_last_and_the_queue_goes_on() {
    let (runs, spawner, sink) = setup();
    spawner
        .push(FakeRun::held(&[r#"{"type":"error","message":"stream disconnected"}"#]).exiting(1));
    spawner.push(FakeRun::ok(&[DONE]));
    runs.send(request("first", Some("abc"))).expect("sends");
    runs.send(request("second", Some("abc"))).expect("queues");
    spawner.processes()[0].release();
    let events = sink.wait_for(5);
    assert!(
        events.contains(&ended("abc", Some("stream disconnected"))),
        "{events:?}"
    );
    idle(&runs);
    assert_eq!(spawner.specs().len(), 2, "the next message still goes out");
}

#[test]
fn an_error_on_standard_error_is_the_failure_when_nothing_better_was_printed() {
    let (runs, spawner, sink) = setup();
    spawner.push(
        FakeRun::ok(&[])
            .stderr("warning: fine")
            .stderr("Error: no such model")
            .exiting(2),
    );
    runs.send(request("go", Some("abc"))).expect("sends");
    assert_eq!(
        sink.wait_for(2),
        [started("abc"), ended("abc", Some("Error: no such model"))]
    );
}

#[test]
fn codexs_own_reason_wins_over_the_generic_line_printed_after_it() {
    let (runs, spawner, sink) = setup();
    spawner.push(
        FakeRun::ok(&[r#"{"type":"error","message":"You've hit your usage limit"}"#])
            .stderr("Error: turn failed")
            .exiting(1),
    );
    runs.send(request("go", Some("abc"))).expect("sends");
    assert_eq!(
        sink.wait_for(2),
        [
            started("abc"),
            ended("abc", Some("You've hit your usage limit"))
        ]
    );
}

#[test]
fn a_later_json_reason_replaces_an_earlier_one() {
    let (runs, spawner, sink) = setup();
    spawner.push(
        FakeRun::ok(&[
            r#"{"type":"error","message":"stream disconnected"}"#,
            r#"{"type":"error","message":"You've hit your usage limit"}"#,
        ])
        .stderr("Error: turn failed")
        .exiting(1),
    );
    runs.send(request("go", Some("abc"))).expect("sends");
    assert_eq!(
        sink.wait_for(2),
        [
            started("abc"),
            ended("abc", Some("You've hit your usage limit"))
        ]
    );
}

#[test]
fn progress_after_a_json_error_lets_a_later_standard_error_be_the_failure() {
    let error = r#"{"type":"error","message":"stream disconnected"}"#;
    for progress in [
        r#"{"type":"turn.started"}"#,
        r#"{"type":"item.completed","item":{"type":"agent_message"}}"#,
        r#"{"type":"turn.completed"}"#,
    ] {
        let (runs, spawner, sink) = setup();
        spawner.push(
            FakeRun::ok(&[error, progress])
                .stderr("Error: connection reset by peer")
                .exiting(1),
        );
        runs.send(request("go", Some("abc"))).expect("sends");
        assert_eq!(
            sink.wait_for(2),
            [
                started("abc"),
                ended("abc", Some("Error: connection reset by peer"))
            ],
            "{progress}"
        );
    }
}

#[test]
fn a_json_error_with_no_progress_after_it_still_beats_the_standard_error() {
    let (runs, spawner, sink) = setup();
    spawner.push(
        FakeRun::ok(&[
            r#"{"type":"turn.started"}"#,
            r#"{"type":"error","message":"You've hit your usage limit"}"#,
            r#"{"type":"turn.failed","error":{"message":"You've hit your usage limit"}}"#,
        ])
        .stderr("Error: turn failed")
        .exiting(1),
    );
    runs.send(request("go", Some("abc"))).expect("sends");
    assert_eq!(
        sink.wait_for(2),
        [
            started("abc"),
            ended("abc", Some("You've hit your usage limit"))
        ]
    );
}

#[test]
fn an_error_item_after_a_json_error_is_not_progress() {
    let (runs, spawner, sink) = setup();
    spawner.push(
        FakeRun::ok(&[
            r#"{"type":"error","message":"You've hit your usage limit"}"#,
            r#"{"type":"item.completed","item":{"type":"error","message":"stream closed"}}"#,
        ])
        .stderr("Error: turn failed")
        .exiting(1),
    );
    runs.send(request("go", Some("abc"))).expect("sends");
    assert_eq!(
        sink.wait_for(2),
        [
            started("abc"),
            ended("abc", Some("You've hit your usage limit"))
        ]
    );
}

#[test]
fn a_new_session_that_is_never_named_is_an_error() {
    let (runs, spawner, sink) = setup();
    spawner.push(FakeRun::ok(&[]).exiting(1).stderr("Error: not logged in"));
    let got = runs.send(request("go", None));
    assert_eq!(
        got,
        Err(SendError::NotStarted("Error: not logged in".into()))
    );
    assert_eq!(
        sink.wait_for(1),
        [TurnEvent::Ended {
            session: None,
            failure: Some("Error: not logged in".into())
        }]
    );
    idle(&runs);

    spawner.push(FakeRun::ok(&[]));
    assert_eq!(
        runs.send(request("go", None)),
        Err(SendError::NotStarted(
            "Codex didn't start a session.".into()
        ))
    );
    idle(&runs);
}

#[test]
fn a_session_that_takes_too_long_to_be_named_is_stopped() {
    let (runs, spawner, _sink) = setup();
    runs.set_announce_wait(Duration::from_millis(50));
    spawner.push(FakeRun::held(&[]));
    let got = runs.send(request("go", None));
    assert!(matches!(got, Err(SendError::NotStarted(_))), "{got:?}");
    assert_eq!(spawner.processes()[0].interrupts(), 1);
    idle(&runs);
}

#[test]
fn a_spawn_error_frees_the_slot() {
    let (runs, spawner, sink) = setup();
    spawner.push_error("no such file");
    assert_eq!(
        runs.send(request("go", Some("abc"))),
        Err(SendError::Spawn("couldn't start it: no such file".into()))
    );
    assert_eq!(runs.active(), 0);
    assert!(!runs.is_running("abc"));
    spawner.push_error("no such file");
    assert!(runs.send(request("go", None)).is_err());
    assert_eq!(runs.active(), 0);
    assert!(sink.all().is_empty());
}

#[test]
fn a_waiting_message_that_cannot_start_is_reported_and_the_rest_dropped() {
    let (runs, spawner, sink) = setup();
    spawner.push(FakeRun::held(&[]));
    runs.send(request("first", Some("abc"))).expect("sends");
    runs.send(request("second", Some("abc"))).expect("queues");
    runs.send(request("third", Some("abc"))).expect("queues");
    spawner.push_error("gone");
    spawner.processes()[0].release();
    let events = sink.wait_for(5);
    let last = events.last().cloned();
    assert_eq!(
        last,
        Some(ended(
            "abc",
            Some("couldn't start the next message: couldn't start it: gone (1 more waiting messages were dropped)")
        )),
        "{events:?}"
    );
    idle(&runs);
    assert!(!runs.is_running("abc"));
    assert_eq!(runs.waiting("abc"), 0);
}

#[test]
fn only_so_many_turns_run_at_once() {
    let (runs, spawner, _sink) = setup();
    for n in 0..MAX_RUNNING {
        spawner.push(FakeRun::held(&[]));
        runs.send(request("go", Some(&format!("s{n}"))))
            .expect("sends");
    }
    assert_eq!(
        runs.send(request("go", Some("extra"))),
        Err(SendError::TooMany)
    );
    assert!(matches!(
        runs.send(request("more", Some("s0"))),
        Ok(Sent::Queued { .. })
    ));
    for process in spawner.processes() {
        process.release();
    }
    idle(&runs);
}

#[test]
fn network_and_picks_reach_the_command() {
    let (runs, spawner, _sink) = setup();
    runs.set_network(false);
    spawner.push(FakeRun::ok(&[]));
    let mut r = request("go", Some("abc"));
    r.pick = Pick {
        model: Some("m1".into()),
        effort: Some("high".into()),
    };
    runs.send(r).expect("sends");
    idle(&runs);
    let args = &spawner.specs()[0].args;
    assert!(args
        .windows(2)
        .any(|w| w == ["-c", "sandbox_workspace_write.network_access=false"]));
    assert!(args.windows(2).any(|w| w == ["-m", "m1"]));
    assert!(args.iter().any(|a| a == "model_reasoning_effort=\"high\""));
}

#[test]
fn a_waiting_message_without_a_folder_runs_where_the_session_does() {
    let (runs, spawner, sink) = setup();
    spawner.push(FakeRun::held(&[]));
    spawner.push(FakeRun::ok(&[]));
    runs.send(request("first", Some("abc"))).expect("sends");
    let mut next = request("second", Some("abc"));
    next.folder = String::new();
    runs.send(next).expect("queues");
    spawner.processes()[0].release();
    sink.wait_for(5);
    idle(&runs);
    assert_eq!(spawner.specs()[1].cwd, "/work");
}

fn switch(runs: &CodexRuns) -> Arc<AtomicBool> {
    let on = Arc::new(AtomicBool::new(true));
    let flag = on.clone();
    runs.set_may_start(Arc::new(move || flag.load(Ordering::SeqCst)));
    on
}

#[test]
fn a_waiting_message_does_not_start_once_starting_is_off() {
    let (runs, spawner, sink) = setup();
    let on = switch(&runs);
    spawner.push(FakeRun::held(&[]));
    spawner.push(FakeRun::ok(&[DONE]));
    runs.send(request("first", Some("abc"))).expect("sends");
    runs.send(request("second", Some("abc"))).expect("queues");
    on.store(false, Ordering::SeqCst);
    spawner.processes()[0].release();
    sink.wait_for(3);
    idle(&runs);
    assert_eq!(
        spawner.specs().len(),
        1,
        "the waiting message never started"
    );
    assert_eq!(runs.waiting("abc"), 0, "and was dropped");
    assert!(!runs.is_running("abc"));
}

#[test]
fn nothing_is_sent_or_queued_while_starting_is_off() {
    let (runs, spawner, _sink) = setup();
    let on = switch(&runs);
    spawner.push(FakeRun::held(&[]));
    runs.send(request("first", Some("abc"))).expect("sends");
    on.store(false, Ordering::SeqCst);
    assert_eq!(
        runs.send(request("more", Some("abc"))),
        Err(SendError::NotAllowed)
    );
    assert_eq!(runs.send(request("new", None)), Err(SendError::NotAllowed));
    assert_eq!(
        runs.send(request("other", Some("zzz"))),
        Err(SendError::NotAllowed)
    );
    assert_eq!(runs.waiting("abc"), 0);
    assert_eq!(spawner.specs().len(), 1);
    spawner.processes()[0].release();
    idle(&runs);
}

#[test]
fn a_turn_that_started_as_starting_went_off_is_interrupted() {
    let (runs, spawner, sink) = setup();
    let on = switch(&runs);
    spawner.push(FakeRun::held(&[]));
    spawner.on_spawn(Box::new(move || on.store(false, Ordering::SeqCst)));
    assert_eq!(
        runs.send_if_idle(request("go", Some("abc"))),
        Err(SendError::Cut)
    );
    assert_eq!(sink.wait_for(2), [started("abc"), ended("abc", None)]);
    assert_eq!(spawner.processes()[0].interrupts(), 1);
    idle(&runs);
    assert!(!runs.is_running("abc"));
}

#[test]
fn a_thread_failure_starts_no_process() {
    let (runs, spawner, sink) = setup();
    spawner.push(FakeRun::ok(&[DONE]));
    NO_FOLLOW_THREAD.with(|no| no.set(true));
    let got = runs.send_if_idle(request("go", Some("abc")));
    NO_FOLLOW_THREAD.with(|no| no.set(false));
    assert!(matches!(got, Err(SendError::Spawn(_))), "{got:?}");
    assert!(spawner.specs().is_empty(), "no codex was started");
    assert_eq!(runs.active(), 0);
    assert!(!runs.is_running("abc"));
    assert!(sink.all().is_empty());
}

#[test]
fn a_message_that_restarts_as_the_switch_goes_off_is_interrupted() {
    let (runs, spawner, sink) = setup();
    let on = switch(&runs);
    spawner.push(FakeRun::held(&[]));
    spawner.push(FakeRun::held(&[]));
    runs.send(request("first", Some("abc"))).expect("sends");
    runs.send(request("second", Some("abc"))).expect("queues");
    spawner.on_spawn(Box::new(move || on.store(false, Ordering::SeqCst)));
    spawner.processes()[0].release();
    sink.wait_for(5);
    assert_eq!(spawner.processes()[1].interrupts(), 1);
    idle(&runs);
}

#[test]
fn a_message_queued_while_a_turn_is_starting_runs_in_its_folder() {
    let (runs, spawner, sink) = setup();
    spawner.push(FakeRun::held(&[]));
    spawner.push(FakeRun::ok(&[]));
    let queued = Arc::new(Mutex::new(None));
    let (again, slot) = (runs.clone(), queued.clone());
    spawner.on_spawn(Box::new(move || {
        let mut next = request("second", Some("abc"));
        next.folder = String::new();
        *slot.lock().unwrap() = Some(again.send(next));
    }));
    runs.send(request("first", Some("abc"))).expect("sends");
    assert!(matches!(
        queued.lock().unwrap().take(),
        Some(Ok(Sent::Queued { .. }))
    ));
    spawner.processes()[0].release();
    sink.wait_for(5);
    idle(&runs);
    assert_eq!(spawner.specs()[1].cwd, "/work");
}

#[path = "runs_stop_tests.rs"]
mod stop;
