use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PathError {
    Outside,
    Link,
    NotFile,
    Missing,
    TooBig,
    Exists,
    Io,
}

fn io_kind(e: &std::io::Error) -> PathError {
    match e.kind() {
        std::io::ErrorKind::NotFound => PathError::Missing,
        std::io::ErrorKind::AlreadyExists => PathError::Exists,
        _ => PathError::Io,
    }
}

fn inside(base: &Path, candidate: &Path) -> Option<(PathBuf, PathBuf)> {
    let canon = fs::canonicalize(base).ok()?;
    let rest = candidate
        .strip_prefix(base)
        .or_else(|_| candidate.strip_prefix(&canon))
        .ok()?
        .to_path_buf();
    Some((canon, rest))
}

pub(crate) fn read_inside(bases: &[PathBuf], path: &str, max: usize) -> Result<Vec<u8>, PathError> {
    let given = Path::new(path);
    if given
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(PathError::Outside);
    }
    let candidate = if given.is_absolute() {
        given.to_path_buf()
    } else {
        bases.first().ok_or(PathError::Outside)?.join(given)
    };
    let (base, rest) = bases
        .iter()
        .find_map(|b| inside(b, &candidate))
        .ok_or(PathError::Outside)?;
    if rest.as_os_str().is_empty() {
        return Err(PathError::NotFile);
    }
    let mut at = base;
    let mut last = None;
    for part in rest.components() {
        let Component::Normal(name) = part else {
            return Err(PathError::Outside);
        };
        at.push(name);
        let meta = fs::symlink_metadata(&at).map_err(|e| io_kind(&e))?;
        if meta.file_type().is_symlink() {
            return Err(PathError::Link);
        }
        last = Some(meta);
    }
    let meta = last.ok_or(PathError::NotFile)?;
    if !meta.file_type().is_file() {
        return Err(PathError::NotFile);
    }
    let file = fs::File::open(&at).map_err(|e| io_kind(&e))?;
    let held = file.metadata().map_err(|e| io_kind(&e))?;
    if !same_file(&held, &meta) || !held.is_file() {
        return Err(PathError::Link);
    }
    if held.len() > max as u64 {
        return Err(PathError::TooBig);
    }
    let mut bytes = Vec::new();
    file.take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| io_kind(&e))?;
    if bytes.len() > max {
        return Err(PathError::TooBig);
    }
    Ok(bytes)
}

pub(crate) fn write_new(path: &str, bytes: &[u8]) -> Result<PathBuf, PathError> {
    let target = Path::new(path);
    if !target.is_absolute() {
        return Err(PathError::Outside);
    }
    if target
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(PathError::Outside);
    }
    let parent = target.parent().ok_or(PathError::Outside)?;
    if !fs::metadata(parent).map_err(|e| io_kind(&e))?.is_dir() {
        return Err(PathError::NotFile);
    }
    let mut file = create_new_private(target).map_err(|e| io_kind(&e))?;
    file.write_all(bytes).map_err(|e| io_kind(&e))?;
    file.sync_all().map_err(|e| io_kind(&e))?;
    Ok(target.to_path_buf())
}

#[cfg(unix)]
fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    a.dev() == b.dev() && a.ino() == b.ino()
}

#[cfg(not(unix))]
fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    a.len() == b.len() && a.modified().ok() == b.modified().ok()
}

#[cfg(unix)]
fn create_new_private(path: &Path) -> std::io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn create_new_private(path: &Path) -> std::io::Result<fs::File> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}
