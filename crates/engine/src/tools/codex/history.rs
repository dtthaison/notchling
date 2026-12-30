use super::children;
use super::list::{find_rollout, rollout_session};
use super::plan::valid_session_id;
use super::writer;
use crate::transcript::codex::goes_on_in;
use notchling_platform::files::ensure_private_dir;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageError {
    Missing,
    Symlink,
    Conflict,
    Locked,
    Io,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncBack {
    Clean,
    Updated,
    Unchanged,
    Conflict,
    Deferred,
    Io,
}

#[derive(Clone, Debug)]
pub struct StagedSession {
    pub shared_home: PathBuf,
    pub lane_home: PathBuf,
    pub session: String,
    pub shared_file: PathBuf,
    pub lane_file: PathBuf,
    pub base_len: u64,
    pub base_hash: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FileStat {
    pub(super) len: u64,
    mtime: Option<SystemTime>,
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
}

impl FileStat {
    fn from_meta(meta: &fs::Metadata) -> Self {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            Self {
                len: meta.len(),
                mtime: meta.modified().ok(),
                dev: meta.dev(),
                ino: meta.ino(),
            }
        }
        #[cfg(not(unix))]
        {
            Self {
                len: meta.len(),
                mtime: meta.modified().ok(),
            }
        }
    }

    pub(super) fn same_file(&self, other: &FileStat) -> bool {
        #[cfg(unix)]
        {
            (self.dev, self.ino) == (other.dev, other.ino)
        }
        #[cfg(not(unix))]
        {
            let _ = other;
            true
        }
    }
}

enum Reconcile {
    SameAsBase,
    SharedSameOrNewer,
    Updated,
    Conflict,
    Io,
}

#[cfg(test)]
thread_local! {
    pub(crate) static OPENED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) fn open_read_no_follow(path: &Path) -> Result<File, StageError> {
    #[cfg(test)]
    OPENED.with(|opened| opened.set(opened.get() + 1));
    let meta = fs::symlink_metadata(path).map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            StageError::Missing
        } else {
            StageError::Io
        }
    })?;
    if meta.file_type().is_symlink() {
        return Err(StageError::Symlink);
    }
    if !meta.is_file() {
        return Err(StageError::Io);
    }
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    options.open(path).map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            StageError::Missing
        } else {
            StageError::Io
        }
    })
}

pub(super) fn stat_no_follow(path: &Path) -> Result<FileStat, StageError> {
    let meta = fs::symlink_metadata(path).map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            StageError::Missing
        } else {
            StageError::Io
        }
    })?;
    if meta.file_type().is_symlink() {
        return Err(StageError::Symlink);
    }
    if !meta.is_file() {
        return Err(StageError::Io);
    }
    Ok(FileStat::from_meta(&meta))
}

struct FileStamp {
    len: u64,
    hash: [u8; 32],
    prefix: Option<[u8; 32]>,
    stat: FileStat,
}

fn stamp_with_prefix(path: &Path, prefix_len: u64) -> Result<FileStamp, StageError> {
    let mut file = open_read_no_follow(path)?;
    let stat = FileStat::from_meta(&file.metadata().map_err(|_| StageError::Io)?);
    let mut hasher = Sha256::new();
    let mut prefix_hash = if prefix_len == 0 {
        Some(hasher.clone().finalize().into())
    } else {
        None
    };
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = file.read(&mut buf).map_err(|_| StageError::Io)?;
        if n == 0 {
            break;
        }
        let chunk = n as u64;
        if prefix_hash.is_none() && total.saturating_add(chunk) >= prefix_len {
            let take = usize::try_from(prefix_len.saturating_sub(total)).unwrap_or(n);
            hasher.update(&buf[..take]);
            prefix_hash = Some(hasher.clone().finalize().into());
            if take < n {
                hasher.update(&buf[take..n]);
            }
        } else {
            hasher.update(&buf[..n]);
        }
        total = total.saturating_add(chunk);
    }
    Ok(FileStamp {
        len: total,
        hash: hasher.finalize().into(),
        prefix: prefix_hash,
        stat,
    })
}

fn file_stamp_with_stat(path: &Path) -> Result<(u64, [u8; 32], FileStat), StageError> {
    let stamp = stamp_with_prefix(path, 0)?;
    Ok((stamp.len, stamp.hash, stamp.stat))
}

