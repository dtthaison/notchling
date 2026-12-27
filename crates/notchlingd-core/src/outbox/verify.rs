use crate::outbox_anchor::{anchor_file, count_anchored, count_row, is_clear, message_of};
use crate::outbox_courier::{live_files, real_clock, Clock, JobFiles};
use crate::outbox_postman::{baseline, Baseline, Verifier};
use crate::outbox_running::still_runs;
use notchling_engine::contract::EarlierCopy;
use notchling_engine::outbox::{
    line_within, queued_verdict, typed_command, verdict, Anchor, Listed, QueuedVerdict, Row, State,
    Verdict, Why, GONE_AFTER_MS, QUEUE_LINE_MS, VERIFY_LOOK_MS, VERIFY_WATCH_MS,
};
use notchling_engine::sessions::fresh::{Held, Holder, ProcessId};
use notchling_engine::sessions::{Agent, Roots};
use notchling_engine::transcript::message::Message;
use notchling_engine::transcript::queue_state::{queue_lists, Listing, QueueState};
use notchling_engine::transcript::sent::Seen;
use notchling_platform::watch::{Batch, WatchConfig, Watcher};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

pub const SINCE_BEFORE_MS: i64 = 2_000;
pub const OWN_LINE_MS: i64 = 600_000;
pub const LOOK_GAP_MS: i64 = 10_000;
const SLICE_MS: i64 = 250;
const WATCH: WatchConfig = WatchConfig {
    poll: Duration::from_secs(1),
    debounce: Duration::from_millis(100),
    max_latency: Duration::from_millis(500),
    settle: true,
    shallow: true,
};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct NoVerify;

impl Verifier for NoVerify {
    fn seen(&self, _row: &Row) -> Baseline {
        Baseline::default()
    }

    fn wait(&self, _row: &Row, _before: Seen, _entered_ms: i64) -> Verdict {
        Verdict::Sent
    }

    fn watch(&self, _row: &Row, _before: Seen, _now_ms: i64) -> QueuedVerdict {
        QueuedVerdict::Sent
    }

    fn next_look_ms(&self, _row: &Row) -> Option<i64> {
        None
    }
}

#[derive(Default)]
pub struct SafeModes {
    failed: Mutex<HashSet<String>>,
}

impl SafeModes {
    pub fn is_safe(&self, session: &str, queue: &QueueState) -> bool {
        queue.unknown > 0 || lock(&self.failed).contains(session)
    }

    pub fn note(&self, session: &str, line_within: bool) {
        let mut failed = lock(&self.failed);
        if line_within {
            failed.remove(session);
        } else {
            failed.insert(session.to_string());
        }
    }
}

pub(crate) trait Waits {
    fn next(&mut self, deadline_ms: i64);
}

pub(crate) trait Pause: Send + Sync {
    fn watch(&self, file: &Path, any_jsonl: bool) -> Box<dyn Waits + '_>;
    fn sleep(&self, deadline_ms: i64);
}

struct RealPause {
    clock: Clock,
    closed: Arc<AtomicBool>,
}

struct RealWaits<'a> {
    pause: &'a RealPause,
    file: PathBuf,
    any_jsonl: bool,
    batches: Option<(Watcher, Receiver<Batch>)>,
}

impl RealPause {
    fn left(&self, deadline_ms: i64) -> Option<Duration> {
        let left = deadline_ms - (self.clock)();
        if left <= 0 || self.closed.load(Ordering::SeqCst) {
            return None;
        }
        Some(Duration::from_millis(left.min(SLICE_MS) as u64))
    }
}

impl Waits for RealWaits<'_> {
    fn next(&mut self, deadline_ms: i64) {
        while let Some(slice) = self.pause.left(deadline_ms) {
            let Some((_, batches)) = &self.batches else {
                std::thread::sleep(slice);
                continue;
            };
            match batches.recv_timeout(slice) {
                Ok(batch) if batch.rescan || names(&batch, &self.file, self.any_jsonl) => return,
                Ok(_) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => self.batches = None,
            }
        }
    }
}

fn names(batch: &Batch, file: &Path, any_jsonl: bool) -> bool {
    batch.paths.iter().any(|p| {
        p.file_name() == file.file_name()
            || (any_jsonl && p.extension().is_some_and(|e| e == "jsonl"))
    })
}

