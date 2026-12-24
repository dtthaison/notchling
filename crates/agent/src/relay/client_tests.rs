use super::*;

const CAP: Duration = Duration::from_secs(30);
const HANG: &str = "exec sleep 20";
const READY: &str = r#"printf '{"r":1}\n'"#;

fn stand_in(folder: &std::path::Path, script: &str, margin: Duration) -> Arc<RelayStream> {
    Arc::new(RelayStream {
        command: ["sh", "-c", script].map(OsString::from).into(),
        folder: folder.to_path_buf(),
        label: "entry".into(),
        state: Mutex::default(),
        next: AtomicU64::new(1),
        margin,
        exit_of,
    })
}

fn exit_of(reason: &str) -> Option<i32> {
    match reason {
        "denied" => Some(5),
        "expired" => Some(124),
        "not_running" => Some(NOT_RUNNING_EXIT),
        _ => None,
    }
}

fn stopped(reason: &str) -> String {
    let line = format!(r#"{{"error":{{"reason":"{reason}","message":"no: {reason}"}}}}"#);
    format!("echo x >> starts; echo '{line}' >&2; exit 125")
}

fn request(body: usize) -> StreamRequest {
    StreamRequest {
        method: "POST",
        url: "https://models.example/v1".into(),
        headers: Vec::new(),
        body: Some(vec![b'a'; body]),
        connect_timeout: Duration::from_millis(100),
        idle_timeout: Duration::from_millis(100),
        allow_plain: false,
        trust: Trust::System,
    }
}

fn within<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let (send, done) = mpsc::channel();
    std::thread::spawn(move || send.send(work()));
    done.recv_timeout(CAP).expect("the request never ended")
}

fn refusal(stream: &Arc<RelayStream>) -> String {
    let stream = stream.clone();
    within(move || stream.open(&request(1), Arc::default()).err())
        .expect("the request was answered")
}

fn starts(folder: &std::path::Path) -> usize {
    let text = std::fs::read_to_string(folder.join("starts")).unwrap_or_default();
    text.lines().count()
}

#[test]
fn a_line_that_cannot_be_read_ends_the_relay_for_good() {
    let dir = tempfile::tempdir().unwrap();
    let script = format!("echo x >> starts; {READY}; read line; echo oops; {HANG}");
    let stream = stand_in(dir.path(), &script, CAP);
    assert_eq!(refusal(&stream), BROKEN);
    assert_eq!(refusal(&stream), BROKEN);
    assert_eq!(starts(dir.path()), 1);
}

#[test]
fn an_answer_that_never_starts_times_out_like_a_direct_one() {
    let dir = tempfile::tempdir().unwrap();
    let script = format!("{READY}; {HANG}");
    let stream = stand_in(dir.path(), &script, Duration::from_millis(200));
    assert_eq!(refusal(&stream), timed_out_message());
}

#[test]
fn an_answer_that_stops_in_the_middle_times_out_like_a_direct_one() {
    let dir = tempfile::tempdir().unwrap();
    let head = r#"printf '{"i":1,"s":200,"h":[]}\n'"#;
    let script = format!("{READY}; read line; {head}; {HANG}");
    let stream = stand_in(dir.path(), &script, Duration::from_millis(500));
    let failed = within(move || {
        let mut response = stream.open(&request(1), Arc::default()).unwrap();
        response.body.read(&mut [0u8; 16]).unwrap_err()
    });
    assert_eq!(failed.kind(), std::io::ErrorKind::TimedOut);
    assert_eq!(failed.to_string(), stalled_error().to_string());
}

#[test]
fn a_relay_that_ended_is_known_though_a_child_holds_its_pipes() {
    let dir = tempfile::tempdir().unwrap();
    let script = format!("{READY}; read line; sleep 20 & exit 0");
    let stream = stand_in(dir.path(), &script, CAP);
    let started = Instant::now();
    assert_eq!(refusal(&stream), closed_message());
    assert!(started.elapsed() < Duration::from_secs(15));
}

#[test]
fn a_relay_that_can_answer_no_more_is_started_again() {
    let dir = tempfile::tempdir().unwrap();
    let script = format!("echo x >> starts; {READY}; read line; exec >&-; {HANG}");
    let stream = stand_in(dir.path(), &script, CAP);
    let started = Instant::now();
    assert_eq!(refusal(&stream), closed_message());
    assert_eq!(refusal(&stream), closed_message());
    assert_eq!(starts(dir.path()), 2);
    assert!(started.elapsed() < Duration::from_secs(15));
}

#[test]
fn a_request_can_be_cancelled_while_the_relay_reads_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let script = format!("{READY}; {HANG}");
    let stream = stand_in(dir.path(), &script, CAP);
    let cancel = Arc::new(AtomicBool::new(false));
    let set = cancel.clone();
    let (send, done) = mpsc::channel();
    let asked = stream.clone();
    std::thread::spawn(move || send.send(asked.open(&request(1 << 20), cancel).err()));
    assert!(done.recv_timeout(Duration::from_secs(3)).is_err());
    set.store(true, Ordering::SeqCst);
    let said = done
        .recv_timeout(Duration::from_secs(1))
        .expect("not cancelled");
    assert_eq!(said.as_deref(), Some("cancelled"));
}

#[test]
fn a_refusal_is_remembered_with_the_way_it_ended() {
    for (reason, exit) in [("denied", 5), ("expired", 124)] {
        let dir = tempfile::tempdir().unwrap();
        let stream = stand_in(dir.path(), &stopped(reason), CAP);
        let first = refusal(&stream);
        assert!(first.contains("entry"), "{first}");
        assert!(first.ends_with(&format!("no: {reason}")), "{first}");
        assert_eq!(refusal(&stream), first);
        assert_eq!(starts(dir.path()), 1);
        assert_eq!(stream.refused_exit(), Some(exit));
    }
}

#[test]
fn a_relay_that_ends_without_saying_why_is_remembered_too() {
    let dir = tempfile::tempdir().unwrap();
    let stream = stand_in(dir.path(), "echo x >> starts; echo boom >&2; exit 2", CAP);
    assert!(refusal(&stream).ends_with("boom"));
    assert!(refusal(&stream).ends_with("boom"));
    assert_eq!(starts(dir.path()), 1);
    assert_eq!(stream.refused_exit(), None);
}

#[test]
fn notchling_not_running_is_asked_again_the_next_time() {
    let dir = tempfile::tempdir().unwrap();
    let stream = stand_in(dir.path(), &stopped("not_running"), CAP);
    assert!(refusal(&stream).ends_with("no: not_running"));
    assert!(refusal(&stream).ends_with("no: not_running"));
    assert_eq!(starts(dir.path()), 2);
    assert_eq!(stream.refused_exit(), Some(NOT_RUNNING_EXIT));
}
