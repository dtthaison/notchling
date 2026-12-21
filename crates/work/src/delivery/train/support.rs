use super::checks::Checks;
use super::machine::{Command, Observation, State};
use super::types::{Eject, Member, ReadyPull};
use crate::delivery::config::Train;

pub const NOW: u64 = 1_796_472_000;

pub fn tested(c: &Train, numbers: &[u64]) -> State {
    let mut st = State::new(c);
    st.advance(c, ready(numbers));
    st.advance(c, built("cand1", numbers));
    st
}

pub fn lands(cmds: &[Command]) -> bool {
    cmds.iter().any(|c| matches!(c, Command::Land { .. }))
}

pub fn cfg(batch: u32, max_batch: u32) -> Train {
    Train {
        batch,
        max_batch,
        ..Train::default()
    }
}

pub fn pull(number: u64) -> ReadyPull {
    ReadyPull {
        number,
        title: format!("pull {number}"),
        head: format!("h{number}"),
        draft: false,
        approved_at_head: true,
        gate_ok: true,
        checks_green: true,
        base_resolvable: true,
        ready_at: NOW + number,
        priority: false,
        alone: false,
        gate_why: None,
    }
}

pub fn member(number: u64) -> Member {
    Member {
        number,
        head: format!("h{number}"),
    }
}

pub fn eject(number: u64, reason: &str) -> Eject {
    Eject {
        number,
        head: format!("h{number}"),
        reason: reason.to_string(),
    }
}

pub fn ready(numbers: &[u64]) -> Observation {
    Observation::Ready {
        main: "m0".to_string(),
        pulls: numbers.iter().map(|n| pull(*n)).collect(),
        now: NOW,
    }
}

pub fn built(sha: &str, included: &[u64]) -> Observation {
    Observation::Built {
        sha: sha.to_string(),
        included: included.to_vec(),
        ejected: Vec::new(),
        now: NOW,
    }
}

pub fn failed(names: &[&str]) -> Observation {
    Observation::Checks {
        result: Checks::Failed(names.iter().map(|n| (*n).to_string()).collect()),
        now: NOW,
    }
}

pub fn green() -> Observation {
    Observation::Checks {
        result: Checks::Green,
        now: NOW,
    }
}

pub fn pending() -> Observation {
    Observation::Checks {
        result: Checks::Pending,
        now: NOW,
    }
}
