use crate::bots_digest::{InboxDigest, ReviewDigest};
use crate::bots_loop::BotsLoop;
use crate::bots_plan_card::{PlanApply, RealPlanCards};
use crate::bots_ops::BotsOps;
use crate::bots_real::InboxSetup;
use crate::bots_recipe::Recipes;
use crate::bots_review::ReviewHeads;
use crate::bots_review_real::RealReviewer;
use crate::daemon_wiring::{Ops, Wired};
use crate::delegate_cli;
use crate::late_emit::Events;
use crate::layout::Layout;
use crate::outputs_ops::{OutputSweep, OutputsOps};
use notchling_engine::bots::outputs::OutputStore;
use notchling_engine::bots::BotStore;
use notchling_engine::consent::PLAN;
use notchling_engine::github::GhCli;
use std::sync::Arc;

pub fn recipes(layout: &Layout, wired: &Wired) -> Recipes {
    let real_home = notchling_platform::paths::home().unwrap_or_else(|| layout.home());
    let folders = delegate_cli::folders(
        layout,
        &real_home,
        std::env::var("PATH").unwrap_or_default(),
        std::env::var_os("CODEX_HOME").as_deref(),
    );
    let work_dir = std::env::temp_dir().join("notchling-bots-review");
    let heads = ReviewHeads::new(
        Arc::new(GhCli::gh()),
        Arc::new(RealReviewer::new(folders, work_dir)),
        Arc::new(OutputStore::new(&layout.data_dir)),
    )
    .with_notices(Arc::new(InboxSetup::new(wired.inbox.clone())));
    let digest = ReviewDigest::new(Arc::new(InboxDigest::new(wired.inbox.clone())));
    Recipes::new().with(Arc::new(heads)).with(Arc::new(digest))
}

pub fn wire_plan_cards(wired: &Wired, store: &Arc<BotStore>) -> Arc<RealPlanCards> {
    wired.consent.register(
        PLAN,
        PlanApply::new(
            store.clone(),
            Arc::new(GhCli::gh()),
            Arc::new(crate::acting_ops::now_ms),
        ),
    );
    Arc::new(RealPlanCards::new(wired.consent.clone()))
}

pub fn wire(ops: Ops, wired: &Wired, layout: &Layout) -> Ops {
    let Ok(store) = BotStore::open(&layout.data_dir) else {
        return ops;
    };
    let store = Arc::new(store);
    let _plan_cards = wire_plan_cards(wired, &store);
    let events = Events::new(wired.events.clone(), wired.salt.clone());
    let made = BotsLoop::for_daemon(
        layout,
        store.clone(),
        wired.switches.clone(),
        wired.limits.clone(),
        wired.inbox.clone(),
        events,
        recipes(layout, wired),
    );
    let dispatcher = made.as_ref().map(|b| b.dispatcher().clone());
    let outputs = Arc::new(OutputStore::new(&layout.data_dir));
    if let Some(bots) = &made {
        bots.add_sweep(Arc::new(OutputSweep::new(store.clone(), outputs.clone())));
    }
    if let Some(bots) = made {
        let _ = wired.bots.set(bots);
    }
    let group = BotsOps::new(
        store,
        wired.consent.clone(),
        wired.switches.bots.clone(),
        Arc::new(crate::acting_ops::now_ms),
    );
    group.bind_inbox(wired.inbox.clone());
    group.bind_room(wired.ask.room.clone());
    group.bind_outputs(outputs.clone());
    if let Some(dispatcher) = dispatcher {
        group.bind_live(dispatcher.clone());
        group.bind_stopper(dispatcher);
    }
    let keep = OutputsOps::new(group.clone(), outputs);
    ops.with_group(group.clone())
        .with_group(keep)
        .with_cited(group)
}