fn prefix_matches(path: &Path, len: u64, hash: [u8; 32]) -> Result<bool, StageError> {
    let mut file = open_read_no_follow(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut remaining = len;
    while remaining > 0 {
        let want = usize::try_from(remaining.min(buf.len() as u64)).unwrap_or(buf.len());
        let n = file.read(&mut buf[..want]).map_err(|_| StageError::Io)?;
        if n == 0 {
            return Ok(false);
        }
        hasher.update(&buf[..n]);
        remaining -= n as u64;
    }
    let digest: [u8; 32] = hasher.finalize().into();
    Ok(digest == hash)
}

fn check_no_symlink_components(base: &Path, rel: &Path) -> Result<(), StageError> {
    let mut cur = base.to_path_buf();
    for component in rel.components() {
        let Component::Normal(part) = component else {
            return Err(StageError::Io);
        };
        cur.push(part);
        match fs::symlink_metadata(&cur) {
            Ok(meta) if meta.file_type().is_symlink() => return Err(StageError::Symlink),
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return Err(StageError::Io),
        }
    }
    Ok(())
}

fn ensure_subdirs_no_follow(base: &Path, rel: &Path) -> Result<(), StageError> {
    let Some(parent) = rel.parent() else {
        return Ok(());
    };
    let mut cur = base.to_path_buf();
    for component in parent.components() {
        let Component::Normal(part) = component else {
            return Err(StageError::Io);
        };
        cur.push(part);
        match fs::symlink_metadata(&cur) {
            Ok(meta) if meta.file_type().is_symlink() => return Err(StageError::Symlink),
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(StageError::Io),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                ensure_private_dir(&cur).map_err(|_| StageError::Io)?;
            }
            Err(_) => return Err(StageError::Io),
        }
    }
    Ok(())
}

fn temp_beside(dst: &Path) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::SeqCst);
    let nanos = SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let name = dst
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    dst.with_file_name(format!(
        ".{name}.nl-{}-{seq}-{nanos}.tmp",
        std::process::id()
    ))
}

fn remove_old_temps(target: &Path) {
    let (Some(dir), Some(name)) = (target.parent(), target.file_name().and_then(|n| n.to_str()))
    else {
        return;
    };
    let prefix = format!(".{name}.nl-");
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let entry_name = entry.file_name();
        let Some(text) = entry_name.to_str() else {
            continue;
        };
        if text.starts_with(&prefix) && text.ends_with(".tmp") {
            let path = entry.path();
            if fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file()) {
                let _ = fs::remove_file(&path);
            }
        }
    }
}

fn open_temp_new(temp: &Path) -> Result<File, StageError> {
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    options.open(temp).map_err(|_| StageError::Io)
}

fn copy_to_temp_hashed(
    src: &Path,
    dst: &Path,
    hash: bool,
) -> Result<(PathBuf, u64, [u8; 32], FileStat), StageError> {
    let mut input = open_read_no_follow(src)?;
    let stat = FileStat::from_meta(&input.metadata().map_err(|_| StageError::Io)?);
    let temp = temp_beside(dst);
    let mut output = open_temp_new(&temp)?;
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    let result = (|| -> io::Result<()> {
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            if hash {
                hasher.update(&buf[..n]);
            }
            output.write_all(&buf[..n])?;
            total = total.saturating_add(n as u64);
        }
        if let Some(written) = stat.mtime {
            let _ = output.set_modified(written);
        }
        output.sync_all()
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
        return Err(StageError::Io);
    }
    let digest = if hash {
        hasher.finalize().into()
    } else {
        [0u8; 32]
    };
    Ok((temp, total, digest, stat))
}

fn told_of_copy(src: &Path, dst: &Path) {
    goes_on_in(&src.to_string_lossy(), &dst.to_string_lossy());
}

fn copy_and_hash_atomic(src: &Path, dst: &Path) -> Result<(u64, [u8; 32]), StageError> {
    if let Ok(meta) = fs::symlink_metadata(dst) {
        if meta.file_type().is_symlink() {
            return Err(StageError::Symlink);
        }
    }
    let (temp, len, digest, _) = copy_to_temp_hashed(src, dst, true)?;
    if fs::rename(&temp, dst).is_err() {
        let _ = fs::remove_file(&temp);
        return Err(StageError::Io);
    }
    told_of_copy(src, dst);
    Ok((len, digest))
}

