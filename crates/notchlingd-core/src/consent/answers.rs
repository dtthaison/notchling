use crate::consent_ops::{ConsentOps, NO_SUCH};
use crate::inbox_ops::{Responder, Why};
use notchling_engine::inbox::{ActionId, Item};
use notchling_events::scope;
use notchling_local_api::ErrorCode;
use notchling_locale::inbox as words;
use serde_json::json;
use std::sync::Weak;

pub(crate) struct Answers {
    pub(crate) ops: Weak<ConsentOps>,
    pub(crate) id: String,
    pub(crate) why: Why,
}

impl Answers {
    fn give(&self, action: ActionId, by: &str, device: Option<String>, note: Option<&str>) -> bool {
        let allow = match action {
            ActionId::Allow | ActionId::AllowOnce => true,
            ActionId::Deny => false,
            _ => return false,
        };
        let Some(ops) = self.ops.upgrade() else {
            return self.why.refuse(words::refused_stopping());
        };
        match ops.decide_noted(&self.id, allow, (None, note), by, device) {
            Ok(v) => self
                .why
                .done_or(v["answered"] == json!(true), words::banner_already_ended()),
            Err(e) if e.code == ErrorCode::Forbidden => {
                self.why.refuse(words::refused_allow_on_mac())
            }
            Err(e) if e.message == NO_SUCH => self.why.refuse(words::banner_already_ended()),
            Err(_) => self.why.refuse(words::refused_not_saved()),
        }
    }
}

impl Responder for Answers {
    fn answered(&self, _item: &Item, action: ActionId) -> bool {
        self.give(action, "mac", None, None)
    }

    fn answered_by(&self, _item: &Item, action: ActionId, by: &str) -> bool {
        let device = scope::current()
            .actor
            .and_then(|a| a.device)
            .map(|d| d.as_str().to_owned());
        self.give(action, by, device, None)
    }

    fn answered_with(&self, _item: &Item, action: ActionId, by: &str, note: Option<&str>) -> bool {
        let device = scope::current()
            .actor
            .and_then(|a| a.device)
            .map(|d| d.as_str().to_owned());
        self.give(action, by, device, note)
    }

    fn refusal_note(&self) -> Option<String> {
        self.why.take()
    }
}
