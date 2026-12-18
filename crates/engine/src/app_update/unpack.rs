use std::ffi::OsString;
use std::path::{Component, Path};

pub const MAX_UNPACKED: u64 = 2 * 1024 * 1024 * 1024;
pub const ZIPINFO: &str = "/usr/bin/zipinfo";

pub fn names_argv(zip: &Path) -> Vec<String> {
    vec![
        ZIPINFO.to_string(),
        "-1".to_string(),
        zip.to_string_lossy().into_owned(),
    ]
}

pub fn entry_ok(name: &str) -> bool {
    let path = Path::new(name);
    let plain = |c: Component| matches!(c, Component::Normal(_) | Component::CurDir);
    !name.is_empty() && !name.starts_with('/') && path.components().all(plain)
}

pub fn entries_ok(listing: &str) -> Result<(), String> {
    match listing.lines().find(|name| !entry_ok(name)) {
        Some(bad) => Err(format!("the update holds an unsafe path: {bad}")),
        None => Ok(()),
    }
}

pub fn stays_inside(root: &Path, link: &Path, target: &Path) -> bool {
    let Some(parent) = link.parent() else {
        return false;
    };
    let Ok(within) = parent.strip_prefix(root) else {
        return false;
    };
    let mut depth: Vec<OsString> = within
        .components()
        .map(|c| c.as_os_str().to_os_string())
        .collect();
    for part in target.components() {
        match part {
            Component::Normal(name) => depth.push(name.to_os_string()),
            Component::CurDir => {}
            Component::ParentDir => {
                if depth.pop().is_none() {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

pub fn inspect(root: &Path, app: &str, cap: u64) -> Result<(), String> {
    let top = std::fs::symlink_metadata(root.join(app));
    if !top.is_ok_and(|m| m.is_dir()) {
        return Err(format!("the download holds no {app} folder"));
    }
    let mut total: u64 = 0;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).map_err(|e| e.to_string())? {
            let path = entry.map_err(|e| e.to_string())?.path();
            let meta = std::fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
            if meta.file_type().is_symlink() {
                let target = std::fs::read_link(&path).map_err(|e| e.to_string())?;
                if !stays_inside(root, &path, &target) {
                    return Err("the update links outside itself".into());
                }
            } else if meta.is_dir() {
                stack.push(path);
            } else {
                total = total.saturating_add(meta.len());
                if total > cap {
                    return Err("the update is too large once unpacked".into());
                }
            }
        }
    }
    Ok(())
}