fn copy_atomic_no_follow(src: &Path, dst: &Path) -> Result<(), StageError> {
    if let Ok(meta) = fs::symlink_metadata(dst) {
        if meta.file_type().is_symlink() {
            return Err(StageError::Symlink);
        }
    }
    let (temp, _, _, _) = copy_to_temp_hashed(src, dst, false)?;
    if fs::rename(&temp, dst).is_err() {
        let _ = fs::remove_file(&temp);
        return Err(StageError::Io);
    }
    told_of_copy(src, dst);
    Ok(())
}

fn copy_atomic_checked(src: &Path, dst: &Path, expected: FileStat) -> Result<(), StageError> {
    if let Ok(meta) = fs::symlink_metadata(dst) {
        if meta.file_type().is_symlink() {
            return Err(StageError::Symlink);
        }
    }
    let (temp, _, _, _) = copy_to_temp_hashed(src, dst, false)?;
    if stat_no_follow(dst).ok() != Some(expected) {
        let _ = fs::remove_file(&temp);
        return Err(StageError::Conflict);
    }
    if fs::rename(&temp, dst).is_err() {
        let _ = fs::remove_file(&temp);
        return Err(StageError::Io);
    }
    told_of_copy(src, dst);
    Ok(())
}

fn copy_atomic_absent(src: &Path, dst: &Path) -> Result<(), StageError> {
    match fs::symlink_metadata(dst) {
        Ok(meta) if meta.file_type().is_symlink() => return Err(StageError::Symlink),
        Ok(_) => return Err(StageError::Conflict),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(_) => return Err(StageError::Io),
    }
    let (temp, _, _, _) = copy_to_temp_hashed(src, dst, false)?;
    #[cfg(unix)]
    {
        match fs::hard_link(&temp, dst) {
            Ok(()) => {
                let _ = fs::remove_file(&temp);
                told_of_copy(src, dst);
                Ok(())
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                let _ = fs::remove_file(&temp);
                Err(StageError::Conflict)
            }
            Err(_) => {
                let _ = fs::remove_file(&temp);
                Err(StageError::Io)
            }
        }
    }
    #[cfg(not(unix))]
    {
        if !matches!(fs::symlink_metadata(dst), Err(e) if e.kind() == io::ErrorKind::NotFound) {
            let _ = fs::remove_file(&temp);
            return Err(StageError::Conflict);
        }
        if fs::rename(&temp, dst).is_err() {
            let _ = fs::remove_file(&temp);
            return Err(StageError::Io);
        }
        told_of_copy(src, dst);
        Ok(())
    }
}

fn move_aside(lane_home: &Path, lane_file: &Path) -> Result<PathBuf, StageError> {
    let meta = fs::symlink_metadata(lane_file).map_err(|_| StageError::Io)?;
    if meta.file_type().is_symlink() {
        return Err(StageError::Symlink);
    }
    if !meta.is_file() {
        return Err(StageError::Io);
    }
    let parent = lane_home.parent().ok_or(StageError::Io)?;
    let lane_name = lane_home
        .file_name()
        .ok_or(StageError::Io)?
        .to_string_lossy();
    let file_name = lane_file
        .file_name()
        .ok_or(StageError::Io)?
        .to_string_lossy();
    for _ in 0..32 {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::SeqCst);
        let nanos = SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let target = parent.join(format!("{lane_name}-conflict-{nanos}-{seq}-{file_name}"));
        #[cfg(unix)]
        match fs::hard_link(lane_file, &target) {
            Ok(()) => {
                let _ = fs::remove_file(lane_file);
                return Ok(target);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(StageError::Io),
        }
        #[cfg(not(unix))]
        {
            if matches!(fs::symlink_metadata(&target), Err(e) if e.kind() == io::ErrorKind::NotFound)
            {
                fs::rename(lane_file, &target).map_err(|_| StageError::Io)?;
                return Ok(target);
            }
        }
    }
    Err(StageError::Io)
}

fn conflict_or_io(lane_home: &Path, lane_file: &Path) -> Reconcile {
    match move_aside(lane_home, lane_file) {
        Ok(_) => Reconcile::Conflict,
        Err(_) => Reconcile::Io,
    }
}

fn real_numbered_dirs(dir: &Path, digits: usize) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.len() != digits || !name.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let path = entry.path();
        if fs::symlink_metadata(&path).is_ok_and(|m| !m.file_type().is_symlink() && m.is_dir()) {
            out.push(path);
        }
    }
    out.sort();
    out
}

fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_symlink() && m.is_dir())
}

