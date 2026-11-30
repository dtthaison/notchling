use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

pub const MAX_DEPTH: usize = 64;

const PROTECTED_DIRS: [&str; 8] = [
    ".git",
    ".github",
    ".claude",
    ".gemini",
    ".codex",
    ".agents",
    ".notchling",
    ".vscode",
];
const PROTECTED_FILES: [&str; 4] = [".mcp.json", "agents.md", "claude.md", "gemini.md"];
const TEST_DIRS: [&str; 6] = [
    "test",
    "tests",
    "__tests__",
    "testdata",
    "fixtures",
    "__snapshots__",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    NoPath,
    Outside,
    Link,
    Protected,
    ExistingTest,
    Directory,
}

pub fn explain(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::NoPath => "That call named no file, so it is refused.",
        Refusal::Outside => "That path is outside the worktree. Use a path inside it.",
        Refusal::Link => "That path goes through a link, so it is refused.",
        Refusal::Protected => {
            "That file is protected: .git, .github, tool settings and AGENTS.md, CLAUDE.md and GEMINI.md are never written."
        }
        Refusal::ExistingTest => "An existing test file is never changed. Add a new test file.",
        Refusal::Directory => "That path is a folder. Name a file.",
    }
}

fn lower(name: &OsStr) -> Option<String> {
    let text = name.to_str()?;
    if text.chars().any(char::is_control) {
        return None;
    }
    Some(text.trim_end_matches(['.', ' ']).to_lowercase())
}

fn protected_name(name: &str) -> bool {
    PROTECTED_DIRS.contains(&name) || PROTECTED_FILES.contains(&name)
}

fn test_dir(name: &str) -> bool {
    TEST_DIRS.contains(&name)
}

fn test_file(name: &str) -> bool {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    ["_test", "_tests", ".test", ".spec", "_spec"]
        .iter()
        .any(|suffix| stem.ends_with(suffix))
        || stem.starts_with("test_")
        || matches!(stem, "test" | "tests" | "conftest")
}

pub fn protected_path(path: &str) -> bool {
    path.split(['/', '\\']).any(|part| {
        let part = part.trim_end_matches(['.', ' ']).to_lowercase();
        protected_name(&part)
    })
}

pub fn looks_like_test(path: &str) -> bool {
    let parts: Vec<String> = path
        .split(['/', '\\'])
        .map(|part| part.to_lowercase())
        .collect();
    let Some((name, dirs)) = parts.split_last() else {
        return false;
    };
    dirs.iter().any(|dir| test_dir(dir)) || test_file(name)
}

#[cfg(unix)]
fn linked_twice(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    meta.nlink() > 1
}

#[cfg(not(unix))]
fn linked_twice(_meta: &std::fs::Metadata) -> bool {
    false
}

pub fn check(root: &Path, raw: &str) -> Result<PathBuf, Refusal> {
    if raw.is_empty() || raw.contains('\0') {
        return Err(Refusal::NoPath);
    }
    if !root.is_absolute() || std::fs::canonicalize(root).ok().as_deref() != Some(root) {
        return Err(Refusal::Outside);
    }
    let given = Path::new(raw);
    let relative = if given.is_absolute() {
        given.strip_prefix(root).map_err(|_| Refusal::Outside)?
    } else {
        if raw.starts_with(['/', '\\']) || raw.as_bytes().get(1) == Some(&b':') {
            return Err(Refusal::Outside);
        }
        given
    };
    let mut names: Vec<&OsStr> = Vec::new();
    for part in relative.components() {
        match part {
            Component::Normal(name) => names.push(name),
            Component::CurDir => {}
            _ => return Err(Refusal::Outside),
        }
    }
    if names.is_empty() {
        return Err(Refusal::Directory);
    }
    if names.len() > MAX_DEPTH || raw.split(['/', '\\']).any(|part| part == "..") {
        return Err(Refusal::Outside);
    }
    let mut lowered = Vec::with_capacity(names.len());
    for name in &names {
        lowered.push(lower(name).ok_or(Refusal::Protected)?);
    }
    let last = lowered.len() - 1;
    if lowered.iter().any(|name| protected_name(name)) {
        return Err(Refusal::Protected);
    }
    let mut at = root.to_path_buf();
    let mut exists = true;
    for name in &names {
        at.push(name);
        if !exists {
            continue;
        }
        match std::fs::symlink_metadata(&at) {
            Ok(meta) if meta.file_type().is_symlink() => return Err(Refusal::Link),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => exists = false,
            Err(_) => return Err(Refusal::Outside),
        }
    }
    if exists {
        let meta = std::fs::symlink_metadata(&at).map_err(|_| Refusal::Outside)?;
        if meta.is_dir() {
            return Err(Refusal::Directory);
        }
        if linked_twice(&meta) {
            return Err(Refusal::Link);
        }
        let in_tests = lowered[..last].iter().any(|name| test_dir(name));
        if in_tests || test_file(&lowered[last]) {
            return Err(Refusal::ExistingTest);
        }
    }
    Ok(at)
}

#[cfg(test)]
#[path = "write_fence_tests.rs"]
mod tests;
