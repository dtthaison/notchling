use super::{auth_path, lock, login, CodexStore};
use crate::accounts::chunked::{rotate_codex, Plain};
use crate::delegate::options::Tool;
use crate::delegate::quota_switch::try_gate;
use base64::{engine::general_purpose::STANDARD, Engine};
use notchling_platform::files::{ensure_private_dir, write_private_no_follow};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

pub fn home(state: &Path, account: &str) -> Option<PathBuf> {
    if account.is_empty()
        || !account
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return None;
    }
    let root = state.join("codex-delegates");
    let dir = root.join(account);
    for path in [state, &root, &dir] {
        ensure_private_dir(path).ok()?;
        if !fs::symlink_metadata(path).ok()?.is_dir() {
            return None;
        }
    }
    Some(dir)
}

pub fn request(dir: &Path, finish: bool) -> bool {
    let action = if finish { "finish" } else { "prepare" };
    write_private_no_follow(&dir.join("delegate.request"), action.as_bytes()).is_ok()
}

fn read_file(path: &Path) -> Option<Vec<u8>> {
    fs::symlink_metadata(path)
        .ok()?
        .is_file()
        .then(|| fs::read(path).ok())?
}

fn copy_settings(shared: &Path, private: &Path) -> Option<()> {
    for name in ["config.toml", "models_cache.json"] {
        let to = private.join(name);
        match fs::read(shared.join(name)) {
            Ok(data) => write_private_no_follow(&to, &data).ok()?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if let Err(e) = fs::remove_file(to) {
                    if e.kind() != std::io::ErrorKind::NotFound {
                        return None;
                    }
                }
            }
            Err(_) => return None,
        }
    }
    Some(())
}

fn renewed(before: &[u8], after: &[u8]) -> Option<bool> {
    let old: Value = serde_json::from_slice(before).ok()?;
    let new: Value = serde_json::from_slice(after).ok()?;
    let refresh = new["tokens"]["refresh_token"]
        .as_str()
        .filter(|s| !s.is_empty())?;
    Some(
        old["tokens"]["refresh_token"] != refresh
            || (!new["last_refresh"].is_null() && old["last_refresh"] != new["last_refresh"]),
    )
}

impl CodexStore {
    pub fn delegate_request(&self, id: &str, account: &str, action: &str) -> Option<()> {
        let dir = home(&self.paths.state_dir, account)?;
        let request = dir.join("delegate.request");
        if read_file(&request)? != action.as_bytes()
            || !matches!(
                try_gate(&dir, Tool::Codex, true),
                Err(fs::TryLockError::WouldBlock)
            )
        {
            return None;
        }
        fs::remove_file(request).ok()?;
        match action {
            "prepare" => self.prepare_delegate(id, account),
            "finish" => self.finish_delegate(id, account),
            _ => None,
        }
    }

    pub(crate) fn prepare_delegate(&self, id: &str, account: &str) -> Option<()> {
        let _op = lock(&self.op);
        let shared = &self.paths.home;
        if lock(&self.inner).active.as_deref() == Some(id)
            || login::identity(&fs::read(auth_path(shared)).ok()?)?.id == id
        {
            return None;
        }
        let dir = home(&self.paths.state_dir, account)?;
        if dir.canonicalize().ok()? == shared.canonicalize().ok()? {
            return None;
        }
        let mut saved = self.saved(id)?;
        if login::identity(&saved)?.id != id {
            return None;
        }
        let marker = dir.join("login.sha256");
        if read_file(&marker).as_deref() == Some(Sha256::digest(&saved).as_slice()) {
            saved = self.save_rotation(id, &dir, saved)?;
        }
        copy_settings(shared, &dir)?;
        write_private_no_follow(&auth_path(&dir), &saved).ok()?;
        write_private_no_follow(&marker, &Sha256::digest(&saved)).ok()?;
        Some(())
    }

    pub(crate) fn finish_delegate(&self, id: &str, account: &str) -> Option<()> {
        let _op = lock(&self.op);
        let dir = home(&self.paths.state_dir, account)?;
        let saved = self.saved(id)?;
        let marker = dir.join("login.sha256");
        if read_file(&marker)? != Sha256::digest(&saved).as_slice() {
            return None;
        }
        self.save_rotation(id, &dir, saved)?;
        fs::remove_file(marker).ok()?;
        fs::remove_file(auth_path(&dir)).ok()
    }

    fn save_rotation(&self, id: &str, dir: &Path, saved: Vec<u8>) -> Option<Vec<u8>> {
        let after = read_file(&auth_path(dir))?;
        if saved == after {
            return Some(saved);
        }
        if login::identity(&after)?.id != id {
            return None;
        }
        if !renewed(&saved, &after)? {
            return Some(saved);
        }
        rotate_codex(
            &Plain(self.deps.keychain.as_ref()),
            id,
            &STANDARD.encode(&after),
        )
        .ok()?;
        lock(&self.inner).fetched.remove(id);
        Some(after)
    }
}
