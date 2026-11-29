use crate::bots_recipe::{CancelToken, Recipe, RecipeOutcome, RunCtx};
use crate::inbox_ops::InboxOps;
use notchling_engine::bots::review_state::ReviewRow;
use notchling_engine::bots::templates::DIGEST_RECIPE;
use notchling_engine::inbox::{Action, ActionId, Item, Kind, Source, State};
use notchling_locale as t;
use std::sync::Arc;

pub const DIGEST_PREFIX: &str = "bot-digest:";
pub const DAY_MS: i64 = 86_400_000;
pub const KEEP_MS: i64 = 3 * DAY_MS;
pub const TOOL: &str = "none";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Summary {
    pub reviewed: u32,
    pub findings: u32,
    pub high: u32,
    pub medium: u32,
    pub low: u32,
    pub too_large: u32,
}

impl Summary {
    pub fn of(rows: &[ReviewRow]) -> Summary {
        rows.iter().fold(Summary::default(), |mut s, r| {
            s.reviewed += 1;
            s.findings += r.total;
            s.high += r.high;
            s.medium += r.medium;
            s.low += r.low;
            s.too_large += u32::from(r.too_large);
            s
        })
    }

    pub fn worth_a_notice(&self) -> bool {
        self.findings > 0 || self.too_large > 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Digest {
    pub id: String,
    pub project: String,
    pub summary: Summary,
    pub at_ms: i64,
}

pub trait DigestSink: Send + Sync {
    fn post(&self, digest: &Digest) -> bool;
}

pub struct ReviewDigest {
    sink: Arc<dyn DigestSink>,
}

impl ReviewDigest {
    pub fn new(sink: Arc<dyn DigestSink>) -> ReviewDigest {
        ReviewDigest { sink }
    }
}

pub fn digest_id(project: &str, at_ms: i64) -> String {
    format!("{DIGEST_PREFIX}{project}:{}", at_ms.div_euclid(DAY_MS))
}

impl Recipe for ReviewDigest {
    fn name(&self) -> &str {
        DIGEST_RECIPE
    }

    fn tool(&self) -> String {
        TOOL.to_string()
    }

    fn run(&self, ctx: RunCtx, _cancel: CancelToken) -> RecipeOutcome {
        let project = &ctx.instance.project;
        let Ok(rows) = ctx.store.undigested_reviews(project) else {
            return RecipeOutcome::Failed;
        };
        if rows.is_empty() {
            return RecipeOutcome::Pass;
        }
        let summary = Summary::of(&rows);
        let now = ctx.clock.now_ms();
        if summary.worth_a_notice() {
            let digest = Digest {
                id: digest_id(project, now),
                project: project.clone(),
                summary,
                at_ms: now,
            };
            if !self.sink.post(&digest) {
                return RecipeOutcome::Failed;
            }
        }
        let through = rows.iter().map(|r| r.created_ms).max().unwrap_or(now);
        match ctx.store.mark_digested_through(project, now, through) {
            Ok(_) if summary.findings > 0 => RecipeOutcome::Issues,
            Ok(_) => RecipeOutcome::Pass,
            Err(_) => RecipeOutcome::Failed,
        }
    }
}

pub fn digest_item(digest: &Digest) -> Item {
    let s = &digest.summary;
    Item {
        id: digest.id.clone(),
        kind: Kind::Notice,
        title: t::bots::review_digest_title(s.reviewed),
        detail: t::bots::review_digest_detail(
            &s.findings.to_string(),
            &s.high.to_string(),
            &s.medium.to_string(),
            &s.low.to_string(),
            &s.too_large.to_string(),
        ),
        source: Source {
            node: None,
            session: None,
            job: None,
        },
        created_ms: digest.at_ms,
        expires_ms: Some(digest.at_ms + KEEP_MS),
        actions: vec![Action {
            id: ActionId::Done,
            label: t::inbox::decided_done().to_string(),
            primary: false,
        }],
        state: State::Open,
        ..Default::default()
    }
}

pub struct InboxDigest {
    inbox: Arc<InboxOps>,
}

impl InboxDigest {
    pub fn new(inbox: Arc<InboxOps>) -> InboxDigest {
        InboxDigest { inbox }
    }
}

impl DigestSink for InboxDigest {
    fn post(&self, digest: &Digest) -> bool {
        self.inbox.raise(digest_item(digest), None);
        true
    }
}

#[cfg(test)]
#[path = "bots_digest_tests.rs"]
mod tests;
