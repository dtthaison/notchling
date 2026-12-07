use super::state::{Held, Phase, Reply, St, NAME};
use crate::tools::acp::{Connection, Done, Handler, METHOD_NOT_FOUND};
use serde_json::Value;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

pub(super) struct Live {
    conn: OnceLock<Connection>,
    st: Mutex<St>,
    writing: Mutex<bool>,
    written: Condvar,
}

pub(super) struct Wired(Arc<Live>);

impl Live {
    pub(super) fn seat(st: St) -> (Arc<Live>, Wired) {
        let live = Arc::new(Live {
            conn: OnceLock::new(),
            st: Mutex::new(st),
            writing: Mutex::new(true),
            written: Condvar::new(),
        });
        let wire = Wired(live.clone());
        (live, wire)
    }

    pub(super) fn lock(&self) -> MutexGuard<'_, St> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn attach(&self, conn: Connection, first: &mut Option<Held>) -> bool {
        let mut st = self.lock();
        if st.phase() == Phase::Gone {
            drop(st);
            conn.close();
            return false;
        }
        if self.conn.set(conn).is_err() {
            return false;
        }
        if let Some(held) = first.take() {
            st.hold(held);
        }
        true
    }

    pub(super) fn unborn(&self) -> bool {
        self.conn.get().is_none()
    }

    fn writing(&self) -> MutexGuard<'_, bool> {
        self.writing.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn wired(self: &Arc<Self>, wait: Duration) -> Option<Wired> {
        let until = Instant::now() + wait;
        let mut writing = self.writing();
        while *writing {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            writing = self
                .written
                .wait_timeout(writing, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        *writing = true;
        Some(Wired(self.clone()))
    }

    pub(super) fn listen(&self, handler: Arc<dyn Handler>) {
        if let Some(conn) = self.conn.get() {
            conn.start(handler);
        }
    }

    pub(super) fn is_closed(&self) -> bool {
        self.conn.get().is_some_and(Connection::is_closed)
    }

    pub(super) fn kill(&self) {
        if let Some(conn) = self.conn.get() {
            conn.close();
        }
    }
}

impl Drop for Wired {
    fn drop(&mut self) {
        *self.0.writing() = false;
        self.0.written.notify_one();
    }
}

impl Wired {
    fn conn(&self) -> Option<&Connection> {
        self.0.conn.get()
    }

    pub(super) fn request(&self, method: &str, params: Value, done: Done) {
        match self.conn() {
            Some(conn) => {
                conn.request(method, params, done);
            }
            None => done(Err(format!("{NAME} isn't running."))),
        }
    }

    pub(super) fn notify(&self, method: &str, params: Value) {
        if let Some(conn) = self.conn() {
            conn.notify(method, params);
        }
    }

    pub(super) fn reply(&self, replies: Vec<Reply>) {
        let Some(conn) = self.conn() else {
            return;
        };
        for (id, result) in replies {
            conn.respond(&id, result);
        }
    }

    pub(super) fn refuse(&self, id: &Value) {
        if let Some(conn) = self.conn() {
            conn.respond_error(id, METHOD_NOT_FOUND, "Not supported");
        }
    }

    pub(super) fn close_input(&self) {
        if let Some(conn) = self.conn() {
            conn.close_input();
        }
    }
}
