use std::fs;
use std::path::{Path, PathBuf};

const REGULAR: u32 = 0o100000;
const FOLDER: u32 = 0o040000;
const REPOSITORY: u32 = 0o160000;
const KIND_MASK: u32 = 0o170000;

pub trait Tracked: Send + Sync {
    fn clean(&self, file: &Path) -> bool;

    fn exists(&self, file: &Path) -> bool {
        file.exists()
    }
}

pub struct GitIndex;

impl Tracked for GitIndex {
    fn clean(&self, file: &Path) -> bool {
        clean_in_git(file).unwrap_or(false)
    }
}

pub(crate) fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let bits = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for block in msg.chunks(64) {
        let mut w = [0u32; 80];
        for (i, word) in block.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let next = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = next;
        }
        for (slot, add) in h.iter_mut().zip([a, b, c, d, e]) {
            *slot = slot.wrapping_add(add);
        }
    }
    let mut out = [0u8; 20];
    for (chunk, value) in out.chunks_mut(4).zip(h) {
        chunk.copy_from_slice(&value.to_be_bytes());
    }
    out
}

pub(crate) fn blob_id(content: &[u8]) -> [u8; 20] {
    let mut data = format!("blob {}\0", content.len()).into_bytes();
    data.extend_from_slice(content);
    sha1(&data)
}

pub(crate) fn git_dir(root: &Path) -> Option<PathBuf> {
    let dot = root.join(".git");
    if dot.is_dir() {
        return Some(dot);
    }
    let text = fs::read_to_string(&dot).ok()?;
    let given = text.trim().strip_prefix("gitdir:")?.trim();
    let path = Path::new(given);
    Some(if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    })
}

fn repo_of(file: &Path) -> Option<(PathBuf, PathBuf)> {
    file.ancestors()
        .skip(1)
        .find(|dir| dir.join(".git").exists())
        .and_then(|dir| git_dir(dir).map(|git| (dir.to_path_buf(), git)))
}

fn be32(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at + 4)?;
    Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn varint(data: &[u8]) -> Option<(usize, usize)> {
    let mut used = 0;
    let mut byte = *data.get(used)?;
    used += 1;
    let mut value = usize::from(byte & 0x7f);
    while byte & 0x80 != 0 {
        byte = *data.get(used)?;
        used += 1;
        value = value.checked_add(1)?.checked_shl(7)? | usize::from(byte & 0x7f);
    }
    Some((value, used))
}

struct Entry<'a> {
    path: &'a [u8],
    mode: u32,
    id: [u8; 20],
    stage: u16,
}

fn each_entry(index: &[u8], each: &mut dyn FnMut(&Entry)) -> Option<()> {
    if index.get(..4)? != b"DIRC" {
        return None;
    }
    let version = be32(index, 4)?;
    if !(2..=4).contains(&version) {
        return None;
    }
    let count = be32(index, 8)? as usize;
    let mut at = 12;
    let mut previous: Vec<u8> = Vec::new();
    for _ in 0..count {
        let head = index.get(at..at + 62)?;
        let mode = be32(head, 24)?;
        let mut id = [0u8; 20];
        id.copy_from_slice(head.get(40..60)?);
        let flags = u16::from_be_bytes([head[60], head[61]]);
        let mut cursor = at + 62;
        if version >= 3 && flags & 0x4000 != 0 {
            cursor += 2;
        }
        let path = if version == 4 {
            let (strip, used) = varint(index.get(cursor..)?)?;
            cursor += used;
            let end = cursor + index.get(cursor..)?.iter().position(|b| *b == 0)?;
            let keep = previous.len().checked_sub(strip)?;
            let mut path = previous[..keep].to_vec();
            path.extend_from_slice(index.get(cursor..end)?);
            cursor = end + 1;
            path
        } else {
            let end = cursor + index.get(cursor..)?.iter().position(|b| *b == 0)?;
            let path = index.get(cursor..end)?.to_vec();
            cursor = at + ((end - at + 8) & !7);
            path
        };
        each(&Entry {
            path: &path,
            mode,
            id,
            stage: (flags >> 12) & 3,
        });
        previous = path;
        at = cursor;
    }
    let tail = index.len().checked_sub(20)?;
    while at + 8 <= tail {
        let name = index.get(at..at + 4)?;
        if name == b"link" {
            return None;
        }
        at = at
            .checked_add(8)?
            .checked_add(be32(index, at + 4)? as usize)?;
    }
    Some(())
}

pub(crate) fn entry_of(index: &[u8], want: &[u8]) -> Option<Option<(u32, [u8; 20])>> {
    let (mut found, mut more) = (None, false);
    each_entry(index, &mut |entry| {
        if entry.path == want {
            more |= entry.stage != 0 || found.is_some();
            found = Some((entry.mode, entry.id));
        }
    })?;
    Some(found.filter(|_| !more))
}

pub(crate) fn names_of(index: &[u8]) -> Option<Vec<String>> {
    let (mut names, mut hidden) = (Vec::new(), false);
    each_entry(index, &mut |entry| {
        hidden |= entry.mode & KIND_MASK == FOLDER;
        names.push(String::from_utf8_lossy(entry.path).into_owned());
    })?;
    (!hidden).then_some(names)
}

pub(crate) fn holds_repos(dir: &Path) -> bool {
    let Some((_, git)) = repo_of(&dir.join("x")) else {
        return true;
    };
    match fs::read(git.join("index")) {
        Ok(index) => {
            let mut found = false;
            let read = each_entry(&index, &mut |entry| {
                found |= entry.mode & KIND_MASK == REPOSITORY;
            });
            read.is_none() || found
        }
        Err(why) => why.kind() != std::io::ErrorKind::NotFound,
    }
}

pub(crate) fn names_in_git(dir: &Path) -> Option<Vec<String>> {
    let (_, git) = repo_of(&dir.join("x"))?;
    match fs::read(git.join("index")) {
        Ok(index) => names_of(&index),
        Err(why) => (why.kind() == std::io::ErrorKind::NotFound).then(Vec::new),
    }
}

fn clean_in_git(file: &Path) -> Option<bool> {
    if !file.is_absolute() {
        return None;
    }
    let meta = fs::symlink_metadata(file).ok()?;
    if !meta.is_file() {
        return Some(false);
    }
    let (root, git) = repo_of(file)?;
    let relative = file.strip_prefix(&root).ok()?;
    let mut want = Vec::new();
    for (i, part) in relative.components().enumerate() {
        if i > 0 {
            want.push(b'/');
        }
        want.extend_from_slice(part.as_os_str().to_str()?.as_bytes());
    }
    let index = fs::read(git.join("index")).ok()?;
    let Some((mode, id)) = entry_of(&index, &want)? else {
        return Some(false);
    };
    if mode & KIND_MASK != REGULAR {
        return Some(false);
    }
    let content = fs::read(file).ok()?;
    Some(blob_id(&content) == id)
}

pub(crate) fn runs_unclean(command: &str, folder: Option<&Path>, tracked: &dyn Tracked) -> bool {
    let found = crate::shell_paths::run_paths(command, folder);
    if found.is_empty() {
        return false;
    }
    found.iter().any(|(path, sure)| {
        (*sure || tracked.exists(path)) && (folder.is_none() || !tracked.clean(path))
    })
}

#[cfg(test)]
#[path = "git_index_tests.rs"]
mod tests;
