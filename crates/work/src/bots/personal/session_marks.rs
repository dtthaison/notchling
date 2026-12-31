use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use notchling_engine::bridge::net::crypto::sha256_hex;
use serde::{Deserialize, Serialize};

use super::home::write_synced;
use super::taint::RunMarks;
use super::turns::{Conversation, Turn};

pub const MAX_MARKS: usize = 256;
pub const MARKS_DIR: &str = "session-marks";
pub const OLD_MARKS_DIR: &str = "tainted";
const LOCK_WITHIN: Duration = Duration::from_secs(3);
const LOCK_POLL: Duration = Duration::from_millis(10);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarkKey {
    Session(String),
    Turn(String),
}

impl MarkKey {
    fn name(&self) -> String {
        let (kind, id) = match self {
            MarkKey::Session(id) => ("session", id),
            MarkKey::Turn(id) => ("turn", id),
        };
        format!("{kind}-{}", sha256_hex(id.as_bytes()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoggedTurn {
    pub turn: String,
    pub session: Option<String>,
    pub open: bool,
}

impl LoggedTurn {
    fn of(t: &Turn) -> LoggedTurn {
        LoggedTurn {
            turn: t.id.clone(),
            session: t.session.clone(),
            open: false,
        }
    }

    fn keys(&self) -> impl Iterator<Item = MarkKey> {
        let session = self.session.clone().map(MarkKey::Session);
        session
            .into_iter()
            .chain([MarkKey::Turn(self.turn.clone())])
    }
}

pub fn keys_of(turns: &[Turn]) -> Vec<MarkKey> {
    turns
        .iter()
        .flat_map(|t| LoggedTurn::of(t).keys())
        .collect()
}

impl Conversation {
    pub fn logged(&self, running: &str) -> Vec<LoggedTurn> {
        let chat = self.get(running).map_or(&[] as &[Turn], |t| self.prior(t));
        self.turns
            .iter()
            .map(|t| LoggedTurn {
                open: chat.iter().any(|open| open.id == t.id),
                ..LoggedTurn::of(t)
            })
            .collect()
    }

    pub fn carried(&self, turn: &Turn, resume: Option<&str>) -> Vec<MarkKey> {
        let from: Vec<Turn> = self
            .prior(turn)
            .iter()
            .filter(|t| resume.is_none_or(|s| t.session.as_deref() == Some(s)))
            .cloned()
            .collect();
        keys_of(&from)
    }

    pub fn current_keys(&self, now: i64) -> Vec<MarkKey> {
        keys_of(self.current(now))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Saved {
    #[serde(flatten)]
    marks: RunMarks,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    away: Option<String>,
}

impl Saved {
    fn all(&self) -> RunMarks {
        match self.away {
            Some(_) => self.marks.and(RunMarks::OUTSIDE),
            None => self.marks,
        }
    }
}

enum Old {
    Gone,
    Every,
    Listed(Vec<String>),
}

pub struct SessionMarks {
    dir: PathBuf,
    lock: PathBuf,
    old: PathBuf,
}

fn names_of(turn: &str, resume: Option<&str>) -> Vec<String> {
    let session = resume.map(|s| MarkKey::Session(s.to_string()).name());
    session
        .into_iter()
        .chain([MarkKey::Turn(turn.to_string()).name()])
        .collect()
}

fn gone_is_fine(done: io::Result<()>) -> io::Result<()> {
    match done {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

impl SessionMarks {
    pub fn new(bots: &Path, organization: &str, bot: &str) -> SessionMarks {
        let marks = bots.join(MARKS_DIR).join(organization);
        SessionMarks {
            dir: marks.join(bot),
            lock: marks.join(format!("{bot}.lock")),
            old: bots.join(OLD_MARKS_DIR).join(organization).join(bot),
        }
    }

    fn hold(&self) -> io::Result<std::fs::File> {
        if let Some(folder) = self.lock.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let file = std::fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&self.lock)?;
        let until = Instant::now() + LOCK_WITHIN;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(std::fs::TryLockError::WouldBlock) if Instant::now() < until => {
                    std::thread::sleep(LOCK_POLL);
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    fn saved(&self, name: &str) -> io::Result<Option<Saved>> {
        match std::fs::read(self.dir.join(name)) {
            Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
            Err(e) if e.kind() == io::ErrorKind::NotFound && !self.dir.is_file() => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn read(&self, name: &str) -> Option<RunMarks> {
        self.saved(name)
            .map_or(Some(RunMarks::GUARDED), |s| s.map(|s| s.all()))
    }

    fn old(&self) -> Old {
        match std::fs::read(&self.old) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_or(Old::Every, Old::Listed),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Old::Gone,
            Err(_) => Old::Every,
        }
    }

    pub fn of(&self, keys: &[MarkKey]) -> RunMarks {
        if keys.is_empty() {
            return RunMarks::default();
        }
        let old = self.old();
        keys.iter().fold(RunMarks::default(), |all, key| {
            let name = key.name();
            let from_before = match &old {
                Old::Gone => false,
                Old::Every => true,
                Old::Listed(names) => names.contains(&name),
            };
            if from_before {
                return RunMarks::GUARDED;
            }
            all.and(self.read(&name).unwrap_or_default())
        })
    }

    pub fn add(&self, key: &MarkKey, marks: RunMarks) -> io::Result<()> {
        let name = key.name();
        let _held = self.hold()?;
        let saved = self.saved(&name);
        let known = match &saved {
            Ok(saved) => saved.clone().unwrap_or_default(),
            Err(_) => Saved {
                marks: RunMarks::GUARDED,
                away: None,
            },
        };
        let all = Saved {
            marks: known.marks.and(marks),
            away: known.away.clone(),
        };
        if saved.is_ok() && all == known {
            return Ok(());
        }
        self.write(&name, &all)
    }

    fn write(&self, name: &str, saved: &Saved) -> io::Result<()> {
        write_synced(&self.dir.join(name), &serde_json::to_vec(saved)?)
    }

    pub fn leave(&self, turn: &str, resume: Option<&str>) -> io::Result<()> {
        let _held = self.hold()?;
        for name in names_of(turn, resume) {
            let known = self.saved(&name)?.unwrap_or_default();
            let away = Some(turn.to_string());
            let marks = known.all();
            self.write(&name, &Saved { marks, away })?;
        }
        Ok(())
    }

    pub fn back(&self, turn: &str, resume: Option<&str>) -> io::Result<()> {
        let _held = self.hold()?;
        for name in names_of(turn, resume) {
            let Some(known) = self.saved(&name)? else {
                continue;
            };
            if known.away.as_deref() != Some(turn) {
                continue;
            }
            let (marks, away) = (known.marks, None);
            if marks.is_clean() {
                gone_is_fine(std::fs::remove_file(self.dir.join(&name)))?;
            } else {
                self.write(&name, &Saved { marks, away })?;
            }
        }
        Ok(())
    }

    pub fn start(&self, turn: &str, resume: Option<&str>, marks: RunMarks) -> io::Result<()> {
        let key = MarkKey::Turn(turn.to_string());
        if marks.is_clean() {
            let _ = std::fs::remove_file(self.dir.join(key.name()));
            return Ok(());
        }
        self.add(&key, marks)?;
        match resume {
            Some(session) => self.add(&MarkKey::Session(session.to_string()), marks),
            None => Ok(()),
        }
    }

    pub fn bind(&self, turn: &str, session: &str) -> io::Result<()> {
        let marks = self.read(&MarkKey::Turn(turn.to_string()).name());
        self.add(
            &MarkKey::Session(session.to_string()),
            marks.unwrap_or_default(),
        )
    }

    fn covered(&self, t: &LoggedTurn, turn: &str) -> bool {
        let session = t.session.clone().map(|s| MarkKey::Session(s).name());
        let session = session.and_then(|name| self.read(&name));
        let turn = self.read(turn).unwrap_or_default();
        session.is_some_and(|s| s.and(turn) == s)
    }

    fn kept(&self, log: &[LoggedTurn], files: &HashSet<String>) -> HashSet<String> {
        let mut keys: Vec<(&LoggedTurn, MarkKey)> = log
            .iter()
            .rev()
            .flat_map(|t| t.keys().map(move |key| (t, key)))
            .collect();
        keys.sort_by_key(|(t, key)| match key {
            MarkKey::Session(_) if t.open => 0,
            _ if t.open => 1,
            _ => 2,
        });
        let mut kept = HashSet::new();
        for (t, key) in keys {
            let name = key.name();
            if kept.len() == MAX_MARKS {
                return kept;
            }
            if !files.contains(&name) {
                continue;
            }
            if matches!(key, MarkKey::Session(_)) || !self.covered(t, &name) {
                kept.insert(name);
            }
        }
        kept
    }

    fn settle_old(&self, log: &[LoggedTurn], running: &str) -> io::Result<()> {
        let listed = match self.old() {
            Old::Gone => return Ok(()),
            Old::Every => None,
            Old::Listed(names) => Some(names),
        };
        let mut seen = HashSet::new();
        let names: Vec<String> = log
            .iter()
            .filter(|t| t.turn != running)
            .filter_map(|t| t.keys().next())
            .map(|key| key.name())
            .filter(|name| listed.as_ref().is_none_or(|l| l.contains(name)))
            .filter(|name| seen.insert(name.clone()))
            .collect();
        if names.is_empty() {
            return gone_is_fine(std::fs::remove_file(&self.old));
        }
        if listed.is_some_and(|l| l.len() == names.len()) {
            return Ok(());
        }
        write_synced(&self.old, &serde_json::to_vec(&names)?)
    }

    pub fn tidy(&self, log: &[LoggedTurn], running: &str) -> io::Result<()> {
        self.settle_old(log, running)?;
        let files: HashSet<String> = match std::fs::read_dir(&self.dir) {
            Ok(files) => files
                .flatten()
                .map(|f| f.file_name().to_string_lossy().into_owned())
                .collect(),
            Err(e) => return gone_is_fine(Err(e)),
        };
        let kept = self.kept(log, &files);
        for name in files.difference(&kept) {
            gone_is_fine(std::fs::remove_file(self.dir.join(name)))?;
        }
        Ok(())
    }
}
