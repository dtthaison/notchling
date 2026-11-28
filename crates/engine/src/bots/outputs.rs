use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use rusqlite::params;
use sha2::{Digest, Sha256};

use super::review_state::ensure;
use super::store::{BotStore, StoreError};

pub const FOLDER: &str = "outputs";
pub const MAX_OUTPUT: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trust {
    Bot,
    Code,
    Outside,
}

impl Trust {
    pub fn as_str(self) -> &'static str {
        match self {
            Trust::Bot => "bot",
            Trust::Code => "code",
            Trust::Outside => "outside",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewOutput<'a> {
    pub kind: &'a str,
    pub mime: &'a str,
    pub run: &'a str,
    pub item: Option<&'a str>,
    pub bot: &'a str,
    pub project: &'a str,
    pub trust: Trust,
    pub created_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputRow {
    pub sha: String,
    pub kind: String,
    pub mime: String,
    pub size: u64,
    pub run: String,
    pub item: Option<String>,
    pub bot: String,
    pub project: String,
    pub trust: String,
    pub created_ms: i64,
    pub pinned: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum OutputError {
    Store(StoreError),
    TooBig,
    Io(String),
    Missing,
}

impl std::fmt::Display for OutputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OutputError::Store(e) => write!(f, "{e}"),
            OutputError::TooBig => write!(f, "output too big"),
            OutputError::Io(e) => write!(f, "{e}"),
            OutputError::Missing => write!(f, "output not found"),
        }
    }
}

impl std::error::Error for OutputError {}

impl From<StoreError> for OutputError {
    fn from(e: StoreError) -> Self {
        OutputError::Store(e)
    }
}

impl From<rusqlite::Error> for OutputError {
    fn from(e: rusqlite::Error) -> Self {
        OutputError::Store(StoreError::Db(e.to_string()))
    }
}

pub fn sha_of(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn is_sha(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub struct OutputStore {
    dir: PathBuf,
}

impl OutputStore {
    pub fn new(data_dir: &Path) -> OutputStore {
        OutputStore {
            dir: data_dir.join("bots").join(FOLDER),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn path_of(&self, sha: &str) -> Option<PathBuf> {
        is_sha(sha).then(|| self.dir.join(sha))
    }

    pub fn put(
        &self,
        store: &BotStore,
        new: &NewOutput<'_>,
        bytes: &[u8],
    ) -> Result<String, OutputError> {
        if bytes.len() > MAX_OUTPUT {
            return Err(OutputError::TooBig);
        }
        let sha = sha_of(bytes);
        self.write_blob(&sha, bytes)?;
        let db = store.lock();
        ensure(&db)?;
        db.execute(
            "INSERT INTO bot_outputs
                 (sha, kind, mime, size, run, item, bot, project, trust, created_ms, pinned)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0)",
            params![
                sha,
                new.kind,
                new.mime,
                bytes.len() as i64,
                new.run,
                new.item,
                new.bot,
                new.project,
                new.trust.as_str(),
                new.created_ms
            ],
        )?;
        Ok(sha)
    }

    fn write_blob(&self, sha: &str, bytes: &[u8]) -> Result<(), OutputError> {
        let io = |e: std::io::Error| OutputError::Io(e.kind().to_string());
        fs::create_dir_all(&self.dir).map_err(io)?;
        let target = self.dir.join(sha);
        if target.is_file() {
            return Ok(());
        }
        let temp = self.dir.join(format!(".{sha}.tmp"));
        let mut file = fs::File::create(&temp).map_err(io)?;
        file.write_all(bytes).map_err(io)?;
        file.sync_all().map_err(io)?;
        drop(file);
        fs::rename(&temp, &target).map_err(io)
    }

    pub fn read(&self, sha: &str) -> Result<Vec<u8>, OutputError> {
        let path = self.path_of(sha).ok_or(OutputError::Missing)?;
        let bytes = fs::read(path).map_err(|_| OutputError::Missing)?;
        if sha_of(&bytes) != sha {
            return Err(OutputError::Missing);
        }
        Ok(bytes)
    }
}

impl BotStore {
    pub fn outputs_of_run(&self, run: &str) -> Result<Vec<OutputRow>, StoreError> {
        let db = self.lock();
        ensure(&db)?;
        let mut query = db.prepare(
            "SELECT sha, kind, mime, size, run, item, bot, project, trust, created_ms, pinned
             FROM bot_outputs WHERE run = ?1 ORDER BY n",
        )?;
        let rows = query.query_map(params![run], |r| {
            Ok(OutputRow {
                sha: r.get(0)?,
                kind: r.get(1)?,
                mime: r.get(2)?,
                size: r.get::<_, i64>(3)? as u64,
                run: r.get(4)?,
                item: r.get(5)?,
                bot: r.get(6)?,
                project: r.get(7)?,
                trust: r.get(8)?,
                created_ms: r.get(9)?,
                pinned: r.get(10)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}
