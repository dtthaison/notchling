use super::{auth_path, lock, login, CodexStore};
use crate::accounts::chunked::{rotate_codex, Checked};
use crate::accounts::proc_env::{could_be_codex, names_codex_path, runs_codex_package, Holder};
use crate::delegate::options::Tool;
use crate::delegate::quota_switch::try_gate;
use base64::{engine::general_purpose::STANDARD, Engine};
use notchling_platform::files::write_private_no_follow;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

pub fn home(state: &Path, account: &str) -> Option<PathBuf> {
    crate::delegate::quota_switch::seat_dir(state, Tool::Codex, account)
}

pub fn request(dir: &Path, finish: bool, nonce: &str) -> bool {
    let action = if finish { "finish" } else { "prepare" };
    write_private_no_follow(
        &dir.join("delegate.request"),
        format!("{action}:{nonce}").as_bytes(),
    )
    .is_ok()
}

fn seconds(etime: &str) -> Option<f64> {
    let (days, rest) = match etime.split_once('-') {
        Some((days, rest)) => (days.parse::<f64>().ok()?, rest),
        None => (0.0, etime),
    };
    let mut total = 0.0;
    for part in rest.split(':') {
        total = total * 60.0 + part.parse::<f64>().ok()?;
    }
    Some(days * 86_400.0 + total)
}

#[derive(Clone, Copy)]
pub(super) struct Proc {
    pid: u32,
    from: f64,
    start: Option<u64>,
    pub(super) codex: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(in crate::accounts::codex) struct Old {
    pid: u32,
    #[serde(default)]
    start: Option<u64>,
}

impl Proc {
    pub(super) fn noted(&self) -> Old {
        Old {
            pid: self.pid,
            start: self.start,
        }
    }

    fn is_noted(&self, old: &Old) -> bool {
        self.pid == old.pid
            && match (self.start, old.start) {
                (Some(now), Some(then)) => now == then,
                _ => true,
            }
    }

    pub(super) fn is_child(&self, pid: u32, start: u64) -> bool {
        self.pid == pid && self.start == Some(start)
    }

