use crate::acting_ops::{ActingOps, Room};
use crate::agent_runner::AgentHosts;
use crate::agy_ops::AgyOps;
use crate::codex_ops::CodexOps;
use crate::delegate_claude_pids::RealPids;
use crate::every_session::{EverySession, Running};
use crate::layout::Layout;
use crate::left_turns::{signal_process, ApartSources, Left, LeftTurns};
use crate::log_bus::wall_ms;
use crate::network_turns::{Follow, NetworkSources, NetworkTurns};
use crate::outbox_ops::{OutboxOps, SendArgs};
use crate::process_facts::booted_ms_if_starts_repeat;
use crate::restart_turns::{self, RestartTurns, Tell, TurnSources};
use crate::turn_failures::TurnFailures;
use std::sync::Arc;

pub fn running(codex: &Arc<CodexOps>, agy: &Arc<AgyOps>, hosts: &Arc<AgentHosts>) -> Running {
    let (codex, agy) = (Arc::downgrade(codex), Arc::downgrade(agy));
    let hosts = Arc::downgrade(hosts);
    Box::new(move || {
        let turns = [
            hosts.upgrade().map(|hosts| hosts.working()),
            agy.upgrade().map(|agy| agy.stoppable()),
            codex.upgrade().map(|codex| codex.working()),
        ];
        turns.into_iter().flatten().flatten().collect()
    })
}

pub fn keep_failures(codex: &CodexOps, agy: &AgyOps, every: &EverySession) {
    let failures = Arc::new(TurnFailures::default());
    codex.attach_failures(failures.clone());
    agy.attach_failures(failures.clone());
    every.attach_failures(failures);
}

fn turn_sources(
    layout: &Layout,
    codex: &Arc<CodexOps>,
    agy: &Arc<AgyOps>,
    hosts: &Arc<AgentHosts>,
    outbox: &Arc<OutboxOps>,
    acting: &Arc<ActingOps>,
    room: &Arc<dyn Room>,
) -> TurnSources {
    let (codex, agy, all) = (codex.clone(), agy.clone(), hosts.clone());
    let (hosted, open_hosts, outbox) = (hosts.clone(), hosts.clone(), outbox.clone());
    let (busy_codex, busy_agy, busy_hosts) = (codex.clone(), agy.clone(), hosts.clone());
    let (acting, room) = (acting.clone(), room.clone());
    TurnSources {
        enabled: restart_turns::setting(layout),
        can_act: Box::new(move || acting.is_on() && room.can_answer()),
        ended_with_us: Box::new(move || hosted.working()),
        working: Box::new(move || {
            let mut turns = all.working();
            turns.extend(agy.working());
            turns.extend(codex.working());
            turns
        }),
        busy: Box::new(move |row| {
            busy_hosts.busy_turn(row) || busy_agy.busy_turn(row) || busy_codex.busy_turn(row)
        }),
        send: Box::new(move |session, text| {
            let open = open_hosts.is_open(session);
            let options = match restart_turns::tell(outbox.ahead(session), session, open) {
                Tell::Now => None,
                Tell::PastTheQueue => Some(serde_json::json!({"delivery": "steer"})),
                Tell::NotNeeded => return Ok(false),
                Tell::Later => return Err("A message before it waits for the user.".into()),
            };
            let message = SendArgs {
                id: session.to_string(),
                text: text.to_string(),
                clear_box: false,
                options,
                via: notchling_engine::outbox::Via::Agent,
            };
            outbox.send(&message).map(|_| true).map_err(|e| e.message)
        }),
    }
}

fn apart_sources(codex: &Arc<CodexOps>, agy: &Arc<AgyOps>) -> ApartSources {
    let held = Arc::new(LeftTurns::default());
    codex.attach_left(held.clone());
    agy.attach_left(held.clone());
    let (codex_now, agy_now) = (codex.clone(), agy.clone());
    let (codex, agy) = (codex.clone(), agy.clone());
    ApartSources {
        working: Box::new(move || {
            let mut turns = codex_now.processes();
            turns.extend(agy_now.processes());
            turns
        }),
        look: Box::new(move |row, since_ms, alive| {
            let left = codex.left_turn(row, since_ms, alive);
            left.or_else(|| agy.left_turn(row, since_ms, alive))
                .unwrap_or(Left::Ended)
        }),
        pids: Arc::new(RealPids),
        signal: Box::new(signal_process),
        held,
        booted_ms: booted_ms_if_starts_repeat(),
    }
}

fn after_network(
    layout: &Layout,
    codex: &Arc<CodexOps>,
    agy: &Arc<AgyOps>,
    turns: TurnSources,
) -> Arc<NetworkTurns> {
    let (codex, agy) = (codex.clone(), agy.clone());
    let enabled = crate::wake_loop::network_enabled(layout.data_dir.join("settings.json"));
    Arc::new(NetworkTurns::new(NetworkSources {
        connected: Box::new(crate::wake_loop::has_route),
        mark: Box::new(move |row| codex.mark(row).or_else(|| agy.mark(row))),
        turns: TurnSources {
            enabled: Box::new(enabled),
            ..turns
        },
    }))
}

pub fn build(
    layout: &Layout,
    codex: &Arc<CodexOps>,
    agy: &Arc<AgyOps>,
    hosts: &Arc<AgentHosts>,
    outbox: &Arc<OutboxOps>,
    acting: &Arc<ActingOps>,
    room: &Arc<dyn Room>,
) -> (Arc<RestartTurns>, Arc<NetworkTurns>) {
    let sources = || turn_sources(layout, codex, agy, hosts, outbox, acting, room);
    let after_restart = Arc::new(
        RestartTurns::open(&layout.data_dir, sources()).with_apart(apart_sources(codex, agy)),
    );
    after_restart.left_running().attach(&after_restart);
    let turns = Arc::downgrade(&after_restart);
    outbox.on_user_message(Arc::new(move |row| {
        if let Some(turns) = turns.upgrade() {
            turns.user_said(row);
        }
    }));
    let after_network = after_network(layout, codex, agy, sources());
    let heard = Arc::downgrade(&after_network);
    let follow: Follow = Arc::new(move |row, turn| {
        if let Some(heard) = heard.upgrade() {
            heard.heard(row, turn, wall_ms());
        }
    });
    codex.follow_turns(follow.clone());
    agy.follow_turns(follow);
    (after_restart, after_network)
}
