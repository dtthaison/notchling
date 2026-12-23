use crate::disk::{Space, Thresholds, GB};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const FILE: &str = "disk-reserve.bin";
pub const RESERVE_GB: u64 = 2;
const CHUNK: usize = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moved {
    Kept,
    Created,
    Released,
}

pub struct Reserve {
    path: PathBuf,
    bytes: u64,
}

impl Reserve {
    pub fn new(data_dir: &Path) -> Reserve {
        Reserve::sized(data_dir, RESERVE_GB * GB)
    }

    pub fn sized(data_dir: &Path, bytes: u64) -> Reserve {
        Reserve {
            path: data_dir.join(FILE),
            bytes,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn present(&self) -> bool {
        std::fs::symlink_metadata(&self.path).is_ok_and(|meta| meta.is_file())
    }

    pub fn step(&self, space: Space, thresholds: Thresholds) -> Moved {
        if thresholds.pauses(space) {
            return if self.release() {
                Moved::Released
            } else {
                Moved::Kept
            };
        }
        let needed = thresholds
            .write_gb
            .saturating_mul(GB)
            .saturating_add(self.bytes);
        if space.free > needed && !self.present() && self.fill() {
            return Moved::Created;
        }
        Moved::Kept
    }

    fn release(&self) -> bool {
        std::fs::remove_file(&self.path).is_ok()
    }

    fn fill(&self) -> bool {
        if let Some(parent) = self.path.parent() {
            if notchling_platform::files::ensure_private_dir(parent).is_err() {
                return false;
            }
        }
        let partial = self.path.with_extension("part");
        let done = write_zeros(&partial, self.bytes).is_ok()
            && std::fs::rename(&partial, &self.path).is_ok();
        if !done {
            let _ = std::fs::remove_file(&partial);
        }
        done
    }
}

fn write_zeros(path: &Path, bytes: u64) -> std::io::Result<()> {
    let mut file = std::fs::File::create(path)?;
    let chunk = vec![0u8; CHUNK];
    let mut left = bytes;
    while left > 0 {
        let n = left.min(CHUNK as u64) as usize;
        file.write_all(&chunk[..n])?;
        left -= n as u64;
    }
    file.sync_all()
}

#[cfg(test)]
#[path = "reserve_tests.rs"]
mod tests;
