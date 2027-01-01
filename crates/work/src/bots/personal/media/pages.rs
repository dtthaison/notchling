use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

use super::store::MediaStore;
use super::{Kind, MediaError};
use crate::bots::personal::home::{hex, write_atomic};

pub const TITLE_MAX_CHARS: usize = 200;
pub const BODY_MAX_BYTES: usize = 512 * 1024;
pub const MAX_MEDIA: usize = 24;
pub const INLINE_MAX_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageRow {
    pub id: String,
    pub title: String,
    pub sha256: String,
    pub created: i64,
    #[serde(default)]
    pub media: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_output: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marks: Option<Vec<String>>,
}

pub struct Labels {
    pub ai_generated: String,
    pub made_by: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageError {
    EmptyTitle,
    TooLarge,
    TooManyMedia,
    NotFound,
    Full,
    HoldsFull(u64),
    Media(MediaError),
}

pub const MAX_PAGES: usize = 100;
pub const MAX_PAGES_BYTES: u64 = 256 * 1024 * 1024;
pub const HOLD_SHARE: u64 = 4;

pub fn page_id_ok(id: &str) -> bool {
    id.len() <= 32 && id.starts_with('p') && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

impl PageError {
    pub fn code(&self) -> &'static str {
        match self {
            PageError::EmptyTitle => "page_empty_title",
            PageError::TooLarge => "page_too_large",
            PageError::TooManyMedia => "page_too_many_media",
            PageError::NotFound => "page_not_found",
            PageError::Full => "pages_full",
            PageError::HoldsFull(_) => "pages_hold_full",
            PageError::Media(e) => e.code(),
        }
    }
}

impl From<MediaError> for PageError {
    fn from(e: MediaError) -> PageError {
        PageError::Media(e)
    }
}

impl From<std::io::Error> for PageError {
    fn from(e: std::io::Error) -> PageError {
        PageError::Media(e.into())
    }
}

pub struct Pages {
    dir: PathBuf,
    rows: Vec<PageRow>,
}

pub fn pages_dir(data: &Path, organization: &str, bot: &str) -> PathBuf {
    data.join("bots").join("pages").join(organization).join(bot)
}

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if c.is_control() && c != '\n' && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

fn body_html(body: &str) -> String {
    let mut out = String::new();
    for block in body.split("\n\n") {
        let block = block.trim();
        if block.is_empty() {
            continue;
        }
        if let Some(h) = block.strip_prefix("## ") {
            out.push_str(&format!("<h2>{}</h2>\n", escape(h.trim())));
        } else if let Some(h) = block.strip_prefix("# ") {
            out.push_str(&format!("<h2>{}</h2>\n", escape(h.trim())));
        } else if block.lines().all(|l| l.trim_start().starts_with("- ")) {
            out.push_str("<ul>\n");
            for line in block.lines() {
                let item = line.trim_start().trim_start_matches("- ");
                out.push_str(&format!("<li>{}</li>\n", escape(item)));
            }
            out.push_str("</ul>\n");
        } else {
            let lines: Vec<String> = block.lines().map(escape).collect();
            out.push_str(&format!("<p>{}</p>\n", lines.join("<br>")));
        }
    }
    out
}

const STYLE: &str = ":root{color-scheme:light dark;--bg:#fff;--fg:#1d1d1f;--mute:#6e6e73;--line:#d2d2d7}\
@media (prefers-color-scheme:dark){:root{--bg:#1c1c1e;--fg:#f5f5f7;--mute:#a1a1a6;--line:#3a3a3c}}\
body{margin:0;background:var(--bg);color:var(--fg);font:16px/1.55 -apple-system,system-ui,sans-serif}\
main{max-width:760px;margin:0 auto;padding:40px 20px}h1{font-size:28px;margin:0 0 8px}\
.by{color:var(--mute);font-size:13px;margin-bottom:24px}figure{margin:24px 0}\
img{max-width:100%;border-radius:10px;border:1px solid var(--line)}\
figcaption{color:var(--mute);font-size:13px;margin-top:6px}.ai{font-weight:600}";

pub fn render(title: &str, body: &str, figures: &[Figure], labels: &Labels) -> String {
    let mut html = String::new();
    html.push_str("<!doctype html>\n<html><head><meta charset=\"utf-8\">\n");
    html.push_str("<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data:; style-src 'unsafe-inline'\">\n");
    html.push_str("<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n");
    html.push_str(&format!("<title>{}</title>\n", escape(title)));
    html.push_str(&format!("<style>{STYLE}</style>\n</head><body><main>\n"));
    html.push_str(&format!("<h1>{}</h1>\n", escape(title)));
    html.push_str(&format!(
        "<div class=\"by\">{}</div>\n",
        escape(&labels.made_by)
    ));
    html.push_str(&body_html(body));
    for fig in figures {
        html.push_str("<figure>");
        if let Some((mime, data)) = &fig.image {
            let b64 = base64::engine::general_purpose::STANDARD.encode(data);
            html.push_str(&format!(
                "<img alt=\"{}\" src=\"data:{};base64,{b64}\">",
                escape(&fig.name),
                escape(mime)
            ));
        }
        let mut cap = escape(if fig.caption.is_empty() {
            &fig.name
        } else {
            &fig.caption
        });
        if fig.ai_generated {
            cap.push_str(&format!(
                " <span class=\"ai\">{}</span>",
                escape(&labels.ai_generated)
            ));
        }
        html.push_str(&format!("<figcaption>{cap}</figcaption></figure>\n"));
    }
    html.push_str("</main></body></html>\n");
    html
}

pub struct Figure {
    pub name: String,
    pub caption: String,
    pub ai_generated: bool,
    pub image: Option<(String, Vec<u8>)>,
}

pub fn figure(store: &MediaStore, id: &str) -> Result<Figure, MediaError> {
    let item = store.get(id).ok_or(MediaError::NotFound)?.clone();
    let image = if item.kind != Kind::Image {
        None
    } else if let Ok((_, webp)) = store
        .thumb(id, Some(1024))
        .or_else(|_| store.thumb(id, None))
    {
        Some(("image/webp".to_string(), webp))
    } else if matches!(
        item.mime.as_str(),
        "image/png" | "image/jpeg" | "image/gif" | "image/webp"
    ) && item.size <= INLINE_MAX_BYTES
    {
        Some((item.mime.clone(), store.read(id)?))
    } else {
        None
    };
    Ok(Figure {
        name: item.name,
        caption: item.caption,
        ai_generated: item.ai_generated,
        image,
    })
}

pub struct MakePage<'a> {
    pub title: &'a str,
    pub body: &'a str,
    pub media: &'a [String],
    pub source_output: Option<&'a str>,
    pub now: i64,
    pub marks: Vec<String>,
}

