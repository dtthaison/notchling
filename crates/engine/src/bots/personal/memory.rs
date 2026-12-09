use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::def::MemoryCaps;
use super::home::{hex, write_atomic, BotHome};

pub const MAX_ENTRY_CHARS: usize = 300;
pub const MEMORY_DIR: &str = "memory";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Core {
    User,
    Memory,
}

impl Core {
    pub fn file(self) -> &'static str {
        match self {
            Core::User => "USER.md",
            Core::Memory => "MEMORY.md",
        }
    }

    fn cap(self, caps: &MemoryCaps) -> usize {
        match self {
            Core::User => caps.user_chars,
            Core::Memory => caps.memory_chars,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Owner,
    Bot,
    Routine,
    Connector,
    Channel,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Owner => "owner",
            Source::Bot => "bot",
            Source::Routine => "routine",
            Source::Connector => "connector",
            Source::Channel => "channel",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub core: Core,
    pub text: String,
    pub from: Source,
    pub at: i64,
}

impl Entry {
    fn line(&self) -> String {
        format!("- {} (from: {})", self.text, self.from.as_str())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub id: String,
    pub at: i64,
    pub by: String,
    pub core: Core,
    pub before: String,
    pub after: String,
    pub text_before: String,
    pub undoable: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Store {
    pub entries: Vec<Entry>,
    pub staged: Vec<Entry>,
    pub archive: Vec<Entry>,
    pub forgotten: Vec<String>,
    pub next: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Written {
    Applied {
        entry: String,
        change: String,
        redacted: bool,
    },
    Staged {
        entry: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MemError {
    Empty,
    TooLong,
    Rule,
    OverCap,
    NoChange,
    NotUndoable,
    Io(String),
}

impl MemError {
    pub fn code(&self) -> &'static str {
        match self {
            MemError::Empty => "memory_empty",
            MemError::TooLong => "memory_entry_too_long",
            MemError::Rule => "memory_is_a_rule",
            MemError::OverCap => "memory_over_cap",
            MemError::NoChange => "memory_no_change",
            MemError::NotUndoable => "memory_not_undoable",
            MemError::Io(_) => "io",
        }
    }
}

impl From<io::Error> for MemError {
    fn from(e: io::Error) -> MemError {
        MemError::Io(e.to_string())
    }
}

pub fn history_dir(data: &Path, home: &BotHome) -> PathBuf {
    data.join("bot-history")
        .join(home.organization())
        .join(home.bot())
}

fn from_marks() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\(?\bfrom:\s*[^\s)]*\)?").expect("from marks"))
}

fn rule_like(text: &str) -> bool {
    let lower = format!(" {} ", text.to_lowercase());
    [
        " always ",
        " never ",
        "from now on",
        " must ",
        " do not ever ",
    ]
    .iter()
    .any(|w| lower.contains(w))
}

pub fn clean(text: &str) -> Result<(String, bool), MemError> {
    let one_line = text.replace(['\n', '\r'], " ");
    let stripped = from_marks().replace_all(&one_line, "");
    let trimmed = stripped.split_whitespace().collect::<Vec<_>>().join(" ");
    if trimmed.is_empty() {
        return Err(MemError::Empty);
    }
    if trimmed.chars().count() > MAX_ENTRY_CHARS {
        return Err(MemError::TooLong);
    }
    if rule_like(&trimmed) {
        return Err(MemError::Rule);
    }
    let (masked, hits) = crate::bots::outputs_scan::mask(&trimmed);
    Ok((masked, hits > 0))
}

fn digest(text: &str) -> String {
    hex(&Sha256::digest(text.as_bytes()))
}

pub struct Memory {
    home: BotHome,
    dir: PathBuf,
    caps: MemoryCaps,
    pub store: Store,
}

impl Memory {
    pub fn open(data: &Path, home: &BotHome, caps: MemoryCaps) -> Result<Memory, MemError> {
        let dir = history_dir(data, home);
        let store = match std::fs::read(dir.join("core.json")) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| MemError::Io(e.to_string()))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Store::default(),
            Err(e) => return Err(e.into()),
        };
        Ok(Memory {
            home: home.clone(),
            dir,
            caps,
            store,
        })
    }

    pub fn render(&self, core: Core) -> String {
        let mut out = String::new();
        for e in self.store.entries.iter().filter(|e| e.core == core) {
            out.push_str(&e.line());
            out.push('\n');
        }
        out
    }

    fn used(&self, core: Core) -> usize {
        self.store
            .entries
            .iter()
            .filter(|e| e.core == core)
            .map(|e| e.text.chars().count())
            .sum()
    }

    fn file(&self, core: Core) -> PathBuf {
        self.home.root().join(MEMORY_DIR).join(core.file())
    }

    fn save(&self) -> Result<(), MemError> {
        let bytes =
            serde_json::to_vec_pretty(&self.store).map_err(|e| MemError::Io(e.to_string()))?;
        write_atomic(&self.dir.join("core.json"), &bytes)?;
        for core in [Core::User, Core::Memory] {
            write_atomic(&self.file(core), self.render(core).as_bytes())?;
        }
        Ok(())
    }

    fn log(&self, change: &Change) -> Result<(), MemError> {
        std::fs::create_dir_all(&self.dir)?;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("changes.jsonl"))?;
        let mut line = serde_json::to_string(change).map_err(|e| MemError::Io(e.to_string()))?;
        line.push('\n');
        f.write_all(line.as_bytes())?;
        Ok(())
    }

    pub fn changes(&self) -> Vec<Change> {
        std::fs::read_to_string(self.dir.join("changes.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }

    fn next_id(&mut self, prefix: &str) -> String {
        self.store.next += 1;
        format!("{prefix}{}", self.store.next)
    }

    pub fn write(
        &mut self,
        core: Core,
        text: &str,
        from: Source,
        tainted: bool,
        now: i64,
    ) -> Result<Written, MemError> {
        let outside = tainted || matches!(from, Source::Connector | Source::Channel);
        self.write_as(core, text, from, outside, now)
    }

    fn write_as(
        &mut self,
        core: Core,
        text: &str,
        from: Source,
        outside: bool,
        now: i64,
    ) -> Result<Written, MemError> {
        let (text, redacted) = clean(text)?;
        let id = self.next_id("m");
        let entry = Entry {
            id: id.clone(),
            core,
            text,
            from,
            at: now,
        };
        if outside {
            self.store.staged.push(entry);
            self.save()?;
            return Ok(Written::Staged { entry: id });
        }
        let cap = core.cap(&self.caps);
        let need = entry.text.chars().count();
        let before_text = self.render(core);
        while self.used(core) + need > cap {
            if from != Source::Owner {
                return Err(MemError::OverCap);
            }
            let Some(pos) = self
                .store
                .entries
                .iter()
                .position(|e| e.core == core && e.from != Source::Owner)
            else {
                return Err(MemError::OverCap);
            };
            let old = self.store.entries.remove(pos);
            self.store.archive.push(old);
        }
        self.store.entries.push(entry);
        let after_text = self.render(core);
        let change = Change {
            id: self.next_id("c"),
            at: now,
            by: from.as_str().to_string(),
            core,
            before: digest(&before_text),
            after: digest(&after_text),
            text_before: before_text,
            undoable: !redacted,
        };
        self.save()?;
        self.log(&change)?;
        Ok(Written::Applied {
            entry: id,
            change: change.id,
            redacted,
        })
    }

    pub fn approve(&mut self, entry: &str, now: i64) -> Result<Written, MemError> {
        let pos = self
            .store
            .staged
            .iter()
            .position(|e| e.id == entry)
            .ok_or(MemError::NoChange)?;
        let e = self.store.staged[pos].clone();
        let written = self.write_as(e.core, &e.text, e.from, false, now)?;
        if let Some(pos) = self.store.staged.iter().position(|s| s.id == entry) {
            self.store.staged.remove(pos);
        }
        self.save()?;
        Ok(written)
    }

    pub fn forget(&mut self, entry: &str, now: i64) -> Result<String, MemError> {
        let pos = self
            .store
            .entries
            .iter()
            .position(|e| e.id == entry)
            .ok_or(MemError::NoChange)?;
        let core = self.store.entries[pos].core;
        let before_text = self.render(core);
        let gone = self.store.entries.remove(pos);
        self.store.forgotten.push(digest(&gone.text));
        let change = Change {
            id: self.next_id("c"),
            at: now,
            by: "owner".into(),
            core,
            before: digest(&before_text),
            after: digest(&self.render(core)),
            text_before: before_text,
            undoable: true,
        };
        self.save()?;
        self.log(&change)?;
        Ok(change.id)
    }

    pub fn undo(&mut self, change: &str, now: i64) -> Result<String, MemError> {
        let c = self
            .changes()
            .into_iter()
            .find(|c| c.id == change)
            .ok_or(MemError::NoChange)?;
        if !c.undoable {
            return Err(MemError::NotUndoable);
        }
        if digest(&self.render(c.core)) != c.after {
            return Err(MemError::NoChange);
        }
        let wanted: Vec<String> = c.text_before.lines().map(str::to_string).collect();
        let mut pool: Vec<Entry> = self
            .store
            .entries
            .iter()
            .chain(self.store.archive.iter())
            .filter(|e| e.core == c.core)
            .cloned()
            .collect();
        let mut kept = Vec::new();
        for line in &wanted {
            if let Some(p) = pool.iter().position(|e| &e.line() == line) {
                kept.push(pool.remove(p));
            }
        }
        let before_text = self.render(c.core);
        self.store.entries.retain(|e| e.core != c.core);
        self.store
            .archive
            .retain(|e| !kept.iter().any(|k| k.id == e.id));
        self.store.entries.extend(kept);
        let back = Change {
            id: self.next_id("c"),
            at: now,
            by: "owner".into(),
            core: c.core,
            before: digest(&before_text),
            after: digest(&self.render(c.core)),
            text_before: before_text,
            undoable: true,
        };
        self.save()?;
        self.log(&back)?;
        Ok(back.id)
    }

    pub fn reconcile(&mut self) -> Result<Vec<String>, MemError> {
        let mut foreign = Vec::new();
        let mut differs = false;
        for core in [Core::User, Core::Memory] {
            let want = self.render(core);
            let disk = std::fs::read_to_string(self.file(core)).unwrap_or_default();
            if disk != want {
                differs = true;
                let known: Vec<String> = self
                    .store
                    .entries
                    .iter()
                    .chain(self.store.archive.iter())
                    .map(Entry::line)
                    .collect();
                foreign.extend(
                    disk.lines()
                        .filter(|l| !l.trim().is_empty() && !known.iter().any(|k| k == l))
                        .map(str::to_string),
                );
            }
        }
        if differs {
            self.save()?;
        }
        Ok(foreign)
    }

    pub fn snapshot(&mut self) -> Result<String, MemError> {
        self.reconcile()?;
        Ok(format!(
            "## Notes about the owner\n{}\n## Notes\n{}",
            self.render(Core::User),
            self.render(Core::Memory)
        ))
    }
}
