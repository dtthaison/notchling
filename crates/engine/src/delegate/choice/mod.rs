pub mod learn;
mod order;
pub mod replay;
mod room;

pub use order::{ask_again, choose, plain_usual, urgent_helps, Again};
pub use room::Room;

pub const FULL_AT: f64 = super::pool::FULL_AT;
pub const BUSY_AT: f64 = super::pool::BUSY_AT;
pub const FRESH_SOON: f64 = 20.0 * 60.0;
pub const MOST_JOBS: u32 = 5;
pub const DAY: f64 = 86_400.0;
pub const MOST_WAIT: f64 = 5.0 * 3_600.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Amount {
    pub work: Option<f64>,
    pub percent: f64,
}

impl Amount {
    pub fn percent(percent: f64) -> Amount {
        Amount {
            work: None,
            percent,
        }
    }

    pub fn work(work: f64, percent: f64) -> Amount {
        Amount {
            work: Some(work),
            percent,
        }
    }

    pub fn times(self, count: f64) -> Amount {
        Amount {
            work: self.work.map(|work| work * count),
            percent: self.percent * count,
        }
    }

    pub fn plus(self, other: Amount) -> Amount {
        Amount {
            work: self.work.zip(other.work).map(|(a, b)| a + b),
            percent: self.percent + other.percent,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Window {
    pub used: f64,
    pub resets_at: Option<f64>,
    pub worth: Option<f64>,
}

impl Window {
    pub fn share(&self, amount: Amount) -> f64 {
        match (amount.work, self.worth) {
            (Some(work), Some(worth)) if worth > 0.0 => work / worth,
            _ => amount.percent,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kept {
    #[default]
    Nothing,
    Share(f64),
    Daily {
        usual: Amount,
        busy: Amount,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cost {
    pub work: Option<f64>,
    pub session: f64,
    pub week: f64,
}

impl Cost {
    pub fn in_session(self) -> Amount {
        Amount {
            work: self.work,
            percent: self.session,
        }
    }

    pub fn in_week(self) -> Amount {
        Amount {
            work: self.work,
            percent: self.week,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Usual {
    pub model: String,
    pub middle: Cost,
    pub mark: Cost,
    pub ends_well: f64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Writer {
    pub maker: String,
    pub model: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Job {
    pub role: String,
    pub needs: Vec<String>,
    pub special: bool,
    pub urgent: bool,
    pub waiting_since: Option<f64>,
    pub known_only: bool,
    pub written_by: Vec<Writer>,
    pub usual: Vec<Usual>,
}

impl Job {
    pub fn since(&self, now: f64) -> f64 {
        let first = self.waiting_since.filter(|at| *at <= now);
        first.unwrap_or(now).floor()
    }

    fn at(&self, now: f64) -> Job {
        Job {
            urgent: self.urgent || now >= self.since(now) + MOST_WAIT,
            ..self.clone()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Offer {
    pub model: String,
    pub effort: String,
    pub maker: String,
    pub roles: Vec<String>,
    pub stands_in: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Closed {
    Off,
    SignedOut,
    Until(Option<f64>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seat {
    pub id: String,
    pub tool: String,
    pub pool: String,
    pub main: bool,
    pub abilities: Vec<String>,
    pub offers: Vec<Offer>,
    pub usual: Vec<Usual>,
    pub key: String,
    pub session: Option<Window>,
    pub week: Option<Window>,
    pub needed: Kept,
    pub chat: Kept,
    pub running: u32,
    pub held_session: Amount,
    pub held_week: Amount,
    pub most: Option<u32>,
    pub closed: Option<Closed>,
}

impl Seat {
    pub fn plan(&self) -> (&str, &str) {
        let account = match self.key.is_empty() {
            true => &self.id,
            false => &self.key,
        };
        (account, &self.pool)
    }

    pub fn take(&mut self, usual: &Usual) {
        self.running += 1;
        let add = |held: Amount, cost: Amount| match held == Amount::default() {
            true => cost,
            false => held.plus(cost),
        };
        self.held_session = add(self.held_session, usual.mark.in_session());
        self.held_week = add(self.held_week, usual.mark.in_week());
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Host {
    pub running: u32,
    pub most: u32,
}

impl Default for Host {
    fn default() -> Host {
        Host {
            running: 0,
            most: MOST_JOBS,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Borrowed {
    pub needed: f64,
    pub chat: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    OnlyOne,
    ResetsFirst(f64),
    Cheaper,
    LeastUsed,
    OtherMaker,
    NoOtherMaker,
    Marked,
    Known,
    SparesMain,
    Borrowed(Borrowed),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seen {
    Taken(Why),
    Fits,
    CannotDo,
    WroteIt,
    MayHaveWrittenIt,
    Off,
    SignedOut,
    LimitHit(Option<f64>),
    Full(Option<f64>),
    Busy,
    Crowded,
    NotKnown,
    TooBig,
    SessionShort(Option<f64>),
    WeekShort(Option<f64>),
    KeptBack {
        needed: f64,
        chat: f64,
        until: Option<f64>,
    },
}

impl Seen {
    pub(super) fn frees_at(self) -> Option<Option<f64>> {
        match self {
            Seen::LimitHit(until)
            | Seen::Full(until)
            | Seen::SessionShort(until)
            | Seen::WeekShort(until)
            | Seen::KeptBack { until, .. } => Some(until),
            _ => None,
        }
    }

    fn until(self, at: Option<f64>) -> Seen {
        match self {
            Seen::LimitHit(_) => Seen::LimitHit(at),
            Seen::Full(_) => Seen::Full(at),
            Seen::SessionShort(_) => Seen::SessionShort(at),
            Seen::WeekShort(_) => Seen::WeekShort(at),
            Seen::KeptBack { needed, chat, .. } => Seen::KeptBack {
                needed,
                chat,
                until: at,
            },
            other => other,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Looked {
    pub seat: usize,
    pub offer: usize,
    pub seen: Seen,
    pub room: Option<Room>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wait {
    Host,
    JobEnds,
    Reset(f64),
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Decision {
    Take { seat: usize, offer: usize, why: Why },
    Wait(Wait),
    Nobody,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub decision: Decision,
    pub looked: Vec<Looked>,
}

#[cfg(test)]
#[path = "order_tests.rs"]
mod order_tests;

#[cfg(test)]
#[path = "rule_tests.rs"]
mod rule_tests;

#[cfg(test)]
#[path = "learn_tests.rs"]
mod learn_tests;

#[cfg(test)]
#[path = "replay_tests.rs"]
mod replay_tests;

#[cfg(test)]
#[path = "wait_tests.rs"]
mod wait_tests;

#[cfg(test)]
#[path = "other_maker_tests.rs"]
mod other_maker_tests;

#[cfg(test)]
#[path = "since_tests.rs"]
mod since_tests;

#[cfg(test)]
#[path = "fair_tests.rs"]
mod fair_tests;
