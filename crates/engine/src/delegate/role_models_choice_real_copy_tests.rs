use super::*;
use crate::accounts::ids::KEY_FILE;
use crate::cost::account_log;
use crate::cost::ledger;
use notchling_platform::files;
use std::io::Read as _;
use std::path::PathBuf;
use std::time::SystemTime;

pub(super) const UNREADABLE: &str = "the data folder can't be read";
pub(super) const BROKEN: &str = "a copied database can't be read";
const CHANGING: &str = "a database changed each time it was copied; run again";
const NO_COPY: &str = "no private folder for the copy";

const DAEMON: &str = "daemon";
const TRIES: usize = 20;
const WAL_HEAD: usize = 32;

pub(super) struct Copied {
    _all: TempDir,
    pub data: PathBuf,
}

impl Copied {
    pub fn database(&self, name: &str) -> Option<PathBuf> {
        let file = self.data.join(DAEMON).join(name);
        file.is_file().then_some(file)
    }
}

pub(super) const EVENTS: &str = "events.db";

type Stamp = (Option<(u64, Option<SystemTime>)>, Vec<u8>);

fn stamp(database: &Path, wal: &Path) -> Stamp {
    let meta = std::fs::metadata(database).ok();
    let mut head = Vec::new();
    if let Ok(file) = std::fs::File::open(wal) {
        let _ = file.take(WAL_HEAD as u64).read_to_end(&mut head);
    }
    (meta.map(|meta| (meta.len(), meta.modified().ok())), head)
}

fn with_wal(file: &Path) -> PathBuf {
    let mut name = file.as_os_str().to_os_string();
    name.push("-wal");
    PathBuf::from(name)
}

pub(super) fn copy_database(from: &Path, to: &Path) -> Result<(), &'static str> {
    if !from.is_file() {
        return Ok(());
    }
    let (wal, wal_copy) = (with_wal(from), with_wal(to));
    for _ in 0..TRIES {
        let before = stamp(from, &wal);
        std::fs::copy(from, to).map_err(|_| UNREADABLE)?;
        let _ = std::fs::remove_file(&wal_copy);
        let whole = !wal.is_file() || std::fs::copy(&wal, &wal_copy).is_ok();
        if whole && before == stamp(from, &wal) {
            return Ok(());
        }
    }
    Err(CHANGING)
}

fn copy_file(from: &Path, to: &Path) -> Result<(), &'static str> {
    match std::fs::copy(from, to) {
        Err(_) if from.exists() => Err(UNREADABLE),
        _ => Ok(()),
    }
}

pub(super) fn copied(folder: &Path) -> Result<Copied, &'static str> {
    if !folder.is_dir() {
        return Err(UNREADABLE);
    }
    let all = TempDir::new("replay-real-copy");
    let data = all.path("data");
    for dir in [data.clone(), data.join(DAEMON), data.join(record::FOLDER)] {
        files::ensure_private_dir(&dir).map_err(|_| NO_COPY)?;
    }
    let plain = [
        "settings.json",
        "catalog.json",
        claude_log::FILE_NAME,
        account_log::FILE_NAME,
    ];
    for name in plain {
        copy_file(&folder.join(name), &data.join(name))?;
    }
    for name in ["accounts.json", KEY_FILE] {
        let own = Path::new(DAEMON).join(name);
        copy_file(&folder.join(&own), &data.join(&own))?;
    }
    let main = crate::store::DB_NAME;
    copy_database(&folder.join(main), &data.join(main))?;
    for name in [ledger::FILE, EVENTS] {
        let own = Path::new(DAEMON).join(name);
        copy_database(&folder.join(&own), &data.join(&own))?;
    }
    let jobs = folder.join(record::FOLDER);
    if jobs.is_dir() {
        for entry in std::fs::read_dir(&jobs).map_err(|_| UNREADABLE)? {
            let path = entry.map_err(|_| UNREADABLE)?.path();
            let name = path.file_name().filter(|_| path.is_file());
            if let Some(name) = name.filter(|_| path.extension().is_some_and(|x| x == "json")) {
                copy_file(&path, &data.join(record::FOLDER).join(name))?;
            }
        }
    }
    Ok(Copied { _all: all, data })
}
