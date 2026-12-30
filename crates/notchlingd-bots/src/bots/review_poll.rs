use crate::bots_dispatch::{Dispatcher, NowRefusal};
use crate::bots_loop::Sweep;
use crate::bots_recipe::{CancelToken, Recipe, RecipeOutcome, RunCtx};
use crate::bots_review::{OneReview, ReviewHeads, BOT};
use notchling_work::bots::templates::HEADS_RECIPE;
use notchling_work::bots::{BotStore, Level};
use std::sync::{Arc, Weak};

pub const TICK_MS: i64 = 60_000;

pub struct ReviewPoll {
    store: Arc<BotStore>,
    dispatcher: Weak<Dispatcher>,
}

impl ReviewPoll {
    pub fn new(store: Arc<BotStore>, dispatcher: &Arc<Dispatcher>) -> Arc<ReviewPoll> {
        Arc::new(ReviewPoll {
            store,
            dispatcher: Arc::downgrade(dispatcher),
        })
    }

    fn projects(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .store
            .list_instances(None, None)
            .unwrap_or_default()
            .into_iter()
            .filter(|i| i.bot == BOT && i.level != Level::Off)
            .map(|i| i.project)
            .collect();
        out.sort();
        out.dedup();
        out
    }

    pub fn tick(&self, now_ms: i64) -> Vec<String> {
        let Some(dispatcher) = self.dispatcher.upgrade() else {
            return Vec::new();
        };
        if !dispatcher.bots_on() {
            return Vec::new();
        }
        let mut started = Vec::new();
        for project in self.projects() {
            let every = self
                .store
                .review_settings(&project)
                .unwrap_or_default()
                .every_ms();
            let Ok(last) = self.store.review_polled(&project) else {
                continue;
            };
            if now_ms - last < every {
                continue;
            }
            match dispatcher.run_now(BOT, &project, HEADS_RECIPE, None) {
                Ok(_) => {
                    let _ = self.store.set_review_polled(&project, now_ms);
                    started.push(project);
                }
                Err(NowRefusal::Busy) => {
                    let _ = self.store.set_review_polled(&project, now_ms);
                }
                Err(_) => {}
            }
        }
        started
    }
}

impl Sweep for ReviewPoll {
    fn sweep(&self, now_ms: i64) {
        self.tick(now_ms);
    }

    fn every_ms(&self) -> i64 {
        TICK_MS
    }
}

pub struct OneHead {
    heads: Arc<ReviewHeads>,
    number: u64,
}

impl OneHead {
    pub fn new(heads: Arc<ReviewHeads>, number: u64) -> Arc<OneHead> {
        Arc::new(OneHead { heads, number })
    }
}

pub fn outcome_of(one: OneReview) -> RecipeOutcome {
    match one {
        OneReview::Reviewed | OneReview::AlreadyDone | OneReview::Capped => RecipeOutcome::Pass,
        OneReview::NotWanted => RecipeOutcome::Blocked,
        OneReview::Skipped | OneReview::Limit | OneReview::Stopped => RecipeOutcome::Failed,
    }
}

impl Recipe for OneHead {
    fn name(&self) -> &str {
        HEADS_RECIPE
    }

    fn tool(&self) -> String {
        self.heads.tool()
    }

    fn target(&self) -> (String, String) {
        self.heads.target()
    }

    fn delegated(&self) -> bool {
        self.heads.delegated()
    }

    fn refusals(&self) -> Option<String> {
        self.heads.refusals()
    }

    fn run(&self, ctx: RunCtx, cancel: CancelToken) -> RecipeOutcome {
        outcome_of(self.heads.review_one(&ctx, &cancel, self.number))
    }
}

#[cfg(test)]
#[path = "review_poll_tests.rs"]
pub(crate) mod tests;
