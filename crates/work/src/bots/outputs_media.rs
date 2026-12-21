use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use rusqlite::params;

use super::outputs::{id_of, parse_id, Extra, NewOutput, OutputError, OutputStore, Saved};
use super::outputs_scan::{sniff, Class, IMAGE_KIND};
use super::store::BotStore;

pub const PREVIEW_EDGE: u32 = 480;
pub const PREVIEW_WAIT: Duration = Duration::from_secs(20);
pub const SIPS: &str = "/usr/bin/sips";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Meta {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<i64>,
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn be64(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

fn le16(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(u16::from_le_bytes(
        b.get(at..at + 2)?.try_into().ok()?,
    )))
}

fn le24(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at + 3)?;
    Some(u32::from(s[0]) | u32::from(s[1]) << 8 | u32::from(s[2]) << 16)
}

fn size_pair(w: Option<u32>, h: Option<u32>) -> Meta {
    match (w, h) {
        (Some(w), Some(h)) if w > 0 && h > 0 => Meta {
            width: Some(w),
            height: Some(h),
            duration_ms: None,
        },
        _ => Meta::default(),
    }
}

fn png(b: &[u8]) -> Meta {
    size_pair(be32(b, 16), be32(b, 20))
}

fn gif(b: &[u8]) -> Meta {
    size_pair(le16(b, 6), le16(b, 8))
}

fn webp(b: &[u8]) -> Meta {
    match b.get(12..16) {
        Some(b"VP8 ") => size_pair(
            le16(b, 26).map(|w| w & 0x3fff),
            le16(b, 28).map(|h| h & 0x3fff),
        ),
        Some(b"VP8L") => {
            let bits = b
                .get(21..25)
                .and_then(|s| <[u8; 4]>::try_from(s).ok())
                .map(u32::from_le_bytes);
            size_pair(
                bits.map(|v| (v & 0x3fff) + 1),
                bits.map(|v| ((v >> 14) & 0x3fff) + 1),
            )
        }
        Some(b"VP8X") => size_pair(le24(b, 24).map(|w| w + 1), le24(b, 27).map(|h| h + 1)),
        _ => Meta::default(),
    }
}

fn jpeg(b: &[u8]) -> Meta {
    let mut at = 2usize;
    while at + 4 <= b.len() {
        if b[at] != 0xff {
            return Meta::default();
        }
        let marker = b[at + 1];
        if marker == 0xff {
            at += 1;
            continue;
        }
        if marker == 0xd8 || (0xd0..=0xd7).contains(&marker) || marker == 0x01 {
            at += 2;
            continue;
        }
        let len = u16::from_be_bytes([b[at + 2], b[at + 3]]) as usize;
        if (0xc0..=0xcf).contains(&marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            let h = b
                .get(at + 5..at + 7)
                .map(|s| u32::from(u16::from_be_bytes([s[0], s[1]])));
            let w = b
                .get(at + 7..at + 9)
                .map(|s| u32::from(u16::from_be_bytes([s[0], s[1]])));
            return size_pair(w, h);
        }
        if len < 2 {
            return Meta::default();
        }
        at += 2 + len;
    }
    Meta::default()
}

struct Boxed<'a> {
    kind: [u8; 4],
    body: &'a [u8],
}

fn boxes(mut data: &[u8]) -> Vec<Boxed<'_>> {
    let mut out = Vec::new();
    while data.len() >= 8 {
        let small = be32(data, 0).unwrap_or(0) as u64;
        let (head, total) = match small {
            0 => (8usize, data.len() as u64),
            1 => (16usize, be64(data, 8).unwrap_or(0)),
            n => (8usize, n),
        };
        if total < head as u64 || total > data.len() as u64 {
            break;
        }
        let kind: [u8; 4] = data[4..8].try_into().unwrap_or([0; 4]);
        out.push(Boxed {
            kind,
            body: &data[head..total as usize],
        });
        data = &data[total as usize..];
    }
    out
}

fn mvhd(body: &[u8]) -> Option<i64> {
    let (scale, units) = match body.first()? {
        0 => (be32(body, 12)? as u64, be32(body, 16)? as u64),
        1 => (be32(body, 20)? as u64, be64(body, 24)?),
        _ => return None,
    };
    if scale == 0 {
        return None;
    }
    i64::try_from(units.saturating_mul(1000) / scale).ok()
}

fn tkhd(body: &[u8]) -> Option<(u32, u32)> {
    let at = match body.first()? {
        0 => 76,
        1 => 88,
        _ => return None,
    };
    Some((be32(body, at)? >> 16, be32(body, at + 4)? >> 16))
}

