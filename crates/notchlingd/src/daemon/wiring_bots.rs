use crate::attach::LiveLauncher;
use crate::bots_build::BuildTiming;
use crate::bots_build_notices::InboxBuildNotices;
use crate::bots_build_ports::{Checks, Publish};
use crate::bots_build_week::LedgerUsage;
use crate::bots_build_wire::{self, BuildEdges, NoChecks};
use crate::bots_checks::{ClusterFleet, GitBundler, NodeChecks};
use crate::bots_commit::RealCommits;
use crate::bots_cost::BotsCost;
use crate::bots_digest::{InboxDigest, ReviewDigest};
use crate::bots_issue::BotsIssue;
use crate::bots_loop::BotsLoop;
use crate::bots_loop::Sweep;
use crate::bots_merge::{thread_spawn as merge_spawn, GhForge, MergeCards};
use crate::bots_merge_ops::MergeOps;
use crate::bots_ops::BotsOps;
use crate::bots_plan::{PlanParts, PlanQueue, PlanRecipe};
use crate::bots_plan_card::{PlanApply, RealPlanCards};
use crate::bots_plan_card_port::PlanCards;
use crate::bots_plan_notices::InboxPlanNotices;
use crate::bots_plan_session::FenceDir;
use crate::bots_plan_session_real::ClaudePlanSession;
use crate::bots_ports::SystemClock;
use crate::bots_publish::{AppIds, RealPublish, VaultKeys};
use crate::bots_publish_ops::PublishOps;
use crate::bots_publish_probe::{PublishProbe, StoreTargets};
use crate::bots_real::InboxSetup;
use crate::bots_real::RealLimits;
use crate::bots_recipe::Recipes;
use crate::bots_replay::{thread_spawn, BotsReplay};
use crate::bots_replay_host::{trees_root, FileHost, ReplayBuilder};
use crate::bots_review::ReviewHeads;
use crate::bots_review_real::RealReviewer;
use crate::bots_session_stop::JobSessionStop;
use crate::bots_verify::post::{Ports, Poster};
use crate::bots_verify::{thread_spawn as verify_spawn, Verifier};
use crate::bots_verify_heads::{bug_repro_of_folder, PosterForge, VerifyHeads};
use crate::bots_verify_ops::VerifyOps;
use crate::bots_work_status::WorkStatus;
use crate::bots_worktrees::{BotWorktrees, WorktreeSweep};
use crate::daemon_wiring::{Ops, Wired};
use crate::delegate_cli;
use crate::delivery_gate::{Board as GateBoard, DeliveryGateOps, GateSweep};
use crate::delivery_ops::{DeliveryOps, Projects};
use crate::delivery_propose::{BotProposer, DeliveryPropose, Proposer};
use crate::delivery_quarantine::DeliveryQuarantine;
use crate::delivery_train::asks::DeliveryTrainAsks;
use crate::delivery_train::budget_ops::DeliveryBudgetOps;
use crate::delivery_train::merge_ops::DeliveryMergeOps;
use crate::delivery_train::notes::{self, TrainNotes};
use crate::delivery_train::ops::DeliveryTrainOps;
use crate::delivery_train::shadow_ops::DeliveryShadowOps;
use crate::delivery_train::{Train, TrainSweep};
use crate::github_app_wiring;
use crate::github_watch::GithubWatch;
use crate::github_watch_inbox::InboxWatchNotices;
use crate::late_emit::Events;
use crate::layout::Layout;
use crate::outputs_ops::{OutputSweep, OutputsOps};
use notchling_engine::consent::PLAN;
use notchling_engine::control::launcher::claude_path;
use notchling_engine::control::RealLauncher;
use notchling_engine::machines::process::ProcessRunner;
use notchling_engine::organizations::Organizations;
use notchling_platform::paths::Os;
use notchling_work::bots::cost::LedgerSource;
use notchling_work::bots::outputs::OutputStore;
use notchling_work::bots::publish::Failure;
use notchling_work::bots::BotStore;
use notchling_work::github::write::{AppClient, Https};
use notchling_work::github::{AppRead, GhCli, GitHub};
use std::path::Path;
use std::sync::{Arc, OnceLock};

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
    let work_dir = std::env::temp_dir().join("notchling-bots-review");
    let reviewer = Arc::new(RealReviewer::new(folders, work_dir));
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
        Arc::new(LiveLauncher::new(RealLauncher::with_claude(claude_path(
            &real_home,
        )))),
        wired.outbox.clone(),
        layout.claude_dir.clone(),
        layout.data_dir.join("bots").join("plan-runs"),
    ));
    let plan = PlanRecipe::new(PlanParts {
        github: github.clone(),
        session: session.clone(),
        fences: fences.clone(),
        outputs: Arc::new(OutputStore::new(&layout.data_dir)),
        cards,
        notices: Arc::new(InboxPlanNotices::new(wired.inbox.clone())),
        worktrees: worktrees.clone(),
        hook_command: hook_command(),
    });
    let recipes = Recipes::new()
        .with(heads)
        .with(Arc::new(digest))
        .with(Arc::new(PlanQueue::new(github.clone())))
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
        limits: Arc::new(RealLimits::new(
            wired.limits.clone(),
            layout.data_dir.join("daemon").join("accounts"),
        )),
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

