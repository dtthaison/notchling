use super::*;
use std::io::{self, Write};

const ANSWER: &[u8] = b"\"stopReason\"";

#[derive(Default)]
struct Jam {
    stalled: AtomicBool,
    broken: AtomicBool,
    reached: Mutex<Option<Sender<()>>>,
}

struct Valve {
    inner: pipe::PipeWriter,
    jam: Arc<Jam>,
}

impl Write for Valve {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.windows(ANSWER.len()).any(|part| part == ANSWER) {
            if self.jam.broken.load(Ordering::SeqCst) {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            if self.jam.stalled.load(Ordering::SeqCst) {
                if let Some(reached) = self.jam.reached.lock().unwrap().as_ref() {
                    let _ = reached.send(());
                }
                let until = Instant::now() + WAIT;
                while self.jam.stalled.load(Ordering::SeqCst) {
                    if Instant::now() > until {
                        return Err(io::ErrorKind::TimedOut.into());
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }
        self.inner.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

struct Open(Arc<Jam>);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.stalled.store(false, Ordering::SeqCst);
    }
}

fn jammed() -> (Rig, Arc<Jam>, Receiver<()>) {
    let (tx, reached) = channel();
    let jam = Arc::new(Jam {
        reached: Mutex::new(Some(tx)),
        ..Jam::default()
    });
    let fake = fake();
    fake.push(Ok(models()));
    let valve = jam.clone();
    let rig = start_over(fake, temp("acp-home"), temp("acp-folder"), move |inner| {
        Valve { inner, jam: valve }
    });
    (rig, jam, reached)
}

fn send(rig: &Rig, method: &str, params: Value) -> Receiver<Result<Value, String>> {
    let (tx, rx) = channel();
    rig.client.request(
        method,
        params,
        Box::new(move |result| {
            let _ = tx.send(result);
        }),
    );
    rx
}

fn first(id: &str) -> Value {
    json!({"sessionId": id, "prompt": [{"type": "text", "text": "first"}]})
}

#[test]
fn a_pipe_that_breaks_under_the_answer_ends_the_server() {
    let (mut rig, jam, _reached) = jammed();
    let id = rig.begin(json!({}));
    rig.fake.push(Ok(text_answer("one")));
    jam.broken.store(true, Ordering::SeqCst);
    let _answered = send(&rig, "session/prompt", first(&id));
    assert_eq!(rig.server.wait(), 0, "a failed write closes the host");
}

#[test]
fn a_stalled_pipe_under_the_answer_does_not_stop_the_reader() {
    let (rig, jam, reached) = jammed();
    let _open = Open(jam.clone());
    let id = rig.begin(json!({}));
    rig.fake.push(Ok(text_answer("one")));
    rig.fake.push(Ok(text_answer("two")));
    jam.stalled.store(true, Ordering::SeqCst);
    let answered = send(&rig, "session/prompt", first(&id));
    reached
        .recv_timeout(WAIT)
        .expect("the answer never reached the pipe");
    let acked = send(
        &rig,
        "_notchling/queue",
        json!({"sessionId": id, "text": "second", "outbox": "ob-2"}),
    );
    let until = Instant::now() + WAIT;
    while !rig.lines(&id).iter().any(|line| line["text"] == "second") {
        assert!(
            Instant::now() < until,
            "the reader stopped behind the stalled write"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(answered.try_recv().is_err(), "the answer is still stalled");
    jam.stalled.store(false, Ordering::SeqCst);
    let answer = answered.recv_timeout(WAIT).unwrap().unwrap();
    assert_eq!(answer["stopReason"], "end_turn");
    let ack = acked.recv_timeout(WAIT).unwrap().unwrap();
    assert_eq!(ack["duplicate"], false);
    more::wait_notes(&rig, "_notchling/turn_end", 1);
    assert_eq!(more::turns(&rig), ["turn_start", "turn_end"]);
}