fn remove_session_temps_in(lane_sessions: &Path, session: &str) {
    let marker = format!("-{session}.jsonl.nl-");
    for year in real_numbered_dirs(lane_sessions, 4) {
        for month in real_numbered_dirs(&year, 2) {
            for day in real_numbered_dirs(&month, 2) {
                let Ok(entries) = fs::read_dir(&day) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let name = entry.file_name();
                    let Some(text) = name.to_str() else {
                        continue;
                    };
                    if text.starts_with(".rollout-")
                        && text.contains(&marker)
                        && text.ends_with(".tmp")
                    {
                        let path = entry.path();
                        if fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file()) {
                            let _ = fs::remove_file(&path);
                        }
                    }
                }
            }
        }
    }
}

struct Related {
    id: String,
    parent: Option<String>,
    path: PathBuf,
}

fn related_rollouts(lane_sessions: &Path, seed_ids: &[String]) -> Vec<Related> {
    if !is_real_dir(lane_sessions) {
        return Vec::new();
    }
    let mut all = Vec::new();
    for year in real_numbered_dirs(lane_sessions, 4) {
        for month in real_numbered_dirs(&year, 2) {
            for day in real_numbered_dirs(&month, 2) {
                let Ok(entries) = fs::read_dir(&day) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let name = entry.file_name();
                    let Some(text) = name.to_str() else {
                        continue;
                    };
                    if !(text.starts_with("rollout-") && text.ends_with(".jsonl")) {
                        continue;
                    }
                    let path = entry.path();
                    if !fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file()) {
                        continue;
                    }
                    let from_name = rollout_session(text).map(String::from);
                    let meta = children::head(&path);
                    let id = meta
                        .as_ref()
                        .map(|h| h.thread.clone())
                        .or(from_name)
                        .unwrap_or_default();
                    let parent = meta.and_then(|h| h.parent);
                    if !id.is_empty() {
                        all.push(Related { id, parent, path });
                    }
                }
            }
        }
    }
    let mut owned: HashSet<String> = seed_ids.iter().cloned().collect();
    let mut chosen = vec![false; all.len()];
    let mut order = Vec::new();
    let mut changed = true;
    while changed {
        changed = false;
        for (idx, Related { id, parent, .. }) in all.iter().enumerate() {
            if chosen[idx] {
                continue;
            }
            if owned.contains(id) || parent.as_deref().is_some_and(|p| owned.contains(p)) {
                chosen[idx] = true;
                order.push(idx);
                owned.insert(id.clone());
                changed = true;
            }
        }
    }
    let mut all: Vec<Option<Related>> = all.into_iter().map(Some).collect();
    order
        .into_iter()
        .rev()
        .filter_map(|idx| all[idx].take())
        .collect()
}

fn bring_related(
    summary: &mut RolloutSummary,
    shared_sessions: &Path,
    lane_home: &Path,
    related: Vec<Related>,
    session: &str,
) {
    let lane_sessions = lane_home.join("sessions");
    let mut waits_for_child: HashSet<String> = HashSet::new();
    for Related { id, parent, path } in related {
        let locked = id != session && writer::locked(lane_home, &id);
        if locked || waits_for_child.contains(&id) {
            summary.deferred = true;
            waits_for_child.extend(parent);
            continue;
        }
        let brought = bring_extra_rollout(shared_sessions, &lane_sessions, lane_home, &path);
        if matches!(brought, Reconcile::Io) {
            waits_for_child.extend(parent);
        }
        summary.note(brought);
    }
}

