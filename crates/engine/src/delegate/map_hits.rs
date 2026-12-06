use std::io::Read;
use std::path::{Path, PathBuf};

pub const MAX_DIRS: usize = 5000;
pub const MAX_IDENTS: usize = 12;
pub const PER_IDENT: usize = 6;
pub const MAX_HITS: usize = 40;
pub const MAX_FILE_BYTES: u64 = 512 * 1024;
pub const MAX_FILES: usize = 20_000;
pub const LINE_CHARS: usize = 160;
pub const SNIPPET_LINE_CHARS: usize = 240;
pub const LINES_BEFORE: usize = 3;
pub const LINES_AFTER: usize = 6;
pub const INLINE_HITS: usize = 12;

const SKIP_DIRS: [&str; 6] = [".git", ".claude", "target", "node_modules", "build", "dist"];
const SKIP_PATH: &str = "docs/local";
const EDGE: &[char] = &[
    '"', '\'', '`', '(', ')', '[', ']', '{', '}', '<', '>', ',', ';', '!', '?',
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub path: String,
    pub line: usize,
    pub text: String,
}

pub fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push_str("...");
    out
}

fn ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_path_form(word: &str) -> bool {
    let Some(dot) = word.rfind('.') else {
        return false;
    };
    let (name, ext) = (&word[..dot], &word[dot + 1..]);
    name.chars().count() >= 2
        && (1..=5).contains(&ext.len())
        && ext.chars().all(|c| c.is_ascii_alphanumeric())
        && ext.chars().any(|c| c.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| ident_char(c) || matches!(c, '-' | '/' | '.' | '~'))
        && !name.contains("..")
}

fn is_camel(word: &str) -> bool {
    word.chars().count() >= 3
        && word.chars().all(char::is_alphanumeric)
        && word
            .chars()
            .zip(word.chars().skip(1))
            .any(|(a, b)| a.is_lowercase() && b.is_uppercase())
}

fn is_snake(word: &str) -> bool {
    word.chars().count() >= 3
        && word.chars().all(ident_char)
        && word.chars().any(char::is_alphabetic)
        && !word.starts_with('_')
        && !word.ends_with('_')
        && word.contains('_')
}

fn is_scoped(word: &str) -> bool {
    word.contains("::")
        && word
            .split("::")
            .all(|part| !part.is_empty() && part.chars().all(ident_char))
}

fn looks_like_identifier(word: &str) -> bool {
    !word.contains("://")
        && (is_scoped(word) || is_camel(word) || is_snake(word) || is_path_form(word))
}

pub fn identifiers(prompt: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut add = |word: &str| {
        if word.len() >= 3
            && word.len() <= 120
            && found.len() < MAX_IDENTS
            && !found.iter().any(|f| f == word)
        {
            found.push(word.to_string());
        }
    };
    let parts: Vec<&str> = prompt.split('`').collect();
    let mut plain = String::new();
    for (i, part) in parts.iter().enumerate() {
        if i % 2 == 1 && i + 1 < parts.len() {
            let word = part.trim().trim_matches(EDGE);
            let word = word.trim_end_matches("()");
            if !word.is_empty() && !word.contains(char::is_whitespace) {
                add(word);
            }
            plain.push(' ');
        } else {
            if i % 2 == 1 {
                plain.push('`');
            }
            plain.push_str(part);
            plain.push(' ');
        }
    }
    for token in plain.split_whitespace() {
        let word = token
            .trim_matches(EDGE)
            .trim_end_matches(['.', ':', '`'])
            .trim_matches(EDGE);
        if looks_like_identifier(word) {
            add(word);
        }
    }
    found
}

fn path_names(rel: &str, ident: &str) -> bool {
    rel == ident || rel.ends_with(&format!("/{ident}"))
}

pub fn read_regular(path: &Path) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_file() || meta.len() > MAX_FILE_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    (!text.contains('\0')).then_some(text)
}

struct Walk<'a> {
    idents: &'a [String],
    counts: Vec<usize>,
    hits: Vec<Hit>,
    files: usize,
    dirs: usize,
}

