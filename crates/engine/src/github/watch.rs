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

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoWatch {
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
}

impl RepoWatch {
    pub fn from_json(text: &str) -> RepoWatch {
        serde_json::from_str(text).unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }

    pub fn due(&self, now_ms: i64) -> bool {
        !self.signed_out && now_ms >= self.next_ms
    }

    pub fn not_modified(&mut self, now_ms: i64, every_ms: i64) {
        self.slow_ms = 0;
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
        self.next_ms = now_ms + every_ms;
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
                continue;
            }
            self.known.insert(issue.number, issue.updated_at.clone());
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
                self.next_ms = now_ms + every_ms;
                Failure::Skipped
            }
        }
    }

    pub fn sign_in_again(&mut self) {
        self.signed_out = false;
        self.next_ms = 0;
    }
}
