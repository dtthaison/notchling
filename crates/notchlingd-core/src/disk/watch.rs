use crate::disk::clean::{CleanButton, Cleaner};
use crate::disk::folders::{size_text, Entry};
use crate::disk::pause::{Pause, Step};
use crate::disk::reserve::Reserve;
use crate::disk::{whole_gb, FreeSpace, Space, Thresholds};
use crate::inbox_ops::{InboxOps, Responder, Why};
use notchling_engine::inbox::{
    Action, ActionId, Item, Kind, State, DISK_LOW_ID_PREFIX, DISK_PAUSED_ID_PREFIX,
};
use notchling_locale::disk as words;
use notchling_locale::inbox as inbox_words;
use std::path::PathBuf;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub(crate) const ID_PREFIX: &str = DISK_LOW_ID_PREFIX;
pub(crate) const PAUSED_PREFIX: &str = DISK_PAUSED_ID_PREFIX;
const BIGGEST: usize = 3;
pub(crate) const EVERY: Duration = Duration::from_secs(60);
pub(crate) const STEP_GB: u64 = 5;
const ENDS_WITHIN: Duration = Duration::from_secs(10);
const FREE_GB: &str = "free_gb";

pub trait Notices: Send + Sync {
    fn raise(&self, item: Item);
    fn raise_acting(&self, item: Item, _responder: Arc<dyn Responder>) {
        self.raise(item);
    }
    fn withdraw(&self, id: &str);
    fn kept_items(&self) -> Vec<Item>;
    fn open_items(&self) -> Vec<Item> {
        let mut items = self.kept_items();
        items.retain(|item| item.state == State::Open);
        items
    }
}

impl Notices for InboxOps {
    fn raise(&self, item: Item) {
        InboxOps::raise(self, item, None);
    }

    fn raise_acting(&self, item: Item, responder: Arc<dyn Responder>) {
        InboxOps::raise(self, item, Some(responder));
    }

    fn withdraw(&self, id: &str) {
        InboxOps::withdraw(self, id);
    }

