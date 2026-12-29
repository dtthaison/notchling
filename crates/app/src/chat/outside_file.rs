use std::path::{Path, PathBuf};
use std::time::SystemTime;

type Stamp = Option<(u64, Option<SystemTime>)>;

#[derive(Debug, Default)]
pub struct OutsideFile {
    seen: Option<(PathBuf, Stamp)>,
}

fn stamp(file: &Path) -> Stamp {
    let meta = std::fs::metadata(file).ok()?;
    Some((meta.len(), meta.modified().ok()))
}

impl OutsideFile {
    pub fn changed(&mut self, file: Option<&Path>) -> bool {
        let now = file.map(|file| (file.to_path_buf(), stamp(file)));
        let before = std::mem::replace(&mut self.seen, now);
        match (&before, &self.seen) {
            (Some((old, was)), Some((file, is))) => old == file && was != is,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_file_written_again_counts_as_changed() {
        let root = std::env::temp_dir().join(format!("nl-outside-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let (one, two) = (root.join("one"), root.join("two"));
        std::fs::write(&one, "a").unwrap();
        std::fs::write(&two, "a").unwrap();
        let mut outside = OutsideFile::default();
        assert!(!outside.changed(None));
        assert!(!outside.changed(Some(&one)));
        assert!(!outside.changed(Some(&one)));
        std::fs::write(&one, "ab").unwrap();
        assert!(outside.changed(Some(&one)));
        assert!(!outside.changed(Some(&one)));
        assert!(!outside.changed(Some(&two)), "another session");
        std::fs::remove_file(&two).unwrap();
        assert!(outside.changed(Some(&two)), "brought home");
        assert!(!outside.changed(None));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
