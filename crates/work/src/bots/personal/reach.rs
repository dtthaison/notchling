use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::home::{hex, write_atomic};
use super::taint::RunMarks;

pub const KEEP_MS: i64 = 86_400_000;
pub const MAX_RETURN: u64 = 200 * 1024 * 1024;
pub const MAX_FILES: usize = 64;
pub const CHUNK: u64 = 256 * 1024;
pub const MIN_CHUNK: u64 = 64 * 1024;
pub const MAX_TOTAL: u64 = 1024 * 1024 * 1024;
pub const MAX_STAGED_BYTES: u64 = 8 * 1024 * 1024;
pub const NOTE_KEEP_MS: i64 = 7 * KEEP_MS;
const NOTE_MAX: usize = 32;
pub const TEMP_KEEP_MS: i64 = 3_600_000;
pub const OWED_BACKOFF_MS: i64 = 3_600_000;
pub const OWED_BACKOFF_MAX_MS: i64 = KEEP_MS;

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private: Option<bool>,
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
        let kept = Kept {
            name: name.to_string(),
            sha256: hex(&Sha256::digest(bytes)),
            size: bytes.len() as u64,
            kept_ms: now,
            private: None,
        };
        let meta = serde_json::to_vec(&kept).map_err(|_| "write_failed")?;
        write_atomic(&dir.join(format!("{}.bin", kept.sha256)), bytes)
            .map_err(|_| "write_failed")?;
        write_atomic(&dir.join(format!("{}.json", kept.sha256)), &meta)
            .map_err(|_| "write_failed")?;
        Ok(kept)
    }

    pub fn keep_file(
        &self,
        run: &str,
        name: &str,
        src: &Path,
        now: i64,
        private: bool,
    ) -> Result<Kept, &'static str> {
        let dir = self.dir(run)?;
        if !valid_name(name) {
            return Err("bad_name");
        }
        let meta = fs::symlink_metadata(src).map_err(|_| "not_found")?;
        if !meta.is_file() {
            return Err("not_found");
        }
        if meta.len() > MAX_RETURN {
            return Err("too_big");
        }
        fs::create_dir_all(&dir).map_err(|_| "write_failed")?;
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = dir.join(format!(".in-{}-{n}", std::process::id()));
        let copied = copy_hashed(src, &tmp);
        let (sha, size) = match copied {
            Ok(done) => done,
            Err(reason) => {
                let _ = fs::remove_file(&tmp);
                return Err(reason);
            }
        };
        let kept = Kept {
            name: name.to_string(),
            sha256: sha,
            size,
            kept_ms: now,
            private: Some(private),
        };
        let meta = serde_json::to_vec(&kept).map_err(|_| "write_failed")?;
        fs::rename(&tmp, dir.join(format!("{}.bin", kept.sha256))).map_err(|_| {
            let _ = fs::remove_file(&tmp);
            "write_failed"
        })?;
        write_atomic(&dir.join(format!("{}.json", kept.sha256)), &meta)
            .map_err(|_| "write_failed")?;
        Ok(kept)
    }

    pub fn waiting(&self, run: &str) -> Vec<Kept> {
        let dir = self.dir(run).ok();
        let mut kept: Vec<(u32, Kept)> = self
            .list(run)
            .into_iter()
            .map(|k| (dir.as_deref().map_or(0, |d| tries_of(d, &k.sha256)), k))
            .collect();
        kept.sort_by(|(at, a), (bt, b)| {
            at.cmp(bt)
                .then(a.kept_ms.cmp(&b.kept_ms))
                .then(a.name.cmp(&b.name))
                .then(a.sha256.cmp(&b.sha256))
        });
        kept.truncate(MAX_FILES);
        kept.into_iter().map(|(_, k)| k).collect()
    }

    pub fn tries(&self, run: &str, sha: &str) -> u32 {
        match self.dir(run) {
            Ok(dir) if valid_sha(sha) => tries_of(&dir, sha),
            _ => 0,
        }
    }

    fn dropped_path(&self, run: &str) -> Result<PathBuf, &'static str> {
        valid_run(run)
            .then(|| {
                self.root
                    .join(format!("{}.dropped.json", run.replace(':', "_")))
            })
            .ok_or("bad_run")
    }

    pub fn take_dropped(&self, run: &str) -> Vec<String> {
        let Ok(path) = self.dropped_path(run) else {
            return Vec::new();
        };
        let names: Vec<String> = fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let _ = fs::remove_file(&path);
        names
    }

    fn note_dropped(&self, run: &str, name: &str) {
        let Ok(path) = self.dropped_path(run) else {
            return;
        };
        let mut names: Vec<String> = fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        names.push(name.to_string());
        let from = names.len().saturating_sub(NOTE_MAX);
        if let Ok(bytes) = serde_json::to_vec(&names[from..]) {
            let _ = write_atomic(&path, &bytes);
        }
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
        if from > meta.len() {
            return Err("bad_offset");
        }
        let mut file = fs::File::open(&path).map_err(|_| "not_found")?;
        if from == 0 {
            let tries = tries_of(&dir, sha).saturating_add(1);
            let _ = write_atomic(
                &dir.join(format!("{sha}.tries")),
                tries.to_string().as_bytes(),
            );
        }
        file.seek(SeekFrom::Start(from)).map_err(|_| "bad_offset")?;
        let mut bytes = Vec::new();
        file.take(CHUNK)
            .read_to_end(&mut bytes)
            .map_err(|_| "not_found")?;
        Ok(bytes)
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
        let _ = fs::remove_file(dir.join(format!("{sha}.tries")));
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
            self.sweep_temps(&run, now);
            for kept in self.list(&run) {
                if now - kept.kept_ms >= KEEP_MS {
                    self.ack(&run, &kept.sha256);
                    self.note_dropped(&run, &kept.name);
                    dropped.push((run.clone(), kept));
                }
            }
        }
        dropped
    }

    fn sweep_temps(&self, run: &str, now: i64) {
        let dir = self.root.join(run);
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let named = entry
                .file_name()
                .to_str()
                .is_some_and(|n| n.starts_with(".in-"));
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let at = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis() as i64);
            if named && meta.is_file() && now - at >= TEMP_KEEP_MS {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

fn tries_of(dir: &Path, sha: &str) -> u32 {
    fs::read_to_string(dir.join(format!("{sha}.tries")))
        .ok()
        .and_then(|t| t.trim().parse().ok())
        .unwrap_or(0)
}

fn copy_hashed(src: &Path, to: &Path) -> Result<(String, u64), &'static str> {
    let mut from = fs::File::open(src).map_err(|_| "not_found")?;
    let mut out = fs::File::create(to).map_err(|_| "write_failed")?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let n = from.read(&mut buf).map_err(|_| "not_found")?;
        if n == 0 {
            break;
        }
        size += n as u64;
        if size > MAX_RETURN {
            return Err("too_big");
        }
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(|_| "write_failed")?;
    }
    out.sync_all().map_err(|_| "write_failed")?;
    Ok((hex(&hasher.finalize()), size))
}

