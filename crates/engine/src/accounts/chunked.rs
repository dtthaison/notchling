use super::generic_password::Keychain;
use super::keychain::{add_line, KeychainError};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use sha2::{Digest, Sha256};

pub const HEADER: &str = "notchling-chunks:v1:";
const ALTERNATE: &str = "notchling-chunks:v2:";
pub const OWN_SERVICES: [&str; 3] = [
    "Notchling Accounts",
    "Notchling Codex",
    "Notchling Antigravity",
];
pub const PART_BYTES: usize = 1050;
pub const MAX_PARTS: usize = 64;

pub fn is_own(service: &str) -> bool {
    OWN_SERVICES.contains(&service)
}

pub fn part_name(account: &str, i: usize) -> String {
    format!("{account}#{i}")
}

pub trait Items {
    fn get(&self, service: &str, account: &str) -> Result<Option<String>, KeychainError>;
    fn put(&self, service: &str, account: &str, value: &str) -> Result<(), KeychainError>;
    fn remove(&self, service: &str, account: &str) -> Result<bool, KeychainError>;
}

pub struct Plain<'a>(pub &'a dyn Keychain);

impl Items for Plain<'_> {
    fn get(&self, service: &str, account: &str) -> Result<Option<String>, KeychainError> {
        Ok(self.0.read(service, account))
    }

    fn put(&self, service: &str, account: &str, value: &str) -> Result<(), KeychainError> {
        self.0.write(service, account, value)
    }

    fn remove(&self, service: &str, account: &str) -> Result<bool, KeychainError> {
        self.0.delete(service, account).map(|()| true)
    }
}

pub struct Checked<'a>(pub &'a dyn Keychain);

impl Items for Checked<'_> {
    fn get(&self, service: &str, account: &str) -> Result<Option<String>, KeychainError> {
        self.0.read_checked(service, account)
    }

    fn put(&self, service: &str, account: &str, value: &str) -> Result<(), KeychainError> {
        self.0.write(service, account, value)
    }

    fn remove(&self, service: &str, account: &str) -> Result<bool, KeychainError> {
        self.0.delete(service, account).map(|()| true)
    }
}

fn sha_hex(bytes: &[u8]) -> String {
    super::keychain::hex(&Sha256::digest(bytes))
}

fn parse_header(rest: &str) -> Option<(usize, &str)> {
    let (n, sha) = rest.split_once(':')?;
    let n: usize = n.parse().ok()?;
    let ok = (1..=MAX_PARTS).contains(&n)
        && sha.len() == 64
        && sha
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    ok.then_some((n, sha))
}

fn header<'a>(service: &str, text: &'a str) -> Option<(usize, &'a str)> {
    if service == crate::accounts::codex::store::SERVICE {
        if let Some(rest) = text.strip_prefix(ALTERNATE) {
            return Some((MAX_PARTS, rest));
        }
    }
    text.strip_prefix(HEADER).map(|rest| (0, rest))
}

fn parts_now(
    items: &dyn Items,
    service: &str,
    account: &str,
) -> Result<(usize, usize), KeychainError> {
    Ok(items
        .get(service, account)?
        .as_deref()
        .and_then(|t| header(service, t))
        .and_then(|(start, rest)| parse_header(rest).map(|(n, _)| (start, n)))
        .unwrap_or_default())
}

pub fn read(
    items: &dyn Items,
    service: &str,
    account: &str,
) -> Result<Option<String>, KeychainError> {
    let Some(text) = items.get(service, account)? else {
        return Ok(None);
    };
    if !is_own(service) {
        return Ok(Some(text));
    }
    let Some((start, rest)) = header(service, &text) else {
        return Ok(Some(text));
    };
    let (n, sha) = parse_header(rest).ok_or(KeychainError::Damaged)?;
    let mut bytes = Vec::new();
    for i in start..start + n {
        let part = items
            .get(service, &part_name(account, i))?
            .ok_or(KeychainError::Damaged)?;
        let data = STANDARD
            .decode(part.trim())
            .map_err(|_| KeychainError::Damaged)?;
        bytes.extend_from_slice(&data);
    }
    if sha_hex(&bytes) != sha {
        return Err(KeychainError::Damaged);
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| KeychainError::Damaged)
}

