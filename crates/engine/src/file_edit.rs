use sha2::{Digest, Sha256};
use std::fs;
use std::io::{ErrorKind, Write};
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
    Unreadable(ErrorKind),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Saved {
    Saved(Stamp),
    ChangedOutside,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failed {
    TooBig,
    NoFolder,
    Io(ErrorKind),
}

impl Failed {
    fn io(e: std::io::Error) -> Self {
        Failed::Io(e.kind())
    }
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

pub fn is_key_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let name = name.to_ascii_lowercase();
    name.starts_with("id_rsa")
        || name.starts_with("id_ed25519")
        || name.starts_with("id_ecdsa")
        || [".pem", ".key", ".p12", ".pfx", ".keystore"]
            .iter()
            .any(|end| name.ends_with(end))
}

pub fn stamp_of(path: &Path) -> Option<Stamp> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return None;
    }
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
        Err(e) => return Err(Refused::Unreadable(e.kind())),
    };
    if meta.is_dir() {
        return Err(Refused::Folder);
    }
    if meta.len() > MAX_BYTES {
        return Err(Refused::TooBig(meta.len()));
    }
    let bytes = fs::read(path).map_err(|e| Refused::Unreadable(e.kind()))?;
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
        secret: is_secret(path) || is_secret(&real_path(path)),
    })
}

pub fn changed_since(path: &Path, since: &Stamp) -> bool {
    match fs::metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() == since.len => match fs::read(path) {
            Ok(bytes) => bytes.len() as u64 != since.len || hash_of(&bytes) != since.hash,
            Err(_) => true,
        },
        _ => true,
    }
}

static TEMP_COUNT: AtomicU64 = AtomicU64::new(0);

fn temp_beside(path: &Path) -> Option<PathBuf> {
    let folder = path.parent()?;
    let name = path.file_name()?.to_string_lossy();
    let n = TEMP_COUNT.fetch_add(1, Ordering::Relaxed);
    Some(folder.join(format!(".{name}.notchling-{}-{n}.tmp", std::process::id())))
}

pub fn real_path(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

pub fn save(path: &Path, text: &str, since: &Stamp, how: Overwrite) -> Result<Saved, Failed> {
    save_with(path, text, since, how, || {})
}

fn save_with(
    path: &Path,
    text: &str,
    since: &Stamp,
    how: Overwrite,
    before_rename: impl FnOnce(),
) -> Result<Saved, Failed> {
    if text.len() as u64 > MAX_BYTES {
        return Err(Failed::TooBig);
    }
    let target = real_path(path);
    let guarded = how == Overwrite::IfUnchanged;
    if guarded && changed_since(&target, since) {
        return Ok(Saved::ChangedOutside);
    }
    let meta = fs::metadata(&target).ok().filter(fs::Metadata::is_file);
    let temp = temp_beside(&target).ok_or(Failed::NoFolder)?;
    let written = write_temp(&temp, &target, text, meta.as_ref());
    before_rename();
    if written.is_ok() && guarded && changed_since(&target, since) {
        let _ = fs::remove_file(&temp);
        return Ok(Saved::ChangedOutside);
    }
    let renamed = written.and_then(|()| fs::rename(&temp, &target).map_err(Failed::io));
    if let Err(e) = renamed {
        let _ = fs::remove_file(&temp);
        return Err(e);
    }
    let after = fs::metadata(&target).ok();
    Ok(Saved::Saved(Stamp {
        modified: after.and_then(|m| m.modified().ok()),
        len: text.len() as u64,
        hash: hash_of(text.as_bytes()),
    }))
}

#[cfg(target_os = "macos")]
fn copy_attributes(target: &Path, temp: &Path) -> bool {
    if fs::copy(target, temp).is_ok() {
        return true;
    }
    let _ = fs::remove_file(temp);
    false
}

#[cfg(not(target_os = "macos"))]
fn copy_attributes(_target: &Path, _temp: &Path) -> bool {
    false
}

fn write_temp(
    temp: &Path,
    target: &Path,
    text: &str,
    meta: Option<&fs::Metadata>,
) -> Result<(), Failed> {
    let copied = meta.is_some() && copy_attributes(target, temp);
    let mut options = fs::OpenOptions::new();
    options.write(true);
    if copied {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(temp, fs::Permissions::from_mode(0o600)).map_err(Failed::io)?;
        }
        options.truncate(true);
    } else {
        options.create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
    }
    let mut file = options.open(temp).map_err(Failed::io)?;
    file.write_all(text.as_bytes()).map_err(Failed::io)?;
    if let Some(meta) = meta {
        file.set_permissions(meta.permissions())
            .map_err(Failed::io)?;
        keep_owner(&file, meta);
    }
    file.sync_all().map_err(Failed::io)
}

