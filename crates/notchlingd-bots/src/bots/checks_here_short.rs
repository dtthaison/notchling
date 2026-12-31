use std::io;
use std::path::{Path, PathBuf};

use super::{entries, named, remove_tree};

const PREFIX: &str = "nl-";
const RANDOM_CHARS: usize = 12;

pub fn short_root() -> PathBuf {
    if cfg!(target_os = "macos") {
        PathBuf::from("/private/tmp")
    } else {
        std::env::temp_dir()
    }
}

pub(super) struct ShortFolder {
    pub(super) at: PathBuf,
    note: PathBuf,
}

fn new_name() -> io::Result<String> {
    let random = notchling_engine::bridge::net::crypto::uuid_v4()
        .map_err(|_| io::Error::from(io::ErrorKind::Other))?;
    let chars = random.chars().filter(|c| *c != '-').take(RANDOM_CHARS);
    Ok(PREFIX.chars().chain(chars).collect())
}

fn plain(name: &str) -> bool {
    name.strip_prefix(PREFIX).is_some_and(|random| {
        random.len() == RANDOM_CHARS && random.bytes().all(|b| b.is_ascii_hexdigit())
    })
}

#[cfg(unix)]
fn make_private(at: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().mode(0o700).create(at)
}

#[cfg(not(unix))]
fn make_private(at: &Path) -> io::Result<()> {
    std::fs::create_dir(at)
}

#[cfg(unix)]
fn ours(at: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let own = unsafe { libc::geteuid() };
    std::fs::symlink_metadata(at).is_ok_and(|meta| meta.is_dir() && meta.uid() == own)
}

#[cfg(not(unix))]
fn ours(at: &Path) -> bool {
    std::fs::symlink_metadata(at).is_ok_and(|meta| meta.is_dir())
}

fn remove(at: &Path, note: &Path) -> io::Result<()> {
    if ours(at) {
        remove_tree(at)?;
    }
    std::fs::remove_file(note)
}

impl ShortFolder {
    pub(super) fn new(notes: &Path, parent: &Path) -> io::Result<ShortFolder> {
        Self::named(&new_name()?, notes, parent)
    }

    fn named(name: &str, notes: &Path, parent: &Path) -> io::Result<ShortFolder> {
        std::fs::create_dir_all(notes)?;
        let (at, note) = (parent.join(name), notes.join(name));
        std::fs::File::create_new(&note)?;
        if let Err(taken) = make_private(&at) {
            let _ = std::fs::remove_file(&note);
            return Err(taken);
        }
        Ok(ShortFolder { at, note })
    }
}

impl Drop for ShortFolder {
    fn drop(&mut self) {
        let _ = remove(&self.at, &self.note);
    }
}

pub(super) fn remove_left(notes: &Path, parent: &Path) -> bool {
    let failed = entries(notes).into_iter().filter(|note| {
        let gone = if plain(named(note)) {
            remove(&parent.join(named(note)), note)
        } else {
            remove_tree(note)
        };
        gone.is_err()
    });
    failed.count() == 0
}

#[cfg(test)]
#[path = "checks_here_short_tests.rs"]
mod short_tests;
