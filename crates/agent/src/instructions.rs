use std::path::{Path, PathBuf};

pub const CAP: usize = 32 * 1024;
const CUT: &str = "[Instructions cut at 32 KB.]";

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

fn inside(path: &Path, boundary: &Path) -> bool {
    let plain = std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file());
    plain
        && path
            .canonicalize()
            .is_ok_and(|real| real.starts_with(boundary))
}

fn pick(dir: &Path, boundary: &Path) -> Option<PathBuf> {
    ["AGENTS.md", "CLAUDE.md"]
        .iter()
        .map(|name| dir.join(name))
        .find(|p| inside(p, boundary))
}

pub fn load(cwd: &Path, home: &Path) -> Instructions {
    let root = root_of(cwd);
    let boundary = root.canonicalize().unwrap_or_else(|_| root.clone());
    let mut dirs: Vec<&Path> = cwd.ancestors().take_while(|d| *d != root).collect();
    dirs.push(root.as_path());
    dirs.reverse();
    let mut sources: Vec<(String, PathBuf)> = Vec::new();
    for dir in dirs {
        if let Some(path) = pick(dir, &boundary) {
            let label = path
                .strip_prefix(&root)
                .map_or_else(|_| path.display().to_string(), |p| p.display().to_string());
            sources.push((label, path));
        }
    }
    let personal = home.join("AGENTS.md");
    if personal.is_file() {
        sources.push(("AGENTS.md in the agent home".to_string(), personal));
    }
    let mut found = Instructions::default();
    for (label, path) in sources {
        let Ok(body) = std::fs::read_to_string(&path) else {
            continue;
        };
        let body = body.trim();
        if body.is_empty() {
            continue;
        }
        let section = format!("## {label}\n{body}\n\n");
        if found.text.len() + section.len() > CAP {
            let room = CAP.saturating_sub(found.text.len());
            let mut end = room.min(section.len());
            while !section.is_char_boundary(end) {
                end -= 1;
            }
            found.text.push_str(&section[..end]);
            found.text.push('\n');
            found.text.push_str(CUT);
            found.text.push('\n');
            found.files.push(path);
            found.truncated = true;
            break;
        }
        found.text.push_str(&section);
        found.files.push(path);
    }
    found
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
