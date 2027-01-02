use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const MAX_PATHS: usize = 200_000;
pub const MAX_READ: usize = 64 * 1024;
pub const MAX_COUNTED: usize = 4 * 1024 * 1024;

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

const REBUILT_DIRS: &[&str] = &[
    "target",
    "node_modules",
    ".dart_tool",
    ".gradle",
    "__pycache__",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
    ".next",
    ".nuxt",
    ".turbo",
    ".parcel-cache",
];

const FINDER_FILE: &str = ".DS_Store";

pub trait Files {
    fn list(&self) -> Listing;
    fn read(&self, path: &str, max: usize) -> Option<String>;
    fn lines(&self, path: &str) -> Option<usize> {
        let text = self.read(path, MAX_READ)?;
        (text.len() < MAX_READ).then(|| text.lines().count())
    }
    fn failed(&self) -> Option<String> {
        None
    }
    fn tracked(&self) -> bool {
        false
    }
}

#[derive(Debug, Default)]
pub struct Tally {
    read: u64,
    ends: usize,
    open: bool,
}

impl Tally {
    pub fn of(from: impl Read) -> Option<usize> {
        let mut tally = Tally::default();
        std::io::copy(&mut from.take(MAX_COUNTED as u64 + 1), &mut tally).ok()?;
        tally.lines()
    }

    pub fn lines(&self) -> Option<usize> {
        (self.read <= MAX_COUNTED as u64).then_some(self.ends + usize::from(self.open))
    }
}

impl Write for Tally {
    fn write(&mut self, part: &[u8]) -> std::io::Result<usize> {
        self.read += part.len() as u64;
        self.ends += part.iter().filter(|byte| **byte == b'\n').count();
        self.open = part.last().map_or(self.open, |last| *last != b'\n');
        Ok(part.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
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

pub fn kept_path(path: &str) -> bool {
    path.match_indices('/').all(|(at, _)| {
        let dir = &path[..at];
        kept_dir(dir, dir.rsplit('/').next().unwrap_or(dir))
    })
}

pub fn rebuilt(path: &str) -> bool {
    let folder = path.strip_suffix('/');
    let name = folder.unwrap_or(path).rsplit('/').next();
    name.is_some_and(|name| match folder {
        Some(_) => REBUILT_DIRS.contains(&name),
        None => name == FINDER_FILE,
    })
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

    fn lines(&self, path: &str) -> Option<usize> {
        Tally::of(file_under(&self.root, path)?)
    }
}

pub const MAX_SCRIPT: usize = 4 * 1024 * 1024;
pub const LINK: &str = "is a link";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Probe {
    Missing,
    Folder,
    File(Vec<u8>),
    Refused(String),
}

enum OpenFail {
    Missing,
    UnderFile,
    Link,
    Other,
}

const UNDER_FILE: &str = "sits under a file that is not a folder";

fn bad_path(path: &str) -> bool {
    path.is_empty()
        || path
            .split('/')
            .any(|part| part == ".." || part == "." || part.is_empty())
}

fn file_under(root: &Path, path: &str) -> Option<std::fs::File> {
    if bad_path(path) {
        return None;
    }
    let file = open_entry(root, path).ok()?;
    file.metadata().ok()?.is_file().then_some(file)
}

pub fn read_bytes_under(root: &Path, path: &str, max: usize) -> Option<Vec<u8>> {
    let file = file_under(root, path)?;
    let mut buf = Vec::new();
    file.take(max as u64).read_to_end(&mut buf).ok()?;
    Some(buf)
}

pub fn probe_under(root: &Path, path: &str, cap: usize) -> Probe {
    probe_with(root, path, cap, false)
}

pub fn probe_strict(root: &Path, path: &str, cap: usize) -> Probe {
    probe_with(root, path, cap, true)
}

fn probe_with(root: &Path, path: &str, cap: usize, strict: bool) -> Probe {
    if bad_path(path) {
        return Probe::Missing;
    }
    let file = match open_entry(root, path) {
        Ok(f) => f,
        Err(OpenFail::Missing) => return Probe::Missing,
        Err(OpenFail::UnderFile) if strict => return Probe::Refused(UNDER_FILE.to_string()),
        Err(OpenFail::UnderFile) => return Probe::Missing,
        Err(OpenFail::Link) => return Probe::Refused(LINK.to_string()),
        Err(OpenFail::Other) => return Probe::Refused("can't be read".to_string()),
    };
    let Ok(meta) = file.metadata() else {
        return Probe::Refused("can't be read".to_string());
    };
    if meta.is_dir() {
        return Probe::Folder;
    }
    if !meta.is_file() {
        return Probe::Refused("is not a regular file".to_string());
    }
    let mut buf = Vec::new();
    if file.take(cap as u64 + 1).read_to_end(&mut buf).is_err() {
        return Probe::Refused("can't be read".to_string());
    }
    if buf.len() > cap {
        return Probe::Refused(format!("is over {} MiB", cap / (1024 * 1024)));
    }
    Probe::File(buf)
}

fn classify(root: &Path, parts: &[&str], last: bool) -> OpenFail {
    let mut at = root.to_path_buf();
    for (i, part) in parts.iter().enumerate() {
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Ok(m) if m.file_type().is_symlink() => return OpenFail::Link,
            Ok(m) if m.is_dir() => {}
            Ok(_) if last && i + 1 == parts.len() => return OpenFail::Other,
            Ok(_) => return OpenFail::UnderFile,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return OpenFail::Missing,
            Err(_) => return OpenFail::Other,
        }
    }
    OpenFail::Other
}

#[cfg(unix)]
fn open_entry(root: &Path, path: &str) -> Result<std::fs::File, OpenFail> {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    let top = CString::new(root.as_os_str().as_bytes()).map_err(|_| OpenFail::Other)?;
    let fd = unsafe {
        libc::open(
            top.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(OpenFail::Other);
    }
    let mut at = unsafe { OwnedFd::from_raw_fd(fd) };
    let parts: Vec<&str> = path.split('/').collect();
    for (i, part) in parts.iter().enumerate() {
        let name = CString::new(*part).map_err(|_| OpenFail::Other)?;
        let kind = if i + 1 == parts.len() {
            libc::O_NONBLOCK
        } else {
            libc::O_DIRECTORY
        };
        let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | kind;
        let next = unsafe { libc::openat(at.as_raw_fd(), name.as_ptr(), flags) };
        if next < 0 {
            return Err(classify(root, &parts[..=i], i + 1 == parts.len()));
        }
        at = unsafe { OwnedFd::from_raw_fd(next) };
    }
    Ok(std::fs::File::from(at))
}

#[cfg(not(unix))]
fn open_entry(root: &Path, path: &str) -> Result<std::fs::File, OpenFail> {
    let parts: Vec<&str> = path.split('/').collect();
    let mut at = root.to_path_buf();
    for (i, part) in parts.iter().enumerate() {
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Ok(m) if m.file_type().is_symlink() => return Err(OpenFail::Link),
            Ok(_) => {}
            Err(_) => return Err(classify(root, &parts[..=i], i + 1 == parts.len())),
        }
    }
    std::fs::File::open(&at).map_err(|_| OpenFail::Other)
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

    fn lines(&self, path: &str) -> Option<usize> {
        Tally::of(self.files.get(path)?.as_bytes())
    }
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod files_tests;