impl Pause for RealPause {
    fn watch(&self, file: &Path, any_jsonl: bool) -> Box<dyn Waits + '_> {
        let folder = file.parent().map(Path::to_path_buf);
        let batches = folder.and_then(|f| Watcher::start(vec![f], WATCH).ok());
        Box::new(RealWaits {
            pause: self,
            file: file.to_path_buf(),
            any_jsonl,
            batches,
        })
    }

    fn sleep(&self, deadline_ms: i64) {
        while let Some(slice) = self.left(deadline_ms) {
            std::thread::sleep(slice);
        }
    }
}

type Read = (String, u64, Option<SystemTime>, Option<i64>);

#[derive(Default)]
struct Watch {
    path: Option<String>,
    agent: Option<Agent>,
    message: Option<Message>,
    read: Option<Read>,
    seen: Option<Seen>,
    listing: Listing,
    process: Option<ProcessId>,
    changed: bool,
    looked_ms: Option<i64>,
    missing_since: Option<i64>,
    gone_since: Option<i64>,
}

pub struct TranscriptVerifier {
    files: Arc<dyn JobFiles>,
    clock: Clock,
    pause: Arc<dyn Pause>,
    safe: Arc<SafeModes>,
    closed: Arc<AtomicBool>,
    watches: Mutex<HashMap<String, Watch>>,
}

impl TranscriptVerifier {
    pub fn new(roots: Roots, safe: Arc<SafeModes>) -> TranscriptVerifier {
        let clock = real_clock();
        let closed = Arc::new(AtomicBool::new(false));
        let pause = Arc::new(RealPause {
            clock: clock.clone(),
            closed: closed.clone(),
        });
        let mut verifier = TranscriptVerifier::with_parts(live_files(roots), clock, pause, safe);
        verifier.closed = closed;
        verifier
    }

    pub(crate) fn with_parts(
        files: Arc<dyn JobFiles>,
        clock: Clock,
        pause: Arc<dyn Pause>,
        safe: Arc<SafeModes>,
    ) -> TranscriptVerifier {
        TranscriptVerifier {
            files,
            clock,
            pause,
            safe,
            closed: Arc::new(AtomicBool::new(false)),
            watches: Mutex::new(HashMap::new()),
        }
    }

    fn transcript(&self, row: &Row) -> Option<(Agent, String)> {
        let agent = self.files.row(&row.session)?;
        let path = self.files.transcript(&agent)?;
        Some((agent, path))
    }

    fn put(&self, id: &str, watch: Watch) {
        lock(&self.watches).insert(id.to_string(), watch);
    }

    #[cfg(any(test, feature = "testkit"))]
    pub fn watching(&self) -> usize {
        lock(&self.watches).len()
    }

    fn take(&self, id: &str) -> Option<Watch> {
        lock(&self.watches).remove(id)
    }