    fn kept_items(&self) -> Vec<Item> {
        self.own_items()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Open {
    id: String,
    free_gb: Option<u64>,
}

fn listed(biggest: &[Entry]) -> String {
    biggest
        .iter()
        .map(|e| format!("{} GB {}", size_text(e.size), e.record.target))
        .collect::<Vec<_>>()
        .join(", ")
}

fn clean_action(primary: bool) -> Action {
    Action {
        id: ActionId::Discard,
        label: words::action_clean().to_string(),
        primary,
    }
}

fn done_action() -> Action {
    Action {
        id: ActionId::Done,
        label: inbox_words::decided_done().to_string(),
        primary: false,
    }
}

struct PausedButtons {
    pause: Arc<Pause>,
    clean: Option<Arc<Cleaner>>,
    why: Why,
}

impl Responder for PausedButtons {
    fn answered(&self, _item: &Item, action: ActionId) -> bool {
        match action {
            ActionId::Continue => {
                self.pause.resume_by_user();
                true
            }
            ActionId::Discard => {
                let Some(cleaner) = &self.clean else {
                    return false;
                };
                match cleaner.ask_for_user() {
                    Ok(reply) if reply["free"] == true => {
                        self.why.refuse(words::clean_nothing_now())
                    }
                    Ok(_) => self.why.refuse(inbox_words::disk_clean_asked()),
                    Err(_) => self.why.refuse(inbox_words::refused_clean()),
                }
            }
            _ => false,
        }
    }

    fn refusal_note(&self) -> Option<String> {
        self.why.take()
    }
}

fn closed_by_done(item: &Item) -> Option<Open> {
    if item.state != State::Answered || item.answer != Some(ActionId::Done) {
        return None;
    }
    let free_gb = item.open.as_ref()?.get(FREE_GB)?.as_u64()?;
    Some(Open {
        id: item.id.clone(),
        free_gb: Some(free_gb),
    })
}

#[derive(Default)]
struct Watching {
    adopted: bool,
    open: Option<Open>,
}

pub struct DiskWatch {
    data_dir: PathBuf,
    probe: Arc<dyn FreeSpace>,
    notices: Arc<dyn Notices>,
    state: Mutex<Watching>,
    cleaner: Option<Arc<Cleaner>>,
    pause: Option<Arc<Pause>>,
    reserve: Option<Reserve>,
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
    pub fn new(
        data_dir: PathBuf,
        probe: Arc<dyn FreeSpace>,
        notices: Arc<dyn Notices>,
    ) -> DiskWatch {
        DiskWatch {
            data_dir,
            probe,
            notices,
            state: Mutex::new(Watching::default()),
            cleaner: None,
            pause: None,
            reserve: None,
        }
    }

    pub fn with_cleaner(mut self, cleaner: Arc<Cleaner>) -> DiskWatch {
        self.cleaner = Some(cleaner);
        self
    }

    pub fn with_pause(mut self, pause: Arc<Pause>) -> DiskWatch {
        self.pause = Some(pause);
        self
    }

    pub fn with_reserve(mut self, reserve: Reserve) -> DiskWatch {
        self.reserve = Some(reserve);
        self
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
        if let Some(reserve) = &self.reserve {
            reserve.step(space, thresholds);
        }
        self.pause_step(space, thresholds, now_ms);
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !state.adopted {
            state.adopted = true;
            state.open = self.adopt();
        }
        if !thresholds.warns(space) {
            let recovered = whole_gb(space.free) >= thresholds.warn_gb.saturating_add(STEP_GB);
            if let Some(was) = state
                .open
                .take_if(|was| recovered || self.shown(&was.id).is_some())
            {
                self.notices.withdraw(&was.id);
            }
            return;
        }
        let free_gb = whole_gb(space.free);
        let id = match state.open.as_ref() {
            Some(was) if was.free_gb.is_some_and(|gb| gb.abs_diff(free_gb) < STEP_GB) => return,
            Some(was) if self.shown(&was.id).is_some() => was.id.clone(),
            Some(was) if was.free_gb.is_some_and(|gb| gb < free_gb) => return,
            _ => format!("{ID_PREFIX}{now_ms}"),
        };
        let mut next = item(&id, space, thresholds, now_ms);
        let acting = self.cleaner.as_ref().map(|cleaner| {
            let (biggest, can) = cleaner.overview(BIGGEST);
            if !biggest.is_empty() {
                next.detail = format!("{} {}", next.detail, words::low_biggest(&listed(&biggest)));
            }
            if can {
                next.actions.push(clean_action(true));
            }
            Arc::new(CleanButton::new(cleaner.clone())) as Arc<dyn Responder>
        });
        next.actions.push(done_action());
        next.open = Some(serde_json::json!({ FREE_GB: free_gb }));
        if let Some(shown) = self.shown(&id) {
            next.seen = shown.seen;
            next.created_ms = shown.created_ms;
        }
        match acting {
            Some(responder) => self.notices.raise_acting(next, responder),
            None => self.notices.raise(next),
        }
        state.open = Some(Open {
            id,
            free_gb: Some(free_gb),
        });
    }

    fn pause_step(&self, space: Space, thresholds: Thresholds, now_ms: i64) {
        let Some(pause) = &self.pause else {
            return;
        };
        match pause.step(space, thresholds, now_ms) {
            Step::Quiet => {}
            Step::Paused(paused) | Step::Adopted(paused) => {
                self.raise_paused(pause, &paused.id, space, thresholds, now_ms);
            }
            Step::Resumed(paused) => self.notices.withdraw(&paused.id),
        }
    }

    fn raise_paused(
        &self,
        pause: &Arc<Pause>,
        id: &str,
        space: Space,
        thresholds: Thresholds,
        now_ms: i64,
    ) {
        let mut card = Item {
            id: id.to_string(),
            kind: Kind::Notice,
            title: words::paused_title().to_string(),
            detail: words::paused_body(
                &whole_gb(space.free).to_string(),
                &thresholds.pause_gb.to_string(),
            ),
            created_ms: now_ms,
            actions: vec![Action {
                id: ActionId::Continue,
                label: words::action_resume().to_string(),
                primary: true,
            }],
            ..Item::default()
        };
        let mut clean = None;
        if let Some(cleaner) = &self.cleaner {
            let (biggest, can) = cleaner.overview(BIGGEST);
            if !biggest.is_empty() {
                card.detail = format!("{} {}", card.detail, words::low_biggest(&listed(&biggest)));
            }
            if can {
                card.actions.push(clean_action(false));
                clean = Some(cleaner.clone());
            }
        }
        let responder = Arc::new(PausedButtons {
            pause: pause.clone(),
            clean,
            why: Why::default(),
        });
        self.notices.raise_acting(card, responder);
    }

    fn adopt(&self) -> Option<Open> {
        let mut found: Vec<Item> = self
            .notices
            .kept_items()
            .into_iter()
            .filter(|item| item.kind == Kind::Notice && item.id.starts_with(ID_PREFIX))
            .collect();
        found.sort_by_key(|item| std::cmp::Reverse(item.created_ms));
        let done = found.first().and_then(closed_by_done);
        found.retain(|item| item.state == State::Open);
        let mut found = found.into_iter();
        let Some(kept) = found.next() else {
            return done;
        };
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

    pub fn spawn(self: Arc<Self>, clock: Arc<dyn Fn() -> i64 + Send + Sync>) -> DiskWatching {
        let (stop, stopped) = channel::<()>();
        let thread = std::thread::Builder::new()
            .name("notchling-disk-watch".into())
            .spawn(move || loop {
                self.tick(clock());
                if stopped.recv_timeout(EVERY) != Err(RecvTimeoutError::Timeout) {
                    return;
                }
            });
        DiskWatching {
            stop,
            thread: thread.ok(),
        }
    }
}

pub struct DiskWatching {
    stop: Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl DiskWatching {
    pub fn finish(self) {
        drop(self.stop);
        let until = Instant::now() + ENDS_WITHIN;
        if let Some(thread) = self.thread {
            while !thread.is_finished() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
