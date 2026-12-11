use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

pub const MAX_BYTES: u64 = 1024 * 1024;

const SECRET_WORDS: [&str; 4] = ["secret", "credential", "password", "passwd"];
const SECRET_ENDS: [&str; 6] = [".pem", ".key", ".p12", ".pfx", ".keystore", ".netrc"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub modified: Option<SystemTime>,
    pub len: u64,
    pub hash: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    pub path: PathBuf,
    pub text: String,
    pub stamp: Stamp,
    pub secret: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    Missing,
    Folder,
    TooBig(u64),
    Binary,
    Unreadable(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Saved {
    Saved(Stamp),
    ChangedOutside,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overwrite {
    IfUnchanged,
    Anyway,
}

pub fn is_secret(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let name = name.to_ascii_lowercase();
    name == ".env"
        || name.starts_with(".env.")
        || name.ends_with(".env")
        || name.starts_with("id_rsa")
        || name.starts_with("id_ed25519")
        || name.starts_with("id_ecdsa")
        || name == ".npmrc"
        || name == ".pypirc"
        || SECRET_ENDS.iter().any(|end| name.ends_with(end))
        || SECRET_WORDS.iter().any(|word| name.contains(word))
}

pub fn looks_binary(bytes: &[u8]) -> bool {
    bytes.contains(&0) || std::str::from_utf8(bytes).is_err()
}

fn hash_of(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

pub fn stamp_of(path: &Path) -> Option<Stamp> {
    let meta = fs::metadata(path).ok()?;
    let bytes = fs::read(path).ok()?;
    Some(Stamp {
        modified: meta.modified().ok(),
        len: bytes.len() as u64,
        hash: hash_of(&bytes),
    })
}

pub fn open(path: &Path) -> Result<Opened, Refused> {
    let meta = match fs::metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Refused::Missing),
        Err(e) => return Err(Refused::Unreadable(e.kind().to_string())),
    };
    if meta.is_dir() {
        return Err(Refused::Folder);
    }
    if meta.len() > MAX_BYTES {
        return Err(Refused::TooBig(meta.len()));
    }
    let bytes = fs::read(path).map_err(|e| Refused::Unreadable(e.kind().to_string()))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(Refused::TooBig(bytes.len() as u64));
    }
    if looks_binary(&bytes) {
        return Err(Refused::Binary);
    }
    let stamp = Stamp {
        modified: meta.modified().ok(),
        len: bytes.len() as u64,
        hash: hash_of(&bytes),
    };
    let text = String::from_utf8(bytes).map_err(|_| Refused::Binary)?;
    Ok(Opened {
        path: path.to_path_buf(),
        text,
        stamp,
        secret: is_secret(path),
    })
}

pub fn changed_since(path: &Path, since: &Stamp) -> bool {
    match stamp_of(path) {
        Some(now) => now.len != since.len || now.hash != since.hash,
        None => true,
    }
}

static TEMP_COUNT: AtomicU64 = AtomicU64::new(0);

fn temp_beside(path: &Path) -> Option<PathBuf> {
    let folder = path.parent()?;
    let name = path.file_name()?.to_string_lossy();
    let n = TEMP_COUNT.fetch_add(1, Ordering::Relaxed);
    Some(folder.join(format!(".{name}.notchling-{}-{n}.tmp", std::process::id())))
}

pub fn save(path: &Path, text: &str, since: &Stamp, how: Overwrite) -> Result<Saved, String> {
    if text.len() as u64 > MAX_BYTES {
        return Err("too big".to_owned());
    }
    if how == Overwrite::IfUnchanged && changed_since(path, since) {
        return Ok(Saved::ChangedOutside);
    }
    let meta = fs::metadata(path).ok();
    let temp = temp_beside(path).ok_or_else(|| "no folder".to_owned())?;
    let written = write_temp(&temp, text, meta.as_ref())
        .and_then(|()| fs::rename(&temp, path).map_err(|e| e.kind().to_string()));
    if let Err(e) = written {
        let _ = fs::remove_file(&temp);
        return Err(e);
    }
    let after = fs::metadata(path).ok();
    Ok(Saved::Saved(Stamp {
        modified: after.and_then(|m| m.modified().ok()),
        len: text.len() as u64,
        hash: hash_of(text.as_bytes()),
    }))
}

fn write_temp(temp: &Path, text: &str, meta: Option<&fs::Metadata>) -> Result<(), String> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(temp).map_err(|e| e.kind().to_string())?;
    file.write_all(text.as_bytes())
        .map_err(|e| e.kind().to_string())?;
    if let Some(meta) = meta {
        file.set_permissions(meta.permissions())
            .map_err(|e| e.kind().to_string())?;
    }
    file.sync_all().map_err(|e| e.kind().to_string())
}

pub fn mask_values(text: &str) -> String {
    text.split_inclusive('\n')
        .map(|line| {
            let body = line.trim_end_matches(['\n', '\r']);
            let end = &line[body.len()..];
            let trimmed = body.trim_start();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                return line.to_owned();
            }
            match body.find(['=', ':']) {
                Some(at) => {
                    let (key, value) = body.split_at(at + 1);
                    if value.trim().is_empty() {
                        line.to_owned()
                    } else {
                        format!("{key}{}{end}", "\u{2022}".repeat(8))
                    }
                }
                None => format!("{}{end}", "\u{2022}".repeat(8)),
            }
        })
        .collect()
}

#[cfg(test)]
#[path = "file_edit_tests.rs"]
mod tests;