pub fn forget_set_aside(lane_homes: &[PathBuf], session: &str) {
    if !valid_session_id(session) {
        return;
    }
    let ending = format!("-{session}.jsonl");
    let parents: HashSet<&Path> = lane_homes.iter().filter_map(|h| h.parent()).collect();
    for parent in parents {
        let Ok(entries) = fs::read_dir(parent) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let ours = name
                .to_str()
                .is_some_and(|n| n.contains("-conflict-") && n.ends_with(&ending));
            if ours && entry.file_type().is_ok_and(|t| t.is_file()) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

fn reconcile_pair(
    shared_file: &Path,
    lane_file: &Path,
    lane_home: &Path,
    base: Option<(u64, [u8; 32])>,
) -> Reconcile {
    let shared_hint_len = stat_no_follow(shared_file).ok().map(|s| s.len);
    let lane = match stamp_with_prefix(lane_file, shared_hint_len.unwrap_or(0)) {
        Ok(stamp) => stamp,
        Err(StageError::Missing) => return Reconcile::SameAsBase,
        Err(_) => return Reconcile::Io,
    };
    let (lane_len, lane_hash, lane_prefix_at_shared) = (lane.len, lane.hash, lane.prefix);
    if base == Some((lane_len, lane_hash)) {
        let _ = fs::remove_file(lane_file);
        return Reconcile::SameAsBase;
    }
    let (shared_len, shared_hash, shared_stat) = match file_stamp_with_stat(shared_file) {
        Ok(stamp) => stamp,
        Err(StageError::Missing) => return conflict_or_io(lane_home, lane_file),
        Err(_) => return Reconcile::Io,
    };
    if lane_len == shared_len && lane_hash == shared_hash {
        let _ = fs::remove_file(lane_file);
        return Reconcile::SharedSameOrNewer;
    }
    if shared_len > lane_len {
        return match prefix_matches(shared_file, lane_len, lane_hash) {
            Ok(true) => {
                let _ = fs::remove_file(lane_file);
                Reconcile::SharedSameOrNewer
            }
            Ok(false) => conflict_or_io(lane_home, lane_file),
            Err(_) => Reconcile::Io,
        };
    }
    if lane_len > shared_len {
        let prefix_ok = if Some(shared_len) == shared_hint_len {
            lane_prefix_at_shared == Some(shared_hash)
        } else {
            match prefix_matches(lane_file, shared_len, shared_hash) {
                Ok(ok) => ok,
                Err(_) => return Reconcile::Io,
            }
        };
        if !prefix_ok {
            return conflict_or_io(lane_home, lane_file);
        }
        return match copy_atomic_checked(lane_file, shared_file, shared_stat) {
            Ok(()) => {
                let _ = fs::remove_file(lane_file);
                Reconcile::Updated
            }
            Err(StageError::Conflict) => conflict_or_io(lane_home, lane_file),
            Err(_) => Reconcile::Io,
        };
    }
    conflict_or_io(lane_home, lane_file)
}

#[derive(Default)]
struct RolloutSummary {
    io: bool,
    deferred: bool,
    conflict: bool,
    updated: bool,
}

impl RolloutSummary {
    fn note(&mut self, outcome: Reconcile) {
        match outcome {
            Reconcile::SameAsBase | Reconcile::SharedSameOrNewer => {}
            Reconcile::Updated => self.updated = true,
            Reconcile::Conflict => self.conflict = true,
            Reconcile::Io => self.io = true,
        }
    }

    fn finish(self, primary_unchanged: bool) -> SyncBack {
        if self.io {
            SyncBack::Io
        } else if self.deferred {
            SyncBack::Deferred
        } else if self.conflict {
            SyncBack::Conflict
        } else if self.updated {
            SyncBack::Updated
        } else if primary_unchanged {
            SyncBack::Unchanged
        } else {
            SyncBack::Clean
        }
    }
}

fn bring_extra_rollout(
    shared_sessions: &Path,
    lane_sessions: &Path,
    lane_home: &Path,
    lane_file: &Path,
) -> Reconcile {
    let Ok(rel) = lane_file.strip_prefix(lane_sessions) else {
        return Reconcile::Io;
    };
    if check_no_symlink_components(lane_sessions, rel).is_err()
        || check_no_symlink_components(shared_sessions, rel).is_err()
    {
        return Reconcile::Io;
    }
    let shared_file = shared_sessions.join(rel);
    match stat_no_follow(&shared_file) {
        Err(StageError::Missing) => {
            if ensure_subdirs_no_follow(shared_sessions, rel).is_err() {
                return Reconcile::Io;
            }
            match copy_atomic_absent(lane_file, &shared_file) {
                Ok(()) => {
                    let _ = fs::remove_file(lane_file);
                    Reconcile::Updated
                }
                Err(StageError::Conflict) => {
                    reconcile_pair(&shared_file, lane_file, lane_home, None)
                }
                Err(_) => Reconcile::Io,
            }
        }
        Ok(_) => reconcile_pair(&shared_file, lane_file, lane_home, None),
        Err(_) => Reconcile::Io,
    }
}

pub fn stage_session(
    shared_home: &Path,
    lane_home: &Path,
    session: &str,
) -> Result<StagedSession, StageError> {
    let shared_sessions = shared_home.join("sessions");
    let shared_file = find_rollout(&shared_sessions, session).ok_or(StageError::Missing)?;
    let rel = shared_file
        .strip_prefix(&shared_sessions)
        .map_err(|_| StageError::Io)?;
    check_no_symlink_components(&shared_sessions, rel)?;

    let lane_sessions = lane_home.join("sessions");
    match fs::symlink_metadata(&lane_sessions) {
        Ok(meta) if meta.file_type().is_symlink() => return Err(StageError::Symlink),
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Err(StageError::Io),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            ensure_private_dir(&lane_sessions).map_err(|_| StageError::Io)?;
        }
        Err(_) => return Err(StageError::Io),
    }
    check_no_symlink_components(&lane_sessions, rel)?;

    let lane_file = lane_sessions.join(rel);
    remove_old_temps(&shared_file);
    remove_old_temps(&lane_file);

    let (base_len, base_hash) = match fs::symlink_metadata(&lane_file) {
        Ok(meta) if meta.file_type().is_symlink() => return Err(StageError::Symlink),
        Ok(meta) if meta.is_file() => {
            let (shared_len, shared_hash, shared_stat) = file_stamp_with_stat(&shared_file)?;
            let lane = stamp_with_prefix(&lane_file, shared_len)?;
            let (lane_len, lane_hash, lane_prefix_at_shared) = (lane.len, lane.hash, lane.prefix);
            if (lane_len, lane_hash) == (shared_len, shared_hash) {
                (shared_len, shared_hash)
            } else if lane_len > shared_len && lane_prefix_at_shared == Some(shared_hash) {
                copy_atomic_checked(&lane_file, &shared_file, shared_stat)?;
                (lane_len, lane_hash)
            } else if shared_len > lane_len && prefix_matches(&shared_file, lane_len, lane_hash)? {
                copy_atomic_no_follow(&shared_file, &lane_file)?;
                (shared_len, shared_hash)
            } else {
                return Err(StageError::Conflict);
            }
        }
        Ok(_) => return Err(StageError::Io),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            ensure_subdirs_no_follow(&lane_sessions, rel)?;
            copy_and_hash_atomic(&shared_file, &lane_file)?
        }
        Err(_) => return Err(StageError::Io),
    };

    Ok(StagedSession {
        shared_home: shared_home.to_path_buf(),
        lane_home: lane_home.to_path_buf(),
        session: session.to_string(),
        shared_file,
        lane_file,
        base_len,
        base_hash,
    })
}

