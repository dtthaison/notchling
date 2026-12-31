use crate::acting_ops::now_ms;
use crate::bots_build_outside::Lasting;
use crate::inbox_ops::InboxOps;
use notchling_engine::inbox::{Action, ActionId, Item, Kind, Source, State};
use notchling_locale as t;
use notchling_work::bots::{Detail, WorkItem};
use std::sync::{Arc, Mutex};

pub const BUILD_PREFIX: &str = "bot-build:";
const NOTICE_DAYS_MS: i64 = 7 * 86_400_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    Parked(Detail),
    Stuck,
    StuckOn(Lasting),
    BadTitle,
    Edited,
    Blocked,
    Waiting(Detail),
}

impl Told {
    fn name(self) -> String {
        match self {
            Told::Parked(d) => format!("parked-{}", d.as_str()),
            Told::Stuck | Told::StuckOn(_) => "stuck".to_string(),
            Told::BadTitle => "bad-title".to_string(),
            Told::Edited => "edited".to_string(),
            Told::Blocked => "blocked".to_string(),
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

fn stuck_detail(why: Lasting) -> &'static str {
    match why {
        Lasting::Key => t::bots::build_stuck_key(),
        Lasting::Access => t::bots::build_stuck_access(),
        Lasting::Closed => t::bots::build_stuck_closed(),
        Lasting::Slow => t::bots::build_stuck_slow(),
        Lasting::Checks => t::bots::build_stuck_checks(),
        Lasting::Statuses => t::bots::build_stuck_statuses(),
        Lasting::Large => t::bots::build_stuck_large(),
    }
}

fn parked_detail(detail: Detail) -> &'static str {
    match detail {
        Detail::VaultOff => t::bots::build_parked_vault(),
        Detail::NeedsNetwork => t::bots::build_parked_network(),
        Detail::NoMachine => t::bots::build_parked_no_machine(),
        Detail::LowDisk => t::bots::build_parked_low_disk(),
        Detail::LowMemory => t::bots::build_parked_low_memory(),
        Detail::SlowHere => t::bots::build_parked_slow_here(),
        Detail::Leftover => t::bots::build_parked_leftover(),
        Detail::Unsaved => t::bots::build_parked_unsaved(),
        _ => t::bots::build_parked_detail(),
    }
}

pub fn notice_item(item: &WorkItem, what: Told, created_ms: i64) -> Item {
    let id = format!("{BUILD_PREFIX}{}:{}:{}", what.name(), item.id, item.rev);
    let (title, detail) = match what {
        Told::Parked(d) => (
            t::bots::build_parked_title(&item.project),
            parked_detail(d).to_string(),
        ),
        Told::Stuck => (
            t::bots::build_stuck_title(&item.project),
            t::bots::build_stuck_detail().to_string(),
        ),
        Told::StuckOn(why) => (
            t::bots::build_stuck_title(&item.project),
            stuck_detail(why).to_string(),
        ),
        Told::BadTitle => (
            t::inbox::bots_plan_bad_title_title(&item.project),
            t::inbox::bots_plan_bad_title_detail().to_string(),
        ),
        Told::Edited => (
            t::bots::build_waiting_title(&item.project),
            t::bots::build_waiting_edited().to_string(),
        ),
        Told::Blocked => (
            t::bots::build_waiting_title(&item.project),
            t::bots::build_waiting_blocked().to_string(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn a_parked_item_says_what_it_waits_for() {
        let item = WorkItem::new("w", "p", "bug", "t", 1);
        let said: HashSet<String> = [
            Detail::Budget,
            Detail::VaultOff,
            Detail::NeedsNetwork,
            Detail::NoMachine,
            Detail::LowDisk,
            Detail::LowMemory,
            Detail::SlowHere,
            Detail::Leftover,
            Detail::Unsaved,
        ]
        .map(|d| notice_item(&item, Told::Parked(d), 1).detail)
        .into();
        assert_eq!(said.len(), 9, "{said:?}");
    }

    #[test]
    fn a_stuck_item_says_what_the_user_has_to_change() {
        let item = WorkItem::new("w", "p", "bug", "t", 1);
        let said: HashSet<String> = [
            Told::Stuck,
            Told::StuckOn(Lasting::Key),
            Told::StuckOn(Lasting::Access),
            Told::StuckOn(Lasting::Closed),
            Told::StuckOn(Lasting::Slow),
            Told::StuckOn(Lasting::Checks),
            Told::StuckOn(Lasting::Statuses),
            Told::StuckOn(Lasting::Large),
            Told::BadTitle,
            Told::Edited,
            Told::Blocked,
        ]
        .map(|told| notice_item(&item, told, 1).detail)
        .into();
        assert_eq!(said.len(), 11, "{said:?}");
        for (why, name) in [
            (Lasting::Checks, "Checks: read"),
            (Lasting::Statuses, "Commit statuses: read"),
            (Lasting::Large, "too large for one pull request"),
        ] {
            let detail = notice_item(&item, Told::StuckOn(why), 1).detail;
            assert!(detail.contains(name), "{detail}");
        }
    }
}
