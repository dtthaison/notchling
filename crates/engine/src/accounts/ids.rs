use crate::bridge::net::crypto::{hex, random_bytes};
use crate::cost_profile::safe::publish_new;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

pub const KEY_FILE: &str = "account-id.key";
const KEY_LEN: usize = 32;

pub fn is_hex_id(text: &str, prefix: &str) -> bool {
    text.strip_prefix(prefix).is_some_and(|rest| {
        rest.len() == 16 && rest.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'))
    })
}

pub struct AccountIds {
    path: PathBuf,
    key: OnceLock<Option<[u8; KEY_LEN]>>,
}

impl AccountIds {
    pub fn in_dir(dir: &Path) -> AccountIds {
        AccountIds {
            path: dir.join(KEY_FILE),
            key: OnceLock::new(),
        }
    }

    pub fn kept_in(dir: &Path) -> Option<AccountIds> {
        let path = dir.join(KEY_FILE);
        let key = OnceLock::from(Some(read_key(&path)?));
        Some(AccountIds { path, key })
    }

    pub fn id(&self, provider: &str, raw: &str) -> Option<String> {
        self.tagged("acct", provider, raw)
    }

    pub fn lane(&self, name: &str) -> Option<String> {
        self.tagged("lane", "lane", name)
    }

    fn tagged(&self, prefix: &str, scope: &str, raw: &str) -> Option<String> {
        let key = (*self.key.get_or_init(|| load_or_create(&self.path)))?;
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&key).ok()?;
        mac.update(scope.as_bytes());
        mac.update(&[0u8]);
        mac.update(raw.as_bytes());
        let tag = mac.finalize().into_bytes();
        Some(format!("{prefix}-{}", hex(&tag[..8])))
    }
}

fn read_key(path: &Path) -> Option<[u8; KEY_LEN]> {
    if !fs::symlink_metadata(path).ok()?.file_type().is_file() {
        return None;
    }
    <[u8; KEY_LEN]>::try_from(fs::read(path).ok()?).ok()
}

fn load_or_create(path: &Path) -> Option<[u8; KEY_LEN]> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(key) = read_key(path) {
        return Some(key);
    }
    let key = <[u8; KEY_LEN]>::try_from(random_bytes(KEY_LEN).ok()?).ok()?;
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let _ = publish_new(path, &key);
    if read_key(path).is_none() && fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
        let _ = fs::remove_file(path);
        let _ = publish_new(path, &key);
    }
    Some(read_key(path).unwrap_or(key))
}

#[cfg(test)]
#[path = "ids_tests.rs"]
mod tests;
