use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io;
use std::path::{Path, PathBuf};

const FOLDER: &str = "delegate-claude-late";
const MAX_FILE: u64 = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Late {
    pub at: f64,
    pub args: Value,
}

impl Late {
    pub fn job(&self) -> Option<&str> {
        self.args.get("job").and_then(Value::as_str)
    }
}

fn file_of(data_dir: &Path, job: &str) -> Option<PathBuf> {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
    (!job.is_empty() && job.len() <= 100 && job.chars().all(plain))
        .then(|| data_dir.join(FOLDER).join(format!("{job}.json")))
}

pub(crate) fn save(data_dir: &Path, late: &Late) -> io::Result<()> {
    let file = late
        .job()
        .and_then(|job| file_of(data_dir, job))
        .ok_or_else(|| io::Error::other("the report names no job"))?;
    std::fs::create_dir_all(data_dir.join(FOLDER))?;
    let temp = file.with_extension("tmp");
    std::fs::write(&temp, serde_json::to_vec(late).map_err(io::Error::other)?)?;
    std::fs::rename(&temp, &file)
}

pub(crate) fn forget(data_dir: &Path, job: &str) {
    if let Some(file) = file_of(data_dir, job) {
        let _ = std::fs::remove_file(file);
    }
}

fn synced_later(data_dir: &Path, job: &str) -> Option<PathBuf> {
    Some(file_of(data_dir, job)?.with_extension("sync"))
}

pub(crate) fn sync_later(data_dir: &Path, job: &str, account: &str) {
    if let Some(file) = synced_later(data_dir, job) {
        let _ = std::fs::create_dir_all(data_dir.join(FOLDER));
        let _ = std::fs::write(file, account);
    }
}

pub(crate) fn to_sync(data_dir: &Path) -> Vec<(PathBuf, String)> {
    with_ending(data_dir, "sync")
        .into_iter()
        .filter_map(|path| {
            let account = std::fs::read_to_string(&path).ok()?;
            Some((path, account))
        })
        .collect()
}

pub(crate) fn files(data_dir: &Path) -> Vec<PathBuf> {
    with_ending(data_dir, "json")
}

fn with_ending(data_dir: &Path, ending: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(data_dir.join(FOLDER)) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|x| x == ending))
        .collect();
    files.sort();
    files
}

pub(crate) fn jobs(data_dir: &Path) -> Vec<String> {
    files(data_dir)
        .iter()
        .filter_map(|path| path.file_stem()?.to_str().map(str::to_string))
        .collect()
}

pub(crate) fn read(path: &Path) -> io::Result<Option<Late>> {
    let meta = std::fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return Ok(None);
    }
    Ok(serde_json::from_slice(&std::fs::read(path)?).ok())
}
