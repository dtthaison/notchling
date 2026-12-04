use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub(crate) struct Deadline(Option<(mpsc::Sender<()>, JoinHandle<bool>)>);

impl Deadline {
    pub(crate) fn start(seconds: Option<u64>, cancel: &Arc<AtomicBool>) -> Self {
        Self(seconds.map(|seconds| {
            let (finished, pending) = mpsc::channel();
            let cancel = cancel.clone();
            let watchdog = thread::spawn(move || {
                let expired = pending
                    .recv_timeout(Duration::from_secs(seconds))
                    .is_err_and(|e| e == mpsc::RecvTimeoutError::Timeout);
                if expired {
                    cancel.store(true, Ordering::SeqCst);
                }
                expired
            });
            (finished, watchdog)
        }))
    }

    pub(crate) fn finish(self, code: i32) -> i32 {
        let expired = self.0.is_some_and(|(finished, watchdog)| {
            let _ = finished.send(());
            watchdog.join().unwrap_or(false)
        });
        if expired {
            crate::cli::TIMED_OUT
        } else {
            code
        }
    }
}
