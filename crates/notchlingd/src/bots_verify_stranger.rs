use crate::bots_verify::{StrangerAsk, Target, Verifier};
use crate::inbox_ops::{InboxOps, Responder};
use notchling_engine::bots::BotStore;
use notchling_engine::inbox::{Action, ActionId, Item, Kind, State};
use notchling_locale as t;
use serde_json::json;
use std::sync::{Arc, Weak};

pub const STRANGER_PREFIX: &str = "verify-stranger:";
const MAY_ALLOW: [&str; 2] = ["mac", "phone"];

pub type Now = Arc<dyn Fn() -> i64 + Send + Sync>;

pub fn stranger_id(repo: &str, number: u64) -> String {
    format!("{STRANGER_PREFIX}{}#{number}", repo.to_ascii_lowercase())
}

pub fn stranger_item(repo: &str, number: u64, title: &str, created_ms: i64) -> Item {
    Item {
        id: stranger_id(repo, number),
        kind: Kind::Notice,
        title: t::inbox::github_verify_stranger_title(&number.to_string(), repo),
        detail: t::inbox::github_verify_stranger_detail(title),
        created_ms,
        actions: vec![
            Action {
                id: ActionId::Allow,
                label: t::inbox::github_verify_stranger_allow().to_string(),
                primary: true,
            },
            Action {
                id: ActionId::Deny,
                label: t::inbox::github_verify_stranger_deny().to_string(),
                primary: false,
            },
        ],
        state: State::Open,
        open: Some(json!({"url": format!("https://github.com/{repo}/issues/{number}")})),
        ..Default::default()
    }
}

pub struct Answer {
    store: Arc<BotStore>,
    verifier: Weak<Verifier>,
    target: Target,
    number: u64,
}

impl Answer {
    pub fn new(
        store: Arc<BotStore>,
        verifier: &Arc<Verifier>,
        target: Target,
        number: u64,
    ) -> Answer {
        Answer {
            store,
            verifier: Arc::downgrade(verifier),
            target,
            number,
        }
    }
}

impl Responder for Answer {
    fn answered(&self, _item: &Item, _action: ActionId) -> bool {
        false
    }

    fn answered_by(&self, _item: &Item, action: ActionId, by: &str) -> bool {
        if action != ActionId::Allow {
            return action == ActionId::Deny;
        }
        if !MAY_ALLOW.contains(&by) {
            return false;
        }
        if self
            .store
            .allow_reproduce(&self.target.repo.full(), self.number)
            .is_err()
        {
            return false;
        }
        if let Some(verifier) = self.verifier.upgrade() {
            let _ = verifier.start(&self.target, self.number);
        }
        true
    }
}

pub struct InboxStrangerAsk {
    inbox: Weak<InboxOps>,
    store: Arc<BotStore>,
    verifier: Weak<Verifier>,
    now: Now,
}

impl InboxStrangerAsk {
    pub fn new(
        inbox: Arc<InboxOps>,
        store: Arc<BotStore>,
        verifier: &Arc<Verifier>,
        now: Now,
    ) -> InboxStrangerAsk {
        InboxStrangerAsk {
            inbox: Arc::downgrade(&inbox),
            store,
            verifier: Arc::downgrade(verifier),
            now,
        }
    }

    pub fn answer(&self, target: &Target, number: u64) -> Answer {
        Answer {
            store: self.store.clone(),
            verifier: self.verifier.clone(),
            target: target.clone(),
            number,
        }
    }
}

impl StrangerAsk for InboxStrangerAsk {
    fn ask(&self, target: &Target, number: u64, title: &str) {
        let Some(inbox) = self.inbox.upgrade() else {
            return;
        };
        let repo = target.repo.full();
        inbox.raise(
            stranger_item(&repo, number, title, (self.now)()),
            Some(Arc::new(self.answer(target, number))),
        );
    }
}

#[cfg(test)]
#[path = "bots_verify_stranger_tests.rs"]
mod tests;
