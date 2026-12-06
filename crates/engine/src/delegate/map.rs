use super::map_hits::{self, clip, read_regular};
use super::map_project;
use super::options::{Options, Tool};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const MAX_NAME_TRIES: usize = 5;
pub const FENCE_ROOM: usize = 5;
pub const SAVED_RESERVE: usize = 400;
pub const MAX_TOTAL: usize = 40 * 1024;
pub const MAX_PROJECT: usize = 6 * 1024;
pub const INLINE_BUDGET: usize = 24 * 1024;
pub const MAX_ROWS: usize = 12;
pub const ROW_CHARS: usize = 700;

const HEAD: &str = "\n\n## Task map (Notchling)\n";
const WORD_MIN: usize = 4;
const STOP: &[&str] = &[
    "that", "this", "with", "from", "into", "code", "file", "files", "test", "tests", "only",
    "your", "make", "need", "does", "have", "what", "when", "where", "which", "will", "should",
    "them", "then", "than", "also", "each", "every", "here", "there", "about",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Built {
    pub text: String,
    pub saved: Option<PathBuf>,
}

pub fn clip_head(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut cut = max;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    match text[..cut].rfind('\n') {
        Some(i) => &text[..i],
        None => &text[..cut],
    }
}

pub fn clip_tail(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut start = text.len() - max;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    match text[start..].find('\n') {
        Some(i) => &text[start + i + 1..],
        None => &text[start..],
    }
}

fn cells(line: &str) -> Option<Vec<&str>> {
    let line = line.trim();
    if !line.starts_with('|') {
        return None;
    }
    let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
    (cells.len() >= 2).then_some(cells)
}

fn split_words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

fn brief_words(prompt: &str) -> Vec<String> {
    split_words(prompt)
        .into_iter()
        .filter(|w| w.len() >= WORD_MIN && !STOP.contains(&w.as_str()))
        .collect()
}

fn path_tokens(prompt: &str) -> Vec<String> {
    prompt
        .to_lowercase()
        .split_whitespace()
        .map(|t| t.trim_matches(|c: char| !c.is_alphanumeric()).to_string())
        .filter(|t| t.len() >= WORD_MIN && t.contains(['/', '.', '_']))
        .collect()
}

fn under_listed_folder(files: &str, rel: &str) -> bool {
    files.contains(rel)
        || files
            .split('`')
            .skip(1)
            .step_by(2)
            .map(|item| item.trim_end_matches('/'))
            .filter(|item| item.contains('/'))
            .any(|item| rel == item || rel.strip_prefix(item).is_some_and(|r| r.starts_with('/')))
}

pub fn feature_rows(table: &str, prompt: &str, rel_folder: &str) -> Vec<String> {
    let wanted = brief_words(prompt);
    let paths = path_tokens(prompt);
    let rel = rel_folder.trim_matches('/').to_lowercase();
    let mut rows: Vec<String> = Vec::new();
    for line in table.lines() {
        let Some(cells) = cells(line) else {
            continue;
        };
        let divider = cells[0].chars().all(|c| matches!(c, '-' | ':' | ' '));
        if divider || cells[0].eq_ignore_ascii_case("area") {
            continue;
        }
        let area = split_words(cells[0]);
        let files = cells[1].to_lowercase();
        let matched = wanted.iter().any(|w| area.contains(w))
            || paths.iter().any(|p| files.contains(p.as_str()))
            || (rel.len() >= 3 && under_listed_folder(&files, &rel));
        if matched {
            rows.push(clip(line.trim(), ROW_CHARS));
            if rows.len() >= MAX_ROWS {
                break;
            }
        }
    }
    rows
}

fn feature_map(folder: &Path) -> Option<(String, String)> {
    folder.ancestors().take(8).find_map(|dir| {
        let text = read_regular(&dir.join("docs").join("feature-map.md"))?;
        let rel = folder
            .strip_prefix(dir)
            .ok()?
            .to_string_lossy()
            .replace('\\', "/");
        Some((text, rel))
    })
}

fn section(body: &mut String, title: &str, content: &str) {
    if !content.trim().is_empty() {
        body.push_str(&format!("### {title}\n{}\n\n", content.trim_end()));
    }
}

pub fn compose(project: &str, rows: &[String], hits: &str, inline: &str) -> String {
    let mut body = String::from(HEAD);
    if !project.trim().is_empty() {
        body.push_str(project.trim_end());
        body.push_str("\n\n");
    }
    section(&mut body, "Feature map rows", &rows.join("\n"));
    section(&mut body, "Hits for the names in the brief", hits);
    section(&mut body, "Code around the hits", inline);
    body
}

fn saved_line(path: &Path) -> String {
    format!(
        "Map saved at {}. Add what you learned (files, commands, pitfalls) under a `## Learned` heading at the end of that file.",
        path.display()
    )
}

pub fn is_fence(line: &str) -> bool {
    line.trim_start()
        .strip_prefix("```")
        .is_some_and(|rest| !rest.contains('`'))
}

fn fence_lines(text: &str) -> usize {
    text.lines().filter(|l| is_fence(l)).count()
}

pub fn closed(text: &str) -> String {
    if fence_lines(text) % 2 == 1 {
        format!("{}\n```", text.trim_end())
    } else {
        text.to_string()
    }
}

fn create_unique(dir: &Path, now_secs: u64) -> Option<(PathBuf, std::fs::File)> {
    std::fs::create_dir_all(dir).ok()?;
    let pid = std::process::id();
    for attempt in 1..=MAX_NAME_TRIES {
        let name = if attempt == 1 {
            format!("delegate-map-{now_secs}-{pid}.md")
        } else {
            format!("delegate-map-{now_secs}-{pid}-{attempt}.md")
        };
        let path = dir.join(name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => return Some((path, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return None,
        }
    }
    None
}

fn clipped(body: &str, room: usize) -> String {
    closed(clip_head(body, room.saturating_sub(FENCE_ROOM)).trim_end())
}

pub fn finish(body: &str, folder: &Path, now_secs: u64) -> Built {
    let created = create_unique(&folder.join("docs").join("local"), now_secs);
    let Some((path, mut file)) = created else {
        return Built {
            text: clipped(body, MAX_TOTAL),
            saved: None,
        };
    };
    let line = saved_line(&path);
    let body = clipped(body, MAX_TOTAL.saturating_sub(line.len() + 2));
    let text = format!("{body}\n\n{line}");
    if file.write_all(text.trim_start().as_bytes()).is_ok() {
        Built {
            text,
            saved: Some(path),
        }
    } else {
        drop(file);
        let _ = std::fs::remove_file(&path);
        Built {
            text: body,
            saved: None,
        }
    }
}

pub fn inline_room(used: usize, folder_len: usize) -> usize {
    MAX_TOTAL
        .saturating_sub(used + folder_len + SAVED_RESERVE)
        .min(INLINE_BUDGET)
}

pub fn build(options: &Options, data_dir: Option<&Path>, now_secs: u64) -> Built {
    let folder = Path::new(&options.folder);
    let project = data_dir
        .map(|dir| {
            closed(&map_project::demote(&map_project::fit(
                &map_project::refresh(dir, folder),
                MAX_PROJECT,
            )))
        })
        .unwrap_or_default();
    let rows = feature_map(folder)
        .map(|(table, rel)| feature_rows(&table, &options.prompt, &rel))
        .unwrap_or_default();
    let hits = map_hits::search(folder, &map_hits::identifiers(&options.prompt));
    let hits_text = map_hits::render(&hits);
    let inline = if options.tool == Tool::Agy {
        let used = compose(&project, &rows, &hits_text, "").len();
        map_hits::inline(folder, &hits, inline_room(used, options.folder.len()))
    } else {
        String::new()
    };
    finish(
        &compose(&project, &rows, &hits_text, &inline),
        folder,
        now_secs,
    )
}

#[cfg(test)]
#[path = "map_tests.rs"]
mod tests;
