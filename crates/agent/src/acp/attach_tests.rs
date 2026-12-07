use super::*;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::net::UnixStream;
use std::time::Instant;

const LIMIT: Duration = Duration::from_secs(10);

const HOUR: Duration = Duration::from_secs(3600);

struct Rig {
    shared: Arc<Shared>,
    _rx: Receiver<Msg>,
}

impl Rig {
    fn new() -> Rig {
        Rig::patient(HOUR)
    }

    fn patient(rejoin: Duration) -> Rig {
        let (tx, rx) = channel();
        let shared = Arc::new(Shared {
            door: Mutex::default(),
            freed: Condvar::new(),
            slot: Slot::default(),
            count: AtomicU64::new(0),
            state: Arc::new(State::default()),
            tx: Mutex::new(tx),
            id: "s1".to_string(),
            masker: Masker::none(),
            settled: Arc::new(AtomicBool::new(false)),
            rejoin,
        });
        Rig { shared, _rx: rx }
    }

    fn join(&self) -> UnixStream {
        let (ours, theirs) = UnixStream::pair().unwrap();
        theirs.set_read_timeout(Some(LIMIT)).unwrap();
        join(ours, &self.shared);
        theirs
    }

    fn out(&self) -> Out {
        let door = self.shared.lock();
        door.client.as_ref().expect("no client").out.clone()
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
    assert!(rig.shared.lock().client.is_none());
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
fn closing_the_session_refuses_the_client_that_waits() {
    let rig = Rig::new();
    let first = rig.join();
    assert!(first_line(&first).contains("_notchling/attached"));
    let second = rig.join();
    assert!(rig.out().draining());
    rig.shared.close_all();
    assert!(first_line(&second).contains("_notchling/busy"));
    drop(first);
}

#[test]
fn the_latest_client_to_arrive_takes_the_waiting_place() {
    let rig = Rig::new();
    let first = rig.join();
    assert!(first_line(&first).contains("_notchling/attached"));
    let second = rig.join();
    let third = rig.join();
    assert!(first_line(&second).contains("_notchling/busy"));
    drop(first);
    assert!(first_line(&third).contains("_notchling/attached"));
}

#[test]
fn a_client_whose_wait_runs_out_is_refused() {
    let rig = Rig::patient(Duration::ZERO);
    let first = rig.join();
    assert!(first_line(&first).contains("_notchling/attached"));
    let second = rig.join();
    assert!(first_line(&second).contains("_notchling/busy"));
    assert!(rig.out().draining());
    drop(first);
}

#[test]
fn a_closed_session_takes_no_client() {
    let rig = Rig::new();
    rig.shared.close_all();
    let late = rig.join();
    assert_eq!(first_line(&late), "");
    assert!(rig.shared.lock().client.is_none());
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

#[test]
fn a_client_that_arrives_while_another_leaves_is_let_in() {
    let rig = Rig::new();
    let first = rig.join();
    assert!(first_line(&first).contains("_notchling/attached"));
    let second = rig.join();
    drop(first);
    assert!(first_line(&second).contains("_notchling/attached"));
}
