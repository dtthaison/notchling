use std::path::PathBuf;
use std::sync::Arc;

use notchling_engine::catalog::Tool as CatalogTool;
use notchling_engine::delegate::claude_account;
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::pool::{Caps, PoolAccount};
use notchling_engine::delegate::target::claims_account;
use notchling_work::bots::personal::brain::{Choice, Hold};
use notchling_work::bots::personal::turns::Spawner;
use serde_json::Value;

use crate::bots_personal_brain::{
    choices_of, hold_of, key_of, process_run, DelegateBrain, Procs, Run, TurnEdge,
    POOL_TIMEOUT_SECS, TURN_TIMEOUT_SECS,
};
use crate::bots_personal_ops::HoldSink;
use crate::bots_personal_ops::PersonalOps;
pub use crate::launch_spawn::own_exe;
use crate::layout::Layout;

pub fn tool_of(name: &str) -> Option<Tool> {
    match name {
        "claude" => Some(Tool::Claude),
        "agy" => Some(Tool::Agy),
        "codex" => Some(Tool::Codex),
        _ => None,
    }
}

pub fn catalog_tool(name: &str) -> Option<CatalogTool> {
    match name {
        "claude" => Some(CatalogTool::Claude),
        "agy" => Some(CatalogTool::Antigravity),
        "codex" => Some(CatalogTool::Codex),
        _ => None,
    }
}

pub fn pool_args(role: &str) -> Vec<String> {
    vec![
        "delegate-models".into(),
        "--for".into(),
        role.into(),
        "--json".into(),
    ]
}

pub fn pool_from(
    run: &Run,
    role: &str,
    claude: &[String],
    window: &dyn Fn(&str, &str) -> Option<u64>,
) -> Result<Vec<Choice>, String> {
    let out = run(&pool_args(role), &|_| {})?;
    let picks: Value = serde_json::from_str(out.trim()).unwrap_or(Value::Null);
    Ok(choices_of(&picks, claude, window))
}

pub const BRAIN_ENV: &str = "NOTCHLING_BOT_BRAIN";

#[cfg(debug_assertions)]
pub fn brain_exe(set: Option<std::ffi::OsString>) -> Option<PathBuf> {
    match set.filter(|v| !v.is_empty()) {
        Some(path) => Some(PathBuf::from(path)),
        None => own_exe(),
    }
}

#[cfg(not(debug_assertions))]
pub fn brain_exe(_set: Option<std::ffi::OsString>) -> Option<PathBuf> {
    own_exe()
}

pub fn bind_brain(
    personal: &Arc<PersonalOps>,
    layout: &Layout,
    (catalog, limits): (
        Arc<crate::catalog_ops::CatalogService>,
        Arc<crate::limits_ops::LimitsOps>,
    ),
    broker: Arc<crate::bots_broker::Broker>,
) -> Option<Procs> {
    let exe = brain_exe(std::env::var_os(BRAIN_ENV))?;
    let weak = Arc::downgrade(personal);
    broker.bind_tainted(Arc::new(move |organization: &str, bot: &str| {
        if let Some(p) = weak.upgrade() {
            p.taint_live_runs(organization, bot);
        }
    }));
    let procs = Procs::default();
    let prompts = layout.data_dir.join("bots").join("prompts");
    let brain: Arc<dyn Spawner> = Arc::new(
        DelegateBrain::new(
            process_run(exe.clone(), TURN_TIMEOUT_SECS + 60),
            procs.clone(),
            prompts,
        )
        .with_gateway(own_exe())
        .with_turns(Arc::new(move |edge: TurnEdge<'_>| match edge {
            TurnEdge::Begin {
                home,
                owner,
                tool,
                resumed,
            } => broker.begin_turn(home, owner, tool, resumed),
            TurnEdge::Brain { home, pid } => broker.brain_started(home, pid),
            TurnEdge::End { home } => broker.end_turn(home),
        })),
    );
    crate::bots_reach::set_member_brain(Some(Arc::downgrade(&brain)));
    personal.bind_spawner(brain);
    let kill = procs.clone();
    personal.bind_killer(Arc::new(move |home: &std::path::Path| {
        kill.kill(&key_of(home))
    }));
    let judge_run = process_run(
        exe.clone(),
        crate::bots_personal_judge::JUDGE_TIMEOUT_SECS + 60,
    );
    let run = process_run(exe, POOL_TIMEOUT_SECS);
    let settings: PathBuf = layout.data_dir.join("settings.json");
    bind_judge(
        personal,
        layout,
        judge_run,
        run.clone(),
        settings.clone(),
        (catalog.clone(), limits.clone()),
    );
    personal.bind_holds(hold_sink(
        limits.clone(),
        Arc::new(crate::cluster_invite::now_ms),
    ));
    let holds_wired = HoldSource { limits };
    personal.bind_pool(Arc::new(move |role: &str, now_ms: i64| {
        let claude = claude_account::enabled(Some(&settings));
        let window = |tool: &str, model: &str| {
            catalog_tool(tool).and_then(|t| catalog.context_window(t, model))
        };
        let choices = pool_from(&run, role, &claude, &window)?;
        let mut holds = holds_wired.holds(now_ms as f64 / 1000.0);
        holds.extend(holds_wired.past_caps(&choices, now_ms));
        Ok((choices, holds))
    }));
    Some(procs)
}

