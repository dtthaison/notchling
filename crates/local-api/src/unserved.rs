use notchling_events::kinds::security::UnservedWhy;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub(crate) const TELL_EVERY: Duration = Duration::from_secs(60);
pub(crate) const SERVES_NOBODY_AFTER: Duration = Duration::from_secs(30);
const SERVES_NOBODY_CLOSED: u32 = 5;
const LONGEST_GAP: Duration = Duration::from_secs(30);
pub(crate) const LOST_TWICE_WITHIN: Duration = Duration::from_secs(10);
const DAMAGED_FOR: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Tell {
    pub why: UnservedWhy,
    pub closed: u64,
    pub os_error: Option<i32>,
}

struct Reason {
    why: UnservedWhy,
    untold: u64,
    told_at: Option<Instant>,
    os_error: Option<i32>,
}

impl Reason {
    fn tell(&mut self, now: Instant) -> Option<Tell> {
        let waits = self
            .told_at
            .is_some_and(|at| now.saturating_duration_since(at) < TELL_EVERY);
        if self.untold == 0 || waits {
            return None;
        }
        self.told_at = Some(now);
        Some(Tell {
            why: self.why,
            closed: std::mem::take(&mut self.untold),
            os_error: self.os_error.take(),
        })
    }
}

fn filled_by_others(os_error: Option<i32>) -> bool {
    #[cfg(unix)]
    if os_error == Some(libc::ENFILE) {
        return true;
    }
    let _ = os_error;
    false
}

#[derive(Clone, Copy)]
struct Streak {
    since: Instant,
    last: Instant,
    closed: u32,
}

#[derive(Default)]
struct State {
    total: u64,
    reasons: Vec<Reason>,
    streak: Option<Streak>,
    lost_at: Option<Instant>,
    traced_at: Option<Instant>,
    lost_twice: bool,
    deaf: bool,
}

impl State {
    fn damaged(&self, now: Instant) -> bool {
        self.lost_twice
            && self
                .lost_at
                .is_some_and(|at| now.saturating_duration_since(at) < DAMAGED_FOR)
    }
}

#[derive(Default)]
pub(crate) struct Unserved(Mutex<State>);

impl Unserved {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn closed(
        &self,
        why: UnservedWhy,
        os_error: Option<i32>,
        crowded: bool,
        now: Instant,
    ) -> Option<Tell> {
        let mut state = self.state();
        state.total += 1;
        if !filled_by_others(os_error) {
            state.streak = (!crowded).then(|| match state.streak {
                Some(streak) if now.saturating_duration_since(streak.last) <= LONGEST_GAP => {
                    Streak {
                        last: now,
                        closed: streak.closed.saturating_add(1),
                        ..streak
                    }
                }
                _ => Streak {
                    since: now,
                    last: now,
                    closed: 1,
                },
            });
        }
        let at = match state.reasons.iter().position(|r| r.why == why) {
            Some(at) => at,
            None => {
                state.reasons.push(Reason {
                    why,
                    untold: 0,
                    told_at: None,
                    os_error: None,
                });
                state.reasons.len() - 1
            }
        };
        let reason = state.reasons.get_mut(at)?;
        reason.untold += 1;
        reason.os_error = os_error.or(reason.os_error);
        reason.tell(now)
    }

    pub(crate) fn served(&self) {
        self.state().streak = None;
    }

    pub(crate) fn lost(&self, now: Instant) -> bool {
        let mut state = self.state();
        let again = state
            .lost_at
            .is_some_and(|at| now.saturating_duration_since(at) <= LOST_TWICE_WITHIN);
        state.lost_twice = again || state.damaged(now);
        state.lost_at = Some(now);
        let waits = state
            .traced_at
            .is_some_and(|at| now.saturating_duration_since(at) < TELL_EVERY);
        if !waits {
            state.traced_at = Some(now);
        }
        !waits
    }

    pub(crate) fn hears_nobody(&self) {
        self.state().deaf = true;
    }

    pub(crate) fn due(&self, now: Instant) -> Vec<Tell> {
        self.state()
            .reasons
            .iter_mut()
            .filter_map(|reason| reason.tell(now))
            .collect()
    }

    pub(crate) fn untold(&self, now: Instant) -> Vec<Tell> {
        let mut state = self.state();
        for reason in &mut state.reasons {
            reason.told_at = None;
        }
        drop(state);
        self.due(now)
    }

    pub(crate) fn total(&self) -> u64 {
        self.state().total
    }

