use std::path::Path;
use std::time::{Duration, Instant};

use notchling_local_api::restarts::last_end;
use notchling_local_api::{ClientError, Started};

use super::{now_ms, Backoff, Link, Shared, SourceConfig};
use crate::acting::{is_busy, is_closed};

const JUST_ENDED_MS: i64 = 60_000;

#[derive(Default)]
pub(super) struct Recovery {
    last_start: Option<Instant>,
    closed_at: Option<Instant>,
    closed_since: Option<Instant>,
    closing: bool,
    answered_end: Option<i64>,
    starting_after: Option<i64>,
}

impl Recovery {
    pub(super) fn reached(&mut self) {
        self.closed_since = None;
        self.closing = false;
    }

    pub(super) fn failed(&mut self, error: &ClientError, config: &SourceConfig) -> Option<Link> {
        if is_busy(error) {
            return Some(Link::Slow);
        }
        if is_closed(error) {
            return self.closed(&config.backoff);
        }
        self.reached();
        Some(match error {
            ClientError::UntrustedServer(_) => Link::Untrusted,
            _ => self.lost(config),
        })
    }

    pub(super) fn left(&mut self, error: &ClientError, config: &SourceConfig) -> Option<Link> {
        if is_busy(error) {
            return Some(Link::Slow);
        }
        let lost = self.lost(config);
        if lost == Link::Restarting || !config.socket.exists() {
            return Some(lost);
        }
        self.closed(&config.backoff)
    }

    fn closed(&mut self, backoff: &Backoff) -> Option<Link> {
        let before = self.closed_at.replace(Instant::now());
        self.closing = true;
        if self.closed_since.is_none() {
            self.closed_since = before.filter(|at| backoff.closed_again(*at));
        }
        let since = self.closed_since?;
        Some(match backoff.closed_long(since) {
            true => Link::Reconnecting,
            false => Link::Restarting,
        })
    }

    fn lost(&self, config: &SourceConfig) -> Link {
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
        let ended = self.starting_after.take();
        if made.is_ok() {
            self.answered_end = ended.or(self.answered_end);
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
            let gone = self.closing && !socket.exists();
            if left.is_zero() || gone {
                return;
            }
            std::thread::sleep(left.min(Duration::from_millis(50)));
        }
    }
}