    fn refresh(&self, row: &Row, watch: &mut Watch, before: Seen, now_ms: i64) -> Listed {
        let agent = self.files.row(&row.session);
        let state = self.files.state(&row.session);
        if let Some(agent) = &agent {
            if let Some(path) = self.files.transcript(agent) {
                watch.path = Some(path);
            }
            watch.agent = Some(agent.clone());
        }
        let Held { holder, status } = self.files.held(&row.session);
        if let Some(process) = holder.process() {
            let first = *watch.process.get_or_insert(row.held_by.unwrap_or(process));
            watch.changed |= process.is_other(first);
        }
        let its_own = |own: ProcessId| row.held_by.is_some_and(|by| by.is_surely(own));
        let alive = !watch.changed && holder.process().is_some_and(its_own);
        let gone = watch.changed || holder == Holder::Gone;
        let over = gone || state.as_deref() == Some("stopped");
        if let (Some(path), Some(agent)) = (watch.path.clone(), watch.agent.clone()) {
            let size = size_of(&path) + anchor_file(row).map_or(0, size_of);
            let folder = Path::new(&path)
                .parent()
                .and_then(|dir| std::fs::metadata(dir).ok())
                .and_then(|meta| meta.modified().ok());
            let since_ms = holder.queue_since();
            let read = Some((path.clone(), size, folder, since_ms));
            if watch.read != read {
                let message = watch.message.get_or_insert_with(|| message_of(row));
                let pending = is_clear(message) && self.files.successor_pending(&agent, &path);
                let (files, since) = (self.files.as_ref(), (before, None));
                watch.seen = count_anchored(files, &agent, &path, row, message, since);
                watch.listing = listing_of(row, &path, message, since_ms);
                watch.read = read.filter(|_| !pending);
            }
        }
        let Listing { waits, lost, .. } = watch.listing;
        let unseen = alive && watch.seen.is_none();
        let waits = waits || unseen || (alive && lost);
        let at_rest = match status.as_deref() {
            Some("idle") => waits,
            Some("shell") => unseen,
            _ => false,
        };
        let slept = |last: i64| (now_ms - last).abs() > LOOK_GAP_MS;
        if watch.looked_ms.replace(now_ms).is_some_and(slept) {
            (watch.missing_since, watch.gone_since) = (None, None);
        }
        let unread = holder == Holder::Unread || (agent.is_none() && state.is_none());
        watch.missing_since = match (unread || at_rest, watch.missing_since) {
            (false, _) => None,
            (true, since) => Some(since.unwrap_or(now_ms)),
        };
        let vanished_at = watch
            .missing_since
            .map(|since| since + GONE_AFTER_MS)
            .filter(|at| now_ms >= *at);
        let runs = still_runs(row, || status, || watch.listing.left_ms, now_ms);
        let held = waits || runs;
        let still = held && !over && vanished_at.is_none();
        if still {
            watch.gone_since = None;
        } else if watch.gone_since.is_none() {
            let only_vanished = held && !over;
            watch.gone_since = Some(match (only_vanished, vanished_at) {
                (true, Some(at)) => at,
                _ => now_ms,
            });
        }
        match (still, lost && gone) {
            (true, _) => Listed::Waits,
            (false, true) => Listed::Lost,
            (false, false) => Listed::Left,
        }
    }
}

fn size_of(path: &str) -> u64 {
    std::fs::metadata(path).map_or(0, |m| m.len())
}

fn listing_of(row: &Row, path: &str, message: &Message, since_ms: Option<i64>) -> Listing {
    let read = |file: &str| queue_lists(file, message, since_ms).unwrap_or_default();
    let listing = read(path);
    match anchor_file(row).filter(|file| *file != path && !listing.waits) {
        Some(file) => Listing {
            lost: listing.lost || (!listing.again && read(file).lost),
            ..listing
        },
        None => listing,
    }
}

impl Verifier for TranscriptVerifier {
    fn seen(&self, row: &Row) -> Baseline {
        self.take(&row.id);
        let found = self.transcript(row);
        let anchor = Some(Anchor {
            file: found.as_ref().map(|(_, path)| path.clone()),
            slack_ms: SINCE_BEFORE_MS,
        });
        let seen = found
            .and_then(|(agent, path)| {
                let message = message_of(row);
                count_row(
                    self.files.as_ref(),
                    &agent,
                    &path,
                    row,
                    &message,
                    (SINCE_BEFORE_MS, None),
                )
            })
            .unwrap_or_default();
        Baseline { seen, anchor }
    }

    fn wait(&self, row: &Row, before: Seen, entered_ms: i64) -> Verdict {
        let message = message_of(row);
        let any_jsonl = is_clear(&message);
        let mut found = self.transcript(row);
        let mut waits = found
            .as_ref()
            .map(|(_, path)| self.pause.watch(Path::new(path), any_jsonl));
        let mut noted = false;
        loop {
            let now = (self.clock)();
            if let Some(current) = self
                .transcript(row)
                .filter(|(_, path)| found.as_ref().map(|(_, p)| p) != Some(path))
            {
                waits = Some(self.pause.watch(Path::new(&current.1), any_jsonl));
                found = Some(current);
            }
            let (files, since) = (self.files.as_ref(), (before, None));
            let seen = found
                .as_ref()
                .and_then(|(agent, path)| count_anchored(files, agent, path, row, &message, since));
            let within = line_within(seen, before);
            let due = now - entered_ms >= QUEUE_LINE_MS;
            let runs =
                !within && due && still_runs(row, || files.status(&row.session), || None, now);
            if !noted && (within || due) {
                if !runs {
                    self.safe.note(&row.session, within);
                }
                noted = true;
            }
            let judged = match runs {
                true => Verdict::InQueue,
                false => verdict(seen, before, now - entered_ms),
            };
            match judged {
                Verdict::Pending => {}
                Verdict::InQueue => {
                    let watch = Watch {
                        path: found.as_ref().map(|(_, path)| path.clone()),
                        agent: found.as_ref().map(|(agent, _)| agent.clone()),
                        process: self.files.holder(&row.session).process(),
                        ..Watch::default()
                    };
                    self.put(&row.id, watch);
                    return Verdict::InQueue;
                }
                other => return other,
            }
            if self.closed.load(Ordering::SeqCst) {
                return Verdict::Pending;
            }
            let watching = now < entered_ms + VERIFY_WATCH_MS;
            let deadline = match (noted, watching) {
                (false, _) => entered_ms + QUEUE_LINE_MS,
                (true, true) => entered_ms + VERIFY_WATCH_MS,
                (true, false) => entered_ms + VERIFY_LOOK_MS,
            };
            match (&mut waits, watching) {
                (Some(waits), true) => waits.next(deadline),
                _ => {
                    waits = None;
                    self.pause.sleep(deadline);
                }
            }
        }
    }

