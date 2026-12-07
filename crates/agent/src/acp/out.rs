use notchling_engine::tools::acp::{Connection, Done};
use serde_json::Value;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const FLUSH_WAIT: Duration = Duration::from_secs(3);

enum Line {
    Notify(String, Value),
    Respond(Value, Value),
    Error(Value, i64, String),
    Request(String, Value, Done),
    Stop(Sender<()>),
}

#[derive(Clone)]
pub(super) struct Out {
    tx: Arc<Mutex<Sender<Line>>>,
    live: Arc<std::sync::atomic::AtomicBool>,
    drainer: std::thread::ThreadId,
}

impl Out {
    pub(super) fn over(conn: &Connection) -> Out {
        let (tx, rx) = channel();
        let conn = conn.clone();
        let live = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let ending = live.clone();
        let drainer = std::thread::spawn(move || {
            drain(&conn, rx);
            drop(conn);
            ending.store(false, std::sync::atomic::Ordering::SeqCst);
        });
        Out {
            tx: Arc::new(Mutex::new(tx)),
            live,
            drainer: drainer.thread().id(),
        }
    }

    pub(super) fn silent() -> Out {
        let (tx, _) = channel();
        Out {
            tx: Arc::new(Mutex::new(tx)),
            live: Arc::default(),
            drainer: std::thread::current().id(),
        }
    }

    fn push(&self, line: Line) {
        let tx = self.tx.lock().unwrap_or_else(|e| e.into_inner());
        let _ = tx.send(line);
    }

    #[cfg(all(test, unix))]
    pub(super) fn draining(&self) -> bool {
        self.live.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub(super) fn same(&self, other: &Out) -> bool {
        Arc::ptr_eq(&self.tx, &other.tx)
    }

    pub(super) fn notify(&self, method: &str, params: Value) {
        self.push(Line::Notify(method.to_string(), params));
    }

    pub(super) fn respond(&self, id: &Value, result: Value) {
        self.push(Line::Respond(id.clone(), result));
    }

    pub(super) fn respond_error(&self, id: &Value, code: i64, message: &str) {
        self.push(Line::Error(id.clone(), code, message.to_string()));
    }

    pub(super) fn request(&self, method: &str, params: Value, done: Done) {
        self.push(Line::Request(method.to_string(), params, done));
    }

    pub(super) fn finish(&self) {
        self.finish_within(FLUSH_WAIT);
    }

    pub(super) fn finish_within(&self, wait: Duration) {
        if !self.live.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let (done, written) = channel();
        self.push(Line::Stop(done));
        if std::thread::current().id() != self.drainer {
            let _ = written.recv_timeout(wait);
        }
    }
}

fn drain(conn: &Connection, lines: Receiver<Line>) {
    for line in lines {
        match line {
            Line::Notify(method, params) => conn.notify(&method, params),
            Line::Respond(id, result) => conn.respond(&id, result),
            Line::Error(id, code, message) => conn.respond_error(&id, code, &message),
            Line::Request(method, params, done) => {
                conn.request(&method, params, done);
            }
            Line::Stop(done) => {
                let _ = done.send(());
                return;
            }
        }
    }
}

#[cfg(test)]
#[path = "out_tests.rs"]
mod tests;
