use crate::disk::{whole_gb, FreeSpace, Space, Thresholds};
use crate::inbox_ops::InboxOps;
use notchling_engine::inbox::{Item, Kind};
use notchling_locale::disk as words;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(crate) const ID_PREFIX: &str = "disk-low:";
pub(crate) const EVERY: Duration = Duration::from_secs(60);

pub(crate) trait Notices: Send + Sync {
    fn raise(&self, item: Item);
    fn withdraw(&self, id: &str);
}

impl Notices for InboxOps {
    fn raise(&self, item: Item) {
        InboxOps::raise(self, item, None);
    }

    fn withdraw(&self, id: &str) {
        InboxOps::withdraw(self, id);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Open {
    id: String,
    free_gb: u64,
}

pub(crate) struct DiskWatch {
    data_dir: PathBuf,
    probe: Arc<dyn FreeSpace>,
    notices: Arc<dyn Notices>,
    open: Mutex<Option<Open>>,
}

pub(crate) fn item(id: &str, space: Space, thresholds: Thresholds, now_ms: i64) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Notice,
        title: words::low_title().to_string(),
        detail: words::low_body(
            &whole_gb(space.free).to_string(),
            &whole_gb(space.total).to_string(),
            &thresholds.warn_gb.to_string(),
        ),
        created_ms: now_ms,
        ..Item::default()
    }
}

impl DiskWatch {
    pub(crate) fn new(
        data_dir: PathBuf,
        probe: Arc<dyn FreeSpace>,
        notices: Arc<dyn Notices>,
    ) -> DiskWatch {
        DiskWatch {
            data_dir,
            probe,
            notices,
            open: Mutex::new(None),
        }
    }

    pub(crate) fn tick(&self, now_ms: i64) {
        let thresholds = Thresholds::read(&self.data_dir.join("settings.json"));
        let space = self.probe.space(&self.data_dir);
        self.check(space, thresholds, now_ms);
    }

    pub(crate) fn check(&self, space: Option<Space>, thresholds: Thresholds, now_ms: i64) {
        let Some(space) = space else {
            return;
        };
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        if !thresholds.warns(space) {
            if let Some(was) = open.take() {
                self.notices.withdraw(&was.id);
            }
            return;
        }
        let free_gb = whole_gb(space.free);
        let id = match open.as_ref() {
            Some(was) if was.free_gb == free_gb => return,
            Some(was) => was.id.clone(),
            None => format!("{ID_PREFIX}{now_ms}"),
        };
        self.notices.raise(item(&id, space, thresholds, now_ms));
        *open = Some(Open { id, free_gb });
    }

    pub(crate) fn spawn(self: Arc<Self>, clock: Arc<dyn Fn() -> i64 + Send + Sync>) {
        let _ = std::thread::Builder::new()
            .name("notchling-disk-watch".into())
            .spawn(move || loop {
                self.tick(clock());
                std::thread::sleep(EVERY);
            });
    }
}

#[cfg(test)]
#[path = "disk_watch_tests.rs"]
mod tests;
