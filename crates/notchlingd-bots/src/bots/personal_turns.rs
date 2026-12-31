use notchling_local_api::{ApiError, ErrorCode};
use notchling_locale as t;
use notchling_work::bots::personal::brain::{self, BrainPick, Choice, Move};
use notchling_work::bots::personal::def::Definition;
use notchling_work::bots::personal::episodes::Episodes;
use notchling_work::bots::personal::journal;
use notchling_work::bots::personal::session::SessionPlan;
use notchling_work::bots::personal::turns::{BrainEvent, Spawner, Turn, TurnRequest, TurnState};
use notchling_work::bots::personal::BotHome;
use serde_json::json;

use super::{HoldSink, PersonalOps, Pooled, Shared};
use crate::bots_ops::Clock;
use crate::reads_ops::mask_email;

const SIGNED_OUT: &str = "signed_out";
const SHORT_NAME: usize = 13;

fn short_name(account: &str) -> String {
    let masked = mask_email(account);
    if !masked.is_empty() {
        return masked;
    }
    let mut rest = account.chars();
    let short: String = rest.by_ref().take(SHORT_NAME).collect();
    match rest.next() {
        Some(_) => format!("{short}…"),
        None => short,
    }
}

fn is_signed_out(end: &BrainEvent) -> bool {
    matches!(end, BrainEvent::Refused { reason } if reason == SIGNED_OUT)
}

fn signed_out(refused: &[(Choice, BrainEvent)]) -> Vec<String> {
    refused
        .iter()
        .filter(|(_, end)| is_signed_out(end))
        .map(|(pick, _)| short_name(&pick.account))
        .collect()
}

pub(super) fn refusal_line((pick, end): &(Choice, BrainEvent)) -> String {
    let account = short_name(&pick.account);
    if is_signed_out(end) {
        t::delegate::seat_signed_out(&account)
    } else {
        t::delegate::seat_unavailable(&account)
    }
}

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
    (turn, spare): (&Turn, &[Choice]),
    clock: &Clock,
    marks: &dyn Fn(&[Turn]) -> Vec<String>,
) {
    note(home, turn, "started", "", clock());
    run_turn(conv, spawner, (home, bot), (turn, spare), clock);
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
    c: &notchling_work::bots::personal::turns::Conversation,
    turn: &Turn,
) -> String {
    let chat = c.chat_of(turn);
    let threads = notchling_work::bots::personal::threads::Threads::new(home);
    let marks = threads.marks(&chat);
    let _ = notchling_work::bots::personal::recall::Recall::new(home).note_read(
        &turn.id,
        &marks,
        turn.started,
    );
    threads.frame(&chat)
}

fn asked(conv: &Shared, home: &BotHome, turn: &Turn) -> Option<(String, Option<String>)> {
    let mut c = conv.lock().ok()?;
    c.get(&turn.id).filter(|t| t.state == TurnState::Running)?;
    let window = turn.pick.as_ref().and_then(|p| p.window);
    Some(match c.plan_in(turn, window) {
        SessionPlan::Resume(s) => (turn.sent.clone(), Some(s)),
        SessionPlan::Fresh => (format!("{}{}", notes(home, &c, turn), turn.sent), None),
        SessionPlan::Rebuild { prompt, note, .. } => {
            let _ = c.mark(&turn.id, note);
            (format!("{}{prompt}", notes(home, &c, turn)), None)
        }
    })
}

fn run_turn(
    conv: &Shared,
    spawner: &dyn Spawner,
    (home, bot): (&BotHome, &str),
    (turn, spare): (&Turn, &[Choice]),
    clock: &Clock,
) {
    let mut turn = turn.clone();
    let mut spare = spare.iter();
    let mut refused: Vec<(Choice, BrainEvent)> = Vec::new();
    let mut run = loop {
        let Some((prompt, resume)) = asked(conv, home, &turn) else {
            return;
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
        let run = match spawner.start(&req) {
            Ok(r) => r,
            Err(_) => {
                if let Ok(mut c) = conv.lock() {
                    let _ = c.fail(&turn.id, "brain_unavailable", clock());
                }
                return;
            }
        };
        let (Some(pick), Some(end)) = (turn.pick.clone(), run.refused()) else {
            break run;
        };
        refused.push((pick, end));
        let Ok(mut c) = conv.lock() else {
            return;
        };
        if let Some(next) = spare.next() {
            let Ok(passed) = c.pass_on(&turn.id, next) else {
                return;
            };
            turn = passed;
            continue;
        }
        if let Some((pick, end)) = brain::settled(&refused) {
            if turn.pick.as_ref() != Some(pick) {
                let _ = c.pass_on(&turn.id, pick);
            }
            let out = signed_out(&refused);
            if matches!(end, BrainEvent::Limit { .. }) && !out.is_empty() {
                let _ = c.set_signed_out(&turn.id, out);
            }
            let _ = c.feed(&turn.id, end.clone(), clock());
        }
        return;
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

#[derive(Default)]
pub(super) struct Picked {
    pub first: Option<(Choice, Move)>,
    pub spare: Vec<Choice>,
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
    ) -> Result<Picked, ApiError> {
        let Some((all, holds)) = pooled else {
            return Ok(Picked::default());
        };
        let all = brain::narrow(all, &def.brain);
        match brain::pick(&all, holds, last, now) {
            BrainPick::Use { choice, moved } => Ok(Picked {
                spare: brain::spare(&all, holds, &choice, now),
                first: Some((*choice, *moved)),
            }),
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

#[cfg(test)]
#[path = "personal_pins_tests.rs"]
pub(super) mod pins_tests;

#[cfg(all(test, unix))]
#[path = "personal_taint_tests.rs"]
mod taint_tests;
