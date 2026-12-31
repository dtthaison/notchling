use crate::acting_ops::now_ms;
use crate::inbox_ops::InboxOps;
use notchling_engine::inbox::{Action, ActionId, Item, Kind, Source, State};
use notchling_locale as t;
use notchling_work::bots::WorkItem;
use std::sync::{Arc, Mutex};

pub const PLAN_PREFIX: &str = "bot-plan:";
const NOTICE_DAYS_MS: i64 = 7 * 86_400_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Blocked {
    Failed,
    Question,
    Settings(String),
    PullOpen(u64),
    Title,
}

impl Blocked {
    fn name(&self) -> &'static str {
        match self {
            Blocked::Failed => "failed",
            Blocked::Question => "question",
            Blocked::Settings(_) => "settings",
            Blocked::PullOpen(_) => "pull-open",
            Blocked::Title => "title",
        }
    }
}

pub trait PlanNotices: Send + Sync {
    fn blocked(&self, item: &WorkItem, why: Blocked);
}

pub struct NoPlanNotices;

impl PlanNotices for NoPlanNotices {
    fn blocked(&self, _item: &WorkItem, _why: Blocked) {}
}

#[derive(Default)]
pub struct FakePlanNotices {
    told: Mutex<Vec<(String, Blocked)>>,
}

impl FakePlanNotices {
    pub fn new() -> Arc<FakePlanNotices> {
        Arc::new(FakePlanNotices::default())
    }

    pub fn told(&self) -> Vec<(String, Blocked)> {
        self.told.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl PlanNotices for FakePlanNotices {
    fn blocked(&self, item: &WorkItem, why: Blocked) {
        self.told
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((item.id.clone(), why));
    }
}

pub struct InboxPlanNotices {
    inbox: Arc<InboxOps>,
}

impl InboxPlanNotices {
    pub fn new(inbox: Arc<InboxOps>) -> InboxPlanNotices {
        InboxPlanNotices { inbox }
    }
}

pub fn blocked_item(item: &WorkItem, why: Blocked, created_ms: i64) -> Item {
    let id = format!("{PLAN_PREFIX}{}:{}:{}", why.name(), item.id, item.rev);
    let (title, detail) = match why {
        Blocked::Failed => (
            t::inbox::bots_plan_failed_title(&item.project),
            t::inbox::bots_plan_failed_detail().to_string(),
        ),
        Blocked::Question => (
            t::inbox::bots_plan_question_title(&item.project),
            t::inbox::bots_plan_question_detail().to_string(),
        ),
        Blocked::Settings(reason) => (t::inbox::bots_plan_failed_title(&item.project), reason),
        Blocked::PullOpen(number) => (
            t::inbox::bots_plan_pull_open_title(&item.project),
            t::inbox::bots_plan_pull_open_detail(&number.to_string()),
        ),
        Blocked::Title => (
            t::inbox::bots_plan_bad_title_title(&item.project),
            t::inbox::bots_plan_bad_title_detail().to_string(),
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

impl PlanNotices for InboxPlanNotices {
    fn blocked(&self, item: &WorkItem, why: Blocked) {
        self.inbox.raise(blocked_item(item, why, now_ms()), None);
    }
}
