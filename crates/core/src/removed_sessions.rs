use crate::store;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

pub const DOC: &str = "removedSessions";

pub const KEPT: usize = 4_096;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Gone {
    at: f64,
    #[serde(default)]
    length: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Removed(HashMap<String, Gone>);

fn parsed(text: Option<&str>) -> HashMap<String, Gone> {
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

    pub fn hides(&self, row: &str, active_ms: f64, length: Option<u64>) -> bool {
        self.0
            .get(row)
            .is_some_and(|gone| match (gone.length, length) {
                (Some(then), Some(now)) => now == 0 || now == then,
                _ => active_ms <= gone.at,
            })
    }
}

pub fn remember(
    data_dir: &Path,
    row: &str,
    at_ms: f64,
    length: Option<u64>,
) -> Result<Removed, String> {
    let mut kept = HashMap::new();
    store::update_doc(data_dir, DOC, |old| {
        kept = parsed(old.as_deref());
        kept.insert(row.to_owned(), Gone { at: at_ms, length });
        while kept.len() > KEPT {
            let oldest = kept
                .iter()
                .min_by(|a, b| a.1.at.total_cmp(&b.1.at))
                .map(|(row, _)| row.clone());
            let Some(oldest) = oldest else { break };
            kept.remove(&oldest);
        }
        serde_json::to_string(&kept)
            .map(Some)
            .map_err(|e| e.to_string())
    })?;
    Ok(Removed(kept))
}

pub type Lengths = Arc<dyn Fn() -> HashMap<String, u64> + Send + Sync>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hidden {
    removed: Arc<Removed>,
    lengths: HashMap<String, u64>,
}

impl Hidden {
    pub fn hides(&self, row: &str, active_ms: f64) -> bool {
        self.removed
            .hides(row, active_ms, self.lengths.get(row).copied())
    }
}

pub struct Removals {
    data_dir: PathBuf,
    current: Mutex<Option<Arc<Removed>>>,
    lengths: Lengths,
}

impl Removals {
    pub fn new(data_dir: PathBuf) -> Removals {
        Removals {
            data_dir,
            current: Mutex::new(None),
            lengths: Arc::new(HashMap::new),
        }
    }

    pub fn measured_by(mut self, lengths: Lengths) -> Removals {
        self.lengths = lengths;
        self
    }

    fn current(&self) -> Arc<Removed> {
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(removed) = current.as_ref() {
            return removed.clone();
        }
        match Removed::read_checked(&self.data_dir) {
            Ok(removed) => current.insert(Arc::new(removed)).clone(),
            Err(_) => Arc::default(),
        }
    }

    pub fn measure(&self, removed: Arc<Removed>) -> Hidden {
        let mut lengths = HashMap::new();
        if !removed.0.is_empty() {
            lengths = (self.lengths)();
            lengths.retain(|row, _| removed.0.contains_key(row));
        }
        Hidden { removed, lengths }
    }

    pub fn hidden(&self) -> Hidden {
        self.measure(self.current())
    }

    pub fn remember(&self, row: &str, at_ms: f64) -> Result<(), String> {
        let length = (self.lengths)().get(row).copied();
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        *current = Some(Arc::new(remember(&self.data_dir, row, at_ms, length)?));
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
        assert!(!removals.hidden().hides("agy:one", 10.0));
        removals.remember("agy:one", 1_000.0).unwrap();
        let kept = removals.measure(Arc::new(Removed::read(&data)));
        for hidden in [removals.hidden(), kept] {
            assert!(hidden.hides("agy:one", 999.0));
            assert!(hidden.hides("agy:one", 1_000.0));
            assert!(!hidden.hides("agy:one", 1_001.0));
            assert!(!hidden.hides("agy:two", 1.0));
        }
    }

    #[test]
    fn a_session_with_a_length_comes_back_when_its_length_changes_not_its_date() {
        let tmp = TempDir::new("removed-sessions-length");
        let length = Arc::new(Mutex::new(4));
        let read = length.clone();
        let removals = Removals::new(tmp.path("data")).measured_by(Arc::new(move || {
            let now = *read.lock().unwrap();
            HashMap::from([("agy:one".to_owned(), now)])
        }));
        removals.remember("agy:one", 1_000.0).unwrap();
        for (now, hidden) in [(4, true), (0, true), (6, false), (2, false)] {
            *length.lock().unwrap() = now;
            assert_eq!(removals.hidden().hides("agy:one", 9_000.0), hidden, "{now}");
        }
    }

    #[test]
    fn only_the_newest_removals_are_kept_however_old() {
        let tmp = TempDir::new("removed-sessions-old");
        let data = tmp.path("data");
        let full: HashMap<String, Gone> = (0..KEPT)
            .map(|n| {
                let at = n as f64;
                (format!("agy:{n}"), Gone { at, length: None })
            })
            .collect();
        let text = serde_json::to_string(&full).unwrap();
        store::update_doc(&data, DOC, |_| Ok(Some(text.clone()))).unwrap();
        let removed = remember(&data, "agy:new", 1e15, None).unwrap();
        assert!(!removed.hides("agy:0", 0.0, None));
        assert!(removed.hides("agy:1", 0.0, None));
        assert!(removed.hides("agy:new", 0.0, None));
        assert_eq!(removed.0.len(), KEPT);
        assert_eq!(Removed::read(&data), removed);
    }
}
