use super::{Flow, Next, CUT_RUNS_GIVEN_BACK};
use crate::bots_build_budget::{park, BUDGET_PARK_MS};
use crate::bots_build_notices::{BuildNotices, Told};
use crate::bots_build_outside::{
    most_parks, outside, BOT_LEVEL, PULL_CLOSED, SECRET_IN_CHANGE, STORE_UNREAD,
};
use crate::bots_checks_here::{NEEDS_PACKAGES, OLD_CACHE, TOO_BIG_HERE};
use crate::bots_recipe::{CancelToken, RecipeOutcome, RunCtx};
use notchling_work::bots::publish::Failure;
use notchling_work::bots::publish_text::valid_branch;
use notchling_work::bots::{Detail, WorkItem};

const MOST_BRANCHES: u32 = 99;

pub(super) fn unread(
    ctx: &RunCtx,
    cancel: &CancelToken,
    item: &WorkItem,
    notices: &dyn BuildNotices,
) -> RecipeOutcome {
    if cancel.is_cancelled() {
        return RecipeOutcome::Failed;
    }
    ctx.keep_reason(STORE_UNREAD);
    let until = ctx.clock.now_ms() + BUDGET_PARK_MS;
    let wait = (Detail::Unsaved, until, true);
    let tells = (Told::Parked(Detail::Unsaved), notices);
    if park(ctx, cancel, item, wait, tells) {
        RecipeOutcome::Pass
    } else {
        RecipeOutcome::Offline
    }
}

impl Flow {
    pub(super) fn not_done(&mut self, reason: &str) -> Next {
        if self.cancel.is_cancelled() {
            return Next::Done(RecipeOutcome::Failed);
        }
        if reason == Failure::Busy.reason() || ["switch_off", BOT_LEVEL].contains(&reason) {
            return Next::Done(RecipeOutcome::Pass);
        }
        let final_now =
            [PULL_CLOSED, TOO_BIG_HERE, NEEDS_PACKAGES, SECRET_IN_CHANGE].contains(&reason);
        if final_now || self.parked_enough(reason) {
            return self.stuck_for(reason);
        }
        let Some(cause) = outside(reason) else {
            let _ = self.ctx.store.forget_park_cause(&self.id);
            self.waits = Some(reason.to_string());
            self.save_resume();
            return Next::Done(self.ctx.failed(reason));
        };
        self.ctx.keep_reason(reason);
        let item = match self.read_item() {
            Ok(Some(item)) => item,
            Ok(None) => return Next::Done(RecipeOutcome::Failed),
            Err(unread) => return Next::Done(unread),
        };
        let until = self.ctx.clock.now_ms() + cause.wait_ms;
        let told = match reason {
            OLD_CACHE => Told::OldCache,
            _ => Told::Parked(cause.detail),
        };
        if !self.park_as(&item, told, (cause.detail, until)) {
            return Next::Done(RecipeOutcome::Failed);
        }
        self.ctx.keep_reason(reason);
        Next::Done(RecipeOutcome::Pass)
    }

    fn parked_enough(&self, reason: &str) -> bool {
        most_parks(reason).is_some_and(|(why, most)| {
            let run = &self.ctx.run.id;
            let ended = self.ctx.store.builds_ended_for(&self.id, run, why);
            ended.is_ok_and(|parks| parks >= most)
        })
    }

    pub(super) fn park_until(&mut self, item: &WorkItem, detail: Detail, until: i64) -> bool {
        self.park_as(item, Told::Parked(detail), (detail, until))
    }

    fn park_as(&mut self, item: &WorkItem, told: Told, (detail, until): (Detail, i64)) -> bool {
        let wait = (detail, until, self.knows(detail));
        let tells = (told, &*self.parts.notices);
        let parked = park(&self.ctx, &self.cancel, item, wait, tells);
        if parked {
            self.remember(detail);
        }
        parked
    }

    pub(super) fn knows(&self, detail: Detail) -> bool {
        self.waits.as_deref() == Some(detail.as_str())
    }

    pub(super) fn remember(&mut self, detail: Detail) {
        if !self.knows(detail) {
            self.waits = Some(detail.as_str().to_string());
            self.save_resume();
        }
    }

    pub(super) fn succeeded(&mut self) {
        self.waits = None;
        let _ = self.ctx.store.forget_park_cause(&self.id);
    }

    pub(super) fn take_back_a_cut_run(&mut self) {
        let Some(step_up) = self.writing.take() else {
            return;
        };
        if self.bs.cut < CUT_RUNS_GIVEN_BACK {
            self.bs.cut += 1;
            self.give_back(step_up);
        } else {
            self.save_resume();
        }
    }

    pub(super) fn give_back(&mut self, step_up: bool) {
        if step_up {
            self.bs.step_ups = self.bs.step_ups.saturating_sub(1);
        } else {
            self.bs.writer_runs = self.bs.writer_runs.saturating_sub(1);
        }
        self.save();
    }

    pub(super) fn own_branch(
        &mut self,
        item: &WorkItem,
        wanted: String,
    ) -> Result<String, &'static str> {
        let saved = self.bs.branch.as_ref();
        if let Some(branch) = saved.filter(|b| valid_branch(b, self.issue)) {
            return Ok(branch.clone());
        }
        let store = &self.ctx.store;
        let claimed = store.claim_branch(&self.repo, &wanted, MOST_BRANCHES, &item.id);
        let branch = claimed.map_err(|_| STORE_UNREAD)?.ok_or("no_branch")?;
        self.bs.branch = Some(branch.clone());
        Ok(branch)
    }
}