    fn still_on(&self, left: &super::Left) -> bool {
        self.codex
            && (left.pending || self.from < left.at + STARTED_MARGIN)
            && left
                .procs
                .as_ref()
                .is_none_or(|old| old.iter().any(|o| self.is_noted(o)))
    }
}

fn is_codex_script(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let base = lower.rsplit('/').next().unwrap_or(&lower);
    base.starts_with("codex")
        || lower
            .split('/')
            .any(|part| part == "codex" || part == "codex.app")
}

pub(crate) fn is_codex_command(command: &str) -> bool {
    if command.to_ascii_lowercase().contains("codex.app/contents/")
        || names_codex_path(command)
        || runs_codex_package(command)
    {
        return true;
    }
    let mut words = command.split_whitespace();
    let Some(mut prog) = words.next() else {
        return false;
    };
    if prog
        .rsplit('/')
        .next()
        .unwrap_or(prog)
        .eq_ignore_ascii_case("env")
    {
        prog = loop {
            let Some(next) = words.next() else {
                return false;
            };
            if next == "-u" {
                let _ = words.next();
                continue;
            }
            if next.starts_with('-') || next.contains('=') {
                continue;
            }
            break next;
        };
    }
    let base = prog.rsplit('/').next().unwrap_or(prog).to_ascii_lowercase();
    if base.starts_with("codex") {
        return true;
    }
    if !matches!(
        base.as_str(),
        "node" | "nodejs" | "bun" | "deno" | "sh" | "bash" | "zsh" | "dash"
    ) {
        return false;
    }
    while let Some(word) = words.next() {
        if matches!(word, "-r" | "--require" | "--import" | "--loader") {
            let _ = words.next();
            continue;
        }
        if matches!(word, "-c" | "-e" | "--eval") {
            return words
                .next()
                .map(|s| s.trim_start_matches(['"', '\'']))
                .is_some_and(is_codex_script);
        }
        if word.starts_with('-') {
            continue;
        }
        return is_codex_script(word);
    }
    false
}

fn split_ps_line(line: &str) -> Option<(u32, f64, &str)> {
    let line = line.trim_start();
    let end_pid = line.find(char::is_whitespace)?;
    let pid = line[..end_pid].parse().ok()?;
    let rest = line[end_pid..].trim_start();
    let end_age = rest.find(char::is_whitespace)?;
    let age = seconds(&rest[..end_age])?;
    let command = rest[end_age..].trim_start();
    (!command.is_empty()).then_some((pid, age, command))
}

fn procs(ps: &str, before: f64) -> Vec<Proc> {
    ps.lines()
        .filter_map(|line| {
            let (pid, age, command) = split_ps_line(line)?;
            let codex = is_codex_command(command);
            Some(Proc {
                pid,
                from: before - age - 1.0,
                start: None,
                codex,
            })
        })
        .collect()
}

pub const SEAT_PID: &str = "codex.pid";
const SEAT_NEXT: &str = "login.next";
const SEAT_FILES: [&str; 6] = [
    "auth.json",
    "login.sha256",
    SEAT_NEXT,
    "delegate.run",
    "login.id",
    SEAT_PID,
];
const PS_ARGS: [&str; 2] = ["-axo", "pid=,etime=,command="];
const STARTED_MARGIN: f64 = 2.0;

pub fn note_child(dir: &Path, pid: u32, start: u64) -> bool {
    write_private_no_follow(&dir.join(SEAT_PID), format!("{pid} {start}").as_bytes()).is_ok()
}

fn seat_child(dir: &Path) -> Option<(u32, u64)> {
    let note = String::from_utf8(read_file(&dir.join(SEAT_PID))?).ok()?;
    let (pid, start) = note.trim().split_once(' ')?;
    Some((pid.parse().ok()?, start.parse().ok()?))
}

fn read_kept(path: &Path) -> Result<Option<Vec<u8>>, SeatError> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Ok(metadata) if metadata.is_file() => {
            fs::read(path).map(Some).map_err(|_| SeatError::Files)
        }
        _ => Err(SeatError::Files),
    }
}

fn auth_unchanged(dir: &Path, seen: Option<&[u8]>) -> bool {
    matches!(read_kept(&auth_path(dir)), Ok(ref now) if now.as_deref() == seen)
}

enum Rotation {
    Unusable,
    Keychain,
    Files,
}

