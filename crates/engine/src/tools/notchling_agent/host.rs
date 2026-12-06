use super::state::{Reply, St};
use crate::tools::acp::{Connection, Done, Handler, METHOD_NOT_FOUND};
use serde_json::Value;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub(super) struct Live {
    conn: Connection,
    st: Mutex<St>,
    writing: Mutex<bool>,
    written: Condvar,
}

pub(super) struct Wired(Arc<Live>);

impl Live {
    pub(super) fn born(conn: Connection, st: St) -> (Arc<Live>, Wired) {
        let live = Arc::new(Live {
            conn,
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
        self.conn.start(handler);
    }

    pub(super) fn is_closed(&self) -> bool {
        self.conn.is_closed()
    }

    pub(super) fn kill(&self) {
        self.conn.close();
    }
}

impl Drop for Wired {
    fn drop(&mut self) {
        *self.0.writing() = false;
        self.0.written.notify_one();
    }
}

impl Wired {
    pub(super) fn request(&self, method: &str, params: Value, done: Done) {
        self.0.conn.request(method, params, done);
    }

    pub(super) fn notify(&self, method: &str, params: Value) {
        self.0.conn.notify(method, params);
    }

    pub(super) fn reply(&self, replies: Vec<Reply>) {
        for (id, result) in replies {
            self.0.conn.respond(&id, result);
        }
    }

    pub(super) fn refuse(&self, id: &Value) {
        self.0
            .conn
            .respond_error(id, METHOD_NOT_FOUND, "Not supported");
    }

    pub(super) fn close_input(&self) {
        self.0.conn.close_input();
    }
}
