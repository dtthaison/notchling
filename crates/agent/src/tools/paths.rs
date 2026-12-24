use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

pub fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

const LINKS_MOST: usize = 40;

fn reversed(path: &Path) -> Vec<OsString> {
    let parts = path.components().rev();
    parts.map(|part| part.as_os_str().to_os_string()).collect()
}

pub(crate) fn walked(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return Some(lexical(path));
    }
    let mut left = reversed(path);
    let (mut out, mut links) = (PathBuf::new(), 0);
    while let Some(part) = left.pop() {
        if part == ".." {
            out.pop();
        } else if part != "." {
            out.push(&part);
            let Ok(target) = std::fs::read_link(&out) else {
                continue;
            };
            links += 1;
            if links > LINKS_MOST {
                return None;
            }
            out.pop();
            left.extend(reversed(&target));
        }
    }
    Some(out)
}

pub(crate) fn taken(path: &Path) -> PathBuf {
    let dotted = path.components().any(|part| part == Component::ParentDir);
    dotted
        .then(|| walked(path))
        .flatten()
        .unwrap_or_else(|| lexical(path))
}

pub(crate) fn real(path: &Path) -> Result<PathBuf, String> {
    let mut missing = Vec::new();
    let mut at = path.to_path_buf();
    loop {
        match std::fs::symlink_metadata(&at) {
            Ok(_) => match at.canonicalize() {
                Ok(done) => {
                    let mut out = done;
                    for part in missing.iter().rev() {
                        out.push(part);
                    }
                    return Ok(out);
                }
                Err(_) => return Err("a link there points nowhere I can follow".to_string()),
            },
            Err(_) => {
                let Some(name) = at.file_name().map(|n| n.to_os_string()) else {
                    return Err("that path has no existing folder".to_string());
                };
                missing.push(name);
                if !at.pop() {
                    return Err("that path has no existing folder".to_string());
                }
            }
        }
    }
}

pub(crate) fn resolve(cwd: &Path, path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty() {
        return Err("The path is empty.".into());
    }
    let joined = cwd.join(path);
    real(&joined)
}

pub fn confine(cwd: &Path, roots: &[PathBuf], path: &str) -> Result<PathBuf, String> {
    if path.trim().is_empty() {
        return Err("The path is empty.".to_string());
    }
    let given = Path::new(path);
    let joined = if given.is_absolute() {
        given.to_path_buf()
    } else {
        cwd.join(given)
    };
    let resolved = real(&lexical(&joined))?;
    let inside = roots.iter().any(|root| {
        real(&lexical(root))
            .map(|r| resolved.starts_with(&r))
            .unwrap_or(false)
    });
    if inside {
        Ok(resolved)
    } else {
        Err(format!(
            "{path} is outside the folder this session works in ({}).",
            cwd.display()
        ))
    }
}
