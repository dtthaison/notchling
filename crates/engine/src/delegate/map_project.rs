use super::map::{clip_head, clip_tail, closed};
use super::map_hits::read_regular;
use crate::checks::build_files;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const MAX_LEARNED_MAPS: usize = 8;
pub const LEARNED: &str = "## Learned";
pub const KEEP_LEARNED: usize = 60;
pub const OVERVIEW_LINES: usize = 60;
pub const LAYOUT_ENTRIES: usize = 60;

const SKIP_LAYOUT: [&str; 4] = [".git", "target", "node_modules", ".DS_Store"];

pub fn path_for(data_dir: &Path, folder: &Path) -> PathBuf {
    let digest = Sha256::digest(folder.to_string_lossy().as_bytes());
    let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    data_dir
        .join("delegate")
        .join("maps")
        .join(format!("{hex}.md"))
}

fn npm_scripts(folder: &Path) -> Vec<String> {
    let Some(text) = read_regular(&folder.join("package.json")) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Vec::new();
    };
    ["build", "test"]
        .into_iter()
        .filter(|key| value["scripts"].get(*key).is_some())
        .map(|key| format!("npm run {key}"))
        .collect()
}

pub fn commands(folder: &Path) -> Vec<String> {
    let has = |name: &str| folder.join(name).is_file();
    let mut list: Vec<String> = Vec::new();
    if has("Cargo.toml") {
        list.extend(["cargo build".to_string(), "cargo test".to_string()]);
    }
    list.extend(npm_scripts(folder));
    if has("go.mod") {
        list.extend(["go build ./...".to_string(), "go test ./...".to_string()]);
    }
    if has("pyproject.toml") || has("setup.py") {
        list.push("python -m pytest".to_string());
    }
    list.extend(build_files::commands(folder));
    if has("pubspec.yaml") {
        list.push("flutter test".to_string());
    }
    list
}

pub fn layout(folder: &Path) -> Vec<String> {
    let Ok(read) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<String> = read
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_string();
            if SKIP_LAYOUT.contains(&name.as_str()) {
                return None;
            }
            let dir = e.file_type().ok()?.is_dir();
            Some(if dir { format!("{name}/") } else { name })
        })
        .collect();
    names.sort();
    names.truncate(LAYOUT_ENTRIES);
    names
}

fn overview(folder: &Path) -> Option<(&'static str, String)> {
    ["AGENTS.md", "README.md"].into_iter().find_map(|name| {
        let text = read_regular(&folder.join(name))?;
        let lines: Vec<&str> = text
            .lines()
            .take(OVERVIEW_LINES)
            .filter(|l| l.trim() != LEARNED)
            .collect();
        Some((name, closed(&lines.join("\n"))))
    })
}

pub fn initial(folder: &Path) -> String {
    let mut text = String::from("### Project map\n");
    if let Some((name, lines)) = overview(folder) {
        text.push_str(&format!("\n#### Overview ({name})\n\n{lines}\n"));
    }
    let commands = commands(folder);
    if !commands.is_empty() {
        text.push_str("\n#### Commands\n\n");
        for command in commands {
            text.push_str(&format!("- `{command}`\n"));
        }
    }
    let layout = layout(folder);
    if !layout.is_empty() {
        text.push_str("\n#### Layout\n\n");
        for name in layout {
            text.push_str(&format!("- {name}\n"));
        }
    }
    text
}

pub fn split_learned(text: &str) -> (String, Vec<String>) {
    let mut base: Vec<&str> = Vec::new();
    let mut learned: Vec<String> = Vec::new();
    let mut inside = false;
    let mut fenced = false;
    for line in text.lines() {
        let fence = super::map::is_fence(line);
        let heading = !fenced && !fence;
        if heading && line.trim() == LEARNED {
            inside = true;
        } else if heading && inside && line.starts_with("## ") {
            inside = false;
            base.push(line);
        } else if inside {
            if !line.trim().is_empty() && !fence {
                learned.push(line.trim_end().to_string());
            }
        } else {
            base.push(line);
        }
        if fence {
            fenced = !fenced;
        }
    }
    (base.join("\n"), learned)
}

pub fn render(base: &str, learned: &[String]) -> String {
    let base = closed(base.trim_end());
    if learned.is_empty() {
        return format!("{}\n", base.trim_end());
    }
    format!("{}\n\n{LEARNED}\n{}\n", base.trim_end(), learned.join("\n"))
}

pub fn merge(old: Vec<String>, fresh: Vec<String>) -> Vec<String> {
    let mut all = old;
    for line in fresh {
        if !all.contains(&line) {
            all.push(line);
        }
    }
    let skip = all.len().saturating_sub(KEEP_LEARNED);
    all.split_off(skip)
}

pub fn map_secs(name: &str) -> Option<u64> {
    name.strip_prefix("delegate-map-")?
        .strip_suffix(".md")?
        .split('-')
        .next()?
        .parse::<u64>()
        .ok()
}

pub fn learned_maps(folder: &Path, since: Option<SystemTime>) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(folder.join("docs").join("local")) else {
        return Vec::new();
    };
    let mut found: Vec<(SystemTime, u64, PathBuf)> = read
        .filter_map(Result::ok)
        .filter_map(|e| {
            let secs = map_secs(e.file_name().to_str()?)?;
            if !e.file_type().ok()?.is_file() {
                return None;
            }
            let modified = e.metadata().ok()?.modified().ok()?;
            if since.is_some_and(|s| modified < s) {
                return None;
            }
            Some((modified, secs, e.path()))
        })
        .collect();
    found.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then(b.1.cmp(&a.1))
            .then(b.2.as_os_str().len().cmp(&a.2.as_os_str().len()))
            .then(b.2.cmp(&a.2))
    });
    found.truncate(MAX_LEARNED_MAPS);
    found.reverse();
    found.into_iter().map(|(_, _, path)| path).collect()
}

pub fn refresh(data_dir: &Path, folder: &Path) -> String {
    let path = path_for(data_dir, folder);
    let existing = read_regular(&path);
    let text = existing.clone().unwrap_or_else(|| initial(folder));
    let (base, learned) = split_learned(&text);
    let since = existing
        .as_ref()
        .and_then(|_| std::fs::symlink_metadata(&path).ok()?.modified().ok());
    let mut merged = learned;
    for map in learned_maps(folder, since) {
        if let Some(text) = read_regular(&map) {
            merged = merge(merged, split_learned(&text).1);
        }
    }
    let out = render(&base, &merged);
    let plain = std::fs::symlink_metadata(&path).map_or(true, |m| m.is_file());
    if plain && existing.as_deref() != Some(out.as_str()) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&path, &out);
    }
    out
}

pub fn fit(text: &str, max: usize) -> String {
    let text = text.trim_end();
    if text.len() <= max {
        return text.to_string();
    }
    let (base, learned) = split_learned(text);
    let learned = learned.join("\n");
    if learned.is_empty() {
        return clip_head(text, max).to_string();
    }
    let tail = clip_tail(&learned, max / 3);
    let room = max.saturating_sub(tail.len() + 24);
    format!(
        "{}\n...\n\n{LEARNED}\n{tail}",
        super::map::closed(clip_head(&base, room).trim_end())
    )
}

pub fn demote(text: &str) -> String {
    text.lines()
        .map(|line| {
            if line.trim() == LEARNED {
                "#### Learned so far"
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
#[path = "map_project_tests.rs"]
mod tests;