pub fn sync_back(staged: &StagedSession) -> SyncBack {
    sync_back_with_threads(staged, &[])
}

pub fn sync_back_with_threads(staged: &StagedSession, extra_threads: &[String]) -> SyncBack {
    let mut summary = RolloutSummary::default();
    let primary = reconcile_pair(
        &staged.shared_file,
        &staged.lane_file,
        &staged.lane_home,
        Some((staged.base_len, staged.base_hash)),
    );
    let primary_unchanged = matches!(primary, Reconcile::SameAsBase);
    summary.note(primary);

    let shared_sessions = staged.shared_home.join("sessions");
    let lane_sessions = staged.lane_home.join("sessions");
    let mut seeds = vec![staged.session.clone()];
    for thread in extra_threads {
        if !thread.is_empty() && !seeds.contains(thread) {
            seeds.push(thread.clone());
        }
    }
    let mut related = related_rollouts(&lane_sessions, &seeds);
    related.retain(|r| r.path != staged.lane_file);
    bring_related(
        &mut summary,
        &shared_sessions,
        &staged.lane_home,
        related,
        &staged.session,
    );
    summary.finish(primary_unchanged)
}

pub fn bring_home(
    shared_home: &Path,
    lane_homes: &[PathBuf],
    session: &str,
) -> Result<SyncBack, StageError> {
    let shared_sessions = shared_home.join("sessions");
    let mut summary = RolloutSummary::default();
    for lane_home in lane_homes {
        let lane_sessions = lane_home.join("sessions");
        if !is_real_dir(&lane_sessions) {
            continue;
        }
        if writer::locked(lane_home, session) {
            return Err(StageError::Locked);
        }
        let seeds = vec![session.to_string()];
        let related = related_rollouts(&lane_sessions, &seeds);
        bring_related(&mut summary, &shared_sessions, lane_home, related, session);
        remove_session_temps_in(&lane_sessions, session);
    }
    Ok(summary.finish(false))
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