    fn watch(&self, row: &Row, before: Seen, now_ms: i64) -> QueuedVerdict {
        let mut watch = self.take(&row.id).unwrap_or_default();
        let listed = self.refresh(row, &mut watch, before, now_ms);
        let judged = queued_verdict(watch.seen, before, listed, watch.gone_since, now_ms);
        if judged == QueuedVerdict::Stay {
            self.put(&row.id, watch);
        }
        judged
    }

    fn next_look_ms(&self, row: &Row) -> Option<i64> {
        lock(&self.watches)
            .get(&row.id)
            .and_then(|w| w.gone_since)
            .map(|since| since + VERIFY_LOOK_MS)
    }

    fn looks_again(&self) -> bool {
        true
    }

    fn found_late(&self, row: &Row, before: Seen) -> bool {
        let Some((agent, path)) = self.transcript(row) else {
            return false;
        };
        let (files, message) = (self.files.as_ref(), message_of(row));
        let seen = |until| count_anchored(files, &agent, &path, row, &message, (before, until));
        if verdict(seen(None), before, 0) != Verdict::Sent {
            return false;
        }
        let asked_again = row.state != State::Unsure && !typed_command(row.tool, &row.text);
        let soon = row.attempt_ms.map(|typed| typed + OWN_LINE_MS);
        !asked_again || line_within(seen(soon), before)
    }

    fn unsure_why(&self, row: &Row) -> Why {
        match typed_command(row.tool, &row.text) {
            true => Why::NotFound,
            false => Why::Dropped,
        }
    }

    fn earlier_is_gone(&self, row: &Row) -> bool {
        let traced = row.tool.earlier_copy() == EarlierCopy::Traced;
        let Some(earlier) = row.earlier.as_ref().filter(|_| traced) else {
            return false;
        };
        let tried = Row {
            attempt_ms: earlier.attempt_ms,
            seen_before: earlier.seen_before,
            queued_before: earlier.queued_before,
            anchor: earlier.anchor.clone(),
            held_by: earlier.held_by,
            ..row.clone()
        };
        let ended = self.files.held(&row.session).holder == Holder::Gone;
        let (mut watch, before) = (Watch::default(), baseline(&tried));
        let listed = self.refresh(&tried, &mut watch, before, (self.clock)());
        let Some(seen) = watch.seen.filter(|seen| seen.taken <= before.taken) else {
            return false;
        };
        let gone = ended || watch.changed;
        let no_trace = seen.enqueued <= before.enqueued && !typed_command(row.tool, &row.text);
        listed == Listed::Lost || (gone && no_trace)
    }

    fn held_by(&self, row: &Row) -> Option<ProcessId> {
        let watches = lock(&self.watches);
        watches.get(&row.id).and_then(|watch| watch.process)
    }

    fn forget(&self, id: &str) {
        self.take(id);
    }

    fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }
}

#[cfg(test)]
#[path = "verify_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "earlier_tests.rs"]
mod earlier_tests;

#[cfg(test)]
#[path = "dead_queue_tests.rs"]
mod dead_queue_tests;

#[cfg(test)]
#[path = "late_tests.rs"]
mod late_tests;

#[cfg(test)]
#[path = "invisible_tests.rs"]
mod invisible_tests;

#[cfg(test)]
#[path = "kept_path_tests.rs"]
mod kept_path_tests;
