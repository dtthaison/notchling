use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const MAX_PATHS: usize = 200_000;
pub const MAX_READ: usize = 64 * 1024;

const SKIPPED_DIRS: &[&str] = &[
    "node_modules",
    "target",
    "build",
    "dist",
    "vendor",
    "Pods",
    "DerivedData",
    "__pycache__",
    "venv",
    "site-packages",
];

const KEPT_HIDDEN_DIRS: &[&str] = &[
    ".github",
    ".gitlab",
    ".circleci",
    ".buildkite",
    ".claude",
    ".cursor",
    ".notchling",
    ".cargo",
    ".config",
    ".fvm",
    ".husky",
];

pub trait Files {
    fn list(&self) -> Listing;
    fn read(&self, path: &str, max: usize) -> Option<String>;
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listing {
    pub paths: Vec<String>,
    pub cut: bool,
}

pub struct DiskFiles {
    root: PathBuf,
}

impl DiskFiles {
    pub fn new(root: &Path) -> DiskFiles {
        DiskFiles {
            root: root.to_path_buf(),
        }
    }
}

pub fn kept_dir(rel: &str, name: &str) -> bool {
    if SKIPPED_DIRS.contains(&name) {
        return false;
    }
    if rel == ".claude/worktrees" {
        return false;
    }
    !name.starts_with('.') || KEPT_HIDDEN_DIRS.contains(&name)
}

impl Files for DiskFiles {
    fn list(&self) -> Listing {
        let mut listing = Listing::default();
        let mut stack = vec![String::new()];
        while let Some(rel) = stack.pop() {
            let dir = if rel.is_empty() {
                self.root.clone()
            } else {
                self.root.join(&rel)
            };
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut names: Vec<(String, bool)> = entries
                .filter_map(|e| e.ok())
                .filter_map(|e| {
                    let kind = e.file_type().ok()?;
                    if kind.is_symlink() {
                        return None;
                    }
                    Some((e.file_name().to_str()?.to_string(), kind.is_dir()))
                })
                .collect();
            names.sort();
            for (name, is_dir) in names.into_iter().rev() {
                let path = if rel.is_empty() {
                    name.clone()
                } else {
                    format!("{rel}/{name}")
                };
                if is_dir {
                    if kept_dir(&path, &name) {
                        stack.push(path);
                    }
                    continue;
                }
                if listing.paths.len() >= MAX_PATHS {
                    listing.cut = true;
                    break;
                }
                listing.paths.push(path);
            }
            if listing.cut {
                break;
            }
        }
        listing.paths.sort();
        listing
    }

    fn read(&self, path: &str, max: usize) -> Option<String> {
        if path.split('/').any(|part| part == ".." || part.is_empty()) {
            return None;
        }
        let mut at = self.root.clone();
        for part in path.split('/') {
            at.push(part);
            let meta = std::fs::symlink_metadata(&at).ok()?;
            if meta.file_type().is_symlink() {
                return None;
            }
        }
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NOFOLLOW);
        }
        let file = options.open(&at).ok()?;
        let mut buf = Vec::new();
        file.take(max.min(MAX_READ) as u64)
            .read_to_end(&mut buf)
            .ok()?;
        Some(String::from_utf8_lossy(&buf).into_owned())
    }
}

#[derive(Debug, Clone, Default)]
pub struct MemFiles {
    pub files: BTreeMap<String, String>,
}

impl MemFiles {
    pub fn new(files: &[(&str, &str)]) -> MemFiles {
        MemFiles {
            files: files
                .iter()
                .map(|(p, t)| (p.to_string(), t.to_string()))
                .collect(),
        }
    }
}

impl Files for MemFiles {
    fn list(&self) -> Listing {
        Listing {
            paths: self.files.keys().cloned().collect(),
            cut: false,
        }
    }

    fn read(&self, path: &str, max: usize) -> Option<String> {
        let text = self.files.get(path)?;
        let mut end = text.len().min(max.min(MAX_READ));
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        Some(text[..end].to_string())
    }
}
