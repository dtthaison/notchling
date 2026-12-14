use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use super::pages::{PageError, PageRow, Pages};
use crate::bots::personal::home::write_atomic;

pub const TARGET_FILE: &str = "publish.json";
pub const LOCAL_FOLDER: &str = "local_folder";
pub const PREVIEW_CHARS: usize = 280;
const NAME_CHARS: usize = 40;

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
        let meta = std::fs::symlink_metadata(folder).map_err(|_| PublishError::Folder)?;
        if !meta.file_type().is_dir() {
            return Err(PublishError::Folder);
        }
        Ok(LocalFolder {
            folder: folder.to_path_buf(),
        })
    }
}

impl Connector for LocalFolder {
    fn kind(&self) -> &'static str {
        LOCAL_FOLDER
    }

    fn place(&self) -> String {
        self.folder.display().to_string()
    }

    fn publish(&self, name: &str, html: &[u8]) -> Result<String, PublishError> {
        let path = self.folder.join(name);
        if std::fs::symlink_metadata(&path).is_ok_and(|m| !m.file_type().is_file()) {
            return Err(PublishError::Folder);
        }
        write_atomic(&path, html).map_err(|e| PublishError::Io(e.to_string()))?;
        Ok(format!("file://{}", path.display()))
    }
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

pub fn preview(html: &str) -> String {
    let body = html.find("<body").map_or(html, |at| &html[at..]);
    let mut out = String::new();
    let mut in_tag = false;
    let mut skip = false;
    let lower = body.to_ascii_lowercase();
    let mut i = 0;
    for (at, c) in body.char_indices() {
        if at < i {
            continue;
        }
        if c == '<' {
            in_tag = true;
            let rest = &lower[at..];
            if rest.starts_with("<style") || rest.starts_with("<script") {
                skip = true;
            } else if rest.starts_with("</style") || rest.starts_with("</script") {
                skip = false;
            }
            continue;
        }
        if c == '>' && in_tag {
            in_tag = false;
            out.push(' ');
            continue;
        }
        if in_tag || skip {
            continue;
        }
        if c == '&' {
            if let Some(end) = body[at..].find(';').filter(|e| *e <= 8) {
                out.push(' ');
                i = at + end + 1;
                continue;
            }
        }
        out.push(c);
    }
    let words: Vec<&str> = out.split_whitespace().collect();
    words.join(" ").chars().take(PREVIEW_CHARS).collect()
}

pub fn publish(
    pages: &mut Pages,
    id: &str,
    sha256: &str,
    connector: &dyn Connector,
) -> Result<PageRow, PublishError> {
    let row = pages.get(id).cloned().ok_or(PageError::NotFound)?;
    if row.sha256 != sha256 {
        return Err(PublishError::Changed);
    }
    let path = pages.html_path(id).ok_or(PageError::NotFound)?;
    let html = std::fs::read(&path).map_err(|e| PublishError::Io(e.to_string()))?;
    let link = connector.publish(&file_name(&row), &html)?;
    Ok(pages.mark_published(id, &link)?)
}