fn expected(dir: &Path, saved: &[u8]) -> Result<bool, SeatError> {
    let digest = Sha256::digest(saved);
    for name in ["login.sha256", SEAT_NEXT] {
        if read_kept(&dir.join(name))?.as_deref() == Some(digest.as_slice()) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn same_dir(dir: &Path, other: &Path) -> bool {
    other == dir
        || dir
            .canonicalize()
            .ok()
            .is_some_and(|real| other.canonicalize().ok() == Some(real))
}

fn named_in(command: &str, seat: &Path) -> bool {
    seat.to_str().is_some_and(|path| {
        command.match_indices(path).any(|(at, _)| {
            command[at + path.len()..]
                .chars()
                .next()
                .is_none_or(|next| {
                    next == '/' || next.is_whitespace() || next == '"' || next == '\''
                })
        })
    })
}

fn has_login(dir: &Path) -> bool {
    SEAT_FILES
        .iter()
        .any(|name| fs::symlink_metadata(dir.join(name)).is_ok())
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum SeatError {
    Busy,
    Lock,
    Unsupported,
    Unsaved,
    Files,
}

pub(super) struct Gate(pub(super) fs::File);

impl Drop for Gate {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub(super) struct SeatFinished {
    pub(super) saved: Vec<u8>,
    pub(super) renewed: bool,
    pub(super) cleaned: bool,
}

fn remove_seat_files(dir: &Path) -> Option<()> {
    for name in SEAT_FILES {
        if let Err(e) = fs::remove_file(dir.join(name)) {
            if e.kind() != std::io::ErrorKind::NotFound {
                return None;
            }
        }
    }
    Some(())
}

fn read_file(path: &Path) -> Option<Vec<u8>> {
    fs::symlink_metadata(path)
        .ok()?
        .is_file()
        .then(|| fs::read(path).ok())?
}

pub(super) fn copy_models_cache(shared: &Path, private: &Path) -> Option<()> {
    copy_optional(shared, private, "models_cache.json")
}

fn copy_optional(shared: &Path, private: &Path, name: &str) -> Option<()> {
    let to = private.join(name);
    match fs::read(shared.join(name)) {
        Ok(data) => write_private_no_follow(&to, &data).ok(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if let Err(e) = fs::remove_file(to) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    return None;
                }
            }
            Some(())
        }
        Err(_) => None,
    }
}

fn copy_settings(shared: &Path, private: &Path) -> Option<()> {
    copy_optional(shared, private, "config.toml")?;
    copy_models_cache(shared, private)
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
    fn seat_root(&self) -> PathBuf {
        self.paths
            .state_dir
            .join(format!("{}-delegates", Tool::Codex.raw()))
    }

    fn lane_root(&self) -> PathBuf {
        self.paths
            .state_dir
            .join(format!("{}-lanes", Tool::Codex.raw()))
    }

    fn list_dirs(root: &Path) -> Vec<PathBuf> {
        fs::read_dir(root)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.path())
                    .filter(|path| fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn all_seat_dirs(&self) -> Vec<PathBuf> {
        let mut dirs = Self::list_dirs(&self.seat_root());
        dirs.extend(Self::list_dirs(&self.lane_root()));
        dirs
    }

    pub fn seat_homes(&self) -> Vec<PathBuf> {
        self.all_seat_dirs()
    }

    pub fn shared_sessions_dir(&self) -> PathBuf {
        super::lane::sessions_dir(&self.paths.home)
    }

    pub fn lane_homes(&self) -> Vec<PathBuf> {
        Self::list_dirs(&self.lane_root())
    }

    fn under_root(dir: &Path, root: &Path) -> Option<String> {
        let parent = dir.parent()?;
        let same = parent == root
            || parent
                .canonicalize()
                .ok()
                .is_some_and(|real| root.canonicalize().ok() == Some(real));
        if !same {
            return None;
        }
        let name = dir.file_name()?.to_str()?;
        crate::delegate::quota_switch::valid_seat_account(name).then(|| name.to_owned())
    }

    fn gate_dir_for(&self, dir: &Path) -> Option<PathBuf> {
        let account = Self::under_root(dir, &self.lane_root())
            .or_else(|| Self::under_root(dir, &self.seat_root()))?;
        home(&self.paths.state_dir, &account)
    }

    fn sibling_dir(&self, dir: &Path) -> Option<PathBuf> {
        if let Some(account) = Self::under_root(dir, &self.lane_root()) {
            return Some(self.seat_root().join(account));
        }
        Self::under_root(dir, &self.seat_root()).map(|account| self.lane_root().join(account))
    }

    pub(super) fn seats_of(&self, id: &str) -> Vec<PathBuf> {
        self.all_seat_dirs()
            .into_iter()
            .filter(|dir| {
                read_file(&dir.join("login.id")).as_deref() == Some(id.as_bytes())
                    || read_file(&auth_path(dir))
                        .and_then(|auth| login::identity(&auth))
                        .is_some_and(|who| who.id == id)
            })
            .collect()
    }

    pub(super) fn hold_seats(&self, id: &str) -> Result<Vec<fs::File>, SeatError> {
        let mut held = Vec::new();
        let mut locked = Vec::new();
        for dir in self.seats_of(id) {
            let lock_dir = self.gate_dir_for(&dir).ok_or(SeatError::Lock)?;
            if !locked.contains(&lock_dir) {
                let gate = try_gate(&lock_dir, Tool::Codex, true).map_err(|e| match e {
                    fs::TryLockError::WouldBlock => SeatError::Busy,
                    fs::TryLockError::Error(_) => SeatError::Lock,
                })?;
                locked.push(lock_dir);
                held.push(gate);
            }
            if has_login(&dir) && !self.deps.procs.reads_env() {
                return Err(SeatError::Unsupported);
            }
            if has_login(&dir) && self.seat_used(&dir) {
                return Err(SeatError::Busy);
            }
            self.recover_seat(&dir)?;
        }
        Ok(held)
    }

    pub(super) fn expire_moves(&self) {
        let recorded = {
            let inner = lock(&self.inner);
            !inner.left_at.is_empty() || inner.unknown_before.is_some()
        };
        if !recorded {
            return;
        }
        let before = self.now();
        let Some(procs) = self.procs_now() else {
            return;
        };
        let gone = |left: &super::Left| {
            !left.pending && left.at < before && !procs.iter().any(|p| p.still_on(left))
        };
        let changed = {
            let mut inner = lock(&self.inner);
            let count = inner.left_at.len();
            inner.left_at.retain(|_, left| !gone(left));
            let mut changed = inner.left_at.len() != count;
            if let Some(at) = inner.unknown_before {
                let unknown = super::Left {
                    at,
                    procs: inner.unknown_procs.clone(),
                    pending: false,
                };
                if inner.held.is_some() && gone(&unknown) {
                    inner.unknown_before = None;
                    inner.unknown_procs = None;
                    changed = true;
                }
            }
            changed
        };
        if changed {
            let _ = self.save_moves();
        }
    }

    pub(super) fn sweep_seats(&self) {
        self.sweep_abandoned_lanes();
        for dir in self.all_seat_dirs() {
            let Some(lock_dir) = self.gate_dir_for(&dir) else {
                continue;
            };
            if let Ok(_gate) = try_gate(&lock_dir, Tool::Codex, true).map(Gate) {
                if has_login(&dir) && !self.seat_used(&dir) {
                    let _ = self.recover_seat(&dir);
                }
            }
        }
    }

    pub(super) fn forget_seats(&self, id: &str) {
        for dir in self.seats_of(id) {
            let Some(lock_dir) = self.gate_dir_for(&dir) else {
                continue;
            };
            if let Ok(_gate) = try_gate(&lock_dir, Tool::Codex, true) {
                if has_login(&dir) && !self.seat_used(&dir) {
                    let _ = super::lane::remove_shared_links(&dir, &self.paths.home);
                    let _ = remove_seat_files(&dir);
                }
            }
        }
    }

    pub(super) fn seat_used(&self, dir: &Path) -> bool {
        let Some(seen) = self.deps.procs.env_seen("CODEX_HOME") else {
            return true;
        };
        if seen
            .held
            .iter()
            .any(|held| could_be_codex(&held.command) && same_dir(dir, Path::new(&held.value)))
        {
            return true;
        }
        if seen.unread.is_empty() {
            return false;
        }
        let seats = self.all_seat_dirs();
        seen.unread.iter().any(|unread| {
            self.owner(unread, &seats)
                .is_none_or(|seat| same_dir(dir, seat))
        })
    }

    fn owner<'a>(&self, unread: &Holder, seats: &'a [PathBuf]) -> Option<&'a PathBuf> {
        let claimed = seats.iter().any(|seat| {
            seat_child(seat).is_some_and(|(pid, _)| pid == unread.pid)
                || self
                    .lane_procs_in(seat)
                    .iter()
                    .any(|(pid, _)| *pid == unread.pid)
        });
        let now = if claimed {
            Some(self.deps.procs.start_of(unread.pid)?)
        } else {
            None
        };
        let mut owners = seats.iter().filter(|seat| {
            seat_child(seat).is_some_and(|(pid, start)| pid == unread.pid && now == Some(start))
                || self
                    .lane_procs_in(seat)
                    .iter()
                    .any(|(pid, start)| *pid == unread.pid && now == Some(*start))
                || named_in(&unread.command, seat)
        });
        let owner = owners.next()?;
        owners.next().is_none().then_some(owner)
    }

    fn remove_seat_if_unchanged(&self, dir: &Path, seen: Option<&[u8]>) -> bool {
        if !auth_unchanged(dir, seen) {
            return false;
        }
        if super::lane::remove_shared_links(dir, &self.paths.home).is_err() {
            return false;
        }
        if !auth_unchanged(dir, seen) {
            return false;
        }
        remove_seat_files(dir).is_some()
    }

    pub(super) fn procs_now(&self) -> Option<Vec<Proc>> {
        let before = self.now();
        let ps =
            self.deps
                .procs
                .capture("/bin/ps", &PS_ARGS, std::time::Duration::from_secs(10))?;
        let mut procs = procs(&ps, before);
        for p in procs.iter_mut().filter(|p| p.codex) {
            p.start = self.deps.procs.start_of(p.pid);
        }
        Some(procs)
    }

    fn recover_seat(&self, dir: &Path) -> Result<(), SeatError> {
        let Some(after) = read_kept(&auth_path(dir))? else {
            if !auth_unchanged(dir, None) {
                return Err(SeatError::Busy);
            }
            return remove_seat_files(dir).ok_or(SeatError::Files);
        };
        let id = read_kept(&dir.join("login.id"))?
            .and_then(|id| String::from_utf8(id).ok())
            .or_else(|| login::identity(&after).map(|who| who.id))
            .ok_or(SeatError::Files)?;
        if let Some(saved) = self.saved_checked(&id).map_err(|_| SeatError::Unsaved)? {
            if expected(dir, &saved)? {
                match self.save_rotation(&id, dir, saved, &after) {
                    Err(Rotation::Keychain) => return Err(SeatError::Unsaved),
                    Err(Rotation::Files) => return Err(SeatError::Files),
                    Ok(_) | Err(Rotation::Unusable) => {}
                }
            }
        }
        if !self.remove_seat_if_unchanged(dir, Some(&after)) {
            return Err(match read_kept(&auth_path(dir)) {
                Ok(now) if now.as_deref() != Some(after.as_slice()) => SeatError::Busy,
                _ => SeatError::Files,
            });
        }
        Ok(())
    }

    pub fn delegate_request(
        &self,
        id: &str,
        account: &str,
        action: &str,
        nonce: &str,
    ) -> Option<()> {
        let _op = lock(&self.op);
        let dir = home(&self.paths.state_dir, account)?;
        let request = dir.join("delegate.request");
        if nonce.is_empty()
            || read_file(&request)? != format!("{action}:{nonce}").as_bytes()
            || !matches!(
                try_gate(&dir, Tool::Codex, true),
                Err(fs::TryLockError::WouldBlock)
            )
        {
            return None;
        }
        fs::remove_file(request).ok()?;
        match action {
            "prepare" => self.prepare_locked(id, &dir, nonce),
            "finish" => {
                let saved = self.finish_locked(id, &dir, nonce)?;
                drop(_op);
                self.read_usage(id, &saved, self.now());
                Some(())
            }
            _ => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn prepare_delegate(&self, id: &str, account: &str) -> Option<()> {
        let _op = lock(&self.op);
        self.prepare_locked(id, &home(&self.paths.state_dir, account)?, "test")
    }

    #[cfg(test)]
    pub(crate) fn finish_delegate(&self, id: &str, account: &str) -> Option<()> {
        let op = lock(&self.op);
        let saved = self.finish_locked(id, &home(&self.paths.state_dir, account)?, "test")?;
        drop(op);
        self.read_usage(id, &saved, self.now());
        Some(())
    }

    fn prepare_locked(&self, id: &str, dir: &Path, nonce: &str) -> Option<()> {
        self.sweep_abandoned_lanes();
        self.prepare_seat_locked(id, dir, nonce, false).ok()
    }

    pub(super) fn prepare_seat_locked(
        &self,
        id: &str,
        dir: &Path,
        nonce: &str,
        for_lane: bool,
    ) -> Result<(), SeatError> {
        let shared = &self.paths.home;
        let shared_auth = fs::read(auth_path(shared)).map_err(|_| SeatError::Files)?;
        let current = login::identity(&shared_auth).ok_or(SeatError::Files)?.id;
        let checks = {
            let inner = lock(&self.inner);
            if inner.active.as_deref() == Some(id) || current == id {
                return Err(SeatError::Busy);
            }
            let mut checks: Vec<super::Left> = Vec::new();
            if let Some(left) = inner.left_at.get(id) {
                checks.push(left.clone());
            }
            if let Some(at) = inner.unknown_before {
                checks.push(super::Left {
                    at,
                    procs: inner.unknown_procs.clone(),
                    pending: false,
                });
            }
            if inner.held.as_deref() != Some(current.as_str()) {
                checks.push(super::Left {
                    at: self.now(),
                    procs: None,
                    pending: false,
                });
            }
            checks
        };
        if dir.canonicalize().map_err(|_| SeatError::Files)?
            == shared.canonicalize().map_err(|_| SeatError::Files)?
        {
            return Err(SeatError::Files);
        }
        if !self.deps.procs.reads_env() {
            return Err(SeatError::Unsupported);
        }
        let sibling = self.sibling_dir(dir);
        let lane_busy = !for_lane
            && (self.lane_holds_dir(dir)
                || sibling.as_deref().is_some_and(|s| self.lane_holds_dir(s)));
        if lane_busy || self.seat_used(dir) || sibling.as_deref().is_some_and(|s| self.seat_used(s))
        {
            return Err(SeatError::Busy);
        }
        if !checks.is_empty() {
            let procs = self.procs_now().ok_or(SeatError::Lock)?;
            let mut private: Vec<(u32, u64)> = self
                .all_seat_dirs()
                .iter()
                .filter_map(|seat| seat_child(seat))
                .collect();
            private.extend(self.lane_procs());
            if procs.iter().any(|p| {
                !private.iter().any(|(pid, start)| p.is_child(*pid, *start))
                    && checks.iter().any(|left| p.still_on(left))
            }) {
                return Err(SeatError::Busy);
            }
        }
        if let Some(sib) = sibling.as_deref().filter(|s| has_login(s)) {
            self.recover_seat(sib)?;
        }
        let mut saved = self
            .saved_checked(id)
            .map_err(|_| SeatError::Unsaved)?
            .ok_or(SeatError::Files)?;
        if login::identity(&saved).is_none_or(|who| who.id != id) {
            return Err(SeatError::Files);
        }
        if !for_lane {
            super::lane::remove_shared_links(dir, shared).map_err(|_| SeatError::Files)?;
        }
        write_private_no_follow(&dir.join("delegate.run"), nonce.as_bytes())
            .map_err(|_| SeatError::Files)?;
        write_private_no_follow(&dir.join("login.id"), id.as_bytes())
            .map_err(|_| SeatError::Files)?;
        if expected(dir, &saved)? {
            if let Some(after) = read_kept(&auth_path(dir))? {
                match self.save_rotation(id, dir, saved.clone(), &after) {
                    Ok(after) => saved = after,
                    Err(Rotation::Unusable) => {}
                    Err(Rotation::Keychain) => return Err(SeatError::Unsaved),
                    Err(Rotation::Files) => return Err(SeatError::Files),
                }
            }
        }
        if !for_lane {
            copy_settings(shared, dir).ok_or(SeatError::Files)?;
        }
        write_private_no_follow(&auth_path(dir), &saved).map_err(|_| SeatError::Files)?;
        write_private_no_follow(&dir.join("login.sha256"), &Sha256::digest(&saved))
            .map_err(|_| SeatError::Files)?;
        let _ = fs::remove_file(dir.join(SEAT_NEXT));
        Ok(())
    }

    fn finish_locked(&self, id: &str, dir: &Path, nonce: &str) -> Option<Vec<u8>> {
        self.finish_seat_locked(id, dir, nonce, false)
            .ok()
            .map(|finished| finished.saved)
    }

    pub(super) fn finish_seat_locked(
        &self,
        id: &str,
        dir: &Path,
        nonce: &str,
        gate_held: bool,
    ) -> Result<SeatFinished, SeatError> {
        if read_file(&dir.join("delegate.run")).as_deref() != Some(nonce.as_bytes()) {
            return Err(SeatError::Files);
        }
        let held_gate = if gate_held {
            None
        } else {
            self.gate_dir_for(dir)
                .and_then(|lock_dir| try_gate(&lock_dir, Tool::Codex, true).ok())
        };
        let owns_gate = gate_held || held_gate.is_some();
        if owns_gate && self.seat_used(dir) {
            return Err(SeatError::Busy);
        }
        let saved = self
            .saved_checked(id)
            .map_err(|_| SeatError::Unsaved)?
            .ok_or(SeatError::Files)?;
        if !expected(dir, &saved)? {
            return Err(SeatError::Files);
        }
        let cleanup = |seen: Option<&[u8]>| -> bool {
            if owns_gate {
                self.remove_seat_if_unchanged(dir, seen)
            } else {
                let _ = fs::remove_file(dir.join("delegate.run"));
                false
            }
        };
        let Some(after) = read_kept(&auth_path(dir))? else {
            let _ = cleanup(None);
            return Err(SeatError::Files);
        };
        let updated = match self.save_rotation(id, dir, saved.clone(), &after) {
            Ok(updated) => updated,
            Err(Rotation::Keychain) => return Err(SeatError::Unsaved),
            Err(Rotation::Files) => return Err(SeatError::Files),
            Err(Rotation::Unusable) => {
                if !cleanup(Some(&after)) && owns_gate {
                    return Err(SeatError::Busy);
                }
                return Err(SeatError::Files);
            }
        };
        let did_renew = updated != saved;
        let cleaned = cleanup(Some(&after));
        Ok(SeatFinished {
            saved: updated,
            renewed: did_renew,
            cleaned,
        })
    }

    fn save_rotation(
        &self,
        id: &str,
        dir: &Path,
        saved: Vec<u8>,
        after: &[u8],
    ) -> Result<Vec<u8>, Rotation> {
        if saved == after {
            return Ok(saved);
        }
        if login::identity(after).is_none_or(|who| who.id != id) {
            return Err(Rotation::Unusable);
        }
        if !renewed(&saved, after).ok_or(Rotation::Unusable)? {
            return Ok(saved);
        }
        let marker = dir.join("login.sha256");
        let held = Sha256::digest(&saved);
        let published = read_kept(&marker).map_err(|_| Rotation::Files)?;
        if published.as_deref() != Some(held.as_slice()) {
            write_private_no_follow(&marker, &held).map_err(|_| Rotation::Files)?;
        }
        let digest = Sha256::digest(after);
        write_private_no_follow(&dir.join(SEAT_NEXT), &digest).map_err(|_| Rotation::Files)?;
        rotate_codex(
            &Checked(self.deps.keychain.as_ref()),
            id,
            &STANDARD.encode(after),
        )
        .map_err(|_| Rotation::Keychain)?;
        lock(&self.inner).fetched.remove(id);
        if write_private_no_follow(&marker, &digest).is_ok() {
            let _ = fs::remove_file(dir.join(SEAT_NEXT));
        }
        Ok(after.to_vec())
    }
}
