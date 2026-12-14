use crate::bots_broker::Broker;
use notchling_engine::inbox::{Action, ActionId, Item, Kind, State};
use notchling_locale as t;
use std::sync::Arc;

pub const LEAK_PREFIX: &str = "bot-secret-leak:";
pub const ENDING_PREFIX: &str = "bot-secret-ending:";
pub const OWN_PREFIX_NOTICE: &str = "bot-secret-own:";
pub const DAY_MS: i64 = 24 * 60 * 60 * 1000;
pub const ENDING_WITHIN_MS: i64 = 7 * DAY_MS;
pub const NOTICE_MS: i64 = 7 * DAY_MS;

pub type NoticeSink = Arc<dyn Fn(Item) + Send + Sync>;

pub(crate) fn notice(id: String, title: String, detail: String, now: i64) -> Item {
    Item {
        id,
        kind: Kind::Notice,
        title,
        detail,
        created_ms: now,
        expires_ms: Some(now + NOTICE_MS),
        actions: vec![Action {
            id: ActionId::Done,
            label: t::inbox::decided_done().to_string(),
            primary: false,
        }],
        state: State::Open,
        ..Default::default()
    }
}

pub fn leak_item(bot: &str, entry: &str, connector: &str, now: i64) -> Item {
    notice(
        format!("{LEAK_PREFIX}{bot}:{entry}:{connector}"),
        t::bots::secrets_leak_title(bot),
        t::bots::secrets_leak_detail(connector, entry, bot),
        now,
    )
}

pub fn ending_item(rule_id: &str, bot: &str, entry: &str, until_ms: i64, now: i64) -> Item {
    let days = ((until_ms - now).max(0) + DAY_MS - 1) / DAY_MS;
    notice(
        format!("{ENDING_PREFIX}{rule_id}"),
        t::bots::secrets_ending_title(days, bot, entry),
        t::bots::secrets_ending_detail().to_string(),
        now,
    )
}

pub fn own_item(request: &str, bot: &str, entry: &str, short: bool, now: i64) -> Item {
    let (title, detail) = if short {
        (
            t::bots::secrets_own_short_title(entry, bot),
            t::bots::secrets_own_short_detail().to_string(),
        )
    } else {
        (
            t::bots::secrets_own_title(bot, entry),
            t::bots::secrets_own_detail().to_string(),
        )
    };
    notice(format!("{OWN_PREFIX_NOTICE}{request}"), title, detail, now)
}

impl Broker {
    pub fn tell_own(&self, item: Item) {
        if let Some(sink) = self.notices.get() {
            sink(item);
        }
    }

    pub fn bind_notices(&self, sink: NoticeSink) {
        let _ = self.notices.set(sink);
    }

    pub fn tell_leaks(&self, bot: &str, connector: &str, entries: &[String]) {
        let Some(sink) = self.notices.get() else {
            return;
        };
        let now = self.now_ms();
        for entry in entries {
            sink(leak_item(bot, entry, connector, now));
        }
    }

    pub fn leaks_in(&self, organization: &str, bot: &str, text: &str) -> Vec<String> {
        self.masks_of_every_entry(organization, bot)
            .mask(text)
            .hits
            .into_iter()
            .collect()
    }

    pub fn tell_ending(&self) -> usize {
        let Some(sink) = self.notices.get() else {
            return 0;
        };
        let now = self.now_ms();
        let book = self.read_book();
        let ending = book.ending_soon(now, ENDING_WITHIN_MS);
        for rule in &ending {
            if let Some(until) = rule.until_ms {
                let mut item = ending_item(&rule.id, &rule.bot, &rule.entry, until, now);
                if rule.connector == notchling_engine::bots::channels::telegram::ID {
                    item.detail = t::bots::secrets_channel_ending_detail(&rule.bot, &rule.entry);
                }
                sink(item);
            }
        }
        ending.len()
    }
}

#[cfg(test)]
#[path = "bots_secret_notices_tests.rs"]
mod tests;
