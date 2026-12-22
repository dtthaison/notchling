use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

pub(crate) struct Scratch(PathBuf);

#[cfg(not(windows))]
fn join_rel(base: &Path, rel: &str) -> PathBuf {
    base.join(rel)
}

#[cfg(windows)]
fn join_rel(base: &Path, rel: &str) -> PathBuf {
    rel.split('/')
        .filter(|part| !part.is_empty())
        .fold(base.to_path_buf(), |path, part| path.join(part))
}

impl Scratch {
    pub(crate) fn new(tag: &str) -> Scratch {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("notchling-app-{tag}-{}-{n}", std::process::id()));
        #[cfg(windows)]
        let dir: PathBuf = dir.components().collect();
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("make the scratch folder");
        Scratch(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    pub(crate) fn dir(&self, rel: &str) -> PathBuf {
        let path = join_rel(&self.0, rel);
        std::fs::create_dir_all(&path).expect("make the folder");
        path
    }

    pub(crate) fn write(&self, rel: &str, text: &str) -> PathBuf {
        let path = join_rel(&self.0, rel);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("make the folder");
        std::fs::write(&path, text).expect("write the file");
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Default)]
pub struct Noted(
    pub std::sync::Arc<std::sync::Mutex<std::collections::BTreeSet<crate::switches::restart::Area>>>,
);

impl Noted {
    pub fn with(areas: &[crate::switches::restart::Area]) -> Noted {
        Noted(std::sync::Arc::new(std::sync::Mutex::new(
            areas.iter().copied().collect(),
        )))
    }

    pub fn on(&self) -> Vec<crate::switches::restart::Area> {
        self.0.lock().unwrap().iter().copied().collect()
    }

    pub fn notice(&self) -> std::sync::Arc<crate::switches::restart::RestartNotice> {
        let notice = crate::switches::restart::RestartNotice::keeping(Box::new(self.clone()));
        assert!(notice.flush(std::time::Duration::from_secs(10)));
        notice
    }
}

impl crate::remembered::SwitchStore for Noted {
    fn load(&mut self) -> crate::remembered::Loaded {
        crate::remembered::Loaded {
            on: self.0.lock().unwrap().clone(),
            ask: None,
        }
    }

    fn set(&mut self, area: crate::switches::restart::Area, on: bool) {
        let mut held = self.0.lock().unwrap();
        if on {
            held.insert(area);
        } else {
            held.remove(&area);
        }
    }

    fn answered(&mut self, on: &[crate::switches::restart::Area]) {
        self.0.lock().unwrap().extend(on);
    }

    fn memory(&self) -> crate::remembered::Memory {
        crate::remembered::Memory::Kept
    }
}
