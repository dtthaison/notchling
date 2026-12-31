use crate::bots_build_notices::{BuildNotices, Told};
use crate::bots_build_ports::{Budget, BudgetRequest, BuildItem, ModelPick};
use crate::bots_recipe::{CancelToken, RunCtx};
use notchling_work::bots::budget::{judge, Reading, Verdict};
use notchling_work::bots::{Actor, Detail, ItemEvent, WorkItem};

pub const BUDGET_PARK_MS: i64 = 60 * 60_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gated {
    Go { week_share: f64 },
    Parked,
    Failed,
}

pub fn park(
    ctx: &RunCtx,
    cancel: &CancelToken,
    item: &WorkItem,
    (detail, until): (Detail, i64),
    notices: &dyn BuildNotices,
) -> bool {
    if cancel.is_cancelled() {
        return false;
    }
    let now = ctx.clock.now_ms();
    let parked = ctx.store.apply_by(
        &item.id,
        ItemEvent::Park,
        now,
        Some(&ctx.run.id),
        &Actor::by(&ctx.instance.bot)
            .detail(detail.as_str())
            .until(Some(until)),
    );
    if parked.is_err() {
        return false;
    }
    if ctx.store.claim_park_notice(&item.id, now).unwrap_or(false) {
        if let Ok(Some(fresh)) = ctx.store.get_item(&item.id) {
            notices.told(&fresh, Told::Parked(detail));
        }
    }
    true
}

pub fn gate(
    (ctx, cancel): (&RunCtx, &CancelToken),
    item: &WorkItem,
    budget: &dyn Budget,
    pick: &ModelPick,
    notices: &dyn BuildNotices,
) -> Gated {
    let now = ctx.clock.now_ms();
    let request = BudgetRequest {
        item: BuildItem {
            organization: ctx.instance.organization.clone(),
            project: ctx.instance.project.clone(),
            item: item.id.clone(),
            run: Some(ctx.run.id.clone()),
        },
        pick: pick.clone(),
        now_ms: now,
    };
    let Ok(read) = budget.budget(request) else {
        return Gated::Failed;
    };
    let verdict = judge(&Reading {
        five_hour_share: read.five_hour_share,
        week_share: read.week_share,
        bot_week_share: read.bot_week_share,
        resets_at: read.resets_at,
    });
    match verdict {
        Verdict::Go => Gated::Go {
            week_share: read.week_share,
        },
        Verdict::Wait { resets_at, .. } => {
            let until = resets_at.unwrap_or(now + BUDGET_PARK_MS);
            if park(ctx, cancel, item, (Detail::Budget, until), notices) {
                Gated::Parked
            } else {
                Gated::Failed
            }
        }
    }
}
