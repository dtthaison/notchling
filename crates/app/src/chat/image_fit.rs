use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use image::imageops::FilterType;
use image::{ImageFormat, RgbaImage};

const SMALLEST_SIDE: f32 = 8.0;

const ROUNDING: f32 = 0.001;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fit {
    Cover,
    Contain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Room {
    pub width: u32,
    pub height: u32,
    pub fit: Fit,
}

impl Room {
    pub fn new(width: f32, height: f32, scale: f32, fit: Fit) -> Room {
        let device = |points: f32| (points * scale - ROUNDING).ceil().max(1.0) as u32;
        Room {
            width: device(width),
            height: device(height),
            fit,
        }
    }

    pub fn target(&self, source: (u32, u32)) -> (u32, u32) {
        let (width, height) = (source.0.max(1) as f32, source.1.max(1) as f32);
        let across = self.width as f32 / width;
        let down = self.height as f32 / height;
        let ratio = match self.fit {
            Fit::Cover => across.max(down),
            Fit::Contain => across.min(down),
        };
        let (w, h) = (width * ratio, height * ratio);
        if ratio >= 1.0 || w < SMALLEST_SIDE || h < SMALLEST_SIDE {
            return source;
        }
        let whole = |side: f32| match self.fit {
            Fit::Cover => (side - ROUNDING).ceil(),
            Fit::Contain => side.round(),
        };
        (
            (whole(w) as u32).min(source.0),
            (whole(h) as u32).min(source.1),
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FileStamp {
    pub path: PathBuf,
    pub modified: u128,
    pub len: u64,
}

impl FileStamp {
    pub fn of(path: &Path) -> FileStamp {
        let meta = std::fs::metadata(path).ok();
        let modified = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        FileStamp {
            path: path.to_path_buf(),
            modified,
            len: meta.map_or(0, |m| m.len()),
        }
    }
}

pub fn raster(bytes: &[u8]) -> Option<ImageFormat> {
    image::guess_format(bytes).ok()
}

pub fn decode(bytes: &[u8], format: ImageFormat, room: Room) -> Result<RgbaImage, String> {
    let full = image::load_from_memory_with_format(bytes, format)
        .map_err(|e| e.to_string())?
        .into_rgba8();
    let mut shown = shrink(full, room);
    for pixel in shown.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Ok(shown)
}

fn shrink(full: RgbaImage, room: Room) -> RgbaImage {
    let source = full.dimensions();
    let (width, height) = room.target(source);
    if (width, height) == source {
        return full;
    }
    let clear = full.pixels().any(|p| p.0[3] != u8::MAX);
    let mut full = full;
    if clear {
        premultiply(&mut full);
    }
    let mut small = image::imageops::resize(&full, width, height, FilterType::Triangle);
    if clear {
        unpremultiply(&mut small);
    }
    small
}

fn premultiply(image: &mut RgbaImage) {
    for pixel in image.pixels_mut() {
        let alpha = u16::from(pixel.0[3]);
        for channel in pixel.0.iter_mut().take(3) {
            *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
}

fn unpremultiply(image: &mut RgbaImage) {
    for pixel in image.pixels_mut() {
        let alpha = u32::from(pixel.0[3]);
        if alpha == 0 {
            continue;
        }
        for channel in pixel.0.iter_mut().take(3) {
            *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
        }
    }
}
