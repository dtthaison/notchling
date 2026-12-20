use notchling_engine::bots::personal::brain::{self, BrainPick, Choice, Move};
use notchling_engine::bots::personal::def::Definition;
use notchling_engine::bots::personal::episodes::Episodes;
use notchling_engine::bots::personal::journal;
use notchling_engine::bots::personal::session::SessionPlan;
use notchling_engine::bots::personal::turns::{Spawner, Turn, TurnRequest, TurnState};
use notchling_engine::bots::personal::BotHome;
use notchling_local_api::{ApiError, ErrorCode};
use notchling_locale as t;
use serde_json::json;

use super::{HoldSink, PersonalOps, Pooled, Shared};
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
    (home, bot): (&BotHome, &str),
    turn: &Turn,
    clock: &Clock,
    marks: &dyn Fn(&[Turn]) -> Vec<String>,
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
    if let Ok(c) = conv.lock() {
        let _ = Episodes::new(home).record_ended(&c, marks, clock());
    }
}

fn notes(
    home: &BotHome,
    c: &notchling_engine::bots::personal::turns::Conversation,
    turn: &Turn,
) -> String {
    let chat = c.chat_of(turn);
    let threads = notchling_engine::bots::personal::threads::Threads::new(home);
    let marks = threads.marks(&chat);
    let _ = notchling_engine::bots::personal::recall::Recall::new(home).note_read(
        &turn.id,
        &marks,
        turn.started,
    );
    threads.frame(&chat)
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
            match c.plan_in(turn, turn.pick.as_ref().and_then(|p| p.window)) {
                SessionPlan::Resume(s) => (turn.sent.clone(), Some(s)),
                SessionPlan::Fresh => (format!("{}{}", notes(home, &c, turn), turn.sent), None),
                SessionPlan::Rebuild { prompt, note, .. } => {
                    let _ = c.mark(&turn.id, note);
                    (format!("{}{prompt}", notes(home, &c, turn)), None)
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
        pick: turn.pick.as_ref(),
        owner: turn.initiator.is_none(),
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

impl PersonalOps {
    pub(super) fn pool_for(&self, def: &Definition, now: i64) -> Result<Option<Pooled>, ApiError> {
        let Some(pool) = self.pool.get() else {
            return Ok(None);
        };
        pool(&def.brain.role, now).map(Some).map_err(|why| {
            ApiError::new(ErrorCode::Forbidden, t::bots::assistant_brain_unavailable())
                .with_reason("brain_unavailable")
                .with_field("error", json!(why))
        })
    }

    pub(super) fn brain_for(
        &self,
        def: &Definition,
        pooled: Option<&Pooled>,
        last: Option<&str>,
        now: i64,
    ) -> Result<Option<(Choice, Move)>, ApiError> {
        let Some((all, holds)) = pooled else {
            return Ok(None);
        };
        match brain::pick(&brain::narrow(all, &def.brain), holds, last, now) {
            BrainPick::Use { choice, moved } => Ok(Some((*choice, *moved))),
            BrainPick::Wait { until } => Err(ApiError::new(
                ErrorCode::Forbidden,
                t::bots::assistant_brain_held(),
            )
            .with_reason("brain_held")
            .with_field("resetAt", json!(until))),
            BrainPick::NoBrain => Err(ApiError::new(
                ErrorCode::Forbidden,
                t::bots::assistant_no_brain(),
            )
            .with_reason("no_brain")),
        }
    }
}
