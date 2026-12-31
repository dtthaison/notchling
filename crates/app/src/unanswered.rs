use crate::acting::{is_busy, is_closed, is_refused};
use notchling_local_api::ClientError;
use std::time::{Duration, Instant};

const SLOW_IN_A_ROW: u32 = 3;
const AGAIN_WITHIN: Duration = Duration::from_secs(10);
const LASTS: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, Default)]
pub struct Unanswered {
    closed_at: Option<Instant>,
    broke_at: Option<Instant>,
    slow: u32,
}

fn within(at: Option<Instant>, now: Instant, wait: Duration) -> bool {
    at.is_some_and(|at| now.saturating_duration_since(at) < wait)
}

impl Unanswered {
    pub fn note<T>(&mut self, result: &Result<T, ClientError>, now: Instant) {
        match result {
            Ok(_) | Err(ClientError::Api(_)) => *self = Unanswered::default(),
            Err(e) if is_closed(e) || is_refused(e) => self.closed(now),
            Err(ClientError::NotRunning(_)) if self.closed_lately(now) => self.closed(now),
            Err(e) if is_busy(e) => self.slow = self.slow.saturating_add(1),
            Err(_) => {}
        }
    }

    fn closed(&mut self, now: Instant) {
        if self.broke_at.is_none() && self.closed_lately(now) {
            self.broke_at = self.closed_at;
        }
        self.closed_at = Some(now);
    }

    fn closed_lately(&self, now: Instant) -> bool {
        within(self.closed_at, now, AGAIN_WITHIN)
    }

    pub fn broke(&self) -> bool {
        self.broke_at.is_some()
    }

    pub fn restarting(&self, now: Instant) -> bool {
        within(self.broke_at, now, LASTS)
    }

    pub fn slow(&self) -> bool {
        !self.broke() && self.slow >= SLOW_IN_A_ROW
    }

    pub fn asks_again(&self, now: Instant) -> bool {
        self.restarting(now) || self.slow() || (!self.broke() && self.closed_lately(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notchling_local_api::ApiError;
    use std::io;

    fn failed(error: ClientError) -> Result<(), ClientError> {
        Err(error)
    }

    fn closed() -> Result<(), ClientError> {
        failed(ClientError::Closed)
    }

    fn not_running(kind: io::ErrorKind) -> Result<(), ClientError> {
        failed(ClientError::NotRunning(kind.into()))
    }

    #[test]
    fn one_closed_call_says_nothing_until_a_second_one_within_ten_seconds() {
        let start = Instant::now();
        let at = |secs| start + Duration::from_secs(secs);
        let mut calls = Unanswered::default();
        assert!(!calls.asks_again(start));
        calls.note(&closed(), start);
        assert!(!calls.restarting(start) && !calls.broke() && !calls.slow());
        assert!(calls.asks_again(start), "looks again sooner than usual");
        assert!(!calls.asks_again(at(10)));
        calls.note(&closed(), at(10));
        assert!(!calls.restarting(at(10)), "too long after the first");
        calls.note(&closed(), at(19));
        assert!(calls.restarting(at(19)) && calls.broke());
        calls.note(&Ok(()), at(20));
        assert!(!calls.restarting(at(20)) && !calls.broke());
        calls.note(&closed(), at(21));
        assert!(!calls.restarting(at(21)), "an answer starts the count anew");
    }

    #[test]
    fn a_restart_that_takes_over_a_minute_is_no_longer_promised() {
        let start = Instant::now();
        let mut calls = Unanswered::default();
        calls.note(&closed(), start);
        for secs in [1, 10, 59] {
            let now = start + Duration::from_secs(secs);
            calls.note(&closed(), now);
            assert!(calls.restarting(now), "{secs}");
        }
        assert!(!calls.restarting(start + LASTS));
        calls.note(&closed(), start + LASTS);
        assert!(!calls.restarting(start + LASTS), "the same break goes on");
        assert!(calls.broke());
        calls.note(&Ok(()), start + LASTS);
        calls.note(&closed(), start + LASTS);
        calls.note(&closed(), start + LASTS);
        assert!(calls.restarting(start + LASTS), "a new one");
    }

    #[test]
    fn slow_answers_never_read_as_a_restart_and_a_closed_call_never_as_slow() {
        let now = Instant::now();
        let slow = || failed(ClientError::Timeout);
        let mut calls = Unanswered::default();
        for _ in 0..2 {
            calls.note(&slow(), now);
            assert!(!calls.slow());
        }
        for _ in 0..20 {
            calls.note(&slow(), now);
            assert!(calls.slow() && calls.asks_again(now));
            assert!(!calls.restarting(now) && !calls.broke());
        }
        calls.note(&closed(), now);
        assert!(calls.slow(), "one closed call changes nothing");
        calls.note(&closed(), now);
        assert!(calls.restarting(now) && !calls.slow());
    }

    #[test]
    fn a_refused_call_counts_and_a_missing_daemon_only_right_after_a_closed_one() {
        let now = Instant::now();
        let mut calls = Unanswered::default();
        for _ in 0..3 {
            calls.note(&not_running(io::ErrorKind::NotFound), now);
            assert!(!calls.restarting(now) && !calls.broke());
        }
        calls.note(&closed(), now);
        calls.note(&not_running(io::ErrorKind::NotFound), now);
        assert!(calls.restarting(now), "it ended and the next one starts");
        let refusal = ClientError::Api(ApiError::bad_request("no such session"));
        calls.note(&failed(refusal), now);
        assert!(!calls.restarting(now), "a refusal is an answer");
        for _ in 0..2 {
            calls.note(&not_running(io::ErrorKind::ConnectionRefused), now);
        }
        assert!(calls.restarting(now));
    }
}
