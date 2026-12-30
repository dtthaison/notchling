use super::tail::inode_of;
use std::collections::hash_map::DefaultHasher;
use std::fs::File;
use std::hash::Hasher;
use std::io::{self, Read, Seek, SeekFrom};

const CHUNK: u64 = 64 * 1024;
pub const LAST_WORDS: u64 = 4 * 1024;

fn fill(file: &mut File, buf: &mut [u8]) -> io::Result<usize> {
    let mut done = 0;
    while done < buf.len() {
        match file.read(&mut buf[done..])? {
            0 => break,
            n => done += n,
        }
    }
    Ok(done)
}

pub fn same_bytes(one: &mut File, other: &mut File, from: u64, upto: u64) -> io::Result<bool> {
    one.seek(SeekFrom::Start(from))?;
    other.seek(SeekFrom::Start(from))?;
    let mut left = upto.saturating_sub(from);
    let size = left.min(CHUNK) as usize;
    let (mut a, mut b) = (vec![0u8; size], vec![0u8; size]);
    while left > 0 {
        let want = left.min(CHUNK) as usize;
        let (got, had) = (fill(one, &mut a[..want])?, fill(other, &mut b[..want])?);
        if got < want || had < want || a[..want] != b[..want] {
            return Ok(false);
        }
        left -= want as u64;
    }
    Ok(true)
}

fn bytes_before(file: &mut File, upto: u64, most: u64) -> Option<Vec<u8>> {
    let from = upto.saturating_sub(most);
    let mut words = vec![0u8; (upto - from) as usize];
    file.seek(SeekFrom::Start(from)).ok()?;
    file.read_exact(&mut words).ok()?;
    Some(words)
}

fn hash_before(file: &mut File, upto: u64) -> Option<u64> {
    let mut hasher = DefaultHasher::new();
    hasher.write(&bytes_before(file, upto, LAST_WORDS)?);
    Some(hasher.finish())
}

pub(super) fn words_before(path: &str, upto: u64) -> Option<u64> {
    hash_before(&mut File::open(path).ok()?, upto)
}

pub(super) struct ReadSoFar {
    pub inode: u64,
    pub line_start: u64,
    pub offset: u64,
    pub last_words: u64,
}

impl ReadSoFar {
    pub(super) fn begins(&self, from: &str, to: &str) -> Option<u64> {
        let mut there = File::open(to).ok()?;
        let starts_a_line =
            self.line_start == 0 || bytes_before(&mut there, self.line_start, 1)? == b"\n";
        if !starts_a_line || hash_before(&mut there, self.offset)? != self.last_words {
            return None;
        }
        if let Ok(mut here) = File::open(from) {
            let still_it = here.metadata().is_ok_and(|m| inode_of(&m) == self.inode);
            if still_it && !same_bytes(&mut here, &mut there, 0, self.offset).unwrap_or(false) {
                return None;
            }
        }
        Some(inode_of(&there.metadata().ok()?))
    }
}