fn repro_remote(
    store: &Arc<BotStore>,
    checks: Option<&Arc<NodeChecks>>,
    data_dir: &std::path::Path,
) -> Arc<dyn crate::bots_verify_repro::ReproRemote> {
    use crate::bots_verify_repro::remote::{organization_from_bots, ClusterRemote};
    let Some(checks) = checks else {
        return Arc::new(crate::bots_verify_repro::NoRemote);
    };
    let fleet = checks.clone();
    let outputs = OutputStore::new(data_dir);
    let rows = store.clone();
    let logs: crate::bots_verify_repro::remote::Logs = Arc::new(move |ids, name| {
        ids.iter().find_map(|id| {
            let n = notchling_work::bots::outputs::parse_id(id)?;
            let row = rows.output(n).ok()??;
            if row.name.as_deref() != Some(name) {
                return None;
            }
            let bytes = outputs.read(&row.sha).ok()?;
            Some(String::from_utf8_lossy(&bytes).into_owned())
        })
    });
    Arc::new(
        ClusterRemote::new(
            store.clone(),
            checks.clone(),
            organization_from_bots(store.clone()),
            Arc::new(move |organization| fleet.machines(organization)),
            Arc::new(ProcessRunner),
        )
        .with_logs(logs),
    )
}

fn build_verifier(
    store: &Arc<BotStore>,
    layout: &Layout,
    reads: Arc<dyn GitHub>,
    checks: Option<&Arc<NodeChecks>>,
) -> Arc<Verifier> {
    let real_home = notchling_platform::paths::home().unwrap_or_else(|| layout.home());
    let folders = delegate_cli::folders(
        layout,
        &real_home,
        std::env::var("PATH").unwrap_or_default(),
        std::env::var_os("CODEX_HOME").as_deref(),
    );
    let work = std::env::temp_dir().join("notchling-verify");
    let fence = crate::bots_verify_repro::real::fence_for(&real_home, &layout.data_dir);
    let reproducer = crate::bots_verify_repro::MacReproducer::new(
        Arc::new(crate::bots_verify_repro::real::GitTrees::new(
            Arc::new(ProcessRunner),
            work.join("trees"),
        )),
        Arc::new(crate::bots_verify_repro::agent::AgentWriter::new(
            layout.data_dir.clone(),
            Arc::new(crate::bots_verify_repro::agent::InProcess::new(
                layout.data_dir.clone(),
                layout.socket.clone(),
                Arc::new(notchling_engine::providers::http_stream::TlsStream),
            )),
        )),
        Arc::new(crate::bots_verify_repro::real::GitRun::new(
            Arc::new(ProcessRunner),
            work.join("scratch"),
            fence,
        )),
        repro_remote(store, checks, &layout.data_dir),
    );
    let reproducer = crate::bots_verify_repro::caps::CappedReproducer::new(
        Arc::new(reproducer),
        store.clone(),
        Arc::new(crate::acting_ops::now_ms),
    );
    let judge = Arc::new(RealReviewer::new(
        folders,
        std::env::temp_dir().join("notchling-bots-verify"),
    ));
    Verifier::new(
        store.clone(),
        reads,
        judge,
        Arc::new(reproducer),
        verify_spawn(),
        Arc::new(crate::acting_ops::now_ms),
    )
}

