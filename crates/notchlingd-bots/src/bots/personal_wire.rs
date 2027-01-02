use std::path::PathBuf;
use std::sync::Arc;

use notchling_engine::catalog::Tool as CatalogTool;
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::role_models::Asked;
use notchling_engine::delegate::target::claims_account;
use notchling_engine::transcript::util::now_secs;
use notchling_events::Emit;
use notchling_work::bots::personal::brain::{Choice, Hold};
use notchling_work::bots::personal::turns::Spawner;
use serde_json::Value;

use crate::bots_first_asks::{Decided, FirstAsks};
use crate::bots_personal_brain::{
    choices_of, hold_of, key_of, process_run, DelegateBrain, Procs, Run, TurnEdge, TurnSink,
    POOL_TIMEOUT_SECS, TURN_TIMEOUT_SECS,
};
use crate::bots_personal_ops::HoldSink;
use crate::bots_personal_ops::PersonalOps;
use crate::bots_tool_free::never_started;
use crate::late_emit::{Events, LateSalt};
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

fn decided_of(picks: &Value) -> Vec<Decided> {
    let all = picks["picks"].as_array().into_iter().flatten();
    let decided = |one: &Value| {
        let text = |key: &str| one[key].as_str().map(str::to_string);
        let named = |key: &str| text(key).unwrap_or_default();
        Decided {
            pick: (named("tool"), named("model"), String::new()),
            asked: Asked {
                role: text("role"),
                urgent: one["urgent"].as_bool().unwrap_or(false),
                waiting_since: one["waitingSince"].as_f64(),
            },
        }
    };
    all.map(decided).collect()
}

pub fn pool_from(
    run: &Run,
    role: &str,
    (asks, now): (&FirstAsks, f64),
    window: &dyn Fn(&str, &str) -> Option<u64>,
) -> Result<Vec<Choice>, String> {
    let asked = Asked {
        waiting_since: asks.of(role, now),
        ..Asked::default()
    };
    let args = [pool_args(role), asked.flags()].concat();
    let out = run(&args, &|_| {})?;
    let picks: Value = serde_json::from_str(out.trim()).unwrap_or(Value::Null);
    let choices = choices_of(&picks, window);
    asks.decides(role, &decided_of(&picks), now);
    if choices.is_empty() {
        match picks["waitingSince"].is_number() {
            true => asks.waits(role, now),
            false => asks.forgets(role),
        }
    }
    Ok(choices)
}

pub fn telling_first_ask(run: Run, asks: Arc<FirstAsks>) -> Run {
    Arc::new(move |args: &[String], started: &(dyn Fn(u32) + Sync)| {
        let model = args.iter().skip_while(|arg| *arg != "--model").nth(1);
        let asked = args.get(1).zip(model).and_then(|(tool, model)| {
            let is = |(its_tool, its_model, _): &_| its_tool == tool && its_model == model;
            asks.decided(None, is)
        });
        let out = run(
            &[args, &asked.unwrap_or_default().flags()].concat(),
            started,
        );
        let refused = out.as_ref().is_ok_and(|out| never_started(out.as_bytes()));
        if !refused {
            asks.starts();
        }
        out
    })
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

pub fn turn_sink(broker: Arc<crate::bots_broker::Broker>) -> TurnSink {
    Arc::new(move |edge: TurnEdge<'_>| match edge {
        TurnEdge::Begin { home, start } => broker
            .begin_turn(home, start)
            .map_err(|e| e.code.to_string()),
        TurnEdge::Brain { home, token, pid } => {
            broker.brain_started(home, token, pid);
            Ok(())
        }
        TurnEdge::Read { home, token, marks } => {
            *marks = marks.and(broker.marks_read(home, token));
            Ok(())
        }
        TurnEdge::End { home, token } => {
            broker.end_turn(home, token);
            Ok(())
        }
    })
}

pub fn bind_brain(
    personal: &Arc<PersonalOps>,
    layout: &Layout,
    (catalog, limits): (
        Arc<crate::catalog_ops::CatalogService>,
        Arc<crate::limits_ops::LimitsOps>,
    ),
    (broker, emit, salt): (Arc<crate::bots_broker::Broker>, Arc<dyn Emit>, LateSalt),
) -> Option<Procs> {
    broker.bind_events(Events::new(emit, salt));
    let exe = brain_exe(std::env::var_os(BRAIN_ENV))?;
    let weak = Arc::downgrade(personal);
    broker.bind_tainted(Arc::new(move |organization: &str, bot: &str, marks| {
        weak.upgrade()
            .is_none_or(|p| p.mark_live_runs(organization, bot, marks))
    }));
    let procs = Procs::default();
    let prompts = layout.data_dir.join("bots").join("prompts");
    let asks = Arc::new(FirstAsks::default());
    let telling = |run: Run| telling_first_ask(run, asks.clone());
    let brain: Arc<dyn Spawner> = Arc::new(
        DelegateBrain::new(
            telling(process_run(exe.clone(), TURN_TIMEOUT_SECS + 60)),
            procs.clone(),
            prompts,
        )
        .with_gateway(own_exe())
        .with_turns(turn_sink(broker)),
    );
    crate::bots_reach::set_member_brain(Some(Arc::downgrade(&brain)));
    personal.bind_spawner(brain);
    let kill = procs.clone();
    personal.bind_killer(Arc::new(move |home: &std::path::Path| {
        kill.kill(&key_of(home))
    }));
    let judge_run = telling(process_run(
        exe.clone(),
        crate::bots_personal_judge::JUDGE_TIMEOUT_SECS + 60,
    ));
    let run = process_run(exe, POOL_TIMEOUT_SECS);
    let asked = (run.clone(), asks.clone());
    bind_judge(personal, layout, judge_run, asked, catalog.clone());
    personal.bind_holds(hold_sink(
        limits.clone(),
        Arc::new(crate::cluster_invite::now_ms),
    ));
    let holds_wired = HoldSource { limits };
    personal.bind_pool(Arc::new(move |role: &str, now_ms: i64| {
        let window = |tool: &str, model: &str| {
            catalog_tool(tool).and_then(|t| catalog.context_window(t, model))
        };
        let choices = pool_from(&run, role, (&asks, now_secs()), &window)?;
        Ok((choices, holds_wired.holds(now_ms as f64 / 1000.0)))
    }));
    Some(procs)
}

fn bind_judge(
    personal: &Arc<PersonalOps>,
    layout: &Layout,
    judge_run: Run,
    (pool_run, asks): (Run, Arc<FirstAsks>),
    catalog: Arc<crate::catalog_ops::CatalogService>,
) {
    let pool: crate::bots_personal_judge::Pool = Arc::new(move || {
        let window = |tool: &str, model: &str| {
            catalog_tool(tool).and_then(|t| catalog.context_window(t, model))
        };
        let role = crate::bots_personal_judge::JUDGE_ROLE;
        pool_from(&pool_run, role, (&asks, now_secs()), &window).unwrap_or_default()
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
        let Some(tool) = tool_of(tool).filter(|tool| !claims_account(tool.raw())) else {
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

pub fn close_open(inbox: &crate::inbox_ops::InboxOps, id: &str) {
    let open = notchling_engine::inbox::State::Open;
    if inbox.own_item(id).is_some_and(|item| item.state == open) {
        inbox.remove(id);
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
    let raised = inbox.clone();
    personal.bind_notify(Arc::new(move |n| {
        raised.raise(notice_item(&n), None);
    }));
    personal.bind_close(Arc::new(move |id: &str| close_open(&inbox, id)));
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
