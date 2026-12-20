use crate::acting_ops::now_ms;
use crate::inbox_ops::InboxOps;
use notchling_engine::bots::{Detail, WorkItem};
use notchling_engine::inbox::{Action, ActionId, Item, Kind, Source, State};
use notchling_locale as t;
use std::sync::{Arc, Mutex};

pub const BUILD_PREFIX: &str = "bot-build:";
const NOTICE_DAYS_MS: i64 = 7 * 86_400_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    Parked(Detail),
    Stuck,
    Waiting(Detail),
}

impl Told {
    fn name(self) -> String {
        match self {
            Told::Parked(d) => format!("parked-{}", d.as_str()),
            Told::Stuck => "stuck".to_string(),
            Told::Waiting(d) => format!("waiting-{}", d.as_str()),
        }
    }
}

pub trait BuildNotices: Send + Sync {
    fn told(&self, item: &WorkItem, what: Told);
}

pub struct NoBuildNotices;

impl BuildNotices for NoBuildNotices {
    fn told(&self, _item: &WorkItem, _what: Told) {}
}

#[derive(Default)]
pub struct FakeBuildNotices {
    told: Mutex<Vec<(String, Told)>>,
}

impl FakeBuildNotices {
    pub fn new() -> Arc<FakeBuildNotices> {
        Arc::new(FakeBuildNotices::default())
    }

    pub fn told(&self) -> Vec<(String, Told)> {
        self.told.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl BuildNotices for FakeBuildNotices {
    fn told(&self, item: &WorkItem, what: Told) {
        self.told
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((item.id.clone(), what));
    }
}

pub struct InboxBuildNotices {
    inbox: Arc<InboxOps>,
}

impl InboxBuildNotices {
    pub fn new(inbox: Arc<InboxOps>) -> InboxBuildNotices {
        InboxBuildNotices { inbox }
    }
}

fn waiting_detail(detail: Detail) -> &'static str {
    match detail {
        Detail::TooBig => t::bots::build_waiting_too_big(),
        Detail::Protected => t::bots::build_waiting_protected(),
        Detail::ReproUnclear => t::bots::build_waiting_repro_unclear(),
        Detail::ReviewSplit => t::bots::build_waiting_review_split(),
        _ => t::bots::build_waiting_ci_red(),
    }
}

pub fn notice_item(item: &WorkItem, what: Told, created_ms: i64) -> Item {
    let id = format!("{BUILD_PREFIX}{}:{}:{}", what.name(), item.id, item.rev);
    let (title, detail) = match what {
        Told::Parked(_) => (
            t::bots::build_parked_title(&item.project),
            t::bots::build_parked_detail().to_string(),
        ),
        Told::Stuck => (
            t::bots::build_stuck_title(&item.project),
            t::bots::build_stuck_detail().to_string(),
        ),
        Told::Waiting(d) => (
            t::bots::build_waiting_title(&item.project),
            waiting_detail(d).to_string(),
        ),
    };
    Item {
        id,
        kind: Kind::Notice,
        title,
        detail,
        source: Source {
            node: None,
            session: None,
            job: None,
        },
        created_ms,
        expires_ms: Some(created_ms + NOTICE_DAYS_MS),
        actions: vec![Action {
            id: ActionId::Done,
            label: t::inbox::decided_done().to_string(),
            primary: false,
        }],
        state: State::Open,
        ..Default::default()
    }
}

impl BuildNotices for InboxBuildNotices {
    fn told(&self, item: &WorkItem, what: Told) {
        self.inbox.raise(notice_item(item, what, now_ms()), None);
    }
}