fn review_poster(
    store: &Arc<BotStore>,
    wired: &Wired,
    layout: &Layout,
) -> Arc<crate::bots_review_post::ReviewPoster> {
    let orgs = Organizations::new(&layout.data_dir).with_home(&layout.home());
    let home = layout.home();
    let (bots, vault) = (wired.switches.bots.clone(), wired.switches.vault.clone());
    let inbox = wired.inbox.clone();
    crate::bots_review_post::ReviewPoster::new(
        store.clone(),
        crate::bots_review_post::ReviewPorts {
            app: AppClient::new(Arc::new(Https)),
            keys: Arc::new(VaultKeys::new(wired.vault.clone(), app_ids(store, layout))),
            gate: Arc::new(move || match (bots.is_on(), vault.is_on()) {
                (false, _) => Err(Failure::Refused("switch_off")),
                (_, false) => Err(Failure::Refused("vault_off")),
                _ => Ok(()),
            }),
            login: Arc::new(move |root| {
                github_app_wiring::login_for(&orgs, &home, Path::new(root))
            }),
            raise: Arc::new(move |item, answer| {
                inbox.raise(item, answer);
            }),
            now: Arc::new(crate::acting_ops::now_ms),
        },
    )
}

fn verify_poster(
    store: &Arc<BotStore>,
    verifier: &Arc<Verifier>,
    wired: &Wired,
    layout: &Layout,
    reads: Arc<dyn GitHub>,
) -> (Arc<Poster>, Arc<crate::bots_broker::Broker>) {
    let orgs = Organizations::new(&layout.data_dir).with_home(&layout.home());
    let home = layout.home();
    let (bots, vault) = (wired.switches.bots.clone(), wired.switches.vault.clone());
    let inbox = wired.inbox.clone();
    let withdraw = wired.inbox.clone();
    let poster = Poster::new(
        store.clone(),
        Ports {
            app: AppClient::new(Arc::new(Https)),
            keys: Arc::new(VaultKeys::new(wired.vault.clone(), app_ids(store, layout))),
            reads,
            gate: Arc::new(move || match (bots.is_on(), vault.is_on()) {
                (false, _) => Err(Failure::Refused("switch_off")),
                (_, false) => Err(Failure::Refused("vault_off")),
                _ => Ok(()),
            }),
            login: Arc::new(move |target| {
                github_app_wiring::login_for(&orgs, &home, Path::new(&target.root))
            }),
            raise: Arc::new(move |item, answer| {
                inbox.raise(item, answer);
            }),
            withdraw: Arc::new(move |id| withdraw.withdraw(id)),
            now: Arc::new(crate::acting_ops::now_ms),
        },
    );
    let broker = Arc::new(crate::bots_broker::Broker::new(
        notchling_work::bots::personal::secrets::book_path(&layout.data_dir),
        Arc::new(crate::bots_broker::VaultSource(wired.vault.clone())),
        Arc::new(crate::bots_broker::PinnedLauncher),
        Arc::new(crate::acting_ops::now_ms),
    ));
    let leaks = broker.clone();
    poster.bind_leaks(Arc::new(move |organization, text| {
        leaks.leaks_in(organization, crate::bots_verify::BOT, text)
    }));
    verifier.set_after(poster.clone());
    poster.restore();
    (poster, broker)
}

fn github_watch(
    store: &Arc<BotStore>,
    verifier: &Arc<Verifier>,
    wired: &Wired,
    layout: &Layout,
    reads: Arc<dyn GitHub>,
) -> Arc<GithubWatch> {
    let orgs = Organizations::new(&layout.data_dir).with_home(&layout.home());
    let home = layout.home();
    verifier.set_app_login(Arc::new(move |target| {
        github_app_wiring::login_for(&orgs, &home, Path::new(&target.root))
    }));
    let ids = app_ids(store, layout);
    let lookup = store.clone();
    let data_dir = layout.data_dir.clone();
    verifier.set_app_state(Arc::new(move |target| {
        let organization =
            crate::bots_verify_repro::remote::project_organization(&lookup, &target.project);
        let grants = notchling_work::github::installs::rows(&data_dir, &organization)
            .iter()
            .map(|r| format!("{}:{}:{}", r.installation_id, r.suspended, r.permissions))
            .collect::<Vec<_>>()
            .join(";");
        crate::bots_verify::AppView {
            id: ids(&target.project).map(|app| app.id),
            grants,
        }
    }));
    let switch = wired.switches.bots.clone();
    verifier.set_stranger_ask(Arc::new(
        crate::bots_verify::stranger::InboxStrangerAsk::new(
            wired.inbox.clone(),
            Arc::new(move || switch.is_on()),
            verifier,
            Arc::new(crate::acting_ops::now_ms),
        ),
    ));
    let settings = layout.data_dir.join("settings.json");
    GithubWatch::polling(
        store.clone(),
        reads,
        verifier.clone(),
        Arc::new(InboxWatchNotices::new(wired.inbox.clone())),
        Arc::new(move || {
            notchling_engine::settings::Settings::open(&settings)
                .ok()
                .and_then(|s| s.get_i64("githubPollMinutes"))
        }),
    )
}