pub fn take_home(
    kept: &Kept,
    deadline: Instant,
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
        if Instant::now() >= deadline {
            return Err("too_slow");
        }
        let chunk = fetch(bytes.len() as u64)?;
        let got = bytes.len() as u64 + chunk.len() as u64;
        if chunk.is_empty() || got > kept.size {
            return Err("bad_files");
        }
        if (chunk.len() as u64) < MIN_CHUNK && got < kept.size {
            return Err("bad_files");
        }
        bytes.extend_from_slice(&chunk);
    }
    if hex(&Sha256::digest(&bytes)) != kept.sha256 {
        return Err("hash_mismatch");
    }
    Ok(bytes)
}

pub fn first_within(files: Vec<Kept>) -> Result<Vec<Kept>, &'static str> {
    if files.len() > MAX_FILES {
        return Err("too_many");
    }
    let mut total = 0u64;
    Ok(files
        .into_iter()
        .take_while(|k| {
            total = total.saturating_add(k.size);
            total <= MAX_TOTAL
        })
        .collect())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
}

pub fn made_files(out: &Path) -> Vec<Made> {
    let mut files: Vec<Made> = fs::read_dir(out)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_string();
            valid_name(&name).then_some(name)
        })
        .filter_map(|name| {
            let path = out.join(&name);
            let meta = fs::symlink_metadata(&path).ok()?;
            (meta.is_file() && meta.len() <= MAX_RETURN).then_some(Made {
                name,
                path,
                size: meta.len(),
            })
        })
        .collect();
    files.sort_by(|a, b| a.name.cmp(&b.name));
    files.truncate(MAX_FILES);
    let mut total = 0u64;
    files.retain(|m| {
        let fits = total + m.size <= MAX_TOTAL;
        if fits {
            total += m.size;
        }
        fits
    });
    files
}

pub fn bucket(organization: &str, bot: &str) -> String {
    let digest = Sha256::digest(format!("{organization}\n{bot}").as_bytes());
    format!("b{}", hex(&digest))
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
        E::Marks(marks) => json!({"kind": "marks", "marks": marks}),
    }
}