    pub(crate) fn serves_nobody(&self, after: Duration, now: Instant) -> bool {
        let state = self.state();
        state.deaf
            || state.damaged(now)
            || state.streak.is_some_and(|streak| {
                streak.closed >= SERVES_NOBODY_CLOSED
                    && streak.last.saturating_duration_since(streak.since) >= after
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, secs: u64) -> Instant {
        start + Duration::from_secs(secs)
    }

    #[test]
    fn a_reason_is_told_at_once_and_then_once_a_minute_with_its_count() {
        let start = Instant::now();
        let unserved = Unserved::default();
        let why = UnservedWhy::NoThread;
        let first = unserved.closed(why, Some(35), false, start).unwrap();
        assert_eq!((first.closed, first.os_error), (1, Some(35)));
        for n in 1..40 {
            assert_eq!(unserved.closed(why, None, false, at(start, n)), None);
        }
        let other = unserved.closed(UnservedWhy::SlotsFull, None, false, at(start, 41));
        assert_eq!(other.map(|t| t.closed), Some(1), "each reason has its own");
        assert!(unserved.due(at(start, 59)).is_empty());
        let late = unserved.due(at(start, 60));
        assert_eq!(late.len(), 1);
        assert_eq!((late[0].why, late[0].closed), (why, 39));
        assert!(unserved.due(at(start, 200)).is_empty(), "nothing left");
        assert_eq!(unserved.total(), 41);
    }

    #[test]
    fn closing_every_connection_for_half_a_minute_is_serving_nobody() {
        let start = Instant::now();
        let unserved = Unserved::default();
        for n in 0..30 {
            unserved.closed(UnservedWhy::NoThread, None, false, at(start, n));
            assert!(
                !unserved.serves_nobody(SERVES_NOBODY_AFTER, at(start, n)),
                "after {n} s"
            );
        }
        unserved.closed(UnservedWhy::NoThread, None, false, at(start, 30));
        assert!(unserved.serves_nobody(SERVES_NOBODY_AFTER, at(start, 30)));
        unserved.served();
        assert!(
            !unserved.serves_nobody(SERVES_NOBODY_AFTER, at(start, 30)),
            "one served client ends it"
        );
    }

    #[test]
    fn one_served_client_in_between_starts_the_half_minute_again() {
        let start = Instant::now();
        let unserved = Unserved::default();
        for n in 0..50 {
            unserved.closed(UnservedWhy::SocketError, None, false, at(start, n));
            if n == 25 {
                unserved.served();
            }
        }
        assert!(!unserved.serves_nobody(SERVES_NOBODY_AFTER, Instant::now()));
    }

    #[test]
    fn a_few_closed_far_apart_are_not_serving_nobody() {
        let start = Instant::now();
        let unserved = Unserved::default();
        for n in 0..20 {
            unserved.closed(UnservedWhy::NoThread, None, false, at(start, n * 31));
        }
        assert!(!unserved.serves_nobody(SERVES_NOBODY_AFTER, Instant::now()));
        let few = Unserved::default();
        for n in [0, 15, 30, 45] {
            few.closed(UnservedWhy::NoThread, None, false, at(start, n));
        }
        assert!(
            !few.serves_nobody(SERVES_NOBODY_AFTER, Instant::now()),
            "four tries prove nothing"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_file_table_filled_by_others_is_counted_but_never_serving_nobody() {
        let start = Instant::now();
        let why = UnservedWhy::NoDescriptor;
        let ends = |code: i32| {
            let unserved = Unserved::default();
            let first = unserved.closed(why, Some(code), false, start);
            assert_eq!(first.and_then(|t| t.os_error), Some(code));
            for n in 1..120 {
                unserved.closed(why, Some(code), false, at(start, n));
            }
            assert_eq!(unserved.total(), 120);
            unserved.serves_nobody(SERVES_NOBODY_AFTER, at(start, 119))
        };
        assert!(!ends(libc::ENFILE));
        assert!(ends(libc::EMFILE), "its own descriptors are its own doing");
    }

    #[test]
    fn a_second_lost_descriptor_within_ten_seconds_is_serving_nobody() {
        let start = Instant::now();
        let unserved = Unserved::default();
        assert!(unserved.lost(start), "the first is traced");
        assert!(!unserved.serves_nobody(SERVES_NOBODY_AFTER, start));
        assert!(!unserved.lost(at(start, 11)), "one trace a minute");
        assert!(
            !unserved.serves_nobody(SERVES_NOBODY_AFTER, at(start, 11)),
            "too far apart"
        );
        assert!(!unserved.lost(at(start, 21)));
        assert!(unserved.serves_nobody(SERVES_NOBODY_AFTER, at(start, 21)));
        unserved.served();
        assert!(
            unserved.serves_nobody(SERVES_NOBODY_AFTER, at(start, 21)),
            "a client served on an older connection heals nothing"
        );
        assert!(unserved.lost(at(start, 60)), "traced again after a minute");
    }

    #[test]
    fn lost_descriptors_are_forgotten_a_minute_after_the_last_one() {
        let start = Instant::now();
        let unserved = Unserved::default();
        unserved.lost(start);
        unserved.lost(at(start, 5));
        let ends = |secs| unserved.serves_nobody(SERVES_NOBODY_AFTER, at(start, secs));
        assert!(ends(5) && ends(64));
        assert!(!ends(65), "it served well since");
        unserved.lost(at(start, 60));
        assert!(ends(119), "one more within the minute goes on");
        assert!(!ends(120));
        unserved.lost(at(start, 130));
        assert!(!ends(130), "and then it takes two again");
        unserved.lost(at(start, 140));
        assert!(ends(140));
    }

    #[test]
    fn a_server_that_stopped_listening_serves_nobody() {
        let unserved = Unserved::default();
        unserved.hears_nobody();
        assert!(unserved.serves_nobody(SERVES_NOBODY_AFTER, Instant::now()));
    }

    #[test]
    fn a_daemon_full_of_live_clients_never_counts_as_serving_nobody() {
        let start = Instant::now();
        let unserved = Unserved::default();
        for n in 0..120 {
            unserved.closed(UnservedWhy::SlotsFull, None, true, at(start, n));
        }
        assert!(!unserved.serves_nobody(SERVES_NOBODY_AFTER, Instant::now()));
        assert_eq!(unserved.total(), 120);
    }
}
