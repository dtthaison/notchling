use std::borrow::Cow;
use std::path::{Path, PathBuf};

const LONG: &str = "//?/";
const LONG_SHARE: &str = "//?/UNC/";

pub(super) fn plain(path: &str) -> String {
    let slashed = path.replace('\\', "/");
    if let Some(share) = slashed.strip_prefix(LONG_SHARE) {
        return format!("//{share}");
    }
    slashed.strip_prefix(LONG).unwrap_or(&slashed).to_string()
}

pub(super) fn comparable(path: &Path) -> Cow<'_, Path> {
    if cfg!(windows) {
        Cow::Owned(PathBuf::from(plain(&path.to_string_lossy())))
    } else {
        Cow::Borrowed(path)
    }
}

pub(super) fn escape(path: &str, windows: bool) -> String {
    let mut escaped = String::new();
    for c in path.chars() {
        let special = matches!(c, '\\' | '*' | '?' | '[' | ']' | '{' | '}');
        match (special, windows) {
            (true, true) => escaped.extend(['[', c, ']']),
            (true, false) => escaped.extend(['\\', c]),
            (false, _) => escaped.push(c),
        }
    }
    escaped
}

fn root_len(path: &str) -> usize {
    if let Some(rest) = path.strip_prefix("//") {
        let named: Vec<&str> = rest.split('/').take(2).filter(|p| !p.is_empty()).collect();
        return match named.is_empty() {
            true => 0,
            false => 2 + named.join("/").len(),
        };
    }
    let bytes = path.as_bytes();
    let drive = bytes.first().is_some_and(u8::is_ascii_alphabetic) && bytes.get(1) == Some(&b':');
    if drive {
        2
    } else {
        0
    }
}

pub(super) fn windows_glob(base: &str, spec: &str) -> String {
    let (base, spec) = (plain(base), spec.replace('\\', "/"));
    let (base_root, base_rest) = base.split_at(root_len(&base));
    let (own_root, rest) = spec.split_at(root_len(&spec));
    let below_base = own_root.is_empty() && !rest.starts_with('/');
    let start = if below_base { base_rest } else { "" };
    let mut parts: Vec<String> = start
        .split('/')
        .filter(|part| !part.is_empty())
        .map(|part| escape(part, true))
        .collect();
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other.to_string()),
        }
    }
    let root = match own_root {
        "" => escape(base_root, true),
        own => own.to_string(),
    };
    format!("{root}/{}", parts.join("/"))
}

#[cfg(test)]
#[path = "rules_paths_tests.rs"]
mod tests;
