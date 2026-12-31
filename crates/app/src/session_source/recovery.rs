use std::path::Path;
use std::time::{Duration, Instant};

use notchling_local_api::restarts::last_end;
use notchling_local_api::{ClientError, Started};

use super::{now_ms, Backoff, Link, Shared, SourceConfig};

const JUST_ENDED_MS: i64 = 60_000;

#[derive(Default)]
pub(super) struct Recovery {
    last_start: Option<Instant>,
    closed_since: Option<Instant>,
    closed: u32,
    answered_end: Option<i64>,
    starting_after: Option<i64>,
}

impl Recovery {
    pub(super) fn served(&mut self) {
        self.closed_since = None;
        self.closed = 0;
    }

    pub(super) fn unserved(&mut self, backoff: &Backoff) -> Link {
        let since = *self.closed_since.get_or_insert_with(Instant::now);
        self.closed = self.closed.saturating_add(1);
        if backoff.closed_long(since) {
            Link::Reconnecting
        } else if self.closed > 1 {
            Link::Restarting
        } else {
            Link::Down
        }
    }

    pub(super) fn lost(&self, config: &SourceConfig) -> Link {
        let ended_itself = self.ended_itself(&config.socket).is_some();
        match config.start.is_some() && ended_itself {
            true => Link::Restarting,
            false => Link::Down,
        }
    }

    pub(super) fn may_start(&mut self, config: &SourceConfig) -> bool {
        if config.start.is_none() {
            return false;
        }
        let ended = self.ended_itself(&config.socket);
        if ended.is_none() && !config.backoff.may_start(self.last_start) {
            return false;
        }
        self.starting_after = ended;
        self.last_start = Some(Instant::now());
        true
    }

    pub(super) fn started(&mut self, made: &Result<Started, ClientError>) {
        let ended_at_once = matches!(made, Err(ClientError::Io(_)));
        if let (false, Some(end)) = (ended_at_once, self.starting_after.take()) {
            self.answered_end = Some(end);
        }
    }

    fn ended_itself(&self, socket: &Path) -> Option<i64> {
        last_end(socket).filter(|at| {
            let ago = now_ms().saturating_sub(*at);
            (0..JUST_ENDED_MS).contains(&ago) && self.answered_end != Some(*at)
        })
    }

    pub(super) fn rest(&self, total: Duration, socket: &Path, shared: &Shared) {
        let end = Instant::now() + total;
        while !shared.stopped() {
            let left = end.saturating_duration_since(Instant::now());
            let gone = self.closed > 0 && !socket.exists();
            if left.is_zero() || gone {
                return;
            }
            std::thread::sleep(left.min(Duration::from_millis(50)));
        }
    }
}
