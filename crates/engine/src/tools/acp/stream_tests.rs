use super::*;
use crate::tools::acp::pipe::pair;
use crate::tools::acp::{Connection, Handler};
use serde_json::{json, Value};
use std::panic::resume_unwind;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(10);
const SOON: Duration = Duration::from_secs(3);

type Seen = Sender<&'static str>;

#[derive(Debug, Clone, PartialEq)]
enum Heard {
    Note(String, Value),
    Exit(Option<String>),
}

struct Recorder {
    heard: Mutex<Sender<Heard>>,
    faulty: bool,
}

impl Handler for Recorder {
    fn notification(&self, method: &str, params: &Value) {
        if self.faulty {
            resume_unwind(Box::new("the handler broke"));
        }
        self.send(Heard::Note(method.into(), params.clone()));
    }
    fn request(&self, _id: &Value, _method: &str, _params: &Value) {}
    fn exit(&self, message: Option<String>) {
        self.send(Heard::Exit(message));
    }
}

impl Recorder {
    fn send(&self, heard: Heard) {
        let _ = self.heard.lock().unwrap().send(heard);
    }
}

fn start(conn: &Connection, faulty: bool) -> Receiver<Heard> {
    let (tx, rx) = channel();
    conn.start(Arc::new(Recorder {
        heard: Mutex::new(tx),
        faulty,
    }));
    rx
}

struct Watch<T> {
    inner: T,
    seen: Seen,
    reading: bool,
}

fn watch<T>(inner: T, seen: &Seen) -> Watch<T> {
    Watch {
        inner,
        seen: seen.clone(),
        reading: false,
    }
}

impl<T: Read> Read for Watch<T> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if !self.reading {
            self.reading = true;
            let _ = self.seen.send("reading");
        }
        self.inner.read(buf)
    }
}

impl<T: Source> Source for Watch<T> {
    fn closer(&self) -> Arc<dyn Killer> {
        self.inner.closer()
    }
}

impl<T> Drop for Watch<T> {
    fn drop(&mut self) {
        let _ = self.seen.send("reader dropped");
    }
}

struct Told<W>(W, Seen);

impl<W: Write> Write for Told<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl<W> Drop for Told<W> {
    fn drop(&mut self) {
        let _ = self.1.send("writer dropped");
    }
}

struct Stuck {
    gate: Receiver<()>,
    seen: Seen,
}

