use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use notchling_local_api::{Client, ClientError};

use super::connect::{list, Rows};
use super::others::FirstList;
use super::{catalog_due, changed_tool, read_catalog, read_tool_catalog, Backoff, Link, Shared};

const EVENT_WAIT: Duration = Duration::from_millis(250);

struct Again {
    backoff: Backoff,
    tries: u32,
    at: Instant,
}

impl Again {
    fn new(backoff: Backoff) -> Again {
        Again {
            backoff,
            tries: 0,
            at: Instant::now() + backoff.delay(0),
        }
    }

    fn left(&self) -> Duration {
        self.at.saturating_duration_since(Instant::now())
    }

    fn list(&mut self, client: &mut Client) -> Result<Option<Rows>, ClientError> {
        if !self.left().is_zero() {
            return Ok(None);
        }
        let rows = list(client)?;
        self.tries = self.tries.saturating_add(1);
        self.at = Instant::now() + self.backoff.delay(self.tries);
        Ok(rows)
    }
}

pub(super) fn follow(
    mut client: Client,
    first_others: Option<FirstList>,
    listed: bool,
    backoff: Backoff,
    shared: &Shared,
) {
    let mut last_read = Instant::now();
    let mut again = (!listed).then(|| Again::new(backoff));
    if read_catalog(&mut client, shared).is_err() {
        return;
    }
    while !shared.stopped() {
        if let Some(list) = first_others.as_ref().and_then(FirstList::late) {
            shared.first_others(list);
        }
        if let Some(asking) = &mut again {
            match asking.list(&mut client) {
                Ok(Some(rows)) => {
                    shared.set_rows(rows);
                    again = None;
                }
                Ok(None) => {}
                Err(_) => return,
            }
        }
        let wait = again.as_ref().map_or(EVENT_WAIT, Again::left);
        match client.next_event(wait.min(EVENT_WAIT)) {
            Ok(Some(event)) => {
                let changed = changed_tool(&event.event, &event.data);
                shared.apply(event);
                if let Some(tool) = changed {
                    if read_tool_catalog(&mut client, shared, tool).is_err() {
                        return;
                    }
                }
            }
            Ok(None) => {}
            Err(_) => return,
        }
        let asked = shared.catalog_ask.swap(false, Ordering::SeqCst);
        if catalog_due(last_read, Instant::now(), asked) {
            last_read = Instant::now();
            if read_catalog(&mut client, shared).is_err() {
                return;
            }
        }
    }
}

impl Shared {
    pub(super) fn set_rows(&self, rows: Rows) {
        self.set_shells(rows.shells);
        self.set_remote_codex(rows.remote_codex);
        self.set_job_marks(rows.job_marks);
        self.set(Link::Daemon, rows.agents);
    }
}
