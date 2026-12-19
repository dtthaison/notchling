use crate::disk::{whole_gb, FreeSpace, Space, Thresholds};
use crate::inbox_ops::InboxOps;
use notchling_engine::inbox::{Item, Kind, State, DISK_LOW_ID_PREFIX};
use notchling_locale::disk as words;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(crate) const ID_PREFIX: &str = DISK_LOW_ID_PREFIX;
pub(crate) const EVERY: Duration = Duration::from_secs(60);
pub(crate) const STEP_GB: u64 = 5;

pub(crate) trait Notices: Send + Sync {
    fn raise(&self, item: Item);
    fn withdraw(&self, id: &str);
    fn open_items(&self) -> Vec<Item>;
}

impl Notices for InboxOps {
    fn raise(&self, item: Item) {
        InboxOps::raise(self, item, None);
    }

    fn withdraw(&self, id: &str) {
        InboxOps::withdraw(self, id);
    }

    fn open_items(&self) -> Vec<Item> {
        let mut items = self.own_items();
        items.retain(|item| item.state == State::Open);
        items
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Open {
    id: String,
    free_gb: Option<u64>,
}

#[derive(Default)]
struct Watching {
    adopted: bool,
    open: Option<Open>,
}

pub(crate) struct DiskWatch {
    data_dir: PathBuf,
    probe: Arc<dyn FreeSpace>,
    notices: Arc<dyn Notices>,
    state: Mutex<Watching>,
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
            state: Mutex::new(Watching::default()),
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
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !state.adopted {
            state.adopted = true;
            state.open = self.adopt();
        }
        if !thresholds.warns(space) {
            if let Some(was) = state.open.take() {
                self.notices.withdraw(&was.id);
            }
            return;
        }
        let free_gb = whole_gb(space.free);
        let id = match state.open.as_ref() {
            Some(was) if was.free_gb.is_some_and(|gb| gb.abs_diff(free_gb) < STEP_GB) => return,
            Some(was) => was.id.clone(),
            None => format!("{ID_PREFIX}{now_ms}"),
        };
        let mut next = item(&id, space, thresholds, now_ms);
        if let Some(shown) = self.shown(&id) {
            next.seen = shown.seen;
            next.created_ms = shown.created_ms;
        }
        self.notices.raise(next);
        state.open = Some(Open {
            id,
            free_gb: Some(free_gb),
        });
    }

    fn adopt(&self) -> Option<Open> {
        let mut found: Vec<Item> = self
            .notices
            .open_items()
            .into_iter()
            .filter(|item| item.kind == Kind::Notice && item.id.starts_with(ID_PREFIX))
            .collect();
        found.sort_by_key(|item| std::cmp::Reverse(item.created_ms));
        let mut found = found.into_iter();
        let kept = found.next()?;
        for extra in found {
            self.notices.withdraw(&extra.id);
        }
        Some(Open {
            id: kept.id,
            free_gb: None,
        })
    }

    fn shown(&self, id: &str) -> Option<Item> {
        self.notices
            .open_items()
            .into_iter()
            .find(|item| item.id == id)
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
