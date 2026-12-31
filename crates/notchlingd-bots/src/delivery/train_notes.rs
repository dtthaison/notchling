use crate::delivery_train::ops::DeliveryTrainOps;
use crate::delivery_train::Notices;
use crate::inbox_ops::{InboxOps, Responder, Why};
use notchling_engine::inbox::{Action, ActionId, Item, Kind, Source, State};
use notchling_locale as t;
use std::sync::Arc;

pub const KEEP_MS: i64 = 3 * 86_400_000;
pub const SHA_CHARS: usize = 7;
pub const ID_PREFIX: &str = "delivery-train:";

pub fn resumer(ops: Arc<DeliveryTrainOps>) -> Resume {
    let ops = Arc::downgrade(&ops);
    Arc::new(move |project: &str| {
        ops.upgrade()
            .is_some_and(|ops| ops.resume(&serde_json::json!({"project": project})).is_ok())
    })
}

pub type Resume = Arc<dyn Fn(&str) -> bool + Send + Sync>;
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

pub struct TrainNotes {
    inbox: Arc<InboxOps>,
    resume: Resume,
    now: Clock,
}

fn source() -> Source {
    Source {
        node: None,
        session: None,
        job: None,
    }
}

fn plain(id: String, title: String, detail: String, now: i64) -> Item {
    Item {
        id,
        kind: Kind::Notice,
        title,
        detail,
        source: source(),
        created_ms: now,
        expires_ms: Some(now + KEEP_MS),
        actions: vec![Action {
            id: ActionId::Done,
            label: t::inbox::decided_done().to_string(),
            primary: false,
        }],
        state: State::Open,
        ..Default::default()
    }
}

pub fn landed_item(project: &str, prs: &[u64], sha: &str, now: i64) -> Item {
    let list: Vec<String> = prs.iter().map(|n| format!("#{n}")).collect();
    let short: String = sha.chars().take(SHA_CHARS).collect();
    plain(
        format!("{ID_PREFIX}landed:{project}:{short}:{now}"),
        t::delivery::train_landed_title(prs.len() as u64, project),
        t::delivery::train_landed_detail(&short, &list.join(", ")),
        now,
    )
}

pub fn ejected_item(project: &str, pr: u64, reason: &str, now: i64) -> Item {
    plain(
        format!("{ID_PREFIX}ejected:{project}:{pr}:{now}"),
        t::delivery::train_ejected_title(&pr.to_string(), project),
        t::delivery::train_ejected_detail(reason),
        now,
    )
}

pub fn held_item(project: &str, reason: &str, now: i64) -> Item {
    let mut item = plain(
        format!("{ID_PREFIX}held:{project}:{now}"),
        t::delivery::train_held_title(project),
        t::delivery::train_held_detail(reason),
        now,
    );
    item.expires_ms = None;
    item.actions = vec![Action {
        id: ActionId::Continue,
        label: t::delivery::train_resume().to_string(),
        primary: true,
    }];
    item
}

pub fn broken_item(project: &str, reason: &str, lowered: bool, now: i64) -> Item {
    let mut item = held_item(project, reason, now);
    item.id = format!("{ID_PREFIX}broken:{project}:{now}");
    item.detail = if lowered {
        t::delivery::train_broken_lowered_detail(reason)
    } else {
        t::delivery::train_broken_detail(reason)
    };
    item
}

pub fn reverted_item(project: &str, pr: u64, prs: &[u64], sha: &str, now: i64) -> Item {
    let list: Vec<String> = prs.iter().map(|n| format!("#{n}")).collect();
    let short: String = sha.chars().take(SHA_CHARS).collect();
    plain(
        format!("{ID_PREFIX}reverted:{project}:{short}:{now}"),
        t::delivery::train_reverted_title(project),
        t::delivery::train_reverted_detail(&pr.to_string(), &list.join(", "), &short),
        now,
    )
}

struct Lift {
    project: String,
    resume: Resume,
    why: Why,
}

impl Responder for Lift {
    fn answered(&self, _item: &Item, _action: ActionId) -> bool {
        false
    }

    fn answered_by(&self, _item: &Item, action: ActionId, by: &str) -> bool {
        if action != ActionId::Continue {
            return false;
        }
        if by != "mac" {
            return self.why.refuse(t::inbox::refused_mac_only());
        }
        self.why
            .done_or((self.resume)(&self.project), t::inbox::refused_train())
    }

    fn refusal_note(&self) -> Option<String> {
        self.why.take()
    }
}

impl TrainNotes {
    pub fn new(inbox: Arc<InboxOps>, resume: Resume, now: Clock) -> Arc<TrainNotes> {
        Arc::new(TrainNotes { inbox, resume, now })
    }
}

impl TrainNotes {
    fn raise_held(&self, project: &str, item: Item) {
        let lift = Lift {
            project: project.to_string(),
            resume: self.resume.clone(),
            why: Why::default(),
        };
        self.inbox.raise(item, Some(Arc::new(lift)));
    }
}

impl Notices for TrainNotes {
    fn landed(&self, project: &str, prs: &[u64], sha: &str) {
        let item = landed_item(project, prs, sha, (self.now)());
        self.inbox.raise(item, None);
    }

    fn ejected(&self, project: &str, pr: u64, reason: &str) {
        let item = ejected_item(project, pr, reason, (self.now)());
        self.inbox.raise(item, None);
    }

    fn held(&self, project: &str, reason: &str) {
        self.raise_held(project, held_item(project, reason, (self.now)()));
    }

    fn broken(&self, project: &str, reason: &str, lowered: bool) {
        self.raise_held(project, broken_item(project, reason, lowered, (self.now)()));
    }

    fn reverted(&self, project: &str, pr: u64, prs: &[u64], sha: &str) {
        let item = reverted_item(project, pr, prs, sha, (self.now)());
        self.inbox.raise(item, None);
    }
}