fn bind_judge(
    personal: &Arc<PersonalOps>,
    layout: &Layout,
    judge_run: Run,
    pool_run: Run,
    settings: PathBuf,
    (catalog, limits): (
        Arc<crate::catalog_ops::CatalogService>,
        Arc<crate::limits_ops::LimitsOps>,
    ),
) {
    let source = HoldSource { limits };
    let pool: crate::bots_personal_judge::Pool = Arc::new(move || {
        let claude = claude_account::enabled(Some(&settings));
        let window = |tool: &str, model: &str| {
            catalog_tool(tool).and_then(|t| catalog.context_window(t, model))
        };
        let choices = pool_from(
            &pool_run,
            crate::bots_personal_judge::JUDGE_ROLE,
            &claude,
            &window,
        )
        .unwrap_or_default();
        source.with_room(choices, crate::cluster_invite::now_ms())
    });
    personal.bind_judge(crate::bots_personal_judge::delegate_judge(
        judge_run,
        pool,
        notchling_engine::sessions::own_runs::judge_root(&layout.data_dir),
    ));
}

pub fn hold_sink(
    limits: Arc<crate::limits_ops::LimitsOps>,
    clock: Arc<dyn Fn() -> i64 + Send + Sync>,
) -> HoldSink {
    Arc::new(move |brain: &str, until: Option<i64>| {
        let (tool, account) = brain.split_once(':').unwrap_or((brain, ""));
        let Some(tool) = tool_of(tool) else {
            return;
        };
        let now = clock();
        let resets_in = until.map(|u| ((u - now).max(0) as f64) / 1000.0);
        let report = notchling_engine::delegate::quota_switch::Report {
            account: account.to_string(),
            model: None,
            hit: notchling_engine::delegate::quota::Detected {
                label: HIT_LABEL.to_string(),
                resets_in,
            },
        };
        limits.record_hit(tool, report, now as f64 / 1000.0);
    })
}

pub const HIT_LABEL: &str = "bot turn";
const LOOK_AGAIN_SECS: f64 = 300.0;

pub(crate) struct HoldSource {
    pub(crate) limits: Arc<crate::limits_ops::LimitsOps>,
}

impl HoldSource {
    pub(crate) fn holds(&self, now_secs: f64) -> Vec<Hold> {
        let mut holds: Vec<Hold> = self
            .limits
            .claude_hits(now_secs)
            .into_iter()
            .map(|e| {
                hold_of(
                    "claude",
                    &e.account,
                    e.quota.model.as_deref(),
                    e.quota.expires_at,
                )
            })
            .collect();
        for (name, tool) in [("agy", Tool::Agy), ("codex", Tool::Codex)] {
            holds.extend(
                self.limits
                    .delegate_hits(tool, now_secs)
                    .into_iter()
                    .map(|e| {
                        hold_of(
                            name,
                            &e.account,
                            e.quota.model.as_deref(),
                            e.quota.expires_at,
                        )
                    }),
            );
        }
        holds
    }

    pub(crate) fn past_caps(&self, choices: &[Choice], now_ms: i64) -> Vec<Hold> {
        let limits = &self.limits;
        let named = |row: PoolAccount| (limits.claude_named(&row.id), row);
        let rows: Vec<(Option<String>, PoolAccount)> =
            limits.claude_job_pool().into_iter().map(named).collect();
        let now = now_ms as f64 / 1000.0;
        let held = |c: &Choice| {
            let public = limits.claude_named(&c.account);
            let same = |(name, row): &&(Option<String>, PoolAccount)| {
                row.id == c.account || (name.is_some() && *name == public)
            };
            let (_, row) = rows.iter().find(same)?;
            let (tool, caps) = (tool_of(&c.tool)?, Caps::BOTS);
            if caps.leave_room(row, tool, &c.model) {
                return None;
            }
            let until = caps
                .room_again(row, tool, &c.model, now)
                .unwrap_or(now + LOOK_AGAIN_SECS);
            Some(hold_of(&c.tool, &c.account, Some(&c.model), until))
        };
        let claims = choices.iter().filter(|c| claims_account(&c.tool));
        claims.filter_map(held).collect()
    }

