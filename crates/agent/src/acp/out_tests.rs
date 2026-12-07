use super::*;
use notchling_engine::tools::acp::{pipe, Handler};
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};

const WAIT: Duration = Duration::from_secs(10);

struct Heard {
    lines: Mutex<Sender<String>>,
    ended: AtomicBool,
}

impl Handler for Heard {
    fn notification(&self, method: &str, _params: &Value) {
        let _ = self.lines.lock().unwrap().send(method.to_string());
    }

    fn request(&self, _id: &Value, _method: &str, _params: &Value) {}

    fn exit(&self, _message: Option<String>) {
        self.ended.store(true, Ordering::SeqCst);
    }
}

#[test]
fn lines_are_written_in_the_order_they_were_pushed_and_finish_waits_for_them() {
    let (near, far) = pipe::pair();
    let server = Connection::over(near.reader, near.writer, "server");
    let client = Connection::over(far.reader, far.writer, "client");
    let (tx, heard) = channel();
    client.start(Arc::new(Heard {
        lines: Mutex::new(tx),
        ended: AtomicBool::new(false),
    }));
    let out = Out::over(&server);
    let names: Vec<String> = (0..200).map(|n| format!("n{n}")).collect();
    for name in &names {
        out.notify(name, json!({}));
    }
    out.finish();
    let got: Vec<String> = names
        .iter()
        .map(|_| heard.recv_timeout(WAIT).expect("a line never came"))
        .collect();
    assert_eq!(got, names);
    out.notify("late", json!({}));
    server.close();
    client.close();
}

struct Leaver {
    out: std::sync::OnceLock<Out>,
    left: Mutex<Sender<()>>,
}

impl Handler for Leaver {
    fn notification(&self, _method: &str, _params: &Value) {}

    fn request(&self, _id: &Value, _method: &str, _params: &Value) {}

    fn exit(&self, _message: Option<String>) {
        if let Some(out) = self.out.get() {
            out.finish_within(Duration::from_secs(3600));
        }
        let _ = self.left.lock().unwrap().send(());
    }
}

#[test]
fn a_writer_that_finds_its_peer_gone_does_not_wait_for_itself() {
    let (near, far) = pipe::pair();
    let server = Connection::over(near.reader, near.writer, "server");
    let (tx, left) = channel();
    let leaver = Arc::new(Leaver {
        out: std::sync::OnceLock::new(),
        left: Mutex::new(tx),
    });
    server.start(leaver.clone());
    let out = Out::over(&server);
    leaver.out.set(out.clone()).ok();
    let pipe::PipeEnd { reader, writer } = far;
    drop(reader);
    out.notify("nobody reads this", json!({}));
    left.recv_timeout(WAIT)
        .expect("the writer waited for itself");
    drop(writer);
    server.close();
}
