use crate::acting::is_busy;
use notchling_local_api::ClientError;
use std::time::{Duration, Instant};

const SLOW_IN_A_ROW: u32 = 3;
const LASTS: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, Default)]
pub struct Unanswered {
    since: Option<Instant>,
    closed: bool,
    slow: u32,
}

impl Unanswered {
    pub fn note<T>(&mut self, result: &Result<T, ClientError>, now: Instant) {
        match result {
            Err(ClientError::Closed) => self.closed = true,
            Err(e) if is_busy(e) => self.slow = self.slow.saturating_add(1),
            Ok(_) | Err(ClientError::Api(_)) => {
                *self = Unanswered::default();
                return;
            }
            Err(_) => return,
        }
        self.since.get_or_insert(now);
    }

    pub fn restarting(&self, now: Instant) -> bool {
        (self.closed || self.slow >= SLOW_IN_A_ROW)
            && self
                .since
                .is_some_and(|at| now.saturating_duration_since(at) < LASTS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notchling_local_api::ApiError;

    fn failed(error: ClientError) -> Result<(), ClientError> {
        Err(error)
    }

    #[test]
    fn a_restart_that_takes_over_a_minute_is_no_longer_promised() {
        let start = Instant::now();
        let mut calls = Unanswered::default();
        assert!(!calls.restarting(start));
        for secs in [0, 10, 59] {
            let now = start + Duration::from_secs(secs);
            calls.note(&failed(ClientError::Closed), now);
            assert!(calls.restarting(now), "{secs}");
        }
        assert!(!calls.restarting(start + LASTS));
        calls.note(&failed(ClientError::Closed), start + LASTS);
        assert!(!calls.restarting(start + LASTS), "the same break goes on");
        calls.note(&Ok(()), start + LASTS);
        calls.note(&failed(ClientError::Closed), start + LASTS);
        assert!(calls.restarting(start + LASTS), "a new one");
    }

    #[test]
    fn a_refusal_is_an_answer_and_a_missing_daemon_is_not_a_break() {
        let now = Instant::now();
        let mut calls = Unanswered::default();
        calls.note(
            &failed(ClientError::NotRunning(std::io::ErrorKind::NotFound.into())),
            now,
        );
        assert!(!calls.restarting(now));
        calls.note(&failed(ClientError::Closed), now);
        calls.note(
            &failed(ClientError::NotRunning(std::io::ErrorKind::NotFound.into())),
            now,
        );
        assert!(calls.restarting(now), "it ended and the next one starts");
        let refusal = ClientError::Api(ApiError::bad_request("no such session"));
        calls.note(&failed(refusal), now);
        assert!(!calls.restarting(now));
    }
}