pub fn told_marks(marks: &serde_json::Value) -> RunMarks {
    serde_json::from_value(marks.clone()).unwrap_or(RunMarks::GUARDED)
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
        "marks" => E::Marks(told_marks(&value["marks"])),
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Staged {
    Dir(PathBuf),
    File(PathBuf),
}

pub fn staged_path(root: &Path, rel: &str) -> Option<Staged> {
    if rel.ends_with('@') {
        return None;
    }
    let (rel, dir) = match rel.strip_suffix('/') {
        Some(rel) => (rel, true),
        None => (rel, false),
    };
    let path = Path::new(rel);
    let plain = !rel.is_empty()
        && !rel.ends_with('/')
        && path
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
    if !plain {
        return None;
    }
    let path = root.join(path);
    Some(if dir {
        Staged::Dir(path)
    } else {
        Staged::File(path)
    })
}

pub fn to_stage(entries: Vec<(String, Vec<u8>)>) -> Result<Vec<(String, Vec<u8>)>, &'static str> {
    if entries.iter().any(|(path, _)| path.ends_with('@')) {
        return Err("symlink");
    }
    let total: u64 = entries.iter().map(|(_, bytes)| bytes.len() as u64).sum();
    if total > MAX_STAGED_BYTES {
        return Err("too_big");
    }
    Ok(entries)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteFile {
    pub name: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub reason: String,
    pub node: String,
    pub at_ms: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FellBack {
    pub node: String,
    pub reason: String,
    pub at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Notes {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owed: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed: Vec<NoteFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dropped: Vec<NoteFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fell_back: Option<FellBack>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub tries: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

pub fn notes_path(data: &Path, organization: &str, bot: &str) -> PathBuf {
    data.join("bots")
        .join("reach")
        .join(organization)
        .join("notes")
        .join(format!("{bot}.json"))
}

pub fn load_notes(path: &Path) -> Notes {
    fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save_notes(path: &Path, notes: &Notes) -> io::Result<()> {
    if notes.is_empty() {
        return match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    write_atomic(path, &serde_json::to_vec(notes).map_err(io::Error::other)?)
}

impl Notes {
    pub fn is_empty(&self) -> bool {
        self.owed.is_none()
            && self.failed.is_empty()
            && self.dropped.is_empty()
            && self.fell_back.is_none()
    }

    pub fn owe(&mut self, node: &str, now: i64) {
        if self.owed.as_deref() != Some(node) {
            self.tries = 0;
        }
        self.owed = Some(node.to_string());
        self.tries = self.tries.saturating_add(1);
        let wait = match self.tries {
            0 | 1 => 0,
            n => OWED_BACKOFF_MS
                .saturating_mul(1i64 << (n - 2).min(16))
                .min(OWED_BACKOFF_MAX_MS),
        };
        self.retry_ms = Some(now.saturating_add(wait));
    }

    pub fn settle(&mut self) {
        self.owed = None;
        self.retry_ms = None;
        self.tries = 0;
    }

    pub fn due(&self, now: i64) -> Option<&str> {
        let node = self.owed.as_deref()?;
        self.retry_ms.is_none_or(|at| now >= at).then_some(node)
    }

    pub fn failed(&mut self, file: NoteFile) {
        self.failed.retain(|f| f.sha256 != file.sha256);
        self.failed.push(file);
        let from = self.failed.len().saturating_sub(NOTE_MAX);
        self.failed.drain(..from);
    }

    pub fn stored(&mut self, sha: &str) {
        self.failed.retain(|f| f.sha256 != sha);
    }

    pub fn dropped(&mut self, names: &[String], node: &str, now: i64) {
        let gone: Vec<String> = self
            .failed
            .iter()
            .filter(|f| names.contains(&f.name))
            .map(|f| f.sha256.clone())
            .collect();
        self.failed.retain(|f| !gone.contains(&f.sha256));
        self.dropped.extend(names.iter().map(|name| NoteFile {
            name: name.clone(),
            node: node.to_string(),
            at_ms: now,
            ..NoteFile::default()
        }));
        let from = self.dropped.len().saturating_sub(NOTE_MAX);
        self.dropped.drain(..from);
    }

    pub fn prune(&mut self, now: i64) {
        self.failed.retain(|f| now - f.at_ms < NOTE_KEEP_MS);
        self.dropped.retain(|f| now - f.at_ms < NOTE_KEEP_MS);
        if self
            .fell_back
            .as_ref()
            .is_some_and(|f| now - f.at_ms >= NOTE_KEEP_MS)
        {
            self.fell_back = None;
        }
    }
}
