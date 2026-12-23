use crate::instruction_imports::Loader;
use std::path::{Path, PathBuf};

pub const CAP: usize = 32 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Instructions {
    pub files: Vec<PathBuf>,
    pub text: String,
    pub truncated: bool,
}

fn root_of(cwd: &Path) -> PathBuf {
    cwd.ancestors()
        .find(|dir| dir.join(".git").exists())
        .unwrap_or(cwd)
        .to_path_buf()
}

pub(crate) fn resolve_inside(path: &Path, boundary: &Path) -> Option<PathBuf> {
    if !std::fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    let real = path.canonicalize().ok()?;
    real.starts_with(boundary).then_some(real)
}

fn pick(dir: &Path, boundary: &Path) -> Option<PathBuf> {
    ["AGENTS.md", "CLAUDE.md"]
        .iter()
        .map(|name| dir.join(name))
        .find(|p| resolve_inside(p, boundary).is_some())
}

pub fn load(cwd: &Path, home: &Path) -> Instructions {
    load_for(cwd, home, true, &|_| false)
}

pub fn load_for(
    cwd: &Path,
    home: &Path,
    trusted: bool,
    denies: &dyn Fn(&Path) -> bool,
) -> Instructions {
    let mut loader = Loader::new(denies);
    if trusted {
        add_project(&mut loader, cwd);
    }
    add_home(&mut loader, home);
    loader.finish()
}

fn add_project(loader: &mut Loader<'_>, cwd: &Path) {
    let root = root_of(cwd);
    let boundary = root.canonicalize().unwrap_or_else(|_| root.clone());
    let mut dirs: Vec<&Path> = cwd.ancestors().take_while(|d| *d != root).collect();
    dirs.push(root.as_path());
    dirs.reverse();
    for dir in dirs {
        if let Some(path) = pick(dir, &boundary) {
            let label = path.strip_prefix(&root).unwrap_or(&path).display();
            loader.add(&path, &boundary, &label.to_string());
        }
    }
}

fn add_home(loader: &mut Loader<'_>, home: &Path) {
    if let Ok(boundary) = home.canonicalize() {
        loader.add(
            &home.join("AGENTS.md"),
            &boundary,
            "AGENTS.md in the agent home",
        );
    }
}

pub fn system_prompt(base: &str, found: &Instructions) -> String {
    if found.text.trim().is_empty() {
        return base.to_string();
    }
    format!(
        "{base}\n\n# Instructions from the folder\n\n{}",
        found.text.trim_end()
    )
}
