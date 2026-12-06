use super::*;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::net::UnixStream;
use std::time::Instant;

const LIMIT: Duration = Duration::from_secs(10);

fn shared() -> Arc<Shared> {
    Arc::new(Shared {
        client: Mutex::new(None),
        freed: Condvar::new(),
        slot: Slot::default(),
        count: AtomicU64::new(0),
    })
}

struct Rig {
    shared: Arc<Shared>,
    state: Arc<State>,
    tx: std::sync::mpsc::Sender<Msg>,
    _rx: Receiver<Msg>,
    settled: Arc<AtomicBool>,
}

impl Rig {
    fn new() -> Rig {
        let (tx, rx) = channel();
        Rig {
            shared: shared(),
            state: Arc::new(State::default()),
            tx,
            _rx: rx,
            settled: Arc::new(AtomicBool::new(false)),
        }
    }

    fn join(&self) -> UnixStream {
        let (ours, theirs) = UnixStream::pair().unwrap();
        theirs.set_read_timeout(Some(LIMIT)).unwrap();
        join(
            ours,
            &self.shared,
            &self.state,
            &self.tx,
            ("s1", &Masker::none()),
            &self.settled,
        );
        theirs
    }

    fn out(&self) -> Out {
        self.shared.lock().as_ref().expect("no client").out.clone()
    }
}

fn first_line(stream: &UnixStream) -> String {
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).unwrap();
    line
}

fn until(what: &str, done: impl Fn() -> bool) {
    let until = Instant::now() + LIMIT;
    while !done() {
        assert!(Instant::now() < until, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_client_that_leaves_ends_its_writer() {
    let rig = Rig::new();
    let theirs = rig.join();
    assert!(first_line(&theirs).contains("_notchling/attached"));
    let out = rig.out();
    assert!(out.draining());
    drop(theirs);
    until("the writer never ended", || !out.draining());
    assert!(rig.shared.lock().is_none());
}

#[test]
fn closing_the_terminal_session_hangs_up_on_chat() {
    let rig = Rig::new();
    let mut theirs = rig.join();
    assert!(first_line(&theirs).contains("_notchling/attached"));
    let out = rig.out();
    rig.shared.close_all();
    let mut rest = Vec::new();
    assert_eq!(theirs.read_to_end(&mut rest).unwrap_or(1), 0);
    until("the writer never ended", || !out.draining());
}

#[test]
fn a_second_client_is_refused_and_the_first_stays() {
    let rig = Rig::new();
    let first = rig.join();
    assert!(first_line(&first).contains("_notchling/attached"));
    let second = rig.join();
    assert!(first_line(&second).contains("_notchling/busy"));
    assert!(rig.out().draining());
    drop(first);
}

#[test]
fn a_client_can_come_back_right_after_leaving() {
    let rig = Rig::new();
    let first = rig.join();
    assert!(first_line(&first).contains("_notchling/attached"));
    drop(first);
    let again = rig.join();
    assert!(first_line(&again).contains("_notchling/attached"));
}
