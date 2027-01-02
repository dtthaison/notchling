use super::*;
use crate::control_stops::NotingLauncher;
use notchling_engine::control::Launcher;

pub(super) fn hook_command() -> String {
    let binary = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .unwrap_or_default();
    notchling_engine::install::hook_command(&binary, Os::current())
}

pub(super) fn session_launcher(wired: &Wired, real_home: &Path) -> Arc<dyn Launcher> {
    let live = LiveLauncher::new(RealLauncher::with_claude(claude_path(real_home)));
    Arc::new(NotingLauncher::new(wired.acting.clone(), Arc::new(live)))
}

#[allow(clippy::too_many_arguments)]
pub fn recipes(
    layout: &Layout,
    wired: &Wired,
    fences: Arc<FenceDir>,
    cards: Arc<dyn PlanCards>,
    worktrees: Arc<BotWorktrees>,
    builders: Option<BuilderEdges>,
    replay: &OnceLock<ReplayBuilder>,
    reads: Arc<dyn GitHub>,
    review_poster: Arc<crate::bots_review_post::ReviewPoster>,
    heads_slot: &OnceLock<Arc<ReviewHeads>>,
) -> Recipes {
    let real_home = notchling_platform::paths::home().unwrap_or_else(|| layout.home());
    let folders = delegate_cli::folders(
        layout,
        &real_home,
        std::env::var("PATH").unwrap_or_default(),
        std::env::var_os("CODEX_HOME").as_deref(),
    );
    let work_dir = std::env::temp_dir().join(own_runs::REVIEW_ROOT);
    let (reviewer, limits) = reviewer_of(
        folders,
        work_dir,
        &wired.limits,
        layout.data_dir.join("daemon").join("accounts"),
    );
    let heads = ReviewHeads::new(
        reads.clone(),
        reviewer.clone(),
        Arc::new(OutputStore::new(&layout.data_dir)),
    )
    .with_notices(Arc::new(InboxSetup::new(wired.inbox.clone())));
    heads.bind_after(review_poster);
    let heads = Arc::new(heads);
    let _ = heads_slot.set(heads.clone());
    let digest = ReviewDigest::new(Arc::new(InboxDigest::new(wired.inbox.clone())));
    let github: Arc<dyn GitHub> = reads;
    let session = Arc::new(ClaudePlanSession::new(
        session_launcher(wired, &real_home),
        wired.outbox.clone(),
        layout.claude_dir.clone(),
        layout.data_dir.join("bots").join("plan-runs"),
    ));
    let plan_notices = Arc::new(InboxPlanNotices::new(wired.inbox.clone()));
    let plan = PlanRecipe::new(PlanParts {
        github: github.clone(),
        session: session.clone(),
        fences: fences.clone(),
        outputs: Arc::new(OutputStore::new(&layout.data_dir)),
        cards: cards.clone(),
        notices: plan_notices.clone(),
        worktrees: worktrees.clone(),
        hook_command: hook_command(),
    });
    let queue = PlanQueue::new(github.clone())
        .with_notices(plan_notices)
        .with_cards(cards);
    let recipes = Recipes::new()
        .with(heads)
        .with(Arc::new(digest))
        .with(Arc::new(queue))
        .with(Arc::new(plan));
    let Some(edges) = builders else {
        return recipes;
    };
    let usage_store = edges.store.clone();
    let replay_trees = Arc::new(BotWorktrees::new(&trees_root(&layout.data_dir)));
    let build_edges = BuildEdges {
        store: edges.store.clone(),
        outputs: Arc::new(OutputStore::new(&layout.data_dir)),
        github,
        publish: edges.publish,
        checks: edges.checks,
        commits: Arc::new(RealCommits {
            trees: worktrees.clone(),
            store: edges.store,
        }),
        trees: worktrees,
        session,
        fences,
        delegate: reviewer,
        limits,
        usage: bot_usage(&usage_store, wired),
        notices: Arc::new(InboxBuildNotices::new(wired.inbox.clone())),
        clock: Arc::new(SystemClock),
        hook_command: hook_command(),
        clones: layout.data_dir.join("bots").join("clones"),
        timing: BuildTiming::default(),
    };
    let rebuild = build_edges.clone();
    let replay_clones = trees_root(&layout.data_dir).join("bots").join("clones");
    let _ = replay.set(Arc::new(move |store, outputs| {
        let mut edges = rebuild.clone();
        edges.store = store.clone();
        edges.outputs = outputs.clone();
        edges.trees = replay_trees.clone();
        edges.clones = replay_clones.clone();
        edges.commits = Arc::new(RealCommits {
            trees: replay_trees.clone(),
            store: store.clone(),
        });
        bots_build_wire::parts(edges)
    }));
    let parts = bots_build_wire::parts(build_edges);
    bots_build_wire::with_builders(recipes, &parts)
}

pub(super) fn reviewer_of(
    folders: notchling_engine::delegate::real::Folders,
    work_dir: PathBuf,
    limits_ops: &Arc<crate::limits_ops::LimitsOps>,
    quota_dir: PathBuf,
) -> (Arc<RealReviewer>, Arc<dyn crate::bots_ports::LimitsGate>) {
    let claude = crate::delegate_claude_seat::call_of(limits_ops.clone());
    let limits: Arc<dyn crate::bots_ports::LimitsGate> =
        Arc::new(RealLimits::new(limits_ops.clone(), quota_dir));
    let reviewer = Arc::new(
        RealReviewer::new(folders, work_dir, claude)
            .with_hits(hit_recorder(limits_ops.clone()))
            .with_limits(limits.clone()),
    );
    (reviewer, limits)
}

pub(super) fn hit_recorder(
    limits: Arc<crate::limits_ops::LimitsOps>,
) -> notchling_notchlingd_bots::bots_review_real::HitRecorder {
    Arc::new(move |tool| {
        let before = limits.delegate_active(tool);
        let limits = limits.clone();
        Box::new(move |model, hit, now| {
            if before != limits.delegate_active(tool) {
                return true;
            }
            let Some(account) = before else {
                return false;
            };
            limits.record_hit(
                tool,
                notchling_engine::delegate::quota_switch::Report {
                    account,
                    model: model.map(str::to_owned),
                    hit: hit.clone(),
                },
                now,
            );
            true
        })
    })
}
