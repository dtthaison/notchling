use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const CHECK_EVERY: Duration = Duration::from_secs(5);
const CACHE_LIMIT: usize = 512;

pub fn is_gone(folder: &str) -> bool {
    !folder.is_empty()
        && matches!(
            std::fs::metadata(Path::new(folder)),
            Err(e) if e.kind() == ErrorKind::NotFound
        )
}

pub fn gone(folder: &str) -> Option<String> {
    is_gone(folder).then(|| notchling_locale::chat::folder_gone(folder))
}

pub fn gone_among<'a>(folders: impl IntoIterator<Item = &'a str>) -> HashSet<String> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut out = HashSet::new();
    for folder in folders {
        if seen.insert(folder) && is_gone(folder) {
            out.insert(folder.to_owned());
        }
    }
    out
}

#[derive(Default)]
pub struct FolderCache {
    seen: Mutex<HashMap<String, (bool, Instant)>>,
}

impl FolderCache {
    pub fn is_gone(&self, folder: &str) -> bool {
        self.is_gone_at(folder, Instant::now())
    }

    pub fn is_gone_at(&self, folder: &str, now: Instant) -> bool {
        if folder.is_empty() {
            return false;
        }
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((gone, at)) = seen.get(folder) {
            if now.saturating_duration_since(*at) < CHECK_EVERY {
                return *gone;
            }
        }
        let gone = is_gone(folder);
        if seen.len() > CACHE_LIMIT {
            seen.clear();
        }
        seen.insert(folder.to_owned(), (gone, now));
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("nl-folder-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_missing_folder_is_gone_and_an_existing_or_empty_one_is_not() {
        let dir = temp("is-gone");
        let missing = dir.join("nope");
        let missing = missing.to_str().unwrap();
        assert!(is_gone(missing));
        assert!(!is_gone(dir.to_str().unwrap()));
        assert!(!is_gone(""));
        assert_eq!(
            gone(missing),
            Some(notchling_locale::chat::folder_gone(missing))
        );
        assert_eq!(gone(dir.to_str().unwrap()), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn gone_among_lists_each_missing_folder_once() {
        let dir = temp("among");
        let missing = dir.join("nope");
        let (a, b) = (dir.to_str().unwrap(), missing.to_str().unwrap());
        let set = gone_among([a, b, b, ""]);
        assert_eq!(set.len(), 1);
        assert!(set.contains(b));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_cache_stats_a_folder_once_per_window() {
        let dir = temp("cache");
        let sub = dir.join("sub");
        std::fs::create_dir(&sub).unwrap();
        let path = sub.to_str().unwrap();
        let cache = FolderCache::default();
        let t0 = Instant::now();
        assert!(!cache.is_gone_at(path, t0));
        std::fs::remove_dir(&sub).unwrap();
        assert!(!cache.is_gone_at(path, t0 + Duration::from_secs(1)));
        assert!(cache.is_gone_at(path, t0 + CHECK_EVERY));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
