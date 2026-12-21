use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

use super::pages::{PageError, PageRow, Pages};
use crate::bots::personal::home::{hex, write_atomic};

pub const TARGET_FILE: &str = "publish.json";
pub const LOCAL_FOLDER: &str = "local_folder";
pub const PREVIEW_CHARS: usize = 280;
const NAME_CHARS: usize = 40;
const HIDDEN: &[&str] = &["noscript", "textarea", "template", "style", "script"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub kind: String,
    pub folder: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PublishError {
    Folder,
    Changed,
    NoTarget,
    Page(PageError),
    Io(String),
}

impl PublishError {
    pub fn code(&self) -> &'static str {
        match self {
            PublishError::Folder => "publish_bad_folder",
            PublishError::Changed => "page_changed",
            PublishError::NoTarget => "publish_no_target",
            PublishError::Page(e) => e.code(),
            PublishError::Io(_) => "publish_failed",
        }
    }
}

impl From<PageError> for PublishError {
    fn from(e: PageError) -> PublishError {
        PublishError::Page(e)
    }
}

pub trait Connector {
    fn kind(&self) -> &'static str;
    fn place(&self) -> String;
    fn holds(&self, name: &str) -> bool;
    fn publish(&self, name: &str, html: &[u8]) -> Result<String, PublishError>;
}

pub struct LocalFolder {
    folder: PathBuf,
}

impl LocalFolder {
    pub fn new(folder: &Path) -> Result<LocalFolder, PublishError> {
        if !folder.is_absolute() {
            return Err(PublishError::Folder);
        }
        let real = folder.canonicalize().map_err(|_| PublishError::Folder)?;
        if !real.is_dir() {
            return Err(PublishError::Folder);
        }
        Ok(LocalFolder { folder: real })
    }
}

impl Connector for LocalFolder {
    fn kind(&self) -> &'static str {
        LOCAL_FOLDER
    }

    fn place(&self) -> String {
        self.folder.display().to_string()
    }

    fn holds(&self, name: &str) -> bool {
        std::fs::symlink_metadata(self.folder.join(name)).is_ok()
    }

    fn publish(&self, name: &str, html: &[u8]) -> Result<String, PublishError> {
        let path = self.folder.join(name);
        if std::fs::symlink_metadata(&path).is_ok_and(|m| !m.file_type().is_file()) {
            return Err(PublishError::Folder);
        }
        write_atomic(&path, html).map_err(|e| PublishError::Io(e.to_string()))?;
        Ok(file_link(&path))
    }
}

