use super::*;
use crate::accounts::ids::KEY_FILE;
use crate::cost::account_log;
use crate::cost::ledger;
use notchling_platform::files;
use std::fs::File;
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

const COPY: &str = "replay-real-copy";
const MARK: &str = "made-by-the-replay";

pub(super) struct Copied {
    _held: File,
    _all: TempDir,
    pub data: PathBuf,
}

fn marked(folder: &Path) -> std::io::Result<File> {
    let unlocked = folder.join(format!("{MARK}-unlocked"));
    let mark = File::create_new(&unlocked)?;
    mark.lock()?;
    std::fs::rename(&unlocked, folder.join(MARK))?;
    Ok(mark)
}

fn is_left_over(folder: &Path) -> bool {
    let own = std::fs::symlink_metadata(folder).is_ok_and(|meta| meta.is_dir());
    let mark = || File::open(folder.join(MARK)).ok();
    own && mark().is_some_and(|mark| mark.try_lock().is_ok())
}

pub(super) fn sweep(root: &Path) -> usize {
    let entries = std::fs::read_dir(root).into_iter().flatten().flatten();
    let ours = entries.filter(|entry| {
        let name = entry.file_name();
        let named = name.to_string_lossy();
        named.starts_with(&format!("notchling-{COPY}-")) && is_left_over(&entry.path())
    });
    ours.filter(|entry| std::fs::remove_dir_all(entry.path()).is_ok())
        .count()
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
    let all = TempDir::new(COPY);
    let held = marked(all.root()).map_err(|_| NO_COPY)?;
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
    Ok(Copied {
        _held: held,
        _all: all,
        data,
    })
}

#[cfg(unix)]
#[test]
fn only_a_copy_this_test_made_and_nobody_uses_is_swept() {
    let root = TempDir::new("replay-real-sweep");
    let named = |tail: &str| format!("notchling-{COPY}-{tail}");
    let folder = |name: &str| {
        root.write(&format!("{name}/data/jobs.json"), PROMPT);
        root.path(name)
    };
    let (left, used) = (folder(&named("1-0")), folder(&named("2-0")));
    drop(marked(&left).unwrap());
    let held = marked(&used).unwrap();
    let unmarked = folder(&named("3-0"));
    let other = folder("somebody-else");
    drop(marked(&other).unwrap());
    let link = root.path(&named("4-0"));
    std::os::unix::fs::symlink(&other, &link).unwrap();
    assert_eq!(sweep(root.root()), 1);
    assert!(!left.exists(), "a run that was ended left it");
    for kept in [&used, &unmarked, &other, &link] {
        assert!(kept.join("data/jobs.json").is_file(), "{kept:?}");
    }
    drop(held);
    assert_eq!(sweep(root.root()), 1);
    assert!(!used.exists());
}

#[test]
fn a_copy_is_held_while_it_is_used() {
    let data = TempDir::new("replay-real-held");
    let copy = copied(data.root()).unwrap();
    let folder = copy.data.parent().unwrap().to_path_buf();
    assert!(folder.join(MARK).is_file());
    assert!(!is_left_over(&folder));
    drop(copy);
    assert!(!folder.exists());
}
