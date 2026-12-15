pub mod generate;
pub mod pages;
pub mod publish;
pub mod sniff;
pub mod store;
pub mod thumbs;

#[cfg(test)]
mod generate_tests;
#[cfg(test)]
mod pages_tests;
#[cfg(test)]
mod publish_tests;
#[cfg(test)]
mod sniff_tests;
#[cfg(test)]
mod store_tests;
#[cfg(test)]
mod thumbs_tests;

#[cfg(test)]
mod tempfile {
    pub struct TempDir(std::path::PathBuf);

    impl TempDir {
        pub fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub fn tempdir() -> std::io::Result<TempDir> {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("nl-media-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        Ok(TempDir(dir))
    }
}

use serde::{Deserialize, Serialize};

pub use store::{Chunk, MediaStore, Put, PutOutcome};

pub const CHUNK_MAX: u64 = 256 * 1024;
pub const CAPTION_MAX_CHARS: usize = 300;
pub const NAME_MAX_CHARS: usize = 120;
pub const KEEP_DAYS: i64 = 30;
pub const DEFAULT_MAX_GB: u64 = 5;
pub const DAY_MS: i64 = 86_400_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Image,
    Audio,
    Video,
    File,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Image => "image",
            Kind::Audio => "audio",
            Kind::Video => "video",
            Kind::File => "file",
        }
    }

    pub fn parse(text: &str) -> Option<Kind> {
        match text {
            "image" => Some(Kind::Image),
            "audio" => Some(Kind::Audio),
            "video" => Some(Kind::Video),
            "file" => Some(Kind::File),
            _ => None,
        }
    }

    pub fn cap(self) -> u64 {
        const MB: u64 = 1024 * 1024;
        match self {
            Kind::Image => 25 * MB,
            Kind::Audio => 50 * MB,
            Kind::Video => 500 * MB,
            Kind::File => 100 * MB,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    Made,
    Received,
    Fetched,
    Owner,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Trust {
    Owner,
    Bot,
    Outside,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Provenance {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_output: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parents: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub sha256: String,
    pub kind: Kind,
    pub mime: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    pub name: String,
    #[serde(default)]
    pub caption: String,
    pub origin: Origin,
    pub trust: Trust,
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_until: Option<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holds: Vec<String>,
    pub created: i64,
    #[serde(default)]
    pub provenance: Provenance,
    pub ai_generated: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub thumbs: Vec<u32>,
}

impl Item {
    pub fn log_line(&self) -> String {
        format!(
            "media id={} kind={} size={}",
            self.id,
            self.kind.as_str(),
            self.size
        )
    }

    pub fn thumb_id(&self) -> Option<String> {
        self.thumbs
            .iter()
            .min()
            .map(|size| format!("{}.{size}", self.id))
    }

    pub fn held(&self, now: i64) -> bool {
        self.pinned || !self.holds.is_empty() || self.keep_until.is_some_and(|k| k > now)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaError {
    Executable,
    UnknownType,
    TypeMismatch {
        claimed: &'static str,
        found: &'static str,
    },
    TooLarge {
        kind: Kind,
        cap: u64,
    },
    Full,
    NotFound,
    ChunkTooLarge,
    BadOffset,
    Corrupt,
    NotRegular,
    Io(String),
}

impl MediaError {
    pub fn code(&self) -> &'static str {
        match self {
            MediaError::Executable => "media_refused",
            MediaError::UnknownType => "media_unknown_type",
            MediaError::TypeMismatch { .. } => "media_type_mismatch",
            MediaError::TooLarge { .. } => "media_too_large",
            MediaError::Full => "media_full",
            MediaError::NotFound => "media_not_found",
            MediaError::ChunkTooLarge => "media_chunk_too_large",
            MediaError::BadOffset => "media_bad_offset",
            MediaError::Corrupt => "media_corrupt",
            MediaError::NotRegular => "media_not_regular",
            MediaError::Io(_) => "io",
        }
    }
}

impl From<std::io::Error> for MediaError {
    fn from(e: std::io::Error) -> MediaError {
        MediaError::Io(e.kind().to_string())
    }
}

impl From<sniff::SniffError> for MediaError {
    fn from(e: sniff::SniffError) -> MediaError {
        match e {
            sniff::SniffError::Executable => MediaError::Executable,
            sniff::SniffError::Unknown => MediaError::UnknownType,
            sniff::SniffError::Mismatch { claimed, found } => {
                MediaError::TypeMismatch { claimed, found }
            }
        }
    }
}

pub fn to_base64(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub fn from_base64(text: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(text).ok()
}

pub fn clean_name(name: Option<&str>, fallback: &str) -> String {
    let base = name
        .and_then(|n| n.rsplit(['/', '\\']).next())
        .unwrap_or("");
    let cleaned: String = base
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
        })
        .collect();
    let cleaned = cleaned.trim().trim_start_matches('.').trim().to_string();
    if cleaned.is_empty() {
        return fallback.to_string();
    }
    cleaned.chars().take(NAME_MAX_CHARS).collect()
}

pub const MARK: &str = "[notchling-media ";

pub fn marker(bot: &str, id: &str) -> String {
    format!("{MARK}{bot}/{id}]")
}

pub fn markers(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(MARK) {
        rest = &rest[at + MARK.len()..];
        let Some(end) = rest.find(']') else { break };
        let named = &rest[..end];
        rest = &rest[end + 1..];
        let Some((bot, id)) = named.split_once('/') else {
            continue;
        };
        let fine = |s: &str| {
            !s.is_empty()
                && s.len() <= 64
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        };
        if fine(bot) && fine(id) && !out.iter().any(|(b, i)| b == bot && i == id) {
            out.push((bot.to_string(), id.to_string()));
        }
    }
    out
}

pub fn without_markers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(MARK) {
        out.push_str(&rest[..at]);
        let after = &rest[at + MARK.len()..];
        match after.find(']') {
            Some(end) => rest = &after[end + 1..],
            None => {
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out.trim_end().to_string()
}

pub fn with_markers(text: &str, bot: &str, media: &[String]) -> String {
    let base = without_markers(text);
    if media.is_empty() {
        return base;
    }
    let marks: Vec<String> = media.iter().map(|m| marker(bot, m)).collect();
    format!("{base}\n\n{}", marks.join(" "))
}

pub fn clean_caption(caption: &str) -> String {
    let one: String = caption
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    crate::bots::outputs_scan::mask(one.trim())
        .0
        .chars()
        .take(CAPTION_MAX_CHARS)
        .collect()
}
