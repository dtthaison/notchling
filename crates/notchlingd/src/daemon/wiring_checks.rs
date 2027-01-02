use crate::checks_gate::GateLink;
use crate::checks_ops::ChecksOps;
use crate::daemon_wiring::{Ops, Wired};
use crate::every_session::EverySession;
use crate::layout::Layout;
use notchling_engine::cost::ledger::GuardSink;
use std::sync::Arc;

impl Wired {
    pub(crate) fn checks_for(&self, layout: &Layout) -> Arc<ChecksOps> {
        let checks = ChecksOps::for_layout(layout);
        if let Some(programs) = self.programs.get() {
            checks.link_programs(programs.clone());
        }
        let acting = self.acting.clone();
        let peer = self.acting.clone();
        checks.link_gate(GateLink {
            acting: Arc::new(move || acting.is_on()),
            peer: Arc::new(move |pid, session| peer.started_by_session(pid, session)),
        });
        checks.link_inbox(self.inbox.clone());
        self.hosts
            .runner
            .link_turn_gate(Arc::new(crate::checks_agent_gate::AgentGate {
                checks: Arc::downgrade(&checks),
                wait: crate::checks_gate::GATE_WAIT,
            }));
        if !layout.fixture {
            let cluster = self.switches.cluster.clone();
            let acting = self.acting.clone();
            checks.link_nightly(crate::checks_nightly::Runtime {
                enabled: Arc::new(move || cluster.is_on() && acting.is_on()),
                http: Arc::new(notchling_engine::providers::http_real::TlsHttp),
                fleet: Arc::new(crate::checks_nightly::remote::Live {
                    admin: self.cluster_asks_for(layout).admin.clone(),
                    dispatch: self.cluster.dispatch.clone(),
                    peers: self.cluster.check_peers.clone(),
                }),
            });
        }
        if !layout.fixture {
            checks.link_pulls(Arc::new(crate::checks_upgrades::pull::BotPulls {
                make: crate::daemon_wiring_bots::pull_maker(self, layout),
            }));
        }
        checks.link_claude_settings(layout.claude_dir.join("settings.json"));
        checks.link_tree(std::sync::Arc::new(crate::checks_gate_run::git_tree));
        checks.link_busy(Arc::new(crate::checks_gate_run::machine_busy));
        let settings_file = layout.data_dir.join("settings.json");
        checks.link_cargo_limit(Arc::new(move || {
            notchling_engine::settings::Settings::open(&settings_file)
                .ok()
                .and_then(|s| s.get_i64(notchling_engine::settings::keys::CARGO_JOBS_AT_ONCE))
                .map_or(
                    crate::checks_gate::cargo_queue::DEFAULT_JOBS,
                    crate::checks_gate::cargo_queue::clamp_jobs,
                )
        }));
        let every = Arc::downgrade(&self.every);
        checks.link_alive(Arc::new(move |session| {
            let Some(every) = every.upgrade() else {
                return true;
            };
            let agents = every.agents(now_ms());
            let tail = format!(":{session}");
            agents.is_empty()
                || agents.iter().any(|a| {
                    a.id == session
                        || a.id.ends_with(&tail)
                        || a.resume_session_id.as_deref() == Some(session)
                })
        }));
        checks.link_board(self.bridge.gate_board());
        checks.link_room(self.acting.room.clone());
        let claude = crate::delegate_claude_seat::masked_call_of(self.limits.clone());
        let builder = Arc::new(
            crate::cluster_dispatch_delegate::RealDelegate::new(layout).with_account(claude),
        );
        let _ = self.checks_builder.set(builder.clone());
        checks.link_builder(
            builder,
            Arc::new(crate::checks_mistakes_build::GitWorktrees),
            Arc::new(crate::checks_mistakes_build::PoolPicker::new(
                layout,
                crate::delegate_cli::folders(
                    layout,
                    &notchling_platform::paths::home().unwrap_or_else(|| layout.home()),
                    std::env::var("PATH").unwrap_or_default(),
                    std::env::var_os("CODEX_HOME").as_deref(),
                ),
            )),
        );
        let _ = self.checks.set(checks.clone());
        let weak_checks = Arc::downgrade(&checks);
        self.acting.acting_switch().watch(Arc::new(move |on| {
            if on {
                if let Some(checks) = weak_checks.upgrade() {
                    checks.spawn_resume_setup_queues();
                }
            }
        }));
        let every = Arc::downgrade(&self.every);
        let acting = Arc::downgrade(&self.acting);
        crate::checks_corrections::spawn_scan(
            Arc::downgrade(&checks),
            Arc::new(crate::checks_corrections::DelegateClassifier::new(
                Arc::new(crate::cluster_dispatch_delegate::RealDelegate::new(layout)),
                Arc::new(crate::checks_mistakes_build::PoolPicker::new(
                    layout,
                    crate::delegate_cli::folders(
                        layout,
                        &notchling_platform::paths::home().unwrap_or_else(|| layout.home()),
                        std::env::var("PATH").unwrap_or_default(),
                        std::env::var_os("CODEX_HOME").as_deref(),
                    ),
                )),
                &layout.data_dir,
            )),
            Arc::new(move || {
                every
                    .upgrade()
                    .map(|e| e.agents(now_ms()))
                    .unwrap_or_default()
            }),
            Arc::new(move || acting.upgrade().is_some_and(|a| a.is_on())),
        );
        let weak = Arc::downgrade(&checks);
        let _ = std::thread::Builder::new()
            .name("checks-mistakes-sweep".to_string())
            .spawn(move || loop {
                std::thread::sleep(crate::checks_mistakes::SWEEP_EVERY);
                match weak.upgrade() {
                    Some(checks) => checks.sweep_all(),
                    None => return,
                }
            });
        let outbox = self.outbox.clone();
        checks.link_feed(Arc::new(move |row, text| {
            outbox
                .send(&crate::outbox_ops::SendArgs {
                    id: row.to_string(),
                    text: text.to_string(),
                    clear_box: false,
                    options: None,
                    via: notchling_engine::outbox::Via::Agent,
                })
                .map(|_| ())
                .map_err(|e| e.message)
        }));
        let every = self.every.clone();
        checks.link_idle(Arc::new(move |row| {
            let Some(tool) = crate::every_session::tool_of(row) else {
                return false;
            };
            every.agents_now(tool, now_ms()).iter().any(|a| {
                a.id == row && a.group == notchling_engine::sessions::AgentGroup::Completed
            })
        }));
        let every = self.every.clone();
        let acting = self.acting.clone();
        let agy = layout.antigravity_dir();
        checks.link_turn_tokens(Arc::new(move |row, kind, since| {
            let agents = if notchling_work::checks::turn_end::TurnTool::of(row).is_some() {
                every.agents(now_ms())
            } else {
                acting.agents_now()
            };
            crate::checks_turn_end::usage::tokens(&agents, &agy, row, kind, since)
        }));
        let every = Arc::downgrade(&self.every);
        let acting = Arc::downgrade(&self.acting);
        crate::checks_turn_end::spawn_watch(
            Arc::downgrade(&checks),
            Arc::new(move || {
                every
                    .upgrade()
                    .map(|e| e.agents(now_ms()))
                    .unwrap_or_default()
            }),
            Arc::new(move || acting.upgrade().map(|a| a.agents_now()).unwrap_or_default()),
        );
        let eval_checks = Arc::downgrade(&checks);
        self.awake.add_own_runs(Box::new(move || {
            eval_checks.upgrade().map_or(0, |c| c.evals_running())
        }));
        self.awake
            .add_own_runs(Box::new(notchling_engine::delegate::command::running));
        checks
    }
}