pub fn write(
    items: &dyn Items,
    service: &str,
    account: &str,
    value: &str,
) -> Result<(), KeychainError> {
    write_parts(items, service, account, value, false)
}

pub(super) fn rotate_codex(
    items: &dyn Items,
    account: &str,
    value: &str,
) -> Result<(), KeychainError> {
    write_parts(
        items,
        crate::accounts::codex::store::SERVICE,
        account,
        value,
        true,
    )
}

fn write_parts(
    items: &dyn Items,
    service: &str,
    account: &str,
    value: &str,
    rotate: bool,
) -> Result<(), KeychainError> {
    if !is_own(service) {
        return items.put(service, account, value);
    }
    let (old, before) = parts_now(items, service, account)?;
    let alternate = rotate && old == 0 && before > 0;
    let start = if alternate { MAX_PARTS } else { 0 };
    let one_item = header(service, value).is_none() && add_line(service, account, value).is_ok();
    let parts = if one_item {
        items.put(service, account, value)?;
        0
    } else {
        let chunks: Vec<&[u8]> = value.as_bytes().chunks(PART_BYTES).collect();
        if chunks.len() > MAX_PARTS {
            return Err(KeychainError::TooLong);
        }
        let prefix = if alternate { ALTERNATE } else { HEADER };
        let header = format!("{prefix}{}:{}", chunks.len(), sha_hex(value.as_bytes()));
        let written = chunks
            .iter()
            .enumerate()
            .try_for_each(|(i, chunk)| {
                items.put(
                    service,
                    &part_name(account, start + i),
                    &STANDARD.encode(chunk),
                )
            })
            .and_then(|()| items.put(service, account, &header));
        if let Err(e) = written {
            if start == old {
                return Err(e);
            }
            match parts_now(items, service, account) {
                Ok((named, _)) if named == old => {
                    let _ = remove_parts(items, service, account, start, 0, 0);
                    return Err(e);
                }
                Ok(_) => {}
                Err(_) => return Err(e),
            }
        }
        if start != old {
            let _ = remove_parts(items, service, account, start, chunks.len(), 0);
        }
        chunks.len()
    };
    if read(items, service, account)?.as_deref() != Some(value) {
        return Err(KeychainError::NotStored);
    }
    let _ = remove_parts(
        items,
        service,
        account,
        old,
        if old == start { parts } else { 0 },
        before,
    );
    Ok(())
}

pub fn delete(items: &dyn Items, service: &str, account: &str) -> Result<bool, KeychainError> {
    if !is_own(service) {
        return items.remove(service, account);
    }
    let (old, before) = parts_now(items, service, account)?;
    let mut parts = remove_parts(items, service, account, old, 0, before);
    if service == crate::accounts::codex::store::SERVICE {
        let other = remove_parts(items, service, account, MAX_PARTS - old, 0, 0);
        parts = parts.and(other);
    }
    parts?;
    items.remove(service, account)
}

fn remove_parts(
    items: &dyn Items,
    service: &str,
    account: &str,
    start: usize,
    from: usize,
    named: usize,
) -> Result<(), KeychainError> {
    let mut outcome = Ok(());
    for i in from..MAX_PARTS {
        let name = part_name(account, start + i);
        if i >= named {
            match items.get(service, &name) {
                Ok(Some(_)) => {}
                Ok(None) => break,
                Err(e) => return outcome.and(Err(e)),
            }
        }
        outcome = outcome.and(items.remove(service, &name).map(|_| ()));
    }
    outcome
}

#[cfg(test)]
#[path = "chunked_tests.rs"]
mod tests;