impl Pages {
    pub fn open(dir: PathBuf) -> Pages {
        let rows: Vec<PageRow> = std::fs::read(dir.join("pages.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let rows = rows.into_iter().filter(|r| page_id_ok(&r.id)).collect();
        Pages { dir, rows }
    }

    pub fn used_bytes(&self) -> u64 {
        self.rows
            .iter()
            .filter_map(|r| std::fs::symlink_metadata(self.dir.join(format!("{}.html", r.id))).ok())
            .filter(|m| m.file_type().is_file())
            .map(|m| m.len())
            .sum()
    }

    pub fn rows(&self) -> &[PageRow] {
        &self.rows
    }

    pub fn held_bytes(&self, store: &MediaStore, more: &[String]) -> u64 {
        let mut ids: Vec<&str> = self
            .rows
            .iter()
            .flat_map(|r| r.media.iter().map(String::as_str))
            .chain(more.iter().map(String::as_str))
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids.iter()
            .filter_map(|id| store.get(id))
            .map(|i| i.size)
            .sum()
    }

    pub fn get(&self, id: &str) -> Option<&PageRow> {
        self.rows.iter().find(|r| r.id == id)
    }

    pub fn html_path(&self, id: &str) -> Option<PathBuf> {
        self.get(id)
            .map(|r| self.dir.join(format!("{}.html", r.id)))
    }

    fn save(&self) -> Result<(), PageError> {
        let bytes = serde_json::to_vec(&self.rows)
            .map_err(|e| PageError::Media(MediaError::Io(e.to_string())))?;
        write_atomic(&self.dir.join("pages.json"), &bytes)?;
        Ok(())
    }

    pub fn make(
        &mut self,
        store: &mut MediaStore,
        req: MakePage<'_>,
        labels: &Labels,
    ) -> Result<PageRow, PageError> {
        let title: String = req
            .title
            .chars()
            .filter(|c| !c.is_control())
            .take(TITLE_MAX_CHARS)
            .collect();
        let title = title.trim().to_string();
        if title.is_empty() {
            return Err(PageError::EmptyTitle);
        }
        if req.body.len() > BODY_MAX_BYTES {
            return Err(PageError::TooLarge);
        }
        if req.media.len() > MAX_MEDIA {
            return Err(PageError::TooManyMedia);
        }
        if self.rows.len() >= MAX_PAGES || self.used_bytes() >= MAX_PAGES_BYTES {
            return Err(PageError::Full);
        }
        let figures = req
            .media
            .iter()
            .map(|id| figure(store, id))
            .collect::<Result<Vec<_>, _>>()?;
        if self.held_bytes(store, req.media) > store.max_bytes() / HOLD_SHARE {
            return Err(PageError::HoldsFull(store.max_bytes() / HOLD_SHARE));
        }
        let html = render(&title, req.body, &figures, labels);
        let sha = hex(&Sha256::digest(html.as_bytes()));
        let id = (self.rows.len() + 1..)
            .map(|n| format!("p{}{n}", &sha[..8]))
            .find(|id| self.get(id).is_none() && !self.dir.join(format!("{id}.html")).exists())
            .ok_or(PageError::Full)?;
        write_atomic(&self.dir.join(format!("{id}.html")), html.as_bytes())?;
        for m in req.media {
            store.hold(m, &format!("page:{id}"))?;
        }
        let row = PageRow {
            id,
            title,
            sha256: sha,
            created: req.now,
            media: req.media.to_vec(),
            source_output: req.source_output.map(str::to_string),
            published: None,
            marks: Some(req.marks),
        };
        self.rows.push(row.clone());
        self.save()?;
        Ok(row)
    }

    pub fn remove(&mut self, store: &mut MediaStore, id: &str) -> Result<PageRow, PageError> {
        let pos = self
            .rows
            .iter()
            .position(|r| r.id == id)
            .ok_or(PageError::NotFound)?;
        let row = self.rows.remove(pos);
        self.save()?;
        let _ = std::fs::remove_file(self.dir.join(format!("{}.html", row.id)));
        for m in &row.media {
            let _ = store.release(m, &format!("page:{}", row.id));
        }
        Ok(row)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn mark_published(&mut self, id: &str, link: &str) -> Result<PageRow, PageError> {
        let row = self
            .rows
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or(PageError::NotFound)?;
        row.published = Some(link.to_string());
        let row = row.clone();
        self.save()?;
        Ok(row)
    }
}
