use super::kept::{Kept, CACHE_MS, SAFETY_MS};
use crate::acting_ops::Room;
use notchling_local_api::topics;
use notchling_platform::dir_stamp::inode;
use notchling_platform::watch::{Batch, WatchConfig, Watcher};
use serde_json::json;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;

const TICK: Duration = Duration::from_millis(500);
const CLOSE_WAIT: Duration = Duration::from_secs(5);
const THREAD: &str = "notchling-session-list";

pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

pub(crate) type Watched = (Box<dyn Send>, Receiver<Batch>);
pub(crate) type Watch = Box<dyn Fn(Vec<PathBuf>) -> Option<Watched> + Send>;

pub(crate) fn native() -> Watch {
    Box::new(|folders| {
        let config = WatchConfig {
            poll: Duration::from_secs(5),
            debounce: Duration::from_millis(300),
            max_latency: Duration::from_secs(1),
            settle: false,
            shallow: false,
        };
        let (watcher, batches) = Watcher::start_without_polling(folders, config)?;
        Some((Box::new(watcher) as Box<dyn Send>, batches))
    })
}

pub(crate) struct Keeper {
    stop: Arc<AtomicBool>,
    thread: std::thread::Thread,
    done: Receiver<()>,
}

impl Keeper {
    pub fn start(
        kept: Arc<Kept>,
        room: Arc<dyn Room>,
        clock: Clock,
        watch: Watch,
    ) -> Option<Keeper> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let (running, done) = mpsc::channel::<()>();
        let handle = std::thread::Builder::new()
            .name(THREAD.to_owned())
            .spawn(move || {
                let _running = running;
                keep(&kept, room.as_ref(), &clock, &watch, &stopped);
            })
            .ok()?;
        Some(Keeper {
            stop,
            thread: handle.thread().clone(),
            done,
        })
    }

    pub fn close(self) {
        self.stop.store(true, Ordering::SeqCst);
        self.thread.unpark();
        let _ = self.done.recv_timeout(CLOSE_WAIT);
    }
}

struct LetGo<'a>(&'a Kept);

impl Drop for LetGo<'_> {
    fn drop(&mut self) {
        self.0.not_kept();
    }
}

#[derive(Default)]
struct Eyes {
    held: Option<Watched>,
    folders: Vec<Option<u64>>,
    opened: i64,
}

fn passed(since: i64, now: i64, ms: i64) -> bool {
    now < since || now - since >= ms
}

fn identities(kept: &Kept) -> Vec<Option<u64>> {
    kept.folders()
        .iter()
        .map(|folder| {
            std::fs::metadata(folder)
                .ok()
                .filter(|meta| meta.is_dir())
                .map(|meta| inode(&meta))
        })
        .collect()
}

impl Eyes {
    fn open(&mut self, kept: &Kept, watch: &Watch, now: i64) {
        self.opened = now;
        self.held = None;
        self.folders = identities(kept);
        let there: Vec<PathBuf> = kept.folders().into_iter().filter(|f| f.is_dir()).collect();
        let nothing = there.is_empty();
        if !nothing {
            self.held = watch(there);
        }
        kept.watched(nothing || self.held.is_some());
        kept.mark_all();
    }

    fn look(&mut self, kept: &Kept, watch: &Watch, now: i64) {
        let folders = identities(kept);
        let lost = self.held.is_none() && folders.iter().any(Option::is_some);
        let again = lost && passed(self.opened, now, SAFETY_MS);
        if again || folders != self.folders {
            self.open(kept, watch, now);
        }
    }

    fn listen(&mut self, kept: &Kept) {
        let Some((_, batches)) = &self.held else {
            std::thread::park_timeout(TICK);
            return;
        };
        match batches.recv_timeout(TICK) {
            Ok(batch) => {
                kept.mark(&batch);
                while let Ok(more) = batches.try_recv() {
                    kept.mark(&more);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                self.held = None;
                kept.watched(false);
            }
        }
    }
}

fn keep(kept: &Kept, room: &dyn Room, clock: &Clock, watch: &Watch, stop: &AtomicBool) {
    let _let_go = LetGo(kept);
    let mut eyes = Eyes::default();
    let mut looked = clock();
    eyes.open(kept, watch, looked);
    while !stop.load(Ordering::SeqCst) {
        let now = clock();
        if passed(looked, now, CACHE_MS) {
            looked = now;
            eyes.look(kept, watch, now);
        }
        let followed = room.followed(topics::SESSIONS_OTHERS);
        if followed {
            kept.refresh(now, kept.keeper_rule(), None);
        }
        for lists in kept.take_out().into_iter().filter(|_| followed) {
            let accounts = kept.codex_accounts();
            let data = json!({
                "rows": super::as_values(&lists.rows, &lists.elsewhere, kept, &accounts),
                "delegated": super::as_values(&lists.delegated, &lists.elsewhere, kept, &accounts),
            });
            room.publish(topics::SESSIONS_OTHERS, topics::SESSIONS_OTHERS, &data);
        }
        eyes.listen(kept);
    }
}
