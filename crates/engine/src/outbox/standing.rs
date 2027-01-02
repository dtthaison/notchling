use super::{Row, State, Why};
use crate::bridge::net::crypto::sha256_hex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    NotSent,
    NoSession,
    MayBeIn,
    Held,
    Waiting,
    Sending,
    InQueue,
}

pub fn standing(state: State, why: Option<Why>, held: bool) -> Standing {
    match state {
        State::Sending => Standing::Sending,
        State::InQueue => Standing::InQueue,
        State::Unsure if matches!(why, Some(Why::Lost | Why::TakenBack)) => Standing::NotSent,
        State::Unsure => Standing::MayBeIn,
        _ if held => Standing::Held,
        State::Queued | State::Waiting => Standing::Waiting,
        State::Box | State::Stopped => Standing::NotSent,
        State::Gone => Standing::NoSession,
    }
}

impl Row {
    pub fn standing(&self, now_ms: i64) -> Standing {
        let held = self.hold_ms.is_some_and(|until| until > now_ms);
        standing(self.state, self.why, held)
    }

    pub fn messages(&self) -> u32 {
        self.joined.max(1)
    }

    pub fn digest(&self) -> String {
        sha256_hex(self.text.as_bytes())
    }
}

#[cfg(test)]
#[path = "standing_tests.rs"]
mod tests;
