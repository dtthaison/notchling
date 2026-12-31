use crate::acting_ops::now_ms;
use crate::bots_ops::BotsOps;
use crate::inbox_ops::{Responder, Why};
use notchling_engine::inbox::{Action, ActionId, Item, Kind, Source, State};
use notchling_locale as t;
use notchling_work::bots::WorkItem;
use std::sync::{Arc, Weak};

pub const STOP_PREFIX: &str = "bot-stop:";
const NOTICE_DAYS_MS: i64 = 7 * 86_400_000;

struct Resume {
    ops: Weak<BotsOps>,
    item: String,
    why: Why,
}

impl Resume {
    fn give(&self, action: ActionId) -> bool {
        if action != ActionId::Continue {
            return false;
        }
        let Some(ops) = self.ops.upgrade() else {
            return self.why.refuse(t::inbox::refused_stopping());
        };
        self.why
            .done_or(ops.resume_item(&self.item), t::inbox::refused_work())
    }
}

impl Responder for Resume {
    fn answered(&self, _item: &Item, action: ActionId) -> bool {
        self.give(action)
    }

    fn answered_by(&self, _item: &Item, action: ActionId, by: &str) -> bool {
        if by != "mac" {
            return self.why.refuse(t::inbox::refused_mac_only());
        }
        self.give(action)
    }

    fn refusal_note(&self) -> Option<String> {
        self.why.take()
    }
}

pub fn stopped_item(project: &str, item: &str, created_ms: i64) -> Item {
    Item {
        id: format!("{STOP_PREFIX}{item}"),
        kind: Kind::Notice,
        title: t::inbox::bots_stopped_title(project),
        detail: t::inbox::bots_stopped_detail().to_string(),
        source: Source {
            node: None,
            session: None,
            job: None,
        },
        created_ms,
        expires_ms: Some(created_ms + NOTICE_DAYS_MS),
        actions: vec![Action {
            id: ActionId::Continue,
            label: t::inbox::bots_stopped_resume().to_string(),
            primary: true,
        }],
        state: State::Open,
        ..Default::default()
    }
}

impl BotsOps {
    pub(crate) fn raise_stopped(&self, item: &WorkItem) {
        let Some(inbox) = self.inbox.get() else {
            return;
        };
        let responder = Arc::new(Resume {
            ops: self.me.clone(),
            item: item.id.clone(),
            why: Why::default(),
        });
        inbox.raise(
            stopped_item(&item.project, &item.id, now_ms()),
            Some(responder),
        );
    }

    fn resume_item(&self, id: &str) -> bool {
        let Ok(Some(item)) = self.store.get_item(id) else {
            return false;
        };
        let done = self.do_retry(&item, "app", None).is_ok();
        if done {
            self.announce(id);
        }
        done
    }
}
