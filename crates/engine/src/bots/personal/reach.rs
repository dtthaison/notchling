use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::home::{hex, write_atomic};

pub const KEEP_MS: i64 = 86_400_000;
pub const MAX_RETURN: u64 = 200 * 1024 * 1024;
pub const MAX_FILES: usize = 64;
pub const CHUNK: u64 = 256 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pin {
    pub node: String,
    pub set_ms: i64,
}

pub fn pin_path(data: &Path, organization: &str, bot: &str) -> PathBuf {
    data.join("bots")
        .join("reach")
        .join(organization)
        .join(format!("{bot}.json"))
}

pub fn load_pin(path: &Path) -> Option<Pin> {
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn save_pin(path: &Path, pin: Option<&Pin>) -> io::Result<()> {
    match pin {
        Some(pin) => write_atomic(path, &serde_json::to_vec(pin).map_err(io::Error::other)?),
        None => match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub id: String,
    pub online: bool,
    pub home: bool,
    pub marked: bool,
}

pub fn check_pin(node: &str, members: &[Member]) -> Result<(), &'static str> {
    let member = members.iter().find(|m| m.id == node).ok_or("no_machine")?;
    if member.home {
        return Err("this_mac");
    }
    if !member.marked {
        return Err("not_marked");
    }
    Ok(())
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    pub pinned: Option<String>,
    pub node: Option<String>,
    pub fallback: Option<&'static str>,
}

pub fn place(pin: Option<&Pin>, members: &[Member]) -> Place {
    let Some(pin) = pin else {
        return Place::default();
    };
    let fallback = match members.iter().find(|m| m.id == pin.node) {
        None => Some("not_member"),
        Some(m) if m.home => Some("this_mac"),
        Some(m) if !m.marked => Some("not_marked"),
        Some(m) if !m.online => Some("offline"),
        Some(_) => None,
    };
    Place {
        pinned: Some(pin.node.clone()),
        node: fallback.is_none().then(|| pin.node.clone()),
        fallback,
    }
}

pub fn valid_run(run: &str) -> bool {
    !run.is_empty()
        && run.len() <= 96
        && !run.starts_with('.')
        && run
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
        && !run.contains("..")
}

fn valid_sha(sha: &str) -> bool {
    sha.len() == 64
        && sha
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && !name.starts_with('.')
        && !name.contains(['/', '\\', '\0'])
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Kept {
    pub name: String,
    pub sha256: String,
    pub size: u64,
    pub kept_ms: i64,
}

pub struct Outbox {
    root: PathBuf,
}

impl Outbox {
    pub fn new(root: PathBuf) -> Outbox {
        Outbox { root }
    }

    fn dir(&self, run: &str) -> Result<PathBuf, &'static str> {
        valid_run(run)
            .then(|| self.root.join(run.replace(':', "_")))
            .ok_or("bad_run")
    }

    pub fn keep(
        &self,
        run: &str,
        name: &str,
        bytes: &[u8],
        now: i64,
    ) -> Result<Kept, &'static str> {
        let dir = self.dir(run)?;
        if !valid_name(name) {
            return Err("bad_name");
        }
        if bytes.len() as u64 > MAX_RETURN {
            return Err("too_big");
        }
        if self.list(run).len() >= MAX_FILES {
            return Err("too_many");
        }
        let kept = Kept {
            name: name.to_string(),
            sha256: hex(&Sha256::digest(bytes)),
            size: bytes.len() as u64,
            kept_ms: now,
        };
        let meta = serde_json::to_vec(&kept).map_err(|_| "write_failed")?;
        write_atomic(&dir.join(format!("{}.bin", kept.sha256)), bytes)
            .map_err(|_| "write_failed")?;
        write_atomic(&dir.join(format!("{}.json", kept.sha256)), &meta)
            .map_err(|_| "write_failed")?;
        Ok(kept)
    }

    pub fn list(&self, run: &str) -> Vec<Kept> {
        let Ok(dir) = self.dir(run) else {
            return Vec::new();
        };
        let mut kept: Vec<Kept> = fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| fs::read(e.path()).ok())
            .filter_map(|b| serde_json::from_slice::<Kept>(&b).ok())
            .filter(|k| valid_sha(&k.sha256))
            .collect();
        kept.sort_by(|a, b| a.name.cmp(&b.name).then(a.sha256.cmp(&b.sha256)));
        kept
    }

    pub fn chunk(&self, run: &str, sha: &str, from: u64) -> Result<Vec<u8>, &'static str> {
        let dir = self.dir(run)?;
        if !valid_sha(sha) {
            return Err("bad_sha");
        }
        let path = dir.join(format!("{sha}.bin"));
        let meta = fs::symlink_metadata(&path).map_err(|_| "not_found")?;
        if !meta.is_file() {
            return Err("not_found");
        }
        let bytes = fs::read(&path).map_err(|_| "not_found")?;
        let from = usize::try_from(from).map_err(|_| "bad_offset")?;
        if from > bytes.len() {
            return Err("bad_offset");
        }
        let end = bytes.len().min(from + CHUNK as usize);
        Ok(bytes[from..end].to_vec())
    }

    pub fn ack(&self, run: &str, sha: &str) -> bool {
        let Ok(dir) = self.dir(run) else {
            return false;
        };
        if !valid_sha(sha) {
            return false;
        }
        let gone = fs::remove_file(dir.join(format!("{sha}.bin"))).is_ok();
        let _ = fs::remove_file(dir.join(format!("{sha}.json")));
        if fs::read_dir(&dir).is_ok_and(|mut d| d.next().is_none()) {
            let _ = fs::remove_dir(&dir);
        }
        gone
    }

    pub fn sweep(&self, now: i64) -> Vec<(String, Kept)> {
        let mut dropped = Vec::new();
        let runs: Vec<String> = fs::read_dir(&self.root)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| e.file_name().to_str().map(str::to_string))
            .collect();
        for run in runs {
            for kept in self.list(&run) {
                if now - kept.kept_ms >= KEEP_MS {
                    self.ack(&run, &kept.sha256);
                    dropped.push((run.clone(), kept));
                }
            }
        }
        dropped
    }
}

