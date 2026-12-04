use crate::tools::paths;
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::bridge::net::files::{lock_path, write_private, FileLock};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct Lists {
    pub allow: Vec<String>,
    pub ask: Vec<String>,
    pub deny: Vec<String>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl Lists {
    pub fn only_rules(mut self) -> Self {
        self.extra.clear();
        self
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct Settings {
    pub permissions: Lists,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

pub(super) fn folder_file(home: &Path, folder: &Path) -> Option<PathBuf> {
    let repo = folder
        .ancestors()
        .find(|dir| dir.join(".git").exists())
        .unwrap_or(folder);
    let home = paths::real(&paths::lexical(home)).ok()?;
    let dir = paths::real(&home.join("folders")).ok()?;
    if dir != home.join("folders") || dir.starts_with(repo) {
        return None;
    }
    Some(dir.join(format!(
        "{}.json",
        sha256_hex(folder.as_os_str().as_encoded_bytes())
    )))
}

fn plain_file(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(()),
        Ok(_) => Err(io::Error::new(
            ErrorKind::InvalidInput,
            "Expected a regular file.",
        )),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

impl Settings {
    pub fn read(path: &Path) -> Result<Self, String> {
        let read = || -> io::Result<Self> {
            plain_file(path)?;
            match fs::read(path) {
                Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
                Err(e) if e.kind() == ErrorKind::NotFound => Ok(Self::default()),
                Err(e) => Err(e),
            }
        };
        read().map_err(|e| format!("Couldn't read {}: {e}", path.display()))
    }

    pub fn allow(path: &Path, rule: &str) -> Result<(), String> {
        let save = || -> Result<(), Box<dyn std::error::Error>> {
            plain_file(&lock_path(path))?;
            let _lock = FileLock::acquire(path)?;
            let mut settings = Self::read(path)?;
            if !settings.permissions.allow.iter().any(|saved| saved == rule) {
                settings.permissions.allow.push(rule.to_string());
                let bytes = serde_json::to_vec_pretty(&settings)?;
                write_private(path, &bytes)?;
            }
            Ok(())
        };
        save().map_err(|e| format!("Couldn't save the allow rule: {e}"))
    }
}
