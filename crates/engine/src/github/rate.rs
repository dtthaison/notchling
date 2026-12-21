pub const MAX_WAIT: u64 = 3600;
pub const DEFAULT_WAIT: u64 = 60;
pub const LOW_REMAINING: u64 = 100;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct RateLimit {
    pub remaining: Option<u64>,
    pub reset_at: Option<u64>,
    pub retry_after: Option<u64>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Backoff {
    pub not_before: u64,
}

impl Backoff {
    pub const NONE: Backoff = Backoff { not_before: 0 };

    pub fn is_none(&self) -> bool {
        self.not_before == 0
    }

    pub fn may_ask(&self, now: u64) -> bool {
        now >= self.not_before
    }

    pub fn wait_secs(&self, now: u64) -> u64 {
        self.not_before.saturating_sub(now)
    }

    pub fn later_of(self, other: Backoff) -> Backoff {
        Backoff {
            not_before: self.not_before.max(other.not_before),
        }
    }
}

pub fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

fn number(headers: &[(String, String)], name: &str) -> Option<u64> {
    header(headers, name)?.trim().parse().ok()
}

impl RateLimit {
    pub fn from_headers(headers: &[(String, String)]) -> RateLimit {
        RateLimit {
            remaining: number(headers, "x-ratelimit-remaining"),
            reset_at: number(headers, "x-ratelimit-reset"),
            retry_after: number(headers, "retry-after"),
        }
    }

    pub fn limited(&self, status: u16) -> bool {
        status == 429
            || (status == 403 && (self.remaining == Some(0) || self.retry_after.is_some()))
    }

    pub fn backoff(&self, status: u16, now: u64) -> Backoff {
        let at = |secs: u64| Backoff {
            not_before: now + secs.min(MAX_WAIT),
        };
        if let Some(secs) = self.retry_after {
            return at(secs);
        }
        if self.remaining == Some(0) || self.limited(status) {
            return match self.reset_at {
                Some(reset) => at(reset.saturating_sub(now) + 1),
                None => at(DEFAULT_WAIT),
            };
        }
        match (self.remaining, self.reset_at) {
            (Some(left), Some(reset)) if left < LOW_REMAINING && reset > now => {
                at((reset - now).div_ceil(left.max(1)))
            }
            _ => Backoff::NONE,
        }
    }
}
