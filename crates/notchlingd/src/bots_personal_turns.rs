use notchling_engine::bots::personal::brain::Move;
use notchling_engine::bots::personal::journal;
use notchling_engine::bots::personal::session::{SessionPlan, REBUILD_BUDGET, REBUILT_NOTE};
use notchling_engine::bots::personal::turns::{Spawner, Turn, TurnRequest, TurnState};
use notchling_engine::bots::personal::BotHome;

use super::{HoldSink, Shared};
use crate::bots_ops::Clock;

pub(super) fn moved_of(m: &Move) -> Option<(String, Option<i64>)> {
    match m {
        Move::Stay => None,
        Move::Took { held, until } => Some((held.key(), Some(*until))),
        Move::Back => Some((String::new(), None)),
    }
}

fn note(home: &BotHome, turn: &Turn, step: &str, label: &str, at: i64) {
    let _ = journal::append(
        home,
        &journal::Step {
            at,
            run: turn.id.clone(),
            trigger: "message".into(),
            step: step.into(),
            label: label.into(),
        },
    );
}

pub(super) fn report_hold(conv: &Shared, id: &str, sink: Option<&HoldSink>) {
    let Some(sink) = sink else {
        return;
    };
    let end = conv.lock().ok().and_then(|c| c.get(id).cloned());
    if let Some(t) = end.filter(|t| t.reason.as_deref() == Some("limit")) {
        if let Some(b) = &t.brain {
            sink(b, t.reset_at);
        }
    }
}

pub(super) fn drive(
    conv: &Shared,
    spawner: &dyn Spawner,
    home: &BotHome,
    bot: &str,
    turn: &Turn,
    clock: &Clock,
) {
    note(home, turn, "started", "", clock());
    run_turn(conv, spawner, home, bot, turn, clock);
    let end = conv.lock().ok().and_then(|c| c.get(&turn.id).cloned());
    if let Some(t) = end {
        let state = serde_json::to_value(t.state)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default();
        note(
            home,
            turn,
            &state,
            t.reason.as_deref().unwrap_or(""),
            clock(),
        );
    }
}

fn run_turn(
    conv: &Shared,
    spawner: &dyn Spawner,
    home: &BotHome,
    bot: &str,
    turn: &Turn,
    clock: &Clock,
) {
    let (prompt, resume) = match conv.lock() {
        Ok(mut c)
            if c.get(&turn.id)
                .is_some_and(|t| t.state == TurnState::Running) =>
        {
            match c.plan(turn, REBUILD_BUDGET) {
                SessionPlan::Resume(s) => (turn.sent.clone(), Some(s)),
                SessionPlan::Fresh => (turn.sent.clone(), None),
                SessionPlan::Rebuild { prompt, .. } => {
                    let _ = c.mark(&turn.id, REBUILT_NOTE);
                    (prompt, None)
                }
            }
        }
        _ => return,
    };
    let req = TurnRequest {
        bot,
        home: home.root(),
        prompt: &prompt,
        resume: resume.as_deref(),
        config_hash: &turn.config_hash,
        brain: turn.brain.as_deref(),
    };
    let mut run = match spawner.start(&req) {
        Ok(r) => r,
        Err(_) => {
            if let Ok(mut c) = conv.lock() {
                let _ = c.fail(&turn.id, "brain_unavailable", clock());
            }
            return;
        }
    };
    while let Some(event) = run.next() {
        let Ok(mut c) = conv.lock() else {
            return;
        };
        match c.feed(&turn.id, event, clock()) {
            Ok(t) if t.state == TurnState::Running => {}
            _ => return,
        }
    }
    if let Ok(mut c) = conv.lock() {
        let _ = c.fail(&turn.id, "brain_exited", clock());
    }
}
