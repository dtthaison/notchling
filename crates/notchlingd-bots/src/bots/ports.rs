use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

pub trait Clock: Send + Sync {
    fn now_ms(&self) -> i64;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> i64 {
        crate::acting_ops::now_ms()
    }
}

pub struct FakeClock {
    at: AtomicI64,
}

impl FakeClock {
    pub fn at(ms: i64) -> Arc<FakeClock> {
        Arc::new(FakeClock {
            at: AtomicI64::new(ms),
        })
    }

    pub fn set(&self, ms: i64) {
        self.at.store(ms, Ordering::SeqCst);
    }

    pub fn advance(&self, ms: i64) {
        self.at.fetch_add(ms, Ordering::SeqCst);
    }
}

impl Clock for FakeClock {
    fn now_ms(&self) -> i64 {
        self.at.load(Ordering::SeqCst)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub usable: bool,
    pub five_hour: Option<f64>,
    pub weekly: Option<f64>,
    pub weekly_resets_at: Option<f64>,
    pub five_hour_resets_at: Option<f64>,
}

impl Reading {
    pub fn room() -> Reading {
        Reading {
            usable: true,
            five_hour: None,
            weekly: None,
            weekly_resets_at: None,
            five_hour_resets_at: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolLimits {
    pub reading: Reading,
    pub stale: bool,
    pub may_run_stale: bool,
    pub known_hit: bool,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoAccount {
    #[default]
    Free,
    SignIn,
    Hit,
}

pub trait LimitsGate: Send + Sync {
    fn reading(&self, tool: &str) -> Option<Reading>;

    fn job_reading(&self, tool: &str) -> Result<Option<Reading>, NoAccount> {
        Ok(self.reading(tool))
    }

    fn reading_for(
        &self,
        tool: &str,
        _model: &str,
        delegated: bool,
    ) -> Result<Option<ToolLimits>, NoAccount> {
        let reading = if delegated {
            self.job_reading(tool)?
        } else {
            self.reading(tool)
        };
        Ok(reading.map(|reading| ToolLimits {
            reading,
            stale: false,
            may_run_stale: false,
            known_hit: false,
        }))
    }
}

pub trait Cards: Send + Sync {
    fn open(&self) -> usize;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub key: String,
    pub item: String,
    pub project: String,
    pub why: String,
    pub since: i64,
    pub until: Option<i64>,
    pub more: usize,
    pub told_at: i64,
}

pub trait Notices: Send + Sync {
    fn limit_reached(&self, tool: &str, day: i64, resets_at: i64, parked: usize);
    fn unreadable(&self, _tool: &str, _day: i64) {}
    fn grant_ending(&self, _bot: &str, _project: &str, _card: &str, _today: bool) {}
    fn budget_spent(&self, _project: &str, _resets_at: u64) {}
    fn budget_unknown(&self, _project: &str, _day: i64) {}
    fn unknown_levels(&self, _bots: &[(String, String)]) {}
    fn waits(&self, _open: &[Waiting], _now: i64) {}
}

pub trait Jitter: Send + Sync {
    fn between(&self, low_ms: i64, high_ms: i64) -> i64;
}

pub struct RandomJitter;

impl Jitter for RandomJitter {
    fn between(&self, low_ms: i64, high_ms: i64) -> i64 {
        if high_ms <= low_ms {
            return low_ms;
        }
        let roll = RandomState::new().build_hasher().finish() as i64 & i64::MAX;
        low_ms + roll % (high_ms - low_ms + 1)
    }
}

pub struct FixedJitter(pub i64);

impl Jitter for FixedJitter {
    fn between(&self, low_ms: i64, high_ms: i64) -> i64 {
        self.0.clamp(low_ms, high_ms)
    }
}

pub struct NoLimits;

impl LimitsGate for NoLimits {
    fn reading(&self, _tool: &str) -> Option<Reading> {
        None
    }
}

pub struct NoCards;

impl Cards for NoCards {
    fn open(&self) -> usize {
        0
    }
}

pub struct NoNotices;

impl Notices for NoNotices {
    fn limit_reached(&self, _tool: &str, _day: i64, _resets_at: i64, _parked: usize) {}
}

pub trait SessionStop: Send + Sync {
    fn stop(&self, session: &notchling_work::bots::RunSession);
}

pub trait ProjectStop: Send + Sync {
    fn stop_project(&self, project: &str) -> usize;
    fn stop_item(&self, _item: &str) -> bool {
        false
    }
    fn stop_lowered(&self, _project: &str) -> usize {
        0
    }
}