pub fn take_home(
    kept: &Kept,
    mut fetch: impl FnMut(u64) -> Result<Vec<u8>, &'static str>,
) -> Result<Vec<u8>, &'static str> {
    if !valid_sha(&kept.sha256) || !valid_name(&kept.name) {
        return Err("bad_files");
    }
    if kept.size > MAX_RETURN {
        return Err("too_big");
    }
    let mut bytes = Vec::new();
    while (bytes.len() as u64) < kept.size {
        let chunk = fetch(bytes.len() as u64)?;
        if chunk.is_empty() || bytes.len() as u64 + chunk.len() as u64 > kept.size {
            return Err("bad_files");
        }
        bytes.extend_from_slice(&chunk);
    }
    if hex(&Sha256::digest(&bytes)) != kept.sha256 {
        return Err("hash_mismatch");
    }
    Ok(bytes)
}

pub fn made_files(out: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<(String, Vec<u8>)> = fs::read_dir(out)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_string();
            valid_name(&name).then_some(name)
        })
        .filter_map(|name| {
            let meta = fs::symlink_metadata(out.join(&name)).ok()?;
            (meta.is_file() && meta.len() <= MAX_RETURN)
                .then(|| fs::read(out.join(&name)).ok().map(|b| (name, b)))
                .flatten()
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files.truncate(MAX_FILES);
    files
}

pub fn bucket(organization: &str, bot: &str) -> String {
    format!("{organization}.{bot}")
}

pub fn event_json(event: &super::turns::BrainEvent) -> serde_json::Value {
    use super::turns::BrainEvent as E;
    use serde_json::json;
    match event {
        E::Accepted { session } => json!({"kind": "accepted", "session": session}),
        E::Activity => json!({"kind": "activity"}),
        E::Text(text) => json!({"kind": "text", "text": text}),
        E::Limit { reset_at } => json!({"kind": "limit", "resetAt": reset_at}),
        E::Usage { context_tokens } => json!({"kind": "usage", "tokens": context_tokens}),
        E::Refused { reason } => json!({"kind": "refused", "reason": reason}),
        E::Lost => json!({"kind": "lost"}),
        E::Done => json!({"kind": "done"}),
        E::Failed { reason } => json!({"kind": "failed", "reason": reason}),
    }
}

pub fn event_of(value: &serde_json::Value) -> Option<super::turns::BrainEvent> {
    use super::turns::BrainEvent as E;
    let text = |key: &str| value.get(key).and_then(|v| v.as_str()).map(str::to_string);
    Some(match value.get("kind")?.as_str()? {
        "accepted" => E::Accepted {
            session: text("session"),
        },
        "activity" => E::Activity,
        "text" => E::Text(text("text")?),
        "limit" => E::Limit {
            reset_at: value.get("resetAt").and_then(|v| v.as_i64()),
        },
        "usage" => E::Usage {
            context_tokens: value.get("tokens")?.as_u64()?,
        },
        "refused" => E::Refused {
            reason: text("reason")?,
        },
        "lost" => E::Lost,
        "done" => E::Done,
        "failed" => E::Failed {
            reason: text("reason")?,
        },
        _ => return None,
    })
}

pub fn ends(event: &super::turns::BrainEvent) -> bool {
    use super::turns::BrainEvent as E;
    matches!(
        event,
        E::Limit { .. } | E::Refused { .. } | E::Lost | E::Done | E::Failed { .. }
    )
}

pub fn staged_path(root: &Path, rel: &str) -> Option<PathBuf> {
    let path = Path::new(rel);
    let plain = !rel.is_empty()
        && path
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
    plain.then(|| root.join(path))
}
