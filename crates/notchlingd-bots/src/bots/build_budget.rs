use crate::bots_build_notices::{BuildNotices, Told};
use crate::bots_build_outside::STORE_UNREAD;
use crate::bots_build_ports::{Budget, BudgetRequest, BuildItem, ModelPick};
use crate::bots_checks_here::OLD_CACHE;
use crate::bots_recipe::{CancelToken, RunCtx};
use notchling_work::bots::budget::{judge, Reading, Verdict};
use notchling_work::bots::{Actor, Detail, ItemEvent, WorkItem};

pub const BUDGET_PARK_MS: i64 = 60 * 60_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gated {
    Go { week_share: f64 },
    Parked,
    Unread,
    Failed,
}

pub fn park(
    ctx: &RunCtx,
    cancel: &CancelToken,
    item: &WorkItem,
    (detail, until, known): (Detail, i64, bool),
    (told, notices): (Told, &dyn BuildNotices),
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
    let cause = match told {
        Told::OldCache => OLD_CACHE,
        _ => detail.as_str(),
    };
    let claimed = ctx.store.claim_park_cause(&item.id, cause, now);
    if claimed.unwrap_or(!known) {
        if let Ok(Some(fresh)) = ctx.store.get_item(&item.id) {
            notices.told(&fresh, told);
        }
    }
    true
}

pub fn gate(
    (ctx, cancel): (&RunCtx, &CancelToken),
    item: &WorkItem,
    budget: &dyn Budget,
    pick: &ModelPick,
    (known, notices): (bool, &dyn BuildNotices),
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
    let read = match budget.budget(request) {
        Ok(read) => read,
        Err(failure) if failure.reason == STORE_UNREAD => return Gated::Unread,
        Err(_) => return Gated::Failed,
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
            let wait = (Detail::Budget, until, known);
            let tells = (Told::Parked(Detail::Budget), notices);
            if park(ctx, cancel, item, wait, tells) {
                Gated::Parked
            } else {
                Gated::Failed
            }
        }
    }
}
