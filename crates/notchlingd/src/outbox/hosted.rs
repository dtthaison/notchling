use crate::outbox_courier::{real_clock, Clock};
use crate::outbox_postman::{Baseline, Verifier};
use crate::outbox_runners::Hosted;
use crate::outbox_verify::LOOK_GAP_MS;
use notchling_engine::outbox::{QueuedVerdict, Row, Verdict, Why, VERIFY_LOOK_MS};
use notchling_engine::sessions::fresh::ProcessId;
use notchling_engine::transcript::agent::landed::Landed;
use notchling_engine::transcript::sent::Seen;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const POLL_MS: i64 = 50;

pub(crate) type Nap = Arc<dyn Fn(i64) + Send + Sync>;

struct Absent {
    since: i64,
    looked: i64,
}

pub struct HostedVerifier {
    host: Arc<dyn Hosted>,
    clock: Clock,
    nap: Nap,
    closed: AtomicBool,
    absent: Mutex<HashMap<String, Absent>>,
}

impl HostedVerifier {
    pub fn new(host: Arc<dyn Hosted>) -> HostedVerifier {
        let nap: Nap = Arc::new(|ms| std::thread::sleep(Duration::from_millis(ms as u64)));
        HostedVerifier::with_parts(host, real_clock(), nap)
    }

    pub(crate) fn with_parts(host: Arc<dyn Hosted>, clock: Clock, nap: Nap) -> HostedVerifier {
        HostedVerifier {
            host,
            clock,
            nap,
            closed: AtomicBool::new(false),
            absent: Mutex::new(HashMap::new()),
        }
    }

    fn landed(&self, row: &Row) -> Landed {
        self.host.landed(id_of(row), &row.id)
    }

    fn holds(&self, row: &Row) -> bool {
        self.host.open(id_of(row)) || self.host.answers(id_of(row))
    }
}

fn id_of(row: &Row) -> &str {
    let bare = row.session.strip_prefix("notchling:");
    bare.unwrap_or(&row.session)
}

impl Verifier for HostedVerifier {
    fn seen(&self, _row: &Row) -> Baseline {
        Baseline::default()
    }

    fn wait(&self, row: &Row, _before: Seen, entered_ms: i64) -> Verdict {
        loop {
            match self.landed(row) {
                Landed::Taken => return Verdict::Sent,
                Landed::Queued => return Verdict::InQueue,
                Landed::Dropped | Landed::Lost => return Verdict::Unsure,
                Landed::No => {}
            }
            if self.closed.load(Ordering::SeqCst) {
                return Verdict::Pending;
            }
            if (self.clock)() - entered_ms >= VERIFY_LOOK_MS {
                return Verdict::Unsure;
            }
            (self.nap)(POLL_MS);
        }
    }

    fn watch(&self, row: &Row, _before: Seen, now_ms: i64) -> QueuedVerdict {
        let line = self.landed(row);
        let mut absent = self.absent.lock().unwrap_or_else(|e| e.into_inner());
        let judged = match line {
            Landed::Taken => QueuedVerdict::Sent,
            Landed::Dropped => QueuedVerdict::Unsure,
            Landed::Lost => QueuedVerdict::Lost,
            Landed::Queued if self.host.open(id_of(row)) => QueuedVerdict::Stay,
            Landed::Queued | Landed::No => {
                let first = Absent {
                    since: now_ms,
                    looked: now_ms,
                };
                let seen = absent.entry(row.id.clone()).or_insert(first);
                if (now_ms - seen.looked).abs() > LOOK_GAP_MS {
                    seen.since = now_ms;
                }
                seen.looked = now_ms;
                if now_ms - seen.since < VERIFY_LOOK_MS {
                    return QueuedVerdict::Stay;
                }
                match line {
                    Landed::Queued if self.host.answers(id_of(row)) => QueuedVerdict::Stay,
                    Landed::Queued => QueuedVerdict::Lost,
                    _ => QueuedVerdict::Unsure,
                }
            }
        };
        absent.remove(&row.id);
        judged
    }

    fn next_look_ms(&self, row: &Row) -> Option<i64> {
        let absent = self.absent.lock().unwrap_or_else(|e| e.into_inner());
        absent.get(&row.id).map(|seen| seen.since + VERIFY_LOOK_MS)
    }

    fn forget(&self, id: &str) {
        let mut absent = self.absent.lock().unwrap_or_else(|e| e.into_inner());
        absent.remove(id);
    }

    fn looks_again(&self) -> bool {
        true
    }

    fn found_late(&self, row: &Row, _before: Seen) -> bool {
        self.landed(row) == Landed::Taken
    }

    fn queued_late(&self, row: &Row) -> bool {
        self.landed(row) == Landed::Queued && self.holds(row)
    }

    fn unsure_why(&self, row: &Row) -> Why {
        match self.landed(row) {
            Landed::Dropped => Why::Dropped,
            _ => Why::NotFound,
        }
    }

    fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }
}

pub struct Routed {
    pub claude: Arc<dyn Verifier>,
    pub notchling: Arc<dyn Verifier>,
}

impl Routed {
    fn of(&self, row: &Row) -> &Arc<dyn Verifier> {
        match row.tool {
            notchling_engine::outbox::Tool::Notchling => &self.notchling,
            _ => &self.claude,
        }
    }
}

impl Verifier for Routed {
    fn seen(&self, row: &Row) -> Baseline {
        self.of(row).seen(row)
    }

    fn wait(&self, row: &Row, before: Seen, entered_ms: i64) -> Verdict {
        self.of(row).wait(row, before, entered_ms)
    }

    fn watch(&self, row: &Row, before: Seen, now_ms: i64) -> QueuedVerdict {
        self.of(row).watch(row, before, now_ms)
    }

    fn next_look_ms(&self, row: &Row) -> Option<i64> {
        self.of(row).next_look_ms(row)
    }

    fn looks_again(&self) -> bool {
        self.claude.looks_again() || self.notchling.looks_again()
    }

    fn found_late(&self, row: &Row, before: Seen) -> bool {
        self.of(row).found_late(row, before)
    }

    fn queued_late(&self, row: &Row) -> bool {
        self.of(row).queued_late(row)
    }

    fn unsure_why(&self, row: &Row) -> Why {
        self.of(row).unsure_why(row)
    }

    fn held_by(&self, row: &Row) -> Option<ProcessId> {
        self.of(row).held_by(row)
    }

    fn earlier_is_gone(&self, row: &Row) -> bool {
        self.of(row).earlier_is_gone(row)
    }

    fn forget(&self, id: &str) {
        self.claude.forget(id);
        self.notchling.forget(id);
    }

    fn close(&self) {
        self.claude.close();
        self.notchling.close();
    }
}

#[cfg(test)]
#[path = "hosted_tests.rs"]
mod tests;
