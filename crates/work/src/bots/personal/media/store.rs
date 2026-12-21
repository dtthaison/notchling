use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use super::sniff::sniff;
use super::thumbs::Preview;
use super::{
    clean_caption, clean_name, Item, Kind, MediaError, Origin, Provenance, Trust, CHUNK_MAX,
    DAY_MS, DEFAULT_MAX_GB, KEEP_DAYS,
};
use crate::bots::personal::home::{hex, write_atomic, BotHome};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Rows {
    #[serde(default)]
    next: u64,
    #[serde(default)]
    items: Vec<Item>,
}

pub struct MediaStore {
    dir: PathBuf,
    rows_path: PathBuf,
    max_bytes: u64,
    rows: Rows,
    broken: bool,
}

pub struct Put<'a> {
    pub bytes: &'a [u8],
    pub name: Option<&'a str>,
    pub mime: Option<&'a str>,
    pub caption: &'a str,
    pub origin: Origin,
    pub trust: Trust,
    pub private: bool,
    pub provenance: Provenance,
    pub ai_generated: bool,
    pub now: i64,
}

impl<'a> Put<'a> {
    pub fn new(bytes: &'a [u8], origin: Origin, trust: Trust, now: i64) -> Put<'a> {
        Put {
            bytes,
            name: None,
            mime: None,
            caption: "",
            origin,
            trust,
            private: false,
            provenance: Provenance::default(),
            ai_generated: false,
            now,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PutOutcome {
    pub item: Item,
    pub evicted: Vec<String>,
    pub new_blob: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub offset: u64,
    pub data: Vec<u8>,
    pub total: u64,
    pub sha256: String,
    pub eof: bool,
}

pub fn rows_path(data: &Path, organization: &str, bot: &str) -> PathBuf {
    data.join("bots")
        .join("media")
        .join(organization)
        .join(format!("{bot}.json"))
}

fn is_sha(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl MediaStore {
    pub fn open(dir: PathBuf, rows_path: PathBuf, max_bytes: u64) -> MediaStore {
        let (mut rows, broken) = match std::fs::read(&rows_path) {
            Ok(b) => match serde_json::from_slice::<Rows>(&b) {
                Ok(rows) => (rows, false),
                Err(_) => (Rows::default(), true),
            },
            Err(e) => (Rows::default(), e.kind() != std::io::ErrorKind::NotFound),
        };
        rows.items.retain(|i| is_sha(&i.sha256));
        MediaStore {
            dir,
            rows_path,
            max_bytes,
            rows,
            broken,
        }
    }

    pub fn for_bot(data: &Path, home: &BotHome, max_gb: Option<u64>) -> MediaStore {
        let gb = max_gb.unwrap_or(DEFAULT_MAX_GB);
        MediaStore::open(
            home.file("media"),
            rows_path(data, home.organization(), home.bot()),
            gb.saturating_mul(1024 * 1024 * 1024),
        )
    }

    pub fn items(&self) -> &[Item] {
        &self.rows.items
    }

    pub fn list(&self, kind: Option<Kind>) -> Vec<&Item> {
        let mut out: Vec<&Item> = self
            .rows
            .items
            .iter()
            .filter(|i| kind.is_none_or(|k| i.kind == k))
            .collect();
        out.sort_by(|a, b| b.created.cmp(&a.created).then(b.id.cmp(&a.id)));
        out
    }

    pub fn get(&self, id: &str) -> Option<&Item> {
        self.rows.items.iter().find(|i| i.id == id)
    }

    pub fn max_bytes(&self) -> u64 {
        self.max_bytes
    }

    pub fn used_bytes(&self) -> u64 {
        let mut seen = HashSet::new();
        self.rows
            .items
            .iter()
            .filter(|i| seen.insert(i.sha256.as_str()))
            .map(|i| i.size)
            .sum()
    }

    pub fn blob_path(&self, sha: &str) -> Option<PathBuf> {
        is_sha(sha).then(|| self.dir.join("blobs").join(&sha[..2]).join(sha))
    }

    fn thumb_path(&self, sha: &str, size: u32) -> Option<PathBuf> {
        is_sha(sha).then(|| self.dir.join("thumbs").join(format!("{sha}.{size}.webp")))
    }

    pub fn broken(&self) -> bool {
        self.broken
    }

    fn save(&self) -> Result<(), MediaError> {
        if self.broken {
            return Err(MediaError::Corrupt);
        }
        let bytes = serde_json::to_vec(&self.rows).map_err(|e| MediaError::Io(e.to_string()))?;
        write_atomic(&self.rows_path, &bytes)?;
        Ok(())
    }

    pub fn put(&mut self, req: Put<'_>) -> Result<PutOutcome, MediaError> {
        if self.broken {
            return Err(MediaError::Corrupt);
        }
        let found = sniff(req.bytes, req.name, req.mime)?;
        let size = req.bytes.len() as u64;
        if size > found.kind.cap() {
            return Err(MediaError::TooLarge {
                kind: found.kind,
                cap: found.kind.cap(),
            });
        }
        let sha = hex(&Sha256::digest(req.bytes));
        let parents_ai = req
            .provenance
            .parents
            .iter()
            .any(|p| self.get(p).is_some_and(|i| i.ai_generated));
        let same_ai = self
            .rows
            .items
            .iter()
            .any(|i| i.sha256 == sha && i.ai_generated);
        let new_blob = !self.rows.items.iter().any(|i| i.sha256 == sha);
        let mut next = self.rows.clone();
        let mut evicted = Vec::new();
        if new_blob {
            let mut used = self.used_bytes();
            let mut order: Vec<(i64, String)> = next
                .items
                .iter()
                .filter(|i| !i.held(req.now))
                .map(|i| (i.created, i.id.clone()))
                .collect();
            order.sort();
            let mut order = order.into_iter();
            while used.saturating_add(size) > self.max_bytes {
                let Some((_, id)) = order.next() else {
                    return Err(MediaError::Full);
                };
                let Some(pos) = next.items.iter().position(|i| i.id == id) else {
                    continue;
                };
                let gone = next.items.remove(pos);
                if !next.items.iter().any(|i| i.sha256 == gone.sha256) {
                    used = used.saturating_sub(gone.size);
                }
                evicted.push(gone);
            }
        }
        let (width, height) = match found.kind {
            Kind::Image => dimensions(req.bytes),
            _ => (None, None),
        };
        next.next += 1;
        let id = format!("m{}{}", &sha[..8], next.next);
        let item = Item {
            id: id.clone(),
            sha256: sha.clone(),
            kind: found.kind,
            mime: found.mime.to_string(),
            size,
            width,
            height,
            duration_ms: None,
            name: clean_name(req.name, &format!("{}-{}", found.kind.as_str(), next.next)),
            caption: clean_caption(req.caption),
            origin: req.origin,
            trust: req.trust,
            private: req.private,
            pinned: false,
            keep_until: None,
            holds: Vec::new(),
            created: req.now,
            provenance: req.provenance,
            ai_generated: req.ai_generated || parents_ai || same_ai,
            thumbs: self
                .rows
                .items
                .iter()
                .find(|i| i.sha256 == sha)
                .map(|i| i.thumbs.clone())
                .unwrap_or_default(),
        };
        if new_blob {
            let path = self.blob_path(&sha).ok_or(MediaError::Corrupt)?;
            write_private(&path, req.bytes)?;
        }
        next.items.push(item.clone());
        let before = std::mem::replace(&mut self.rows, next);
        if let Err(e) = self.save() {
            self.rows = before;
            return Err(e);
        }
        for gone in &evicted {
            self.drop_blob_if_unused(&gone.sha256, &gone.thumbs);
        }
        Ok(PutOutcome {
            item,
            evicted: evicted.into_iter().map(|i| i.id).collect(),
            new_blob,
        })
    }

    fn drop_blob_if_unused(&self, sha: &str, thumbs: &[u32]) {
        if self.rows.items.iter().any(|i| i.sha256 == sha) {
            return;
        }
        if let Some(path) = self.blob_path(sha) {
            let _ = std::fs::remove_file(path);
        }
        for size in thumbs {
            if let Some(path) = self.thumb_path(sha, *size) {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    fn update(&mut self, id: &str, f: impl FnOnce(&mut Item)) -> Result<Item, MediaError> {
        let before = self.rows.clone();
        let item = self
            .rows
            .items
            .iter_mut()
            .find(|i| i.id == id)
            .ok_or(MediaError::NotFound)?;
        f(item);
        let out = item.clone();
        if let Err(e) = self.save() {
            self.rows = before;
            return Err(e);
        }
        Ok(out)
    }

    pub fn pin(&mut self, id: &str, pinned: bool) -> Result<Item, MediaError> {
        self.update(id, |i| i.pinned = pinned)
    }

    pub fn hold(&mut self, id: &str, by: &str) -> Result<Item, MediaError> {
        self.update(id, |i| {
            if !i.holds.iter().any(|h| h == by) {
                i.holds.push(by.to_string());
            }
        })
    }

    pub fn release(&mut self, id: &str, by: &str) -> Result<Item, MediaError> {
        self.update(id, |i| i.holds.retain(|h| h != by))
    }

    pub fn set_preview(&mut self, id: &str, preview: &Preview) -> Result<Item, MediaError> {
        let sha = self.get(id).ok_or(MediaError::NotFound)?.sha256.clone();
        let mut sizes = Vec::new();
        for (size, bytes) in &preview.thumbs {
            let path = self.thumb_path(&sha, *size).ok_or(MediaError::Corrupt)?;
            write_private(&path, bytes)?;
            sizes.push(*size);
        }
        let before = self.rows.clone();
        for item in self.rows.items.iter_mut().filter(|i| i.sha256 == sha) {
            item.thumbs = sizes.clone();
            item.width = preview.width.or(item.width);
            item.height = preview.height.or(item.height);
            item.duration_ms = preview.duration_ms.or(item.duration_ms);
        }
        if let Err(e) = self.save() {
            self.rows = before;
            return Err(e);
        }
        self.get(id).cloned().ok_or(MediaError::NotFound)
    }

    pub fn remove(&mut self, id: &str) -> Result<Item, MediaError> {
        let pos = self
            .rows
            .items
            .iter()
            .position(|i| i.id == id)
            .ok_or(MediaError::NotFound)?;
        let before = self.rows.clone();
        let gone = self.rows.items.remove(pos);
        if let Err(e) = self.save() {
            self.rows = before;
            return Err(e);
        }
        self.drop_blob_if_unused(&gone.sha256, &gone.thumbs);
        Ok(gone)
    }

    pub fn sweep(&mut self, now: i64) -> Result<Vec<String>, MediaError> {
        let keep_ms = KEEP_DAYS * DAY_MS;
        let old: Vec<String> = self
            .rows
            .items
            .iter()
            .filter(|i| !i.held(now) && i.created.saturating_add(keep_ms) <= now)
            .map(|i| i.id.clone())
            .collect();
        for id in &old {
            self.remove(id)?;
        }
        Ok(old)
    }

    pub fn read(&self, id: &str) -> Result<Vec<u8>, MediaError> {
        let item = self.get(id).ok_or(MediaError::NotFound)?;
        let mut file = self.open_blob(item)?;
        let mut out = Vec::with_capacity(item.size as usize);
        file.read_to_end(&mut out)?;
        if hex(&Sha256::digest(&out)) != item.sha256 {
            return Err(MediaError::Corrupt);
        }
        Ok(out)
    }

    fn open_blob(&self, item: &Item) -> Result<std::fs::File, MediaError> {
        let path = self.blob_path(&item.sha256).ok_or(MediaError::Corrupt)?;
        let file = open_inside(&self.dir, &path).map_err(|e| match e {
            MediaError::NotFound => MediaError::Corrupt,
            other => other,
        })?;
        if file.metadata()?.len() != item.size {
            return Err(MediaError::Corrupt);
        }
        Ok(file)
    }

    pub fn read_chunk(&self, id: &str, offset: u64, length: u64) -> Result<Chunk, MediaError> {
        if length == 0 || length > CHUNK_MAX {
            return Err(MediaError::ChunkTooLarge);
        }
        let item = self.get(id).ok_or(MediaError::NotFound)?;
        if offset > item.size {
            return Err(MediaError::BadOffset);
        }
        let mut file = self.open_blob(item)?;
        file.seek(SeekFrom::Start(offset))?;
        let mut data = Vec::new();
        file.take(length).read_to_end(&mut data)?;
        let end = offset + data.len() as u64;
        Ok(Chunk {
            offset,
            data,
            total: item.size,
            sha256: item.sha256.clone(),
            eof: end >= item.size,
        })
    }

    pub fn thumb(&self, id: &str, size: Option<u32>) -> Result<(u32, Vec<u8>), MediaError> {
        let item = self.get(id).ok_or(MediaError::NotFound)?;
        let pick = match size {
            Some(s) => item.thumbs.iter().copied().find(|t| *t == s),
            None => item.thumbs.iter().copied().min(),
        }
        .ok_or(MediaError::NotFound)?;
        let path = self
            .thumb_path(&item.sha256, pick)
            .ok_or(MediaError::Corrupt)?;
        let mut file = open_inside(&self.dir, &path)?;
        let mut out = Vec::new();
        file.read_to_end(&mut out)?;
        Ok((pick, out))
    }
}

pub fn open_inside(root: &Path, path: &Path) -> Result<std::fs::File, MediaError> {
    let rel = path
        .strip_prefix(root)
        .map_err(|_| MediaError::NotRegular)?;
    let root_meta = std::fs::symlink_metadata(root).map_err(|_| MediaError::NotFound)?;
    if !root_meta.file_type().is_dir() {
        return Err(MediaError::NotRegular);
    }
    let mut at = root.to_path_buf();
    for part in rel.components() {
        let std::path::Component::Normal(name) = part else {
            return Err(MediaError::NotRegular);
        };
        at.push(name);
        let meta = std::fs::symlink_metadata(&at).map_err(|_| MediaError::NotFound)?;
        if meta.file_type().is_symlink() {
            return Err(MediaError::NotRegular);
        }
    }
    let real_root = root.canonicalize()?;
    let real = path.canonicalize()?;
    if real != real_root.join(rel) {
        return Err(MediaError::NotRegular);
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    let file = opts.open(&real).map_err(|_| MediaError::NotRegular)?;
    let meta = file.metadata()?;
    if !meta.file_type().is_file() {
        return Err(MediaError::NotRegular);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let now = std::fs::symlink_metadata(&real)?;
        if now.ino() != meta.ino() || now.dev() != meta.dev() {
            return Err(MediaError::NotRegular);
        }
    }
    Ok(file)
}

pub fn dimensions(bytes: &[u8]) -> (Option<u32>, Option<u32>) {
    image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()
        .and_then(|r| r.into_dimensions().ok())
        .map_or((None, None), |(w, h)| (Some(w), Some(h)))
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), MediaError> {
    write_atomic(path, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}
