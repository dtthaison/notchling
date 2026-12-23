use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant, UNIX_EPOCH};

use image::imageops::FilterType;
use image::{ImageFormat, ImageReader, Limits, RgbaImage};
use resvg::{tiny_skia, usvg};

pub const MAX_FILE: u64 = 32 * 1024 * 1024;

const MAX_SIDE: u32 = 40_000;

const MAX_ALLOC: u64 = 384 * 1024 * 1024;

const MAX_CANVAS: u64 = 64 * 1024 * 1024;

const MAX_LAYERS: u64 = 384 * 1024 * 1024;

const LAYER_TO_CANVAS: u64 = 25;

const MAX_HELD: u64 = MAX_FILE;

const MAX_DEPTH: usize = 200;

const HEAD: usize = 64 * 1024;

const LOOK_AGAIN: Duration = Duration::from_secs(1);

const KNOWN: usize = 1024;

const SMALLEST_SIDE: f32 = 8.0;

const ROUNDING: f32 = 0.001;

const VECTOR_SCALE: f32 = 2.0;

static FONTS: LazyLock<Arc<usvg::fontdb::Database>> = LazyLock::new(|| {
    let mut fonts = usvg::fontdb::Database::new();
    fonts.load_system_fonts();
    Arc::new(fonts)
});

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

struct Look {
    at: Instant,
    stamp: FileStamp,
    shape: Option<Option<(u32, u32)>>,
}

#[derive(Default)]
pub struct Looks(HashMap<PathBuf, Look>);

impl Looks {
    fn look(&mut self, path: &Path, now: Instant, keep: Duration) -> &mut Look {
        if self.0.len() >= KNOWN && !self.0.contains_key(path) {
            self.0.clear();
        }
        let look = self.0.entry(path.to_path_buf()).or_insert_with(|| Look {
            at: now,
            stamp: FileStamp::of(path),
            shape: None,
        });
        if now.saturating_duration_since(look.at) >= keep {
            let stamp = FileStamp::of(path);
            if stamp != look.stamp {
                look.stamp = stamp;
                look.shape = None;
            }
            look.at = now;
        }
        look
    }

    pub fn stamp(&mut self, path: &Path, now: Instant) -> (FileStamp, Option<Instant>) {
        let look = self.look(path, now, LOOK_AGAIN);
        let cached_until = (look.at != now).then(|| look.at + LOOK_AGAIN);
        (look.stamp.clone(), cached_until)
    }

    pub fn stamp_now(&mut self, path: &Path, now: Instant) -> FileStamp {
        self.look(path, now, Duration::ZERO).stamp.clone()
    }

    pub fn shape(&mut self, path: &Path, now: Instant) -> Option<(u32, u32)> {
        *self
            .look(path, now, LOOK_AGAIN)
            .shape
            .get_or_insert_with(|| {
                let mut head = Vec::with_capacity(HEAD);
                crate::chat::file_panel::open_regular(path)?
                    .take(HEAD as u64)
                    .read_to_end(&mut head)
                    .ok()?;
                crate::chat::image_size::size(&head)
            })
    }
}

thread_local! {
    static LOOKS: RefCell<Looks> = RefCell::default();
}

pub fn stamp_of(path: &Path) -> (FileStamp, Option<Instant>) {
    LOOKS.with(|looks| looks.borrow_mut().stamp(path, Instant::now()))
}

pub fn stamp_now(path: &Path) -> FileStamp {
    LOOKS.with(|looks| looks.borrow_mut().stamp_now(path, Instant::now()))
}

pub fn shape_of(path: &Path) -> Option<(u32, u32)> {
    LOOKS.with(|looks| looks.borrow_mut().shape(path, Instant::now()))
}

pub fn read(path: &Path) -> Result<Vec<u8>, String> {
    let file = crate::chat::file_panel::open_regular(path).ok_or("not a readable file")?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_FILE {
        return Err("the file is too big".to_owned());
    }
    Ok(bytes)
}

pub fn raster(bytes: &[u8]) -> Option<ImageFormat> {
    image::guess_format(bytes).ok()
}

pub fn dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let Some(format) = raster(bytes) else {
        return crate::chat::image_size::svg(&bytes[..bytes.len().min(HEAD)]);
    };
    ImageReader::with_format(Cursor::new(bytes), format)
        .into_dimensions()
        .ok()
}

