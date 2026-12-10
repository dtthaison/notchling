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
        let buf = read_bytes_under(&self.root, path, max.min(MAX_READ))?;
        Some(String::from_utf8_lossy(&buf).into_owned())
    }
}

pub const MAX_SCRIPT: usize = 4 * 1024 * 1024;

pub fn read_bytes_under(root: &Path, path: &str, max: usize) -> Option<Vec<u8>> {
    if path.is_empty()
        || path
            .split('/')
            .any(|part| part == ".." || part == "." || part.is_empty())
    {
        return None;
    }
    let file = open_under(root, path)?;
    let mut buf = Vec::new();
    file.take(max as u64).read_to_end(&mut buf).ok()?;
    Some(buf)
}

#[cfg(unix)]
fn open_under(root: &Path, path: &str) -> Option<std::fs::File> {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    let top = CString::new(root.as_os_str().as_bytes()).ok()?;
    let fd = unsafe {
        libc::open(
            top.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return None;
    }
    let mut at = unsafe { OwnedFd::from_raw_fd(fd) };
    let parts: Vec<&str> = path.split('/').collect();
    for (i, part) in parts.iter().enumerate() {
        let name = CString::new(*part).ok()?;
        let kind = if i + 1 == parts.len() {
            libc::O_NONBLOCK
        } else {
            libc::O_DIRECTORY
        };
        let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | kind;
        let next = unsafe { libc::openat(at.as_raw_fd(), name.as_ptr(), flags) };
        if next < 0 {
            return None;
        }
        at = unsafe { OwnedFd::from_raw_fd(next) };
    }
    let file = std::fs::File::from(at);
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    Some(file)
}

#[cfg(not(unix))]
fn open_under(root: &Path, path: &str) -> Option<std::fs::File> {
    let mut at = root.to_path_buf();
    for part in path.split('/') {
        at.push(part);
        if std::fs::symlink_metadata(&at)
            .ok()?
            .file_type()
            .is_symlink()
        {
            return None;
        }
    }
    let file = std::fs::File::open(&at).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    Some(file)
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
