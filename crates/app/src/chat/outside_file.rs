use std::path::{Path, PathBuf};
use std::time::SystemTime;

type Stamp = Option<(u64, Option<SystemTime>)>;

#[derive(Debug, Default)]
pub struct OutsideFile {
    seen: Option<(String, Option<(PathBuf, Stamp)>)>,
}

fn stamp(file: &Path) -> Stamp {
    let meta = std::fs::metadata(file).ok()?;
    Some((meta.len(), meta.modified().ok()))
}

impl OutsideFile {
    pub fn changed(&mut self, session: Option<&str>, file: Option<&Path>) -> bool {
        let file = file.map(|file| (file.to_path_buf(), stamp(file)));
        let now = session.map(|session| (session.to_owned(), file));
        let before = std::mem::replace(&mut self.seen, now);
        match (&before, &self.seen) {
            (Some((old, was)), Some((session, is))) => old == session && was != is,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_whose_file_is_written_or_changes_place_counts_as_changed() {
        let root = std::env::temp_dir().join(format!("nl-outside-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let (one, two) = (root.join("one"), root.join("two"));
        std::fs::write(&one, "a").unwrap();
        std::fs::write(&two, "a").unwrap();
        let mut outside = OutsideFile::default();
        assert!(!outside.changed(None, None));
        assert!(!outside.changed(Some("a"), None));
        assert!(outside.changed(Some("a"), Some(&one)), "into a lane");
        assert!(!outside.changed(Some("a"), Some(&one)));
        std::fs::write(&one, "ab").unwrap();
        assert!(outside.changed(Some("a"), Some(&one)));
        assert!(!outside.changed(Some("a"), Some(&one)));
        assert!(!outside.changed(Some("b"), Some(&two)), "another session");
        std::fs::remove_file(&two).unwrap();
        assert!(outside.changed(Some("b"), Some(&two)), "brought home");
        assert!(outside.changed(Some("b"), None), "read at home");
        assert!(!outside.changed(Some("b"), None));
        assert!(!outside.changed(None, None));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