pub fn decode(bytes: &[u8], format: ImageFormat, room: Room) -> Result<RgbaImage, String> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_ALLOC);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);
    let full = reader.decode().map_err(|e| e.to_string())?.into_rgba8();
    let mut shown = shrink(full, room);
    for pixel in shown.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Ok(shown)
}

fn nests_too_deep(text: &str) -> bool {
    let mut depth = 0_usize;
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        rest = &rest[at + 1..];
        let skipped = [("!--", "-->"), ("![CDATA[", "]]>"), ("?", "?>")]
            .iter()
            .find(|(start, _)| rest.starts_with(start));
        if let Some((_, end)) = skipped {
            rest = rest.find(end).map_or("", |at| &rest[at + end.len()..]);
        } else if rest.starts_with('/') {
            depth = depth.saturating_sub(1);
        } else if !rest.starts_with('!') {
            let tag = rest.split('>').next().unwrap_or(rest);
            if !tag.ends_with('/') {
                depth += 1;
            }
            if depth > MAX_DEPTH {
                return true;
            }
        }
    }
    false
}

fn vector_options() -> usvg::Options<'static> {
    let named = usvg::FontResolver::default_font_selector();
    let inner = usvg::ImageHrefResolver::default_data_resolver();
    let held = AtomicU64::new(0);
    usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(move |mime, data, options| {
                let text = std::str::from_utf8(&data).ok()?;
                let size = data.len() as u64;
                if held.fetch_add(size, Ordering::Relaxed) + size > MAX_HELD || nests_too_deep(text)
                {
                    return None;
                }
                inner(mime, data, options)
            }),
            resolve_string: Box::new(|_, _| None),
        },
        font_resolver: usvg::FontResolver {
            select_font: Box::new(move |font, fonts| {
                if fonts.is_empty() {
                    *fonts = FONTS.clone();
                }
                named(font, fonts)
            }),
            select_fallback: usvg::FontResolver::default_fallback_selector(),
        },
        ..usvg::Options::default()
    }
}

fn layers(group: &usvg::Group, scale: f32, canvas: u64) -> u64 {
    let below = group
        .children()
        .iter()
        .map(|node| match node {
            usvg::Node::Group(inner) => layers(inner, scale, canvas),
            usvg::Node::Text(text) => layers(text.flattened(), scale, canvas),
            usvg::Node::Image(image) => match image.kind() {
                usvg::ImageKind::SVG(tree) => canvas + layers(tree.root(), scale, canvas),
                _ => 0,
            },
            usvg::Node::Path(_) => 0,
        })
        .max()
        .unwrap_or(0);
    if !group.should_isolate() {
        return below;
    }
    let room = group.abs_layer_bounding_box();
    let own = f64::from(room.width() * scale) * f64::from(room.height() * scale) * 4.0;
    let steps: usize = group.filters().iter().map(|f| f.primitives().len()).sum();
    let copies = 1 + steps + usize::from(group.mask().is_some());
    (own as u64).min(canvas * LAYER_TO_CANVAS) * copies as u64 + below
}

fn pixels(width: u32, height: u32) -> u64 {
    u64::from(width) * u64::from(height) * 4
}

pub fn vector(bytes: &[u8], room: Room) -> Result<RgbaImage, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "not a picture")?;
    if nests_too_deep(text) {
        return Err("the picture is too deep".to_owned());
    }
    let tree = usvg::Tree::from_str(text, &vector_options()).map_err(|e| e.to_string())?;
    let size = tree.size();
    let whole = |side: f32| ((side * VECTOR_SCALE) as u32).max(1);
    let (width, height) = room.target((whole(size.width()), whole(size.height())));
    let canvas = pixels(width, height);
    let scale = (width as f32 / size.width()).max(height as f32 / size.height());
    if width > MAX_SIDE
        || height > MAX_SIDE
        || canvas > MAX_CANVAS
        || layers(tree.root(), scale, canvas) > MAX_LAYERS
    {
        return Err("the picture is too big".to_owned());
    }
    let mut pixmap = tiny_skia::Pixmap::new(width, height).ok_or("an empty picture")?;
    let scale = tiny_skia::Transform::from_scale(
        width as f32 / size.width(),
        height as f32 / size.height(),
    );
    resvg::render(&tree, scale, &mut pixmap.as_mut());
    let mut shown = RgbaImage::from_raw(width, height, pixmap.take()).ok_or("an empty picture")?;
    unpremultiply(&mut shown);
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
