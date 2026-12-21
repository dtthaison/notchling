use image::{DynamicImage, ImageFormat, ImageReader, Limits};
use std::io::Cursor;

use super::Kind;

pub const SIZES: [u32; 2] = [256, 1024];
pub const MAX_SIDE: u32 = 16_384;
pub const MAX_ALLOC: u64 = 512 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preview {
    pub thumbs: Vec<(u32, Vec<u8>)>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u64>,
    pub unsupported: bool,
}

impl Preview {
    pub fn icon() -> Preview {
        Preview {
            unsupported: true,
            ..Preview::default()
        }
    }
}

pub trait Previewer {
    fn preview(&self, kind: Kind, mime: &str, bytes: &[u8]) -> Preview;
}

pub struct CodePreviewer;

impl Previewer for CodePreviewer {
    fn preview(&self, kind: Kind, mime: &str, bytes: &[u8]) -> Preview {
        match (kind, mime) {
            (Kind::Image, "image/png" | "image/jpeg" | "image/gif" | "image/webp") => {
                image_preview(bytes, mime).unwrap_or_else(Preview::icon)
            }
            (Kind::Audio, "audio/wav") => Preview {
                duration_ms: wav_duration(bytes),
                unsupported: true,
                ..Preview::default()
            },
            _ => Preview::icon(),
        }
    }
}

fn format_of(mime: &str) -> Option<ImageFormat> {
    match mime {
        "image/png" => Some(ImageFormat::Png),
        "image/jpeg" => Some(ImageFormat::Jpeg),
        "image/gif" => Some(ImageFormat::Gif),
        "image/webp" => Some(ImageFormat::WebP),
        _ => None,
    }
}

pub fn decode(bytes: &[u8], mime: &str) -> Option<DynamicImage> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format_of(mime)?);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    reader.decode().ok()
}

fn image_preview(bytes: &[u8], mime: &str) -> Option<Preview> {
    let img = decode(bytes, mime)?;
    let (w, h) = (img.width(), img.height());
    let mut thumbs = Vec::new();
    for size in SIZES {
        if size > SIZES[0] && w.max(h) <= SIZES[0] {
            break;
        }
        let small = if w.max(h) > size {
            img.thumbnail(size, size)
        } else {
            img.clone()
        };
        thumbs.push((size, webp(&small)?));
    }
    Some(Preview {
        thumbs,
        width: Some(w),
        height: Some(h),
        duration_ms: None,
        unsupported: false,
    })
}

pub fn webp(img: &DynamicImage) -> Option<Vec<u8>> {
    let rgba = DynamicImage::ImageRgba8(img.to_rgba8());
    let mut out = Cursor::new(Vec::new());
    rgba.write_to(&mut out, ImageFormat::WebP).ok()?;
    Some(out.into_inner())
}

pub const CHILD_ARG: &str = "__media-thumb";
pub const CHILD_MAX_INPUT: u64 = 25 * 1024 * 1024;

pub fn encode(p: &Preview) -> Vec<u8> {
    let thumbs: Vec<serde_json::Value> = p
        .thumbs
        .iter()
        .map(|(size, data)| serde_json::json!({"size": size, "data": super::to_base64(data)}))
        .collect();
    serde_json::to_vec(&serde_json::json!({
        "thumbs": thumbs,
        "width": p.width,
        "height": p.height,
        "durationMs": p.duration_ms,
        "unsupported": p.unsupported,
    }))
    .unwrap_or_default()
}

pub fn decode_preview(bytes: &[u8]) -> Option<Preview> {
    let v: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let mut thumbs = Vec::new();
    for t in v["thumbs"].as_array()? {
        let size = u32::try_from(t["size"].as_u64()?).ok()?;
        if !SIZES.contains(&size) {
            return None;
        }
        let data = super::from_base64(t["data"].as_str()?)?;
        if !data.starts_with(b"RIFF") {
            return None;
        }
        thumbs.push((size, data));
    }
    let num = |k: &str| v[k].as_u64();
    Some(Preview {
        thumbs,
        width: num("width").and_then(|n| u32::try_from(n).ok()),
        height: num("height").and_then(|n| u32::try_from(n).ok()),
        duration_ms: num("durationMs"),
        unsupported: v["unsupported"].as_bool().unwrap_or(true),
    })
}

pub fn serve(kind: &str, mime: &str, input: &mut impl std::io::Read) -> Vec<u8> {
    use std::io::Read;
    let mut bytes = Vec::new();
    let read = input.take(CHILD_MAX_INPUT + 1).read_to_end(&mut bytes);
    let preview = match (read, Kind::parse(kind)) {
        (Ok(n), Some(kind)) if (n as u64) <= CHILD_MAX_INPUT => {
            CodePreviewer.preview(kind, mime, &bytes)
        }
        _ => Preview::icon(),
    };
    encode(&preview)
}

pub fn wav_duration(bytes: &[u8]) -> Option<u64> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut at = 12;
    let mut byte_rate = None;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let len = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().ok()?) as usize;
        let body = at + 8;
        if id == b"fmt " && body + 12 <= bytes.len() {
            byte_rate = Some(u32::from_le_bytes(
                bytes[body + 8..body + 12].try_into().ok()?,
            ));
        }
        if id == b"data" {
            let rate = byte_rate.filter(|r| *r > 0)? as u64;
            let len = (len as u64).min((bytes.len() - body) as u64);
            return Some(len * 1000 / rate);
        }
        at = body.checked_add(len)?.checked_add(len % 2)?;
    }
    None
}
