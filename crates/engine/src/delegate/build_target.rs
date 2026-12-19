use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const SHARED_NAME: &str = "nl-target-delegate";
const MANIFEST: &str = "Cargo.toml";
const NAME_CHARS: usize = 32;
const HASH_BYTES: usize = 6;

pub fn shared_root() -> PathBuf {
    if cfg!(unix) {
        PathBuf::from(super::agy_confine::SANDBOX_TARGET)
    } else {
        std::env::temp_dir().join(SHARED_NAME)
    }
}

pub fn worktree_of(folder: &Path) -> PathBuf {
    folder
        .ancestors()
        .find(|dir| std::fs::symlink_metadata(dir.join(".git")).is_ok())
        .unwrap_or(folder)
        .to_path_buf()
}

pub fn is_cargo(folder: &Path, worktree: &Path) -> bool {
    folder
        .ancestors()
        .take_while(|dir| dir.starts_with(worktree))
        .any(|dir| dir.join(MANIFEST).is_file())
}

pub fn key(worktree: &Path) -> String {
    let digest = Sha256::digest(worktree.to_string_lossy().as_bytes());
    let hash = digest
        .iter()
        .take(HASH_BYTES)
        .fold(String::new(), |mut hash, b| {
            let _ = write!(hash, "{b:02x}");
            hash
        });
    let name: String = worktree
        .file_name()
        .map(|n| {
            n.to_string_lossy()
                .chars()
                .take(NAME_CHARS)
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                        c
                    } else {
                        '-'
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    if name.is_empty() {
        hash
    } else {
        format!("{name}-{hash}")
    }
}

pub fn dir_in(root: &Path, folder: &Path) -> Option<PathBuf> {
    let folder = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    let worktree = worktree_of(&folder);
    is_cargo(&folder, &worktree).then(|| root.join(key(&worktree)))
}

pub fn dir_for(folder: &str) -> Option<String> {
    dir_in(&shared_root(), Path::new(folder)).map(|dir| dir.to_string_lossy().into_owned())
}

#[cfg(test)]
#[path = "build_target_tests.rs"]
mod tests;