pub fn file_link(path: &Path) -> String {
    let mut out = String::from("file://");
    for b in path.to_string_lossy().bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn saved_target(dir: &Path) -> Option<Target> {
    let bytes = std::fs::read(dir.join(TARGET_FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn save_target(dir: &Path, target: &Target) -> Result<(), PublishError> {
    std::fs::create_dir_all(dir).map_err(|e| PublishError::Io(e.to_string()))?;
    let bytes = serde_json::to_vec(target).map_err(|e| PublishError::Io(e.to_string()))?;
    write_atomic(&dir.join(TARGET_FILE), &bytes).map_err(|e| PublishError::Io(e.to_string()))
}

pub fn file_name(row: &PageRow) -> String {
    let mut slug = String::new();
    for c in row.title.chars() {
        if slug.chars().count() >= NAME_CHARS {
            break;
        }
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        format!("{}.html", row.id)
    } else {
        format!("{slug}-{}.html", row.id)
    }
}

fn hidden_tag(rest: &str) -> Option<&'static str> {
    let name = rest.strip_prefix('<')?;
    HIDDEN.iter().copied().find(|tag| {
        name.starts_with(tag)
            && name[tag.len()..]
                .bytes()
                .next()
                .is_none_or(|b| !b.is_ascii_alphanumeric() && b != b'-')
    })
}

fn is_body(rest: &str) -> bool {
    rest.strip_prefix("<body").is_some_and(|after| {
        after
            .bytes()
            .next()
            .is_none_or(|b| b.is_ascii_whitespace() || b == b'>' || b == b'/')
    })
}

fn past(lower: &str, from: usize, needle: &str) -> usize {
    lower[from..]
        .find(needle)
        .map_or(lower.len(), |at| from + at + needle.len())
}

fn comment_end(lower: &str, from: usize) -> usize {
    let rest = &lower[from..];
    if rest.starts_with('>') {
        return from + 1;
    }
    if rest.starts_with("->") {
        return from + 2;
    }
    let mut at = 0;
    while let Some(dash) = rest[at..].find("--") {
        let after = at + dash + 2;
        if rest[after..].starts_with('>') {
            return from + after + 1;
        }
        if rest[after..].starts_with("!>") {
            return from + after + 2;
        }
        at = at + dash + 1;
    }
    lower.len()
}

fn tag_end(lower: &str, from: usize) -> usize {
    let mut quote: Option<u8> = None;
    let mut last = 0u8;
    for (i, b) in lower.bytes().enumerate().skip(from) {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'>' => return i + 1,
            None if (b == b'"' || b == b'\'') && last == b'=' => quote = Some(b),
            None => {}
        }
        if !b.is_ascii_whitespace() {
            last = b;
        }
    }
    lower.len()
}

fn entity_end(rest: &str) -> Option<usize> {
    let mut limit = rest.len().min(10);
    while !rest.is_char_boundary(limit) {
        limit -= 1;
    }
    rest[..limit].find(';').filter(|e| *e <= 8)
}

pub fn preview(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::new();
    let mut body_at: Option<usize> = None;
    let mut at = 0;
    while at < html.len() {
        let rest = &lower[at..];
        if rest.starts_with("<!--") {
            at = comment_end(&lower, at + 4);
            out.push(' ');
            continue;
        }
        if let Some(tag) = hidden_tag(rest) {
            let close = format!("</{tag}");
            let end = past(&lower, at + 1, &close);
            at = past(&lower, end, ">");
            out.push(' ');
            continue;
        }
        if rest.starts_with('<') {
            if body_at.is_none() && is_body(rest) {
                body_at = Some(out.len());
            }
            at = tag_end(&lower, at + 1);
            out.push(' ');
            continue;
        }
        if rest.starts_with('&') {
            if let Some(end) = entity_end(rest) {
                out.push(' ');
                at += end + 1;
                continue;
            }
        }
        let c = html[at..].chars().next().unwrap_or(' ');
        out.push(c);
        at += c.len_utf8();
    }
    let shown = body_at.map_or(out.as_str(), |b| &out[b..]);
    let words: Vec<&str> = shown.split_whitespace().collect();
    words.join(" ").chars().take(PREVIEW_CHARS).collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Staged {
    pub row: PageRow,
    pub html: Vec<u8>,
    pub sha256: String,
    pub name: String,
}

impl Staged {
    pub fn preview(&self) -> String {
        preview(&String::from_utf8_lossy(&self.html))
    }
}

pub fn stage(pages: &Pages, id: &str) -> Result<Staged, PublishError> {
    let row = pages.get(id).cloned().ok_or(PageError::NotFound)?;
    let path = pages.html_path(id).ok_or(PageError::NotFound)?;
    let html = std::fs::read(&path).map_err(|e| PublishError::Io(e.to_string()))?;
    let sha256 = hex(&Sha256::digest(&html));
    if sha256 != row.sha256 {
        return Err(PublishError::Changed);
    }
    let name = file_name(&row);
    Ok(Staged {
        row,
        html,
        sha256,
        name,
    })
}

pub fn publish(
    pages: &mut Pages,
    id: &str,
    sha256: &str,
    connector: &dyn Connector,
) -> Result<PageRow, PublishError> {
    let staged = stage(pages, id)?;
    if staged.sha256 != sha256 {
        return Err(PublishError::Changed);
    }
    let link = connector.publish(&staged.name, &staged.html)?;
    Ok(pages.mark_published(id, &link)?)
}
