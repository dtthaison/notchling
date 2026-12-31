use sha2::{Digest, Sha256};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use super::def::{valid_slug, MAX_NAME, MAX_ORG};

pub const DEF_FILE: &str = "bot.toml";
pub const SOUL_FILE: &str = "SOUL.md";
pub const PINNED_FILES: &[&str] = &[DEF_FILE, SOUL_FILE, "CLAUDE.md", "AGENTS.md"];
pub const PINNED_DIRS: &[&str] = &["soul", "prompts", "skills"];
pub const DATA_DIRS: &[&str] = &["memory", "media", "work"];
pub const STAGING_MARK: &str = ".installing-";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BotHome {
    root: PathBuf,
    organization: String,
    bot: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HomeError {
    Name,
    Organization,
}

pub fn homes_root(data: &Path) -> PathBuf {
    data.join("bots").join("homes")
}

impl BotHome {
    pub fn new(data: &Path, organization: &str, bot: &str) -> Result<BotHome, HomeError> {
        if !valid_slug(bot, MAX_NAME) {
            return Err(HomeError::Name);
        }
        if organization.chars().count() > MAX_ORG
            || !notchling_engine::organizations::valid_id(organization)
        {
            return Err(HomeError::Organization);
        }
        Ok(BotHome {
            root: homes_root(data).join(organization).join(bot),
            organization: organization.to_string(),
            bot: bot.to_string(),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn organization(&self) -> &str {
        &self.organization
    }

    pub fn bot(&self) -> &str {
        &self.bot
    }

    pub fn file(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    pub fn work(&self) -> PathBuf {
        self.root.join("work")
    }

    pub fn staged(&self) -> BotHome {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        let name = format!(
            ".{}{STAGING_MARK}{}-{n}-{nanos}",
            self.bot,
            std::process::id()
        );
        BotHome {
            root: self.root.with_file_name(name),
            organization: self.organization.clone(),
            bot: self.bot.clone(),
        }
    }

    pub fn exists(&self) -> bool {
        self.root.join(DEF_FILE).is_file()
    }

    pub fn lay_out(&self) -> io::Result<()> {
        for dir in PINNED_DIRS.iter().chain(DATA_DIRS.iter()) {
            std::fs::create_dir_all(self.root.join(dir))?;
        }
        Ok(())
    }

    pub fn pinned(&self) -> io::Result<Vec<(String, Vec<u8>)>> {
        let mut out = Vec::new();
        for name in PINNED_FILES {
            let path = self.root.join(name);
            match std::fs::symlink_metadata(&path) {
                Ok(m) if m.file_type().is_symlink() => {
                    let target = std::fs::read_link(&path)?;
                    out.push((
                        format!("{name}@"),
                        target.to_string_lossy().into_owned().into_bytes(),
                    ));
                }
                Ok(_) => out.push((name.to_string(), std::fs::read(&path)?)),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        for dir in PINNED_DIRS {
            walk(&self.root, &self.root.join(dir), &mut out)?;
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }

    pub fn definition_hash(&self) -> io::Result<String> {
        let mut h = Sha256::new();
        h.update(b"bot-home-v2\0");
        for (rel, bytes) in self.pinned()? {
            h.update(rel.as_bytes());
            h.update(b"\0");
            h.update((bytes.len() as u64).to_le_bytes());
            h.update(&bytes);
        }
        Ok(hex(&h.finalize()))
    }

    pub fn writable(&self, path: &Path) -> bool {
        let joined = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.root.join(path)
        };
        if joined
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
        {
            return false;
        }
        let work = self.work();
        if !joined.starts_with(&work) || joined == work {
            return false;
        }
        let mut probe = joined.as_path();
        loop {
            if probe == work {
                return true;
            }
            if let Ok(m) = std::fs::symlink_metadata(probe) {
                if m.file_type().is_symlink() {
                    return false;
                }
            }
            match probe.parent() {
                Some(p) => probe = p,
                None => return false,
            }
        }
    }
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) -> io::Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            let target = std::fs::read_link(&path)?;
            out.push((
                format!("{rel}@"),
                target.to_string_lossy().into_owned().into_bytes(),
            ));
        } else if kind.is_dir() {
            out.push((format!("{rel}/"), Vec::new()));
            walk(root, &path, out)?;
        } else {
            out.push((rel, std::fs::read(&path)?));
        }
    }
    Ok(())
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn has_link(dir: &Path) -> io::Result<bool> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_symlink() || (kind.is_dir() && has_link(&entry.path())?) {
            return Ok(true);
        }
    }
    Ok(false)
}

pub fn has_link_outside_work(root: &Path) -> io::Result<bool> {
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            return Ok(true);
        }
        if kind.is_dir() && entry.file_name() != "work" && has_link(&entry.path())? {
            return Ok(true);
        }
    }
    Ok(false)
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace(path, bytes, &|_| Ok(()))
}

pub fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace(path, bytes, &std::fs::File::sync_all)?;
    #[cfg(unix)]
    if let Some(folder) = path.parent() {
        let _ = std::fs::File::open(folder).and_then(|folder| folder.sync_all());
    }
    Ok(())
}

pub(super) fn replace(
    path: &Path,
    bytes: &[u8],
    settle: &dyn Fn(&std::fs::File) -> io::Result<()>,
) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let name = path
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.tmp-{}-{n}-{nanos}", std::process::id()));
    std::fs::File::create(&tmp)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            settle(&file)
        })
        .and_then(|()| std::fs::rename(&tmp, path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
}
