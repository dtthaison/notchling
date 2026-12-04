use crate::transcript::{Line, Meta, Record, SESSION_EXTENSION};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    pub id: String,
    pub path: PathBuf,
    pub started: u64,
    pub first_prompt: String,
    pub meta: Meta,
}

impl Info {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "started": self.started,
            "firstPrompt": self.first_prompt,
            "model": self.meta.model,
            "endpoint": self.meta.endpoint,
            "cwd": self.meta.cwd,
        })
    }
}

fn same_folder(a: &str, b: &Path) -> bool {
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    canon(Path::new(a)) == canon(b)
}

fn files_under(root: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.with_extension(SESSION_EXTENSION).exists() {
                continue;
            }
            files_under(&path, found);
        } else if path.extension().is_some_and(|e| e == SESSION_EXTENSION) {
            found.push(path);
        }
    }
}

fn head(path: &Path) -> Option<Info> {
    let file = std::fs::File::open(path).ok()?;
    let mut meta: Option<(Meta, u64)> = None;
    let mut prompt: Option<String> = None;
    for line in BufReader::new(file).split(b'\n').filter_map(Result::ok) {
        let Ok(record) = serde_json::from_slice::<Record>(&line) else {
            continue;
        };
        match record.line {
            Line::Meta(m) if meta.is_none() => meta = Some((m, record.ts)),
            Line::User { text, .. } if prompt.is_none() => prompt = Some(text),
            _ => {}
        }
        if meta.is_some() && prompt.is_some() {
            break;
        }
    }
    let (meta, started) = meta?;
    Some(Info {
        id: meta.id.clone(),
        path: path.to_path_buf(),
        started,
        first_prompt: prompt.unwrap_or_default(),
        meta,
    })
}

pub fn list(home: &Path, folder: Option<&Path>) -> Vec<Info> {
    let mut files = Vec::new();
    files_under(&home.join("sessions"), &mut files);
    let mut found: Vec<Info> = files
        .iter()
        .filter_map(|p| head(p))
        .filter(|i| folder.is_none_or(|f| same_folder(&i.meta.cwd, f)))
        .collect();
    found.sort_by(|a, b| b.started.cmp(&a.started).then(b.id.cmp(&a.id)));
    found
}

pub fn find(home: &Path, id: &str) -> Result<Info, String> {
    let all = list(home, None);
    if let Some(exact) = all.iter().find(|i| i.id == id) {
        return Ok(exact.clone());
    }
    let mut starts = all
        .iter()
        .filter(|i| !id.is_empty() && i.id.starts_with(id));
    match (starts.next(), starts.next()) {
        (Some(one), None) => Ok(one.clone()),
        (Some(_), Some(_)) => Err(format!("More than one session starts with {id}.")),
        _ => Err(format!(
            "No session {id}. `notchling agent sessions` lists them."
        )),
    }
}

pub fn latest(home: &Path, folder: &Path) -> Result<Info, String> {
    list(home, Some(folder))
        .into_iter()
        .next()
        .ok_or_else(|| "No earlier session in this folder.".to_string())
}

pub fn shorten(text: &str, max: usize) -> String {
    let one: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= max {
        return one;
    }
    let cut: String = one.chars().take(max.saturating_sub(1)).collect();
    format!("{cut}…")
}