impl Write for Stuck {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let _ = self.seen.send("writing");
        let _ = self.gate.recv_timeout(WAIT);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Bomb;

impl Write for Bomb {
    fn write(&mut self, _data: &[u8]) -> io::Result<usize> {
        resume_unwind(Box::new("the writer broke"));
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct SlowToDrop {
    gate: Receiver<()>,
    seen: Seen,
}

impl Write for SlowToDrop {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for SlowToDrop {
    fn drop(&mut self) {
        let _ = self.seen.send("dropping the writer");
        let _ = self.gate.recv_timeout(WAIT);
    }
}

fn next(rx: &Receiver<&'static str>) -> &'static str {
    rx.recv_timeout(WAIT).expect("an event")
}

fn both(rx: &Receiver<&'static str>) -> [&'static str; 2] {
    let mut events = [next(rx), next(rx)];
    events.sort_unstable();
    events
}

fn within<T: Send + 'static>(limit: Duration, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(limit).ok()
}

fn joined<T: Send + 'static>(handle: std::thread::JoinHandle<T>) -> Option<bool> {
    within(WAIT, move || handle.join().is_ok())
}

#[test]
fn a_connection_dropped_before_start_frees_the_pipe_while_the_peer_stays_silent() {
    let (a, b) = pair();
    let (tx, rx) = channel();
    let client = Connection::over(watch(a.reader, &tx), Told(a.writer, tx), "Client");
    assert_eq!(next(&rx), "reading");
    assert_eq!(within(SOON, move || drop(client)), Some(()), "drop hung");
    assert_eq!(both(&rx), ["reader dropped", "writer dropped"]);
    drop(b);
}

#[test]
fn closing_a_started_connection_frees_the_pipe_while_the_peer_stays_silent() {
    let (a, b) = pair();
    let (tx, rx) = channel();
    let client = Connection::over(watch(a.reader, &tx), Told(a.writer, tx), "Client");
    let _heard = start(&client, false);
    assert_eq!(next(&rx), "reading");
    let closer = client.clone();
    assert_eq!(within(SOON, move || closer.close()), Some(()), "close hung");
    assert_eq!(both(&rx), ["reader dropped", "writer dropped"]);
    drop(b);
}

#[test]
fn closing_while_another_thread_writes_still_closes_the_pipe() {
    let (a, b) = pair();
    let mut peer = b;
    let client = Connection::over(a.reader, a.writer, "Client");
    let heard = start(&client, false);
    let writers: Vec<_> = (0..4)
        .map(|_| {
            let c = client.clone();
            std::thread::spawn(move || {
                for _ in 0..500 {
                    c.notify("n", json!({"pad": "x".repeat(64)}));
                }
            })
        })
        .collect();
    std::thread::sleep(Duration::from_millis(5));
    let closer = client.clone();
    assert_eq!(within(WAIT, move || closer.close()), Some(()), "close hung");
    let finished = within(WAIT, move || writers.into_iter().all(|w| w.join().is_ok()));
    assert_eq!(finished, Some(true), "a writer never came back");
    drop(heard);
    let ended = within(WAIT, move || {
        let mut sink = Vec::new();
        let _ = peer.reader.read_to_end(&mut sink);
    });
    assert_eq!(ended, Some(()), "the peer never saw the end of the stream");
}

#[test]
fn closing_does_not_wait_on_a_stuck_write_which_drops_the_writer_when_it_returns() {
    let (tx, rx) = channel();
    let (gate_tx, gate) = channel();
    let (a, _b) = pair();
    let stuck = Stuck {
        gate,
        seen: tx.clone(),
    };
    let client = Connection::over(watch(a.reader, &tx), Told(stuck, tx), "Client");
    assert_eq!(next(&rx), "reading");
    let writer = {
        let c = client.clone();
        std::thread::spawn(move || c.notify("n", json!({})))
    };
    assert_eq!(next(&rx), "writing");
    let closer = client.clone();
    assert_eq!(
        within(SOON, move || closer.close()),
        Some(()),
        "close waited on the stuck write"
    );
    assert_eq!(next(&rx), "reader dropped");
    assert_eq!(rx.try_recv().ok(), None, "the writer went under its write");
    gate_tx.send(()).unwrap();
    assert_eq!(joined(writer), Some(true), "the stuck write never returned");
    assert_eq!(next(&rx), "writer dropped");
    assert!(client.is_closed());
}

#[test]
fn a_write_that_panics_drops_the_writer_and_ends_the_connection() {
    let (tx, rx) = channel();
    let (a, _b) = pair();
    let client = Connection::over(watch(a.reader, &tx), Told(Bomb, tx), "Client");
    let heard = start(&client, false);
    assert_eq!(next(&rx), "reading");
    let writer = {
        let c = client.clone();
        std::thread::spawn(move || c.notify("n", json!({})))
    };
    assert_eq!(joined(writer), Some(false), "the write did not panic");
    assert_eq!(next(&rx), "writer dropped");
    assert_eq!(next(&rx), "reader dropped");
    assert_eq!(heard.recv_timeout(WAIT), Ok(Heard::Exit(None)));
    assert!(client.is_closed());
    assert!(!client.request("late", json!({}), Box::new(|_| {})));
}

#[test]
fn a_handler_that_panics_ends_the_connection_while_the_peer_stays_silent() {
    let (tx, rx) = channel();
    let (a, mut b) = pair();
    let client = Connection::over(watch(a.reader, &tx), Told(a.writer, tx), "Client");
    let heard = start(&client, true);
    assert_eq!(next(&rx), "reading");
    let (done, answer) = channel();
    assert!(client.request(
        "slow",
        json!({}),
        Box::new(move |r| {
            let _ = done.send(r);
        }),
    ));
    b.writer
        .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"x\"}\n")
        .unwrap();
    assert_eq!(both(&rx), ["reader dropped", "writer dropped"]);
    assert_eq!(
        answer.recv_timeout(WAIT),
        Ok(Err("Client stopped.".to_string()))
    );
    assert_eq!(heard.recv_timeout(WAIT), Ok(Heard::Exit(None)));
    assert!(client.is_closed());
    drop(b);
}

#[test]
fn when_nobody_listens_the_next_line_closes_the_pipe_and_no_further_read_starts() {
    let (tx, rx) = channel();
    let (a, mut b) = pair();
    let reader = UntilPeerCloses(watch(a.reader, &tx));
    let Spawned { process, output } = spawned(reader, Told(a.writer, tx));
    assert_eq!(next(&rx), "reading");
    drop(output);
    b.writer.write_all(b"{}\n").unwrap();
    assert_eq!(next(&rx), "writer dropped");
    assert_eq!(next(&rx), "reader dropped");
    drop(process);
}

#[test]
fn a_writer_slow_to_drop_holds_up_neither_a_write_nor_another_kill() {
    let (tx, rx) = channel();
    let (gate_tx, gate) = channel();
    let (a, _b) = pair();
    let Spawned {
        mut process,
        output: _output,
    } = spawned(a.reader, SlowToDrop { gate, seen: tx });
    let killer = process.killer();
    let first = {
        let k = killer.clone();
        std::thread::spawn(move || k.kill())
    };
    assert_eq!(next(&rx), "dropping the writer");
    assert_eq!(
        within(SOON, move || killer.kill()),
        Some(()),
        "a second kill waited on the writer's drop"
    );
    let written = within(SOON, move || process.write_line("{}").map_err(|e| e.kind()));
    assert_eq!(written, Some(Err(io::ErrorKind::BrokenPipe)));
    gate_tx.send(()).unwrap();
    assert_eq!(joined(first), Some(true), "the first kill never returned");
}

#[test]
fn a_reader_only_the_peer_can_close_ends_at_the_peers_next_line_and_delivers_nothing() {
    let (tx, rx) = channel();
    let (a, mut b) = pair();
    let reader = UntilPeerCloses(watch(a.reader, &tx));
    let client = Connection::over(reader, Told(a.writer, tx), "Client");
    let heard = start(&client, false);
    assert_eq!(next(&rx), "reading");
    assert_eq!(
        within(SOON, move || client.close()),
        Some(()),
        "close waited on the read"
    );
    assert_eq!(next(&rx), "writer dropped");
    assert_eq!(rx.try_recv().ok(), None, "the read ended with no peer");
    b.writer
        .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"late\"}\n")
        .unwrap();
    assert_eq!(next(&rx), "reader dropped");
    assert_eq!(
        heard.recv_timeout(WAIT),
        Err(RecvTimeoutError::Disconnected)
    );
}

#[test]
fn a_write_that_panics_still_ends_the_connection_while_the_peer_stays_silent() {
    let (tx, rx) = channel();
    let (a, b) = pair();
    let client = Connection::over(
        UntilPeerCloses(watch(a.reader, &tx)),
        Told(Bomb, tx),
        "Client",
    );
    let heard = start(&client, false);
    assert_eq!(next(&rx), "reading");
    let (done, answer) = channel();
    let writer = {
        let c = client.clone();
        std::thread::spawn(move || {
            c.request(
                "slow",
                json!({}),
                Box::new(move |r| {
                    let _ = done.send(r);
                }),
            )
        })
    };
    assert_eq!(joined(writer), Some(false), "the write did not panic");
    assert_eq!(
        answer.recv_timeout(WAIT),
        Ok(Err("Client stopped.".to_string()))
    );
    assert_eq!(heard.recv_timeout(WAIT), Ok(Heard::Exit(None)));
    assert!(client.is_closed());
    assert_eq!(next(&rx), "writer dropped");
    drop(b);
}

struct Doomed {
    exited: Mutex<Sender<&'static str>>,
}

impl Handler for Doomed {
    fn notification(&self, _method: &str, _params: &Value) {
        resume_unwind(Box::new("the handler broke"));
    }
    fn request(&self, _id: &Value, _method: &str, _params: &Value) {}
    fn exit(&self, _message: Option<String>) {
        let _ = self.exited.lock().unwrap().send("exit called");
        resume_unwind(Box::new("exit broke too"));
    }
}

#[test]
fn a_handler_that_panics_and_whose_exit_panics_too_ends_the_connection_without_aborting() {
    let (tx, rx) = channel();
    let (a, mut b) = pair();
    let client = Connection::over(watch(a.reader, &tx), Told(a.writer, tx), "Client");
    let (exited, exits) = channel();
    client.start(Arc::new(Doomed {
        exited: Mutex::new(exited),
    }));
    assert_eq!(next(&rx), "reading");
    let (done, answer) = channel();
    assert!(client.request(
        "slow",
        json!({}),
        Box::new(move |r| {
            let _ = done.send(r);
        }),
    ));
    b.writer
        .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"x\"}\n")
        .unwrap();
    assert_eq!(exits.recv_timeout(WAIT), Ok("exit called"));
    assert_eq!(both(&rx), ["reader dropped", "writer dropped"]);
    assert_eq!(
        answer.recv_timeout(WAIT),
        Ok(Err("Client stopped.".to_string()))
    );
    assert!(client.is_closed());
    drop(b);
}
