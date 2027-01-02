use super::conversation::{SESSION_TAILS, SUBAGENT_TAILS};
use super::snapshot::SNAPSHOT_OUTPUT_BYTES;
use super::{agent, codex, conversation, snapshot};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub session_tails: u64,
    pub session_bytes: usize,
    pub subagent_tails: u64,
    pub subagent_bytes: usize,
    pub codex_bytes: usize,
    pub joined_bytes: usize,
    pub agent_bytes: usize,
    pub snapshot_bytes: usize,
    pub row_bytes: usize,
}

impl Limits {
    pub const USUAL: Limits = Limits {
        session_tails: SESSION_TAILS,
        session_bytes: 48_000_000,
        subagent_tails: SUBAGENT_TAILS,
        subagent_bytes: 24_000_000,
        codex_bytes: 32_000_000,
        joined_bytes: 24_000_000,
        agent_bytes: 32_000_000,
        snapshot_bytes: SNAPSHOT_OUTPUT_BYTES,
        row_bytes: 32_000_000,
    };

    pub const APP: Limits = Limits {
        session_tails: 6,
        session_bytes: 12_000_000,
        subagent_tails: 4,
        subagent_bytes: 8_000_000,
        codex_bytes: 12_000_000,
        joined_bytes: 6_000_000,
        agent_bytes: 8_000_000,
        snapshot_bytes: 1_000_000,
        row_bytes: 32_000_000,
    };
}

static SET: OnceLock<Limits> = OnceLock::new();

pub fn set(limits: Limits) {
    SET.get_or_init(|| limits);
}

pub fn current() -> Limits {
    SET.get().copied().unwrap_or(Limits::USUAL)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stored {
    pub name: &'static str,
    pub entries: usize,
    pub bytes: usize,
}

pub fn held() -> Vec<Stored> {
    [
        ("sessions", conversation::held_sessions()),
        ("subagents", conversation::held_subagents()),
        ("joined", conversation::held_joined()),
        ("sessionRows", snapshot::held_rows()),
        ("snapshots", snapshot::held()),
        ("codex", codex::held()),
        ("codexRows", codex::held_rows()),
        ("agent", agent::held()),
        ("agentRows", agent::held_rows()),
    ]
    .map(|(name, (entries, bytes))| Stored {
        name,
        entries,
        bytes,
    })
    .to_vec()
}
