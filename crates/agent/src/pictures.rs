use crate::transcript::{make_dirs, open_private, Block};
use notchling_engine::bridge::net::crypto::{base64, sha256_hex};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MAX_IMAGE: u64 = 5 * 1024 * 1024;
pub(crate) const NO_IMAGES: &str = "This model can't see images.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    format: Format,
    bytes: Arc<[u8]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    Png,
    Jpeg,
    Gif,
    Webp,
}

impl Format {
    pub(crate) fn of(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "png" => Some(Self::Png),
            "jpg" | "jpeg" => Some(Self::Jpeg),
            "gif" => Some(Self::Gif),
            "webp" => Some(Self::Webp),
            _ => None,
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpeg",
            Self::Gif => "gif",
            Self::Webp => "webp",
        }
    }

    fn matches(self, bytes: &[u8]) -> bool {
        match self {
            Self::Png => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            Self::Jpeg => bytes.starts_with(b"\xff\xd8\xff"),
            Self::Gif => bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"),
            Self::Webp => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
        }
    }
}

pub(crate) fn read_regular(path: &Path, cap: u64, limit: &str) -> Result<Vec<u8>, String> {
    let error = |e| format!("Couldn't read {}: {e}.", path.display());
    let metadata = fs::metadata(path).map_err(error)?;
    if !metadata.is_file() {
        return Err(format!("{} is not a regular file.", path.display()));
    }
    if metadata.len() > cap {
        return Err(format!("{} is larger than {limit}.", path.display()));
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|f| f.take(cap + 1).read_to_end(&mut bytes))
        .map_err(error)?;
    if bytes.len() as u64 > cap {
        return Err(format!("{} is larger than {limit}.", path.display()));
    }
    Ok(bytes)
}

impl Picture {
    pub(crate) fn read(path: &Path, format: Format) -> Result<Self, String> {
        let bytes = read_regular(path, MAX_IMAGE, "5 MiB")?;
        if !format.matches(&bytes) {
            return Err(format!(
                "{} does not match its image format.",
                path.display()
            ));
        }
        Ok(Self {
            format,
            bytes: bytes.into(),
        })
    }

    pub(crate) fn from_bytes(bytes: Vec<u8>) -> Option<Self> {
        if bytes.len() as u64 > MAX_IMAGE {
            return None;
        }
        let format = [Format::Png, Format::Jpeg, Format::Gif, Format::Webp]
            .into_iter()
            .find(|f| f.matches(&bytes))?;
        Some(Self {
            format,
            bytes: bytes.into(),
        })
    }

    pub(crate) fn data_url(&self) -> String {
        format!(
            "data:image/{};base64,{}",
            self.format.extension(),
            base64(&self.bytes)
        )
    }

    pub(crate) fn save(&self, dir: &Path) -> io::Result<Block> {
        make_dirs(dir)?;
        let hash = sha256_hex(&self.bytes);
        let path = dir.join(format!("{hash}.{}", self.format.extension()));
        match open_private(&path) {
            Ok(mut file) => {
                if let Err(e) = file.write_all(&self.bytes) {
                    let _ = fs::remove_file(&path);
                    return Err(e);
                }
            }
            Err(e)
                if e.kind() == io::ErrorKind::AlreadyExists
                    && Self::restore(dir, &path, &hash).is_some() => {}
            Err(e) => return Err(e),
        }
        Ok(Block::Image {
            path: path.display().to_string(),
            hash,
        })
    }

    pub(crate) fn restore(dir: &Path, path: &Path, hash: &str) -> Option<Self> {
        if path.parent()? != dir || !fs::symlink_metadata(path).ok()?.is_file() {
            return None;
        }
        let picture = Self::read(path, Format::of(path)?).ok()?;
        (sha256_hex(&picture.bytes) == hash).then_some(picture)
    }
}

pub(crate) fn attachment_dir(home: &Path, id: &str) -> Option<PathBuf> {
    if id.is_empty()
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return None;
    }
    let dir = home.canonicalize().ok()?.join("attachments").join(id);
    for path in [dir.parent()?, dir.as_path()] {
        match fs::symlink_metadata(path) {
            Ok(m) if !m.is_dir() => return None,
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return None,
        }
    }
    Some(dir)
}