impl Walk<'_> {
    fn done(&self) -> bool {
        self.files >= MAX_FILES
            || self.dirs >= MAX_DIRS
            || self.counts.iter().all(|c| *c >= PER_IDENT)
    }

    fn dir(&mut self, path: &Path, rel: &str) {
        self.dirs += 1;
        let Ok(read) = std::fs::read_dir(path) else {
            return;
        };
        let mut entries: Vec<(String, PathBuf, std::fs::FileType)> = read
            .filter_map(Result::ok)
            .filter_map(|e| {
                Some((
                    e.file_name().to_str()?.to_string(),
                    e.path(),
                    e.file_type().ok()?,
                ))
            })
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, full, kind) in entries {
            if self.done() {
                return;
            }
            let child = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            if kind.is_dir() {
                if name.starts_with('.') || SKIP_DIRS.contains(&name.as_str()) || child == SKIP_PATH
                {
                    continue;
                }
                self.dir(&full, &child);
            } else if kind.is_file() {
                self.file(&full, &child);
            }
        }
    }

    fn file(&mut self, path: &Path, rel: &str) {
        self.files += 1;
        let idents = self.idents;
        for (i, ident) in idents.iter().enumerate() {
            if self.counts[i] < PER_IDENT && path_names(rel, ident) {
                self.counts[i] += 1;
                self.hits.push(Hit {
                    path: rel.to_string(),
                    line: 1,
                    text: "(file)".to_string(),
                });
            }
        }
        let Some(text) = read_regular(path) else {
            return;
        };
        for (n, line) in text.lines().enumerate() {
            let found = idents
                .iter()
                .enumerate()
                .find(|(i, id)| self.counts[*i] < PER_IDENT && line.contains(id.as_str()))
                .map(|(i, _)| i);
            if let Some(i) = found {
                self.counts[i] += 1;
                self.hits.push(Hit {
                    path: rel.to_string(),
                    line: n + 1,
                    text: clip(line.trim(), LINE_CHARS),
                });
            }
        }
    }
}

pub fn search(folder: &Path, idents: &[String]) -> Vec<Hit> {
    if idents.is_empty() {
        return Vec::new();
    }
    let mut walk = Walk {
        idents,
        counts: vec![0; idents.len()],
        hits: Vec::new(),
        files: 0,
        dirs: 0,
    };
    walk.dir(folder, "");
    let mut hits = walk.hits;
    hits.sort_by(|a, b| a.path.cmp(&b.path).then(a.line.cmp(&b.line)));
    hits.dedup_by(|a, b| a.path == b.path && a.line == b.line);
    hits.truncate(MAX_HITS);
    hits
}

pub fn render(hits: &[Hit]) -> String {
    hits.iter()
        .map(|h| format!("- {}:{}: {}", h.path, h.line, h.text))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn inline(folder: &Path, hits: &[Hit], budget: usize) -> String {
    let mut out = String::new();
    let mut taken: Vec<(String, usize, usize)> = Vec::new();
    for hit in hits.iter().take(INLINE_HITS) {
        let from = hit.line.saturating_sub(LINES_BEFORE).max(1);
        let to = hit.line + LINES_AFTER;
        if taken
            .iter()
            .any(|(p, a, b)| *p == hit.path && from <= *b && to >= *a)
        {
            continue;
        }
        let Some(text) = read_regular(&folder.join(&hit.path)) else {
            continue;
        };
        let lines: Vec<&str> = text.lines().collect();
        if hit.line > lines.len() {
            continue;
        }
        let end = to.min(lines.len());
        let mut block = format!("\n#### {}:{from}-{end}\n```\n", hit.path);
        for n in from..=end {
            block.push_str(&format!(
                "{n}: {}\n",
                clip(lines[n - 1], SNIPPET_LINE_CHARS)
            ));
        }
        block.push_str("```\n");
        if out.len() + block.len() > budget {
            break;
        }
        taken.push((hit.path.clone(), from, to));
        out.push_str(&block);
    }
    out
}

#[cfg(test)]
#[path = "map_hits_tests.rs"]
mod tests;
