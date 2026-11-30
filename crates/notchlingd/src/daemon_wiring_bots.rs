use crate::attach::LiveLauncher;
use crate::bots_digest::{InboxDigest, ReviewDigest};
use crate::bots_loop::BotsLoop;
use crate::bots_loop::Sweep;
use crate::bots_ops::BotsOps;
use crate::bots_plan::{PlanParts, PlanQueue, PlanRecipe};
use crate::bots_plan_card::{PlanApply, RealPlanCards};
use crate::bots_plan_card_port::PlanCards;
use crate::bots_plan_notices::InboxPlanNotices;
use crate::bots_plan_session::FenceDir;
use crate::bots_plan_session_real::ClaudePlanSession;
use crate::bots_publish::{AppIds, RealPublish, VaultKeys};
use crate::bots_publish_config;
use crate::bots_publish_ops::PublishOps;
use crate::bots_publish_probe::{PublishProbe, StoreTargets};
use crate::bots_real::InboxSetup;
use crate::bots_recipe::Recipes;
use crate::bots_review::ReviewHeads;
use crate::bots_review_real::RealReviewer;
use crate::bots_session_stop::JobSessionStop;
use crate::bots_worktrees::{BotWorktrees, WorktreeSweep};
use crate::daemon_wiring::{Ops, Wired};
use crate::delegate_cli;
use crate::late_emit::Events;
use crate::layout::Layout;
use crate::outputs_ops::{OutputSweep, OutputsOps};
use notchling_engine::bots::outputs::OutputStore;
use notchling_engine::bots::BotStore;
use notchling_engine::consent::PLAN;
use notchling_engine::control::launcher::claude_path;
use notchling_engine::control::RealLauncher;
use notchling_engine::github::write::{AppClient, Https};
use notchling_engine::github::{GhCli, GitHub};
use notchling_platform::paths::Os;
use std::path::Path;
use std::sync::Arc;

pub struct FenceSweep {
    fences: Arc<FenceDir>,
    store: Arc<BotStore>,
}

impl FenceSweep {
    pub fn new(fences: Arc<FenceDir>, store: Arc<BotStore>) -> FenceSweep {
        FenceSweep { fences, store }
    }
}

impl Sweep for FenceSweep {
    fn sweep(&self, now_ms: i64) {
        let Ok(open) = self.store.open_runs() else {
            return;
        };
        let live = |run: &str| open.iter().any(|r| r.id == run);
        self.fences.sweep(now_ms, &live);
    }
}

fn hook_command() -> String {
    let binary = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .unwrap_or_default();
    notchling_engine::install::hook_command(&binary, Os::current())
}

