use crate::acting_ops::now_ms;
use crate::github_watch::WatchNotices;
use crate::inbox_ops::InboxOps;
use notchling_engine::github::watch::DAY_MS;
use notchling_engine::inbox::{Action, ActionId, Item, Kind, Source, State};
use notchling_locale as t;
use std::sync::Arc;

pub const WATCH_PREFIX: &str = "github-watch:";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    SignedOut,
    Slowed,
    Capped,
}

impl Why {
    fn word(self) -> &'static str {
        match self {
            Why::SignedOut => "signed-out",
            Why::Slowed => "slowed",
            Why::Capped => "capped",
        }
    }
}

pub fn watch_item(why: Why, repo: &str, created_ms: i64) -> Item {
    let day = created_ms.div_euclid(DAY_MS);
    let (title, detail) = match why {
        Why::SignedOut => (
            t::inbox::github_watch_signed_out_title(repo),
            t::inbox::github_watch_signed_out_detail().to_string(),
        ),
        Why::Slowed => (
            t::inbox::github_watch_slowed_title(repo),
            t::inbox::github_watch_slowed_detail().to_string(),
        ),
        Why::Capped => (
            t::inbox::github_watch_capped_title(repo),
            t::inbox::github_watch_capped_detail().to_string(),
        ),
    };
    Item {
        id: format!(
            "{WATCH_PREFIX}{}:{}:{day}",
            why.word(),
            repo.to_ascii_lowercase()
        ),
        kind: Kind::Notice,
        title,
        detail,
        source: Source {
            node: None,
            session: None,
            job: None,
        },
        created_ms,
        expires_ms: Some((day + 1) * DAY_MS),
        actions: vec![Action {
            id: ActionId::Done,
            label: t::inbox::decided_done().to_string(),
            primary: false,
        }],
        state: State::Open,
        ..Default::default()
    }
}

pub struct InboxWatchNotices {
    inbox: Arc<InboxOps>,
}

impl InboxWatchNotices {
    pub fn new(inbox: Arc<InboxOps>) -> InboxWatchNotices {
        InboxWatchNotices { inbox }
    }

    fn raise(&self, why: Why, repo: &str) {
        self.inbox.raise(watch_item(why, repo, now_ms()), None);
    }
}

impl WatchNotices for InboxWatchNotices {
    fn signed_out(&self, _project: &str, repo: &str) {
        self.raise(Why::SignedOut, repo);
    }

    fn slowed(&self, _project: &str, repo: &str) {
        self.raise(Why::Slowed, repo);
    }

    fn capped(&self, _project: &str, repo: &str) {
        self.raise(Why::Capped, repo);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_notice_has_one_id_a_day_per_repository_and_ends_with_the_day() {
        let at = 20 * DAY_MS + 5;
        let item = watch_item(Why::SignedOut, "Octo/Hello", at);
        assert_eq!(item.id, "github-watch:signed-out:octo/hello:20");
        assert_eq!(item.kind, Kind::Notice);
        assert!(item.title.contains("Octo/Hello"));
        assert_eq!(item.expires_ms, Some(21 * DAY_MS));
        assert_eq!(
            watch_item(Why::SignedOut, "octo/hello", at + 10).id,
            item.id
        );
        assert_ne!(watch_item(Why::Slowed, "octo/hello", at).id, item.id);
        assert_ne!(watch_item(Why::Capped, "octo/hello", at).id, item.id);
        assert_ne!(
            watch_item(Why::SignedOut, "octo/hello", at + DAY_MS).id,
            item.id
        );
    }
}
