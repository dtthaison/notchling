use super::model::Issue;
use super::types::{Error, Etag};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const EVERY_MINUTES: i64 = 5;
pub const MIN_MINUTES: i64 = 2;
pub const MAX_MINUTES: i64 = 60;
pub const MINUTE_MS: i64 = 60_000;
pub const DAY_MS: i64 = 86_400_000;
pub const KNOWN_MAX: usize = 2_000;
pub const RECHECK_GAP_MS: i64 = 30 * MINUTE_MS;
pub const PAGE: usize = 100;
pub const SIGNED_OUT_RETRY_MS: i64 = 60 * MINUTE_MS;
pub const POLL_NOW_GAP_MS: i64 = MINUTE_MS;

pub fn every_ms(minutes: Option<i64>) -> i64 {
    minutes
        .unwrap_or(EVERY_MINUTES)
        .clamp(MIN_MINUTES, MAX_MINUTES)
        * MINUTE_MS
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum EventKind {
    IssueNew,
    IssueChanged,
}

impl EventKind {
    pub fn as_str(self) -> &'static str {
        match self {
            EventKind::IssueNew => "issue.new",
            EventKind::IssueChanged => "issue.changed",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub kind: EventKind,
    pub repo: String,
    pub number: u64,
    pub updated_at: String,
}

impl Event {
    pub fn key(&self) -> String {
        match self.kind {
            EventKind::IssueNew => format!(
                "{}:{}#{}",
                self.kind.as_str(),
                self.repo.to_ascii_lowercase(),
                self.number
            ),
            EventKind::IssueChanged => format!(
                "{}:{}#{}:{}",
                self.kind.as_str(),
                self.repo.to_ascii_lowercase(),
                self.number,
                self.updated_at
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Backoff { notice: bool },
    SignedOut { notice: bool },
    Skipped,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pending {
    #[serde(default)]
    pub revision: String,
    #[serde(default)]
    pub reserved: bool,
    pub updated_at: String,
    #[serde(default)]
    pub recheck: bool,
    #[serde(default)]
    pub started_ms: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rechecks {
    pub count: u32,
    pub last_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecheckRoom {
    Go,
    Wait,
    Spent,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoWatch {
    #[serde(default)]
    pub pending: BTreeMap<u64, Pending>,
    #[serde(default)]
    pub rechecks: BTreeMap<u64, Rechecks>,
    #[serde(default)]
    pub etag: Option<Etag>,
    #[serde(default)]
    pub since: Option<String>,
    #[serde(default)]
    pub known: BTreeMap<u64, String>,
    #[serde(default)]
    pub next_ms: i64,
    #[serde(default)]
    pub slow_ms: i64,
    #[serde(default)]
    pub notice_ms: Option<i64>,
    #[serde(default)]
    pub signed_out: bool,
    #[serde(default)]
    pub last_poll_ms: Option<i64>,
}

impl RepoWatch {
    pub fn from_json(text: &str) -> RepoWatch {
        serde_json::from_str(text).unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }

    pub fn due(&self, now_ms: i64) -> bool {
        now_ms >= self.next_ms
    }

    pub fn may_poll_now(&self, now_ms: i64, every_ms: i64) -> bool {
        self.due(now_ms)
            || (!self.signed_out
                && self.slow_ms == 0
                && now_ms
                    >= self
                        .last_poll_ms
                        .unwrap_or(self.next_ms - every_ms)
                        .saturating_add(POLL_NOW_GAP_MS))
    }

    pub fn not_modified(&mut self, now_ms: i64, every_ms: i64) {
        self.slow_ms = 0;
        self.signed_out = false;
        self.last_poll_ms = Some(now_ms);
        self.next_ms = now_ms + every_ms;
    }

    pub fn fresh(
        &mut self,
        repo: &str,
        issues: &[Issue],
        etag: Option<Etag>,
        now_ms: i64,
        every_ms: i64,
    ) -> Vec<Event> {
        self.slow_ms = 0;
        self.last_poll_ms = Some(now_ms);
        self.next_ms = now_ms + every_ms;
        self.signed_out = false;
        let newest = issues.iter().map(|i| i.updated_at.as_str()).max();
        if let Some(newest) = newest {
            if self.since.as_deref().is_none_or(|since| newest > since) {
                self.since = Some(newest.to_string());
                if issues.len() >= PAGE {
                    self.next_ms = now_ms;
                }
            }
        }
        if etag.is_some() {
            self.etag = etag;
        }
        let mut events = Vec::new();
        for issue in issues.iter().filter(|i| !i.is_pull_request) {
            if self
                .since
                .as_deref()
                .is_none_or(|since| issue.updated_at.as_str() > since)
            {
                self.since = Some(issue.updated_at.clone());
            }
            let open = issue.state.eq_ignore_ascii_case("open");
            let kind = match self.known.get(&issue.number) {
                Some(seen) if *seen == issue.updated_at => continue,
                Some(_) => EventKind::IssueChanged,
                None => EventKind::IssueNew,
            };
            if !open {
                self.known.remove(&issue.number);
                self.pending.remove(&issue.number);
                self.rechecks.remove(&issue.number);
                continue;
            }
            if self
                .pending
                .get(&issue.number)
                .is_some_and(|p| p.updated_at == issue.updated_at)
            {
                continue;
            }
            events.push(Event {
                kind,
                repo: repo.to_string(),
                number: issue.number,
                updated_at: issue.updated_at.clone(),
            });
        }
        while self.known.len() > KNOWN_MAX {
            let Some(oldest) = self
                .known
                .iter()
                .min_by(|a, b| a.1.cmp(b.1).then(a.0.cmp(b.0)))
                .map(|(n, _)| *n)
            else {
                break;
            };
            self.known.remove(&oldest);
        }
        events.sort_by(|a, b| a.number.cmp(&b.number).then(a.kind.cmp(&b.kind)));
        events
    }

    pub fn failed(&mut self, error: &Error, now_ms: i64, every_ms: i64) -> Failure {
        let notice = self
            .notice_ms
            .is_none_or(|at| now_ms.saturating_sub(at) >= DAY_MS);
        match error {
            Error::Forbidden => {
                self.signed_out = true;
                self.next_ms = now_ms + SIGNED_OUT_RETRY_MS;
                if notice {
                    self.notice_ms = Some(now_ms);
                }
                Failure::SignedOut { notice }
            }
            Error::RateLimited(_) | Error::Server(_) | Error::Timeout | Error::Unavailable(_) => {
                let slow = if self.slow_ms == 0 {
                    every_ms * 2
                } else {
                    self.slow_ms * 2
                };
                self.slow_ms = slow.min(MAX_MINUTES * MINUTE_MS);
                let wait = match error {
                    Error::RateLimited(backoff) => {
                        let until = i64::try_from(backoff.not_before)
                            .unwrap_or(0)
                            .saturating_mul(1000);
                        until.saturating_sub(now_ms).max(self.slow_ms)
                    }
                    _ => self.slow_ms,
                };
                self.next_ms = now_ms + wait;
                if notice {
                    self.notice_ms = Some(now_ms);
                }
                Failure::Backoff { notice }
            }
            _ => {
                self.last_poll_ms = Some(now_ms);
                self.next_ms = now_ms + every_ms;
                Failure::Skipped
            }
        }
    }

    pub fn queue(&mut self, event: &Event, recheck: bool) {
        self.pending.insert(
            event.number,
            Pending {
                revision: String::new(),
                reserved: false,
                updated_at: event.updated_at.clone(),
                recheck,
                started_ms: None,
            },
        );
    }

    pub fn holds(&mut self, event: &Event, revision: &str) -> bool {
        match self.pending.get_mut(&event.number) {
            Some(p) if p.reserved && p.revision == revision => {
                p.updated_at = event.updated_at.clone();
                true
            }
            _ => false,
        }
    }

    pub fn skip(&mut self, event: &Event) {
        self.pending.remove(&event.number);
        self.known.insert(event.number, event.updated_at.clone());
    }

    pub fn settle(&mut self, number: u64) {
        if let Some(done) = self.pending.remove(&number) {
            self.known.insert(number, done.updated_at);
        }
    }

    pub fn begin(&mut self, number: u64, now_ms: i64) {
        let Some(pending) = self.pending.get_mut(&number) else {
            return;
        };
        pending.started_ms = Some(now_ms);
        if pending.reserved {
            return;
        }
        pending.reserved = true;
        if pending.recheck {
            self.count_recheck(number, now_ms);
        }
    }

    pub fn count_recheck(&mut self, number: u64, now_ms: i64) {
        let done = self.rechecks.entry(number).or_default();
        done.count += 1;
        done.last_ms = now_ms;
    }

    pub fn recheck_room(&self, number: u64, cap: u32, now_ms: i64) -> RecheckRoom {
        let Some(done) = self.rechecks.get(&number) else {
            return if cap == 0 {
                RecheckRoom::Spent
            } else {
                RecheckRoom::Go
            };
        };
        if done.count >= cap {
            RecheckRoom::Spent
        } else if now_ms - done.last_ms < RECHECK_GAP_MS {
            RecheckRoom::Wait
        } else {
            RecheckRoom::Go
        }
    }

    pub fn sign_in_again(&mut self) {
        self.signed_out = false;
        self.next_ms = 0;
    }
}