pub fn recipes(
    layout: &Layout,
    wired: &Wired,
    fences: Arc<FenceDir>,
    cards: Arc<dyn PlanCards>,
    worktrees: Arc<BotWorktrees>,
) -> Recipes {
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
    let github: Arc<dyn GitHub> = Arc::new(GhCli::gh());
    let session = ClaudePlanSession::new(
        Arc::new(LiveLauncher::new(RealLauncher::with_claude(claude_path(
            &real_home,
        )))),
        wired.outbox.clone(),
        layout.claude_dir.clone(),
        layout.data_dir.join("bots").join("plan-runs"),
    );
    let plan = PlanRecipe::new(PlanParts {
        github: github.clone(),
        session: Arc::new(session),
        fences,
        outputs: Arc::new(OutputStore::new(&layout.data_dir)),
        cards,
        notices: Arc::new(InboxPlanNotices::new(wired.inbox.clone())),
        worktrees,
        hook_command: hook_command(),
    });
    Recipes::new()
        .with(Arc::new(heads))
        .with(Arc::new(digest))
        .with(Arc::new(PlanQueue::new(github)))
        .with(Arc::new(plan))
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

fn publish_ops(
    store: &Arc<BotStore>,
    bots: &Arc<BotsOps>,
    wired: &Wired,
    layout: &Layout,
) -> Option<Arc<PublishOps>> {
    let root = layout.data_dir.join("bots").join("publish");
    std::fs::create_dir_all(&root).ok()?;
    let lookup = store.clone();
    let app_ids: AppIds = Arc::new(move |project| {
        let row = lookup.project_repo(project).ok().flatten()?;
        bots_publish_config::app_id(Path::new(&row.root), &row.repo)
    });
    let publish = Arc::new(RealPublish::new(
        store.clone(),
        AppClient::new(Arc::new(Https)),
        Arc::new(VaultKeys::new(wired.vault.clone(), app_ids)),
        [wired.switches.bots.clone(), wired.switches.vault.clone()],
        root,
        Arc::new(crate::acting_ops::now_ms),
    ));
    bots.bind_publisher(publish.clone());
    let probe = PublishProbe::new(
        publish,
        Arc::new(StoreTargets::new(store.clone())),
        wired.switches.bots.clone(),
    );
    Some(PublishOps::new(store.clone(), bots.clone(), probe))
}

pub fn wire(ops: Ops, wired: &Wired, layout: &Layout) -> Ops {
    let ops = ops.with_group(Arc::new(crate::bots_build_stubs::Stubs::new(
        wired.switches.bots.clone(),
    )));
    let Ok(store) = BotStore::open(&layout.data_dir) else {
        return ops;
    };
    let store = Arc::new(store);
    let store_for_checks = store.clone();
    let plan_cards = wire_plan_cards(wired, &store);
    let events = Events::new(wired.events.clone(), wired.salt.clone());
    let fences = Arc::new(FenceDir::new(&layout.data_dir));
    let worktrees = Arc::new(BotWorktrees::new(&layout.data_dir));
    let made = BotsLoop::for_daemon(
        layout,
        store.clone(),
        wired.switches.clone(),
        wired.limits.clone(),
        wired.inbox.clone(),
        events,
        recipes(
            layout,
            wired,
            fences.clone(),
            plan_cards.clone(),
            worktrees.clone(),
        ),
        plan_cards,
    );
    let dispatcher = made.as_ref().map(|b| b.dispatcher().clone());
    let outputs = Arc::new(OutputStore::new(&layout.data_dir));
    if let Some(bots) = &made {
        bots.add_sweep(Arc::new(OutputSweep::new(store.clone(), outputs.clone())));
        bots.add_sweep(Arc::new(FenceSweep::new(fences, store.clone())));
        bots.add_sweep(Arc::new(WorktreeSweep {
            trees: worktrees,
            store: store.clone(),
        }));
    }
    if let Some(bots) = made {
        let _ = wired.bots.set(bots);
    }
    let group = BotsOps::new(
        store.clone(),
        wired.consent.clone(),
        wired.switches.bots.clone(),
        Arc::new(crate::acting_ops::now_ms),
    );
    group.bind_inbox(wired.inbox.clone());
    group.bind_room(wired.ask.room.clone());
    group.bind_outputs(outputs.clone());
    if let Some(dispatcher) = dispatcher {
        let real_home = notchling_platform::paths::home().unwrap_or_else(|| layout.home());
        dispatcher.bind_session_stop(Arc::new(JobSessionStop::new(
            Arc::new(LiveLauncher::new(RealLauncher::with_claude(claude_path(
                &real_home,
            )))),
            layout.claude_dir.clone(),
        )));
        dispatcher.bind_bot_filter(Arc::new(notchling_engine::bots::templates::bot_runs));
        let renewing = group.clone();
        dispatcher.bind_renewal(Arc::new(move |bot, project, expires_at| {
            renewing.renew_grant(bot, project, expires_at)
        }));
        group.bind_live(dispatcher.clone());
        group.bind_stopper(dispatcher);
    }
    if let Ok(node) = &wired.cluster.node {
        let real_home = notchling_platform::paths::home().unwrap_or_else(|| layout.home());
        group.bind_checks(Arc::new(crate::bots_checks::NodeChecks::new(
            store_for_checks,
            Arc::new(crate::bots_checks::ClusterFleet::new(
                node.clone(),
                wired.cluster.check_peers.clone(),
            )),
            outputs.clone(),
            Arc::new(crate::bots_checks::GitBundler::new(
                Arc::new(LiveLauncher::new(RealLauncher::with_claude(claude_path(
                    &real_home,
                )))),
                layout.data_dir.join("bots").join("check-bundle-work"),
            )),
            layout.data_dir.join("bots").join("check-bundles"),
            Arc::new(crate::acting_ops::now_ms),
        )));
    }
    let keep = OutputsOps::new(group.clone(), outputs);
    let publish = publish_ops(&store, &group, wired, layout);
    wired.bridge.work().bind_bots(group.clone());
    wired.bridge.work().bind_outputs(keep.clone());
    let ops = match publish {
        Some(publish) => ops.with_group(publish),
        None => ops,
    };
    ops.with_group(group.clone())
        .with_group(keep)
        .with_cited(group)
}