pub(crate) fn guard_sink(layout: &Layout, every: &Arc<EverySession>) -> GuardSink {
    let data_dir = layout.data_dir.clone();
    let every = Arc::downgrade(every);
    Arc::new(move |rows| {
        let snapshot: std::cell::OnceCell<Option<Vec<_>>> = std::cell::OnceCell::new();
        crate::checks_mistakes::note_guard(&data_dir, rows, &|session| {
            let agents = snapshot
                .get_or_init(|| every.upgrade().map(|e| e.agents(now_ms())))
                .as_ref()?;
            let tail = format!(":{session}");
            agents
                .iter()
                .find(|a| {
                    a.id == session
                        || a.id.ends_with(&tail)
                        || a.resume_session_id.as_deref() == Some(session)
                })
                .map(|a| a.cwd.clone())
                .filter(|cwd| !cwd.is_empty())
        });
    })
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn wire(ops: Ops, consent: Arc<crate::consent_ops::ConsentOps>, checks: Arc<ChecksOps>) -> Ops {
    let asks = crate::checks_asks::ChecksAsks::new(consent, checks.clone());
    ops.with_group(checks)
        .with_group(asks.clone())
        .with_cited(asks)
}

#[cfg(test)]
#[path = "wiring_checks_tests.rs"]
mod tests;
