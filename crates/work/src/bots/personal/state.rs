use serde::{Deserialize, Serialize};
use std::io;

use super::home::BotHome;
use crate::bots::store::BotStore;

pub const KEEP_VERSIONS: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SoulVersion {
    pub n: u32,
    pub sha256: String,
    pub by: String,
    pub at: i64,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotState {
    pub installed_hash: String,
    pub installed_at: i64,
    pub installed_by: String,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub soul: Vec<SoulVersion>,
}

impl BotState {
    pub fn soul_version(&self) -> u32 {
        self.soul.last().map(|v| v.n).unwrap_or(0)
    }

    pub fn version(&self, n: u32) -> Option<&SoulVersion> {
        self.soul.iter().find(|v| v.n == n)
    }

    pub fn push_soul(&mut self, mut v: SoulVersion) -> u32 {
        v.n = self.soul_version() + 1;
        let n = v.n;
        self.soul.push(v);
        if self.soul.len() > KEEP_VERSIONS {
            let cut = self.soul.len() - KEEP_VERSIONS;
            self.soul.drain(..cut);
        }
        n
    }
}

fn to_io(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

pub fn load(store: &BotStore, home: &BotHome) -> io::Result<Option<BotState>> {
    store
        .load_personal(home.organization(), home.bot())
        .map_err(to_io)
}

pub fn save(store: &BotStore, home: &BotHome, state: &BotState) -> io::Result<()> {
    store
        .save_personal(home.organization(), home.bot(), state)
        .map_err(to_io)
}

pub fn list(store: &BotStore) -> io::Result<Vec<(String, String)>> {
    store.list_personal().map_err(to_io)
}
