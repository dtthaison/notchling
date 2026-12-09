use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

use super::home::{state_root, write_atomic, BotHome};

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

pub fn state_dir(data: &Path, home: &BotHome) -> PathBuf {
    state_root(data).join(home.organization()).join(home.bot())
}

pub fn load(data: &Path, home: &BotHome) -> io::Result<Option<BotState>> {
    let path = state_dir(data, home).join("state.json");
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub fn save(data: &Path, home: &BotHome, state: &BotState) -> io::Result<()> {
    let path = state_dir(data, home).join("state.json");
    let bytes = serde_json::to_vec_pretty(state)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    write_atomic(&path, &bytes)
}
