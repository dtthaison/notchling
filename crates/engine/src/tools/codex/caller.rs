use super::list::rollout_session;
use crate::transcript::codex::{lineage, started_in};
use std::path::{Path, PathBuf};

const PARENTS_MAX: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proven {
    pub session: String,
    pub folder: Option<String>,
}

pub fn is_program(exe: &Path, home: &Path, resolve: &dyn Fn(&Path) -> Option<PathBuf>) -> bool {
    let named = exe
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with("codex"));
    if !named {
        return false;
    }
    let under = |folder: PathBuf| resolve(&folder).is_some_and(|f| exe.starts_with(f));
    let installed = [
        home.join(".codex").join("packages"),
        PathBuf::from("/Applications/ChatGPT.app/Contents/Resources"),
        PathBuf::from("/Applications/Codex.app/Contents/Resources"),
        PathBuf::from("/opt/homebrew/Caskroom/codex"),
        PathBuf::from("/usr/local/Caskroom/codex"),
        PathBuf::from("/opt/homebrew/Cellar/codex"),
        PathBuf::from("/usr/local/Cellar/codex"),
        PathBuf::from("/opt/homebrew/lib/node_modules/@openai"),
        PathBuf::from("/usr/local/lib/node_modules/@openai"),
    ];
    if installed.into_iter().any(under) {
        return true;
    }
    under(home.join(".nvm").join("versions"))
        && exe
            .components()
            .any(|c| c.as_os_str().to_str() == Some("@openai"))
}

pub fn holds_a_thread(written: &[PathBuf], sessions: &Path) -> bool {
    written
        .iter()
        .any(|path| thread_in(path, sessions).is_some())
}

fn thread_in<'a>(path: &'a Path, sessions: &Path) -> Option<&'a str> {
    path.starts_with(sessions)
        .then(|| path.file_name()?.to_str().and_then(rollout_session))
        .flatten()
}

pub fn proven(written: &[PathBuf], sessions: &Path, claimed: &str) -> Option<Proven> {
    let held: Vec<(&str, &Path)> = written
        .iter()
        .filter_map(|path| Some((thread_in(path, sessions)?, path.as_path())))
        .collect();
    if !held.iter().any(|(thread, _)| *thread == claimed) {
        return None;
    }
    let mut roots: Vec<(&str, &Path)> = Vec::new();
    for (thread, path) in &held {
        let root = root_of(thread, path, &held)?;
        if !roots.iter().any(|(known, _)| *known == root.0) {
            roots.push(root);
        }
    }
    let [(session, path)] = roots.as_slice() else {
        return None;
    };
    Some(Proven {
        session: (*session).to_owned(),
        folder: started_in(&path.to_string_lossy()),
    })
}

fn root_of<'a>(
    thread: &'a str,
    path: &'a Path,
    held: &[(&'a str, &'a Path)],
) -> Option<(&'a str, &'a Path)> {
    let mut at = (thread, path);
    for _ in 0..PARENTS_MAX {
        let Some(line) = lineage(&at.1.to_string_lossy()) else {
            return Some(at);
        };
        at = *held.iter().find(|(known, _)| *known == line.parent)?;
    }
    None
}
