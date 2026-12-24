use std::fs::{DirEntry, Metadata};
use std::path::Path;
use std::time::{Duration, SystemTime};

const SETTLE: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirStamp {
    modified: SystemTime,
    inode: u64,
}

impl DirStamp {
    pub fn of(dir: &Path) -> Option<DirStamp> {
        let meta = std::fs::metadata(dir).ok()?;
        Some(DirStamp {
            modified: meta.modified().ok()?,
            inode: inode(&meta),
        })
    }

    pub fn settled(&self, listed_at: SystemTime) -> bool {
        listed_at
            .duration_since(self.modified)
            .is_ok_and(|age| age >= SETTLE)
    }
}

#[cfg(unix)]
pub fn inode(meta: &Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::ino(meta)
}

#[cfg(not(unix))]
pub fn inode(_: &Metadata) -> u64 {
    0
}

#[cfg(unix)]
pub fn entry_inode(entry: &DirEntry) -> u64 {
    std::os::unix::fs::DirEntryExt::ino(entry)
}

#[cfg(not(unix))]
pub fn entry_inode(_: &DirEntry) -> u64 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_settles_a_second_after_its_last_change() {
        let folder = std::env::temp_dir().join(format!("nl-dir-stamp-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("a folder");
        let stamp = DirStamp::of(&folder).expect("a stamp");
        assert!(!stamp.settled(stamp.modified));
        assert!(!stamp.settled(stamp.modified + Duration::from_millis(999)));
        assert!(stamp.settled(stamp.modified + SETTLE));
        assert!(
            !stamp.settled(stamp.modified - SETTLE),
            "a clock that went back"
        );
        std::fs::remove_dir_all(&folder).ok();
        assert_eq!(DirStamp::of(&folder), None);
    }
}
