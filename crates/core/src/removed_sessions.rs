use crate::store;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

pub const DOC: &str = "removedSessions";

pub const KEPT_MS: f64 = 30.0 * 24.0 * 3_600_000.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Removed(HashMap<String, f64>);

fn parsed(text: Option<&str>) -> HashMap<String, f64> {
    text.and_then(|t| serde_json::from_str(t).ok())
        .unwrap_or_default()
}

impl Removed {
    pub fn read(data_dir: &Path) -> Removed {
        Removed::read_checked(data_dir).unwrap_or_default()
    }

    fn read_checked(data_dir: &Path) -> Result<Removed, String> {
        let text = store::doc(data_dir, DOC)?;
        Ok(Removed(parsed(text.as_deref())))
    }

    pub fn hides(&self, row: &str, active_ms: f64) -> bool {
        self.0.get(row).is_some_and(|removed| active_ms <= *removed)
    }
}

pub fn remember(data_dir: &Path, row: &str, at_ms: f64) -> Result<Removed, String> {
    let mut kept = HashMap::new();
    store::update_doc(data_dir, DOC, |old| {
        kept = parsed(old.as_deref());
        kept.retain(|_, at| at_ms - *at < KEPT_MS);
        kept.insert(row.to_owned(), at_ms);
        serde_json::to_string(&kept)
            .map(Some)
            .map_err(|e| e.to_string())
    })?;
    Ok(Removed(kept))
}

#[derive(Debug)]
pub struct Removals {
    data_dir: PathBuf,
    current: Mutex<Option<Arc<Removed>>>,
}

impl Removals {
    pub fn new(data_dir: PathBuf) -> Removals {
        Removals {
            data_dir,
            current: Mutex::new(None),
        }
    }

    pub fn current(&self) -> Arc<Removed> {
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(removed) = current.as_ref() {
            return removed.clone();
        }
        match Removed::read_checked(&self.data_dir) {
            Ok(removed) => current.insert(Arc::new(removed)).clone(),
            Err(_) => Arc::default(),
        }
    }

    pub fn remember(&self, row: &str, at_ms: f64) -> Result<(), String> {
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        *current = Some(Arc::new(remember(&self.data_dir, row, at_ms)?));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn a_removed_session_is_hidden_until_it_has_newer_activity() {
        let tmp = TempDir::new("removed-sessions");
        let data = tmp.path("data");
        assert_eq!(Removed::read(&data), Removed::default());
        let removals = Removals::new(data.clone());
        assert!(!removals.current().hides("agy:one", 10.0));
        removals.remember("agy:one", 1_000.0).unwrap();
        for removed in [(*removals.current()).clone(), Removed::read(&data)] {
            assert!(removed.hides("agy:one", 999.0));
            assert!(removed.hides("agy:one", 1_000.0));
            assert!(!removed.hides("agy:one", 1_001.0));
            assert!(!removed.hides("agy:two", 1.0));
        }
    }

    #[test]
    fn an_old_removal_is_dropped_at_the_next_one() {
        let tmp = TempDir::new("removed-sessions-old");
        let data = tmp.path("data");
        remember(&data, "agy:old", 1_000.0).unwrap();
        remember(&data, "agy:kept", 2_000.0).unwrap();
        let removed = remember(&data, "agy:new", 1_000.0 + KEPT_MS).unwrap();
        assert!(!removed.hides("agy:old", 1.0));
        assert!(removed.hides("agy:kept", 1.0));
        assert!(removed.hides("agy:new", 1.0));
        assert_eq!(Removed::read(&data), removed);
    }
}