fn mp4(b: &[u8]) -> Meta {
    let mut meta = Meta::default();
    for top in boxes(b) {
        if &top.kind != b"moov" {
            continue;
        }
        for inner in boxes(top.body) {
            if &inner.kind == b"mvhd" {
                meta.duration_ms = mvhd(inner.body);
            } else if &inner.kind == b"trak" && meta.width.is_none() {
                for part in boxes(inner.body) {
                    if &part.kind == b"tkhd" {
                        if let Some((w, h)) = tkhd(part.body).filter(|(w, h)| *w > 0 && *h > 0) {
                            meta.width = Some(w);
                            meta.height = Some(h);
                        }
                    }
                }
            }
        }
    }
    meta
}

pub fn probe(mime: &str, bytes: &[u8]) -> Meta {
    match mime {
        "image/png" => png(bytes),
        "image/gif" => gif(bytes),
        "image/webp" => webp(bytes),
        "image/jpeg" => jpeg(bytes),
        "video/mp4" | "video/quicktime" => mp4(bytes),
        _ => Meta::default(),
    }
}

pub trait Thumbnailer: Send + Sync {
    fn thumbnail(&self, from: &Path, to: &Path, edge: u32) -> bool;
}

pub struct Sips;

impl Thumbnailer for Sips {
    fn thumbnail(&self, from: &Path, to: &Path, edge: u32) -> bool {
        let spawned = Command::new(SIPS)
            .arg("-Z")
            .arg(edge.to_string())
            .arg("-s")
            .arg("format")
            .arg("jpeg")
            .arg(from)
            .arg("--out")
            .arg(to)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut child) = spawned else {
            return false;
        };
        let deadline = Instant::now() + PREVIEW_WAIT;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return status.success(),
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return false;
                }
            }
        }
    }
}

pub fn extension_of(mime: &str) -> &'static str {
    match mime {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => "bin",
    }
}

pub fn needs_preview(meta: &Meta) -> bool {
    match (meta.width, meta.height) {
        (Some(w), Some(h)) => w.max(h) > PREVIEW_EDGE,
        _ => true,
    }
}

impl OutputStore {
    pub fn preview(
        &self,
        store: &BotStore,
        n: i64,
        thumbs: &dyn Thumbnailer,
        now: i64,
    ) -> Result<Option<Saved>, OutputError> {
        let Some(row) = store.output(n)? else {
            return Err(OutputError::Missing);
        };
        if row.kind != IMAGE_KIND || row.generated || row.removed() {
            return Ok(None);
        }
        if let Some(existing) = row.preview.as_deref().and_then(parse_id) {
            if store.output(existing)?.is_some_and(|p| !p.removed()) {
                return Ok(None);
            }
        }
        let meta = Meta {
            width: row.width,
            height: row.height,
            duration_ms: None,
        };
        if !needs_preview(&meta) {
            return Ok(None);
        }
        let bytes = self.read(&row.sha)?;
        let io = |e: std::io::Error| OutputError::Io(e.kind().to_string());
        fs::create_dir_all(self.dir()).map_err(io)?;
        let source = self
            .dir()
            .join(format!(".{}.src.{}", row.sha, extension_of(&row.mime)));
        let target = self.dir().join(format!(".{}.preview.jpg", row.sha));
        fs::write(&source, &bytes).map_err(io)?;
        let _ = fs::remove_file(&target);
        let made = thumbs.thumbnail(&source, &target, PREVIEW_EDGE);
        let produced = if made { fs::read(&target).ok() } else { None };
        let _ = fs::remove_file(&source);
        let _ = fs::remove_file(&target);
        let Some(produced) = produced else {
            return Ok(None);
        };
        let Some(mime) = sniff(Class::Image, &produced) else {
            return Ok(None);
        };
        let name = row.name.as_deref().map(|n| format!("{n}.preview"));
        let saved = self.save(
            store,
            &NewOutput {
                kind: IMAGE_KIND,
                mime,
                run: &row.run,
                item: row.item.as_deref(),
                bot: &row.bot,
                project: &row.project,
                trust: super::outputs::Trust::parse(&row.trust)
                    .unwrap_or(super::outputs::Trust::Bot),
                created_ms: now,
            },
            &Extra {
                trigger: row.trigger.as_deref(),
                name: name.as_deref(),
                step: row.step.as_deref(),
                generated: true,
                ..Extra::default()
            },
            &produced,
        )?;
        let db = store.lock();
        db.execute(
            "UPDATE bot_outputs SET preview = ?2 WHERE n = ?1",
            params![n, id_of(saved.n)],
        )?;
        Ok(Some(saved))
    }
}