#[cfg(unix)]
fn keep_owner(file: &fs::File, was: &fs::Metadata) {
    use std::os::unix::fs::MetadataExt;
    let Ok(now) = file.metadata() else {
        return;
    };
    if now.uid() != was.uid() || now.gid() != was.gid() {
        let _ = std::os::unix::fs::fchown(file, Some(was.uid()), Some(was.gid()));
    }
}

#[cfg(not(unix))]
fn keep_owner(_file: &fs::File, _was: &fs::Metadata) {}

const DOTS: &str = "\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}";

fn is_armor(line: &str) -> bool {
    let line = line.trim();
    let label = line
        .strip_prefix("-----BEGIN ")
        .or_else(|| line.strip_prefix("-----END "))
        .and_then(|rest| rest.strip_suffix("-----"));
    label.is_some_and(|label| {
        label
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == ' ')
    })
}

fn key_like(key: &str) -> bool {
    let key = key.trim();
    let key = key.strip_prefix("export ").unwrap_or(key).trim();
    let key = key.trim_matches(['"', '\'']);
    let allowed = key
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    let marked = key.contains(['_', '-', '.'])
        || !key.chars().any(|c| c.is_ascii_lowercase())
        || !key.chars().any(|c| c.is_ascii_uppercase());
    !key.is_empty() && key.len() <= 64 && allowed && marked
}

fn mask_line(body: &str, in_block: bool) -> String {
    let trimmed = body.trim_start();
    if trimmed.is_empty() || is_armor(body) {
        return body.to_owned();
    }
    if in_block {
        return DOTS.to_owned();
    }
    if trimmed.starts_with('#') {
        return body.to_owned();
    }
    let Some(at) = body.find(['=', ':']) else {
        return DOTS.to_owned();
    };
    let (key, value) = body.split_at(at + 1);
    if !key_like(&key[..at]) {
        return DOTS.to_owned();
    }
    if value.trim().is_empty() {
        if key.contains(['_', '-', '.']) {
            body.to_owned()
        } else {
            DOTS.to_owned()
        }
    } else {
        format!("{key}{DOTS}")
    }
}

pub fn mask_values(text: &str) -> String {
    mask_text(text, false)
}

pub fn masked(path: &Path, text: &str) -> String {
    mask_text(text, is_key_file(path))
}

fn mask_text(text: &str, key_file: bool) -> String {
    let mut in_block = key_file;
    text.split_inclusive('\n')
        .map(|line| {
            let body = line.trim_end_matches(['\n', '\r']);
            let end = &line[body.len()..];
            let trimmed = body.trim();
            if trimmed.starts_with("-----BEGIN ") {
                in_block = true;
            }
            let shown = mask_line(body, in_block);
            if trimmed.starts_with("-----END ") {
                in_block = key_file;
            }
            format!("{shown}{end}")
        })
        .collect()
}

pub fn draft_path(data_dir: &Path, file: &Path) -> PathBuf {
    let real = real_path(file);
    let hash = hash_of(real.as_os_str().as_encoded_bytes());
    let id: String = hash[..16].iter().map(|b| format!("{b:02x}")).collect();
    data_dir.join("file-drafts").join(format!("{id}.json"))
}

pub fn save_draft(data_dir: &Path, file: &Path, text: &str) -> Result<(), Failed> {
    let path = draft_path(data_dir, file);
    let folder = path.parent().ok_or(Failed::NoFolder)?;
    fs::create_dir_all(folder).map_err(Failed::io)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(folder, fs::Permissions::from_mode(0o700));
    }
    let body = serde_json::json!({
        "path": real_path(file).to_string_lossy(),
        "text": text,
    })
    .to_string();
    let temp = temp_beside(&path).ok_or(Failed::NoFolder)?;
    let written = write_temp(&temp, &path, &body, None)
        .and_then(|()| fs::rename(&temp, &path).map_err(Failed::io));
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    written
}

pub fn load_draft(data_dir: &Path, file: &Path) -> Option<String> {
    let body = fs::read_to_string(draft_path(data_dir, file)).ok()?;
    let value: serde_json::Value = serde_json::from_str(&body).ok()?;
    let real = real_path(file);
    if value.get("path")?.as_str()? != real.to_string_lossy() {
        return None;
    }
    value.get("text")?.as_str().map(str::to_owned)
}

pub fn drop_draft(data_dir: &Path, file: &Path) {
    let _ = fs::remove_file(draft_path(data_dir, file));
}

#[cfg(test)]
#[path = "file_edit_tests.rs"]
mod tests;