    pub(crate) fn with_room(&self, choices: Vec<Choice>, now_ms: i64) -> Vec<Choice> {
        let held = self.past_caps(&choices, now_ms);
        let covers = |hold: &Hold, c: &Choice| {
            (&hold.tool, &hold.account, hold.model.as_ref())
                == (&c.tool, &c.account, Some(&c.model))
        };
        let free = |c: &Choice| !held.iter().any(|hold| covers(hold, c));
        choices.into_iter().filter(free).collect()
    }
}

pub fn notice_item(
    n: &crate::bots_personal_ops::runner::BotNotice,
) -> notchling_engine::inbox::Item {
    use notchling_engine::inbox::{Action, ActionId, Item, Kind, Source, State};
    let done = Action {
        id: ActionId::Done,
        label: notchling_locale::inbox::decided_done().to_string(),
        primary: false,
    };
    let (actions, open) = match action_bot(&n.id) {
        Some(bot) => (
            vec![
                Action {
                    id: ActionId::Open,
                    label: notchling_locale::bots::assistant_action_notice_open().to_string(),
                    primary: true,
                },
                done,
            ],
            Some(serde_json::json!({"bot_actions": bot})),
        ),
        None => (vec![done], None),
    };
    Item {
        id: n.id.clone(),
        kind: Kind::Notice,
        title: n.title.clone(),
        detail: n.detail.clone(),
        source: Source {
            node: None,
            session: None,
            job: None,
        },
        created_ms: n.at,
        expires_ms: Some(n.at + 7 * 86_400_000),
        actions,
        state: State::Open,
        open,
        ..Default::default()
    }
}

pub fn action_bot(id: &str) -> Option<&str> {
    let rest = id.strip_prefix(crate::bots_personal_ops::ACTION_NOTICE)?;
    let (place, _) = rest.rsplit_once(':')?;
    place.rsplit_once('/').map(|(_, bot)| bot)
}

pub fn fetched_reader(projects: PathBuf) -> crate::bots_personal_ops::runner::Fetched {
    Arc::new(move |root: &std::path::Path, session: &str| {
        let projects = projects.to_string_lossy();
        let path = notchling_engine::transcript::locate::find_transcript(
            &projects,
            session,
            &root.to_string_lossy(),
        )?;
        let text = std::fs::read_to_string(path).ok()?;
        Some(notchling_work::bots::personal::check_kit::fetched_in(&text))
    })
}

pub struct RoutineParts<'a> {
    pub embed: Option<&'a Arc<crate::embed_ops::EmbedOps>>,
    pub inbox: Arc<crate::inbox_ops::InboxOps>,
    pub awake: &'a crate::awake_loop::AwakeLoop,
    pub bots: Option<&'a Arc<crate::bots_loop::BotsLoop>>,
}

pub fn bind_routines(personal: &Arc<PersonalOps>, layout: &Layout, parts: RoutineParts<'_>) {
    if let Some(embed) = parts.embed {
        let weak = Arc::downgrade(embed);
        personal.bind_recall(Arc::new(move || weak.upgrade()?.recall_embed()));
    }
    personal.bind_fetched(fetched_reader(layout.claude_dir.join("projects")));
    let inbox = parts.inbox;
    personal.bind_notify(Arc::new(move |n| {
        inbox.raise(notice_item(&n), None);
    }));
    personal.recover_actions(crate::acting_ops::now_ms());
    let scheduled = personal.clone();
    parts.awake.bind_scheduled(Box::new(move || {
        scheduled.awake_wanted(crate::acting_ops::now_ms())
    }));
    if let Some(bots) = parts.bots {
        bots.add_sweep(Arc::new(crate::bots_personal_ops::runner::RoutineSweep(
            personal.clone(),
        )));
        bots.add_sweep(Arc::new(crate::bots_personal_ops::MediaSweep(
            personal.clone(),
        )));
        bots.add_sweep(Arc::new(crate::bots_personal_ops::ActionSweep(
            personal.clone(),
        )));
    }
}