fn bot_usage(store: &Arc<BotStore>, wired: &Wired) -> Arc<LedgerUsage> {
    let cost = wired.limits.cost().clone();
    let totals = cost.clone();
    Arc::new(LedgerUsage::new(
        store.clone(),
        Arc::new(LedgerSource::new(
            cost,
            Arc::new(|| crate::acting_ops::now_ms() as f64 / 1000.0),
        )),
        Arc::new(move || {
            totals
                .snapshot()
                .summary(notchling_engine::cost::summary::Window::Days(7))
                .map_or(0.0, |s| s.week)
        }),
    ))
}

pub struct BuilderEdges {
    pub store: Arc<BotStore>,
    pub publish: Arc<dyn Publish>,
    pub checks: Arc<dyn Checks>,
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

fn app_ids(store: &Arc<BotStore>, layout: &Layout) -> AppIds {
    let lookup = store.clone();
    let orgs = Organizations::new(&layout.data_dir).with_home(&layout.home());
    let home = layout.home();
    Arc::new(move |project| {
        let row = lookup.project_repo(project).ok().flatten()?;
        github_app_wiring::app_for(&orgs, &home, Path::new(&row.root), &row.repo)
    })
}

fn app_reads(store: &Arc<BotStore>, wired: &Wired, layout: &Layout) -> Arc<dyn GitHub> {
    let tokens = crate::github_watch::read::AppReadTokens::new(
        store.clone(),
        app_ids(store, layout),
        Arc::new(VaultKeys::new(wired.vault.clone(), app_ids(store, layout))),
        Arc::new(Https),
    );
    Arc::new(AppRead::app(Arc::new(tokens)))
}

fn bot_proposer(store: &Arc<BotStore>, wired: &Wired, layout: &Layout) -> Arc<dyn Proposer> {
    let app_ids = app_ids(store, layout);
    Arc::new(BotProposer::new(
        AppClient::new(Arc::new(Https)),
        Arc::new(VaultKeys::new(wired.vault.clone(), app_ids)),
        [wired.switches.bots.clone(), wired.switches.vault.clone()],
    ))
}

pub(crate) fn pull_maker(
    wired: &Wired,
    layout: &Layout,
) -> crate::checks_upgrades::pull::MakeProposer {
    let vault = wired.vault.clone();
    let switches = [wired.switches.bots.clone(), wired.switches.vault.clone()];
    let layout = layout.clone();
    Arc::new(move || {
        let store = Arc::new(BotStore::open(&layout.data_dir).ok()?);
        let proposer: Arc<dyn Proposer> = Arc::new(BotProposer::new(
            AppClient::new(Arc::new(Https)),
            Arc::new(VaultKeys::new(vault.clone(), app_ids(&store, &layout))),
            switches.clone(),
        ));
        Some((proposer, bot_project_repos(&store)))
    })
}

fn real_publish(store: &Arc<BotStore>, wired: &Wired, layout: &Layout) -> Option<Arc<RealPublish>> {
    let root = layout.data_dir.join("bots").join("publish");
    std::fs::create_dir_all(&root).ok()?;
    let app_ids = app_ids(store, layout);
    Some(Arc::new(RealPublish::new(
        store.clone(),
        AppClient::new(Arc::new(Https)),
        Arc::new(VaultKeys::new(wired.vault.clone(), app_ids)),
        [wired.switches.bots.clone(), wired.switches.vault.clone()],
        root,
        Arc::new(crate::acting_ops::now_ms),
    )))
}

fn publish_ops(
    store: &Arc<BotStore>,
    bots: &Arc<BotsOps>,
    wired: &Wired,
    publish: Arc<RealPublish>,
) -> Arc<PublishOps> {
    bots.bind_publisher(publish.clone());
    let probe = PublishProbe::new(
        publish,
        Arc::new(StoreTargets::new(store.clone())),
        wired.switches.bots.clone(),
    );
    PublishOps::new(store.clone(), bots.clone(), probe)
}

fn node_checks(
    store: &Arc<BotStore>,
    outputs: &Arc<OutputStore>,
    wired: &Wired,
    layout: &Layout,
) -> Option<Arc<NodeChecks>> {
    let node = wired.cluster.node.as_ref().ok()?;
    let real_home = notchling_platform::paths::home().unwrap_or_else(|| layout.home());
    Some(Arc::new(NodeChecks::new(
        store.clone(),
        Arc::new(ClusterFleet::new(
            node.clone(),
            wired.cluster.check_peers.clone(),
            notchling_engine::machines::registry::RegistryFiles::single(&layout.data_dir),
        )),
        outputs.clone(),
        Arc::new(GitBundler::new(
            Arc::new(LiveLauncher::new(RealLauncher::with_claude(claude_path(
                &real_home,
            )))),
            layout.data_dir.join("bots").join("check-bundle-work"),
        )),
        layout.data_dir.join("bots").join("check-bundles"),
        Arc::new(crate::acting_ops::now_ms),
    )))
}

fn bot_project_repos(store: &Arc<BotStore>) -> Projects {
    let store = store.clone();
    Arc::new(move || {
        let mut names: Vec<String> = store
            .list_instances(None, None)
            .map(|rows| rows.into_iter().map(|row| row.project).collect())
            .unwrap_or_default();
        names.sort();
        names.dedup();
        names
            .into_iter()
            .filter_map(|name| {
                let repo = store.project_repo(&name).ok().flatten()?.repo;
                (!repo.is_empty()).then_some((name, repo))
            })
            .collect()
    })
}

pub fn wire(
    ops: Ops,
    wired: &Wired,
    layout: &Layout,
    upgrades: &Arc<crate::checks_ops::ChecksOps>,
) -> Ops {
    crate::bots_reach::set_member_brain(None);
    crate::bots_reach::set_member_gate(None);
    let ops = ops.with_group(Arc::new(crate::bots_build_stubs::Stubs::new(
        wired.switches.bots.clone(),
    )));
    let Ok(store) = BotStore::open(&layout.data_dir) else {
        return ops;
    };
    if store.lose_open_checks(crate::acting_ops::now_ms()).is_err() {
        return ops;
    }
    let store = Arc::new(store);
    let rules_bots = Arc::new(crate::checks_asks::rules::StoreBots::new(store.clone()));
    upgrades.link_rules_bots(rules_bots.clone());
    let bots_switch = wired.switches.bots.clone();
    upgrades.link_reviewer(crate::checks_reviewer::from_store(
        store.clone(),
        Arc::new(move || bots_switch.is_on()),
    ));
    let gh = Arc::new(GhCli::gh());
    let projects = bot_project_repos(&store);
    let delivery = DeliveryOps::new(gh.clone(), layout.data_dir.clone(), projects.clone());
    {
        let (store, projects) = (store.clone(), projects.clone());
        delivery.bind_bot_triggers(Arc::new(move |repo, bot| {
            use crate::delivery_ops::bot_checks::{posts_checks, BotState};
            let Some(project) = projects()
                .into_iter()
                .find(|(_, r)| r.eq_ignore_ascii_case(repo))
                .map(|(name, _)| name)
            else {
                return BotState::Missing;
            };
            let installed = store
                .list_instances(Some(&project), None)
                .unwrap_or_default();
            if !installed.iter().any(|i| i.bot == bot) {
                return BotState::Missing;
            }
            let Ok(triggers) = store.list_triggers(bot, &project) else {
                return BotState::Missing;
            };
            if !posts_checks(bot, &triggers) {
                return BotState::Off;
            }
            let now = crate::acting_ops::now_ms();
            match crate::bots_verify_heads::waiting(&store, &project, now) {
                Some(why) if bot == crate::bots_verify::BOT => BotState::Waiting(why),
                _ => BotState::Running,
            }
        }));
    }
    let ops = ops.with_group(delivery.clone());
    let autonomy = crate::autonomy_ops::AutonomyOps::new(
        wired.consent.clone(),
        layout.data_dir.clone(),
        crate::autonomy_ops::from_delivery(delivery.clone()),
        projects.clone(),
        Arc::new(|| crate::acting_ops::now_ms() as u64),
    );
    let ops = ops.with_group(autonomy.clone()).with_cited(autonomy);
    let github_app = crate::github_app_vault::wire(&store, wired, layout);
    {
        let consent = wired.consent.clone();
        github_app.bind_scope(Arc::new(move |caller| {
            if caller.tier == notchling_local_api::Tier::App {
                None
            } else {
                consent.who(caller).organization
            }
        }));
    }
    let github_asks = crate::github_app_asks::GithubAppAsks::new(
        wired.consent.clone(),
        github_app.clone(),
        Arc::new(crate::acting_ops::now_ms),
        crate::github_app_asks::background(),
    );
    let ops = ops
        .with_group(github_app.clone())
        .with_group(github_asks.clone())
        .with_cited(github_asks);
    let proposer = bot_proposer(&store, wired, layout);
    let ops = ops.with_group(DeliveryPropose::new(delivery.clone(), proposer.clone()));
    let ops = ops.with_group(DeliveryQuarantine::new(delivery, proposer));
    let stores = Arc::new(crate::delivery_facts::LiveStores::new(
        layout.data_dir.clone(),
        app_reads(&store, wired, layout),
        Arc::new(
            notchling_engine::machines::release_download::CurlDownloads::new(Arc::new(
                ProcessRunner,
            )),
        ),
        Arc::new(|| crate::acting_ops::now_ms() as u64 / 1000),
    )
    .with_spend(Arc::new(crate::delivery_budget_spend::BotSpend::new(
        store.clone(),
        Arc::new(LedgerSource::new(
            wired.limits.cost().clone(),
            Arc::new(|| crate::acting_ops::now_ms() as f64 / 1000.0),
        )),
    ))));
    let host = Arc::new(
        crate::delivery_host::ConfiguredHost::new(
            gh.clone(),
            Arc::new(crate::delivery_host::VaultKeys::new(wired.vault.clone())),
            Arc::new(Https),
        )
        .with_stores(stores.clone()),
    );
    let train = Train::new(
        host.clone(),
        gh,
        layout.data_dir.clone(),
        projects,
        Arc::new(|| crate::acting_ops::now_ms() as u64 / 1000),
    );
    train.link_upgrades(upgrades);
    train.link_stores(stores);
    let train_ops = DeliveryTrainOps::new(train.clone());
    let train_asks = DeliveryTrainAsks::new(wired.consent.clone(), train_ops.clone());
    let release_train = Arc::downgrade(&train);
    let release = crate::release_ops::ReleaseOps::new(
        layout.data_dir.clone(),
        crate::release_ops::Parts {
            runner: Arc::new(crate::release_ops::ProcessRunner::new(
                crate::release_ops::release_feed(),
            )),
            cards: crate::release_ops::InboxCards::new(wired.inbox.clone()),
            smoker: crate::release_ops::DispatchSmoker::new(
                wired.cluster.dispatch.clone(),
                Arc::new(crate::acting_ops::now_ms),
            ),
            configs: Arc::new(move |project: &str| {
                let repo = notchling_work::github::Repo::parse(project).ok()?;
                release_train
                    .upgrade()?
                    .config_text(&repo)
                    .ok()
                    .map(|(config, _)| config.release)
            }),
        },
        Arc::new(crate::acting_ops::now_ms),
    );
    train.set_notices(Arc::new(crate::release_ops::Fan(vec![
        TrainNotes::new(
            wired.inbox.clone(),
            notes::resumer(train_ops.clone()),
            Arc::new(crate::acting_ops::now_ms),
        ),
        release.clone(),
    ])));
    let ops = ops
        .with_group(release)
        .with_group(DeliveryShadowOps::new(train.clone()))
        .with_group(DeliveryMergeOps::new(train.clone()))
        .with_group(DeliveryBudgetOps::new(train.clone()))
        .with_group(train_ops)
        .with_group(train_asks.clone())
        .with_cited(train_asks);
    let gate_board = Arc::new(GateBoard::default());
    let ops = ops.with_group(DeliveryGateOps::new(train.clone(), gate_board.clone()));
    let gate_sweep = Arc::new(GateSweep::new(train.clone(), host, gate_board));
    let plan_cards = wire_plan_cards(wired, &store);
    let events = Events::new(wired.events.clone(), wired.salt.clone());
    let fences = Arc::new(FenceDir::new(&layout.data_dir));
    let worktrees = Arc::new(BotWorktrees::new(&layout.data_dir));
    let outputs = Arc::new(OutputStore::new(&layout.data_dir));
    let publish = real_publish(&store, wired, layout);
    let checks = node_checks(&store, &outputs, wired, layout);
    let builders = publish.clone().map(|publish| BuilderEdges {
        store: store.clone(),
        publish,
        checks: match &checks {
            Some(checks) => checks.clone(),
            None => Arc::new(NoChecks),
        },
    });
    let replay_builder = OnceLock::new();
    let reads = app_reads(&store, wired, layout);
    let review_poster = review_poster(&store, wired, layout);
    let heads_slot = OnceLock::new();
    let verify_heads = Arc::new(VerifyHeads::new(reads.clone(), bug_repro_of_folder()));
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
            builders,
            &replay_builder,
            reads.clone(),
            review_poster.clone(),
            &heads_slot,
        )
        .with(verify_heads.clone()),
        plan_cards,
    );
    let dispatcher = made.as_ref().map(|b| b.dispatcher().clone());
    let merge_cards = MergeCards::new(
        store.clone(),
        wired.inbox.clone(),
        Arc::new(GhForge::new(Arc::new(GhCli::gh()))),
        Arc::new(
            notchling_engine::forge::shared_over_runner(
                Arc::new(ProcessRunner),
                crate::bots_merge::WRITE_SECS,
            )
            .quiet(),
        ),
        merge_spawn(),
        Arc::new(crate::acting_ops::now_ms),
    );
    let verifier = build_verifier(&store, layout, reads.clone(), checks.as_ref());
    let (poster, broker) = verify_poster(&store, &verifier, wired, layout, reads.clone());
    verify_heads.bind(verifier.clone(), Arc::new(PosterForge::new(&poster)));
    let review_leaks = broker.clone();
    review_poster.bind_leaks(Arc::new(move |organization, text| {
        review_leaks.leaks_in(organization, crate::bots_review::BOT, text)
    }));
    let mut poll_watch = None;
    if let Some(bots) = &made {
        bots.dispatcher().bind_verifier(&verifier);
        bots.add_sweep(merge_cards.clone());
        bots.add_sweep(Arc::new(TrainSweep::new(train.clone())));
        bots.add_sweep(crate::bots_review::poll::ReviewPoll::new(
            store.clone(),
            bots.dispatcher(),
        ));
        bots.add_sweep(gate_sweep);
        let watch = github_watch(&store, &verifier, wired, layout, reads);
        poll_watch = Some(watch.clone());
        let resumes = watch.clone();
        github_app.bind_resume(Arc::new(move |org| resumes.sign_in_again(org)));
        bots.add_sweep(watch);
        bots.add_sweep(WorkStatus::new(
            store.clone(),
            poster.clone(),
            verifier.clone(),
        ));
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
    {
        let installs = Arc::downgrade(&group);
        rules_bots.bind_installer(Arc::new(move |project, bot| {
            let group = installs.upgrade().ok_or("Notchling is stopping.")?;
            group
                .install_for_rule(&crate::checks_asks::rules::inside_app(), project, bot)
                .map(|_| ())
                .map_err(|e| e.message)
        }));
    }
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
        dispatcher.bind_bot_filter(Arc::new(notchling_work::bots::templates::bot_runs));
        let renewing = Arc::downgrade(&group);
        dispatcher.bind_renewal(Arc::new(move |bot, project, expires_at| {
            if let Some(group) = renewing.upgrade() {
                group.renew_grant(bot, project, expires_at);
            }
        }));
        group.bind_live(dispatcher.clone());
        group.bind_dispatcher(&dispatcher);
        group.bind_stopper(dispatcher);
    }
    let reach_checks = checks.clone();
    if let Some(checks) = checks {
        group.bind_checks(checks);
    }
    let keep = OutputsOps::new(group.clone(), outputs);
    let merge_ops = MergeOps::new(merge_cards, group.clone());
    let verify_ops = VerifyOps::new(verifier, group.clone());
    let review_ops = crate::bots_review::ops::ReviewOps::new(group.clone());
    if let Some(heads) = heads_slot.get() {
        review_ops.bind_heads(heads.clone());
    }
    verify_ops.bind_poster(poster.clone());
    verify_ops.bind_app(github_app.clone());
    if let Some(watch) = poll_watch {
        verify_ops.bind_watch(watch);
    }
    let publish = publish.map(|publish| publish_ops(&store, &group, wired, publish));
    let cost = BotsCost::new(
        group.clone(),
        Arc::new(LedgerSource::new(
            wired.limits.cost().clone(),
            Arc::new(|| crate::acting_ops::now_ms() as f64 / 1000.0),
        )),
    );
    let replay = BotsReplay::new(
        group.clone(),
        Arc::new(
            FileHost::new(group.store.clone(), layout.data_dir.clone())
                .with_builder(replay_builder.get().cloned()),
        ),
        &layout.data_dir,
        thread_spawn(),
        Arc::new(crate::bots_ports::SystemClock),
    );
    let issues = BotsIssue::new(group.clone(), thread_spawn());
    let eval = crate::bots_eval::BotsEval::new();
    if let Some(bots) = wired.bots.get() {
        bots.add_sweep(issues.clone());
    }
    wired.bridge.work().bind_bots(group.clone());
    wired.bridge.work().bind_outputs(keep.clone());
    wired.bridge.work().bind_poster(poster.clone());
    let ops = match publish {
        Some(publish) => ops.with_group(publish),
        None => ops,
    };
    let personal = crate::bots_personal_ops::PersonalOps::new(
        layout.data_dir.clone(),
        store.clone(),
        wired.switches.bots.clone(),
        Arc::new(crate::acting_ops::now_ms),
        Arc::new(|job| {
            std::thread::spawn(job);
        }),
    );
    let inbox = wired.inbox.clone();
    broker.bind_notices(Arc::new(move |item| {
        inbox.raise(item, None);
    }));
    personal.bind_broker(broker.clone());
    if let Some(checks) = reach_checks {
        let gate = wired.cluster.node.as_ref().ok().map(|node| {
            let node = Arc::downgrade(node);
            Arc::new(crate::bots_reach::ClusterGate {
                cluster: Arc::new(move || crate::bots_reach::status_of(&node)),
                registry: notchling_engine::machines::registry::RegistryFiles::single(
                    &layout.data_dir,
                ),
                switch: Arc::downgrade(&wired.switches.bots),
            }) as Arc<dyn crate::bots_reach::MemberGate>
        });
        crate::bots_reach::set_member_gate(gate);
        personal.bind_reach(Arc::new(crate::bots_reach::ClusterReach::new(
            checks,
            store.clone(),
            layout.data_dir.clone(),
        )));
    }
    let poller = Arc::downgrade(&personal);
    std::thread::spawn(move || {
        let mut polled = 0;
        loop {
            if polled == 0 {
                std::thread::sleep(std::time::Duration::from_secs(5));
            }
            let Some(personal) = poller.upgrade() else {
                return;
            };
            polled = personal.poll_channels();
        }
    });
    crate::bots_personal_wire::bind_brain(&personal, layout, wired, broker);
    personal.bind_consent(wired.consent.clone());
    crate::bots_fence::install(crate::bots_fence::BotRunFence::new(
        notchling_work::bots::personal::home::homes_root(&layout.data_dir),
        Arc::new(crate::vault_caller::SystemProcesses),
    ));
    personal.set_skill_home(layout.claude_dir.join("skills"));
    crate::bots_personal_wire::bind_routines(&personal, layout, wired);
    wired.bridge.work().bind_personal(personal.clone());
    let _ = personal.reconcile();
    ops.with_group(merge_ops)
        .with_group(verify_ops.clone())
        .with_cited(verify_ops)
        .with_group(review_ops.clone())
        .with_cited(review_ops)
        .with_group(personal.clone())
        .with_cited(personal)
        .with_group(group.clone())
        .with_group(cost)
        .with_group(issues)
        .with_group(replay)
        .with_group(eval)
        .with_group(keep)
        .with_cited(group)
}

#[cfg(test)]
#[path = "wiring_bots_tests.rs"]
mod tests;
