use super::login;
use std::fs;
use std::io;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const FOLDER: &str = "agy-refresh";
pub const DELEGATE_FOLDER: &str = "agy-delegate";
pub const TOKEN_FILES: [&str; 2] = [
    ".gemini/antigravity-cli/antigravity-oauth-token",
    ".gemini/jetski-standalone-oauth-token",
];
pub const CALLED: &str = "browser-called";

const PASSED_ON: [&str; 8] = [
    "LANG",
    "LC_ALL",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "NO_PROXY",
    "https_proxy",
    "http_proxy",
    "no_proxy",
];

static COUNTER: AtomicU64 = AtomicU64::new(0);

pub struct ScopedHome {
    root: PathBuf,
}

pub struct Tokens {
    pub names: Vec<&'static str>,
    pub texts: Vec<String>,
}

pub struct Cleanup {
    pub retried: bool,
    pub left_behind: bool,
}

fn private_dir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    builder.mode(0o700);
    builder.create(path)
}

pub fn random_name() -> String {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut bytes = [0u8; 8];
    if SystemRandom::new().fill(&mut bytes).is_err() {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        bytes = (std::process::id() as u64)
            .wrapping_mul(0x9e37_79b9)
            .wrapping_add(n)
            .to_le_bytes();
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn stub(path: &Path, called: &Path) -> io::Result<()> {
    use std::io::Write;
    let body = format!("#!/bin/sh\necho called > '{}'\nexit 1\n", called.display());
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o700);
    let mut file = options.open(path)?;
    file.write_all(body.as_bytes())
}

impl ScopedHome {
    pub fn create(data_dir: &Path) -> io::Result<ScopedHome> {
        ScopedHome::create_in(data_dir, FOLDER)
    }

    pub fn create_in(data_dir: &Path, folder: &str) -> io::Result<ScopedHome> {
        let parent = data_dir.join(folder);
        private_dir(&parent)?;
        let root = parent.join(random_name());
        if root.to_string_lossy().contains('\'') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the data folder name has a quote",
            ));
        }
        let made = ScopedHome { root };
        private_dir(&made.root)?;
        for part in ["home", "work", "tmp", "bin"] {
            private_dir(&made.root.join(part))?;
        }
        let called = made.root.join(CALLED);
        for name in ["open", "xdg-open"] {
            stub(&made.root.join("bin").join(name), &called)?;
        }
        Ok(made)
    }

    pub fn at(root: PathBuf) -> ScopedHome {
        ScopedHome { root }
    }

    pub fn keep(self) -> PathBuf {
        let kept = std::mem::ManuallyDrop::new(self);
        kept.root.clone()
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    pub fn work(&self) -> PathBuf {
        self.root.join("work")
    }

    pub fn log_file(&self) -> PathBuf {
        self.root.join("agy.log")
    }

    pub fn stage(&self, saved: &str) -> io::Result<()> {
        let mut files = vec![TOKEN_FILES[0]];
        if login::has_id_token(saved) {
            files.push(TOKEN_FILES[1]);
        }
        for name in files {
            let path = self.home().join(name);
            if let Some(dir) = path.parent() {
                private_dir(dir)?;
            }
            notchling_platform::files::write_private_no_follow(&path, saved.as_bytes())
                .map_err(|e| io::Error::other(e.to_string()))?;
        }
        Ok(())
    }

    pub fn env(&self, inherited: &dyn Fn(&str) -> Option<String>) -> Vec<(String, String)> {
        let root = &self.root;
        let path = |p: &str| root.join(p).to_string_lossy().into_owned();
        let mut env = vec![
            (
                "PATH".to_string(),
                format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", path("bin")),
            ),
            ("HOME".to_string(), path("home")),
            ("TMPDIR".to_string(), path("tmp")),
            ("PWD".to_string(), path("work")),
        ];
        env.extend(delegate_env(root));
        for name in PASSED_ON {
            if let Some(value) = inherited(name).filter(|v| !v.is_empty()) {
                env.push((name.to_string(), value));
            }
        }
        env
    }

    pub fn tokens(&self) -> Tokens {
        let mut names = vec![];
        let mut texts = vec![];
        for name in TOKEN_FILES {
            let Ok(data) = fs::read(self.home().join(name)) else {
                continue;
            };
            names.push(name);
            if !data.is_empty() {
                texts.extend(String::from_utf8(data).ok());
            }
        }
        Tokens { names, texts }
    }

    pub fn browser_called(&self) -> bool {
        self.root.join(CALLED).exists()
    }
}

impl Drop for ScopedHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

pub fn clear_with(root: &Path, mut remove: impl FnMut(&Path) -> io::Result<()>) -> Cleanup {
    if !root.exists() {
        return Cleanup {
            retried: false,
            left_behind: false,
        };
    }
    let _ = remove(root);
    Cleanup {
        retried: true,
        left_behind: root.exists(),
    }
}

pub const CHILDREN: &str = "agy.pids";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Proc {
    pub pid: u32,
    pub start: Option<u64>,
    pub group: bool,
}

pub fn delegate_env(root: &Path) -> Vec<(String, String)> {
    let path = |p: &str| root.join(p).to_string_lossy().into_owned();
    vec![
        ("SSH_TTY".to_string(), "notchling-refresh".to_string()),
        ("BROWSER".to_string(), path("bin/open")),
        (
            "AGY_CLI_DISABLE_AUTO_UPDATE".to_string(),
            "true".to_string(),
        ),
        (
            "ANTIGRAVITY_DISABLE_EMBEDDED_RIPGREP".to_string(),
            "true".to_string(),
        ),
    ]
}

pub fn note_child(home: &Path, pid: u32, start: u64) -> io::Result<()> {
    let root = home
        .parent()
        .ok_or_else(|| io::Error::other("no private root"))?;
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join(CHILDREN))?;
    io::Write::write_all(&mut file, format!("{pid} {start}\n").as_bytes())?;
    file.sync_all()
}

pub fn children(root: &Path) -> Vec<Proc> {
    fs::read_to_string(root.join(CHILDREN))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let pid = parts.next()?.parse().ok()?;
            let start = parts.next().and_then(|s| s.parse().ok());
            Some(Proc {
                pid,
                start,
                group: true,
            })
        })
        .collect()
}

#[cfg(unix)]
fn exists(target: libc::pid_t) -> bool {
    let found = unsafe { libc::kill(target, 0) } == 0;
    found || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(unix)]
pub fn running(process: &Proc) -> bool {
    let Ok(pid) = libc::pid_t::try_from(process.pid) else {
        return false;
    };
    if pid <= 0 {
        return false;
    }
    let same = || {
        process
            .start
            .is_none_or(|start| crate::tools::codex::process::start_of(process.pid) == Some(start))
    };
    (exists(pid) && same()) || (process.group && exists(-pid))
}

#[cfg(not(unix))]
pub fn running(_process: &Proc) -> bool {
    true
}

pub fn clear(root: &Path) -> Cleanup {
    clear_with(root, |path| fs::remove_dir_all(path))
}

pub fn sweep(data_dir: &Path) -> usize {
    sweep_in(data_dir, FOLDER) + sweep_in(data_dir, DELEGATE_FOLDER)
}

pub fn sweep_in(data_dir: &Path, folder: &str) -> usize {
    let Ok(entries) = fs::read_dir(data_dir.join(folder)) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|entry| {
            let path = entry.path();
            match fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_dir() => fs::remove_dir_all(&path).is_ok(),
                Ok(_) => fs::remove_file(&path).is_ok(),
                Err(_) => false,
            }
        })
        .count()
}

#[cfg(all(test, unix))]
#[path = "scoped_home_tests.rs"]
mod tests;
