use notchling_engine::limits::text::{self, Zone};
use notchling_local_api::{ApiError, ErrorCode};
use notchling_locale as t;
use notchling_work::bots::personal::brain::{self, BrainPick, Choice, Move};
use notchling_work::bots::personal::core_notes::{with_notes, CoreNotes};
use notchling_work::bots::personal::def::Definition;
use notchling_work::bots::personal::episodes::Episodes;
use notchling_work::bots::personal::gateway::has_gate;
use notchling_work::bots::personal::journal;
use notchling_work::bots::personal::media::given::TurnFiles;
use notchling_work::bots::personal::media::MediaError;
use notchling_work::bots::personal::session::SessionPlan;
use notchling_work::bots::personal::session_marks::MarkKey;
use notchling_work::bots::personal::taint::{RunMarks, GUARD_UNSAVED, GUARD_UNSET};
use notchling_work::bots::personal::turns::{
    BrainEvent, RunGuard, Spawner, Turn, TurnRequest, TurnState,
};
use notchling_work::bots::personal::BotHome;
use serde_json::json;

use self::guard::Guard;
use super::{sha256_hex, HoldSink, PersonalOps, Pooled, Shared};
use crate::bots_ops::Clock;
use crate::bots_reach::MARKS_UNKNOWN;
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

fn clock_text(at: i64, now: i64) -> String {
    text::clock(at as f64 / 1000.0, now as f64 / 1000.0, Zone::LOCAL)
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

pub(super) struct Own<'a> {
    pub home: &'a BotHome,
    pub guard: &'a Guard,
    pub notes: &'a CoreNotes,
    pub files: Result<TurnFiles, MediaError>,
}

pub(super) fn drive(
    conv: &Shared,
    spawner: &dyn Spawner,
    own: &Own<'_>,
    (turn, spare): (&Turn, &[Choice]),
    clock: &Clock,
    marks: &dyn Fn(&[Turn]) -> Vec<String>,
) {
    let home = own.home;
    note(home, turn, "started", "", clock());
    run_turn(conv, spawner, own, (turn, spare), clock);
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

fn thread_notes(
    home: &BotHome,
    c: &notchling_work::bots::personal::turns::Conversation,
    turn: &Turn,
) -> (String, RunMarks) {
    let chat = c.chat_of(turn);
    let threads = notchling_work::bots::personal::threads::Threads::new(home);
    let marks = threads.marks(&chat);
    let _ = notchling_work::bots::personal::recall::Recall::new(home).note_read(
        &turn.id,
        &marks,
        turn.started,
    );
    (threads.frame(&chat), RunMarks::from_marks(&marks))
}

struct Asked {
    prompt: String,
    resume: Option<String>,
    from: Vec<MarkKey>,
    notes: RunMarks,
}

fn asked(
    conv: &Shared,
    (own, files): (&Own<'_>, &TurnFiles),
    turn: &Turn,
    afresh: bool,
) -> Option<Asked> {
    let mut c = conv.lock().ok()?;
    c.get(&turn.id).filter(|t| t.state == TurnState::Running)?;
    let window = turn.pick.as_ref().and_then(|p| p.window);
    let plan = if afresh {
        c.plan_afresh(turn, window)
    } else {
        c.plan_in(turn, window)
    };
    let prompt = match plan {
        SessionPlan::Resume(s) => {
            return Some(Asked {
                prompt: format!("{}{}", turn.sent, files.lines()),
                from: c.carried(turn, Some(&s)),
                resume: Some(s),
                notes: files.marks(),
            })
        }
        SessionPlan::Fresh => turn.sent.clone(),
        SessionPlan::Rebuild { prompt, note, .. } => {
            let _ = c.mark(&turn.id, note);
            prompt
        }
    };
    let (core, core_marks) = own.notes.given(!guard::has_no_gate(turn.pick.as_ref()));
    let (thread, thread_marks) = thread_notes(own.home, &c, turn);
    let prompt = with_notes(&format!("{core}{thread}"), &prompt);
    Some(Asked {
        prompt: format!("{prompt}{}", files.lines()),
        resume: None,
        from: c.carried(turn, None),
        notes: core_marks.and(thread_marks).and(files.marks()),
    })
}

fn is_running(conv: &Shared, id: &str) -> bool {
    conv.lock()
        .is_ok_and(|c| c.get(id).is_some_and(|t| t.state == TurnState::Running))
}

fn fail(conv: &Shared, turn: &Turn, reason: &str, at: i64) {
    if let Ok(mut c) = conv.lock() {
        let _ = c.fail(&turn.id, reason, at);
    }
}

fn run_turn(
    conv: &Shared,
    spawner: &dyn Spawner,
    own: &Own<'_>,
    (turn, spare): (&Turn, &[Choice]),
    clock: &Clock,
) {
    let (home, guard) = (own.home, own.guard);
    let files = match &own.files {
        Ok(files) => files,
        Err(e) => return fail(conv, turn, e.code(), clock()),
    };
    let mut turn = turn.clone();
    let log = conv.lock().ok().map(|c| c.logged(&turn.id));
    if let Some(log) = log {
        guard.tidy(&log, &turn.id);
    }
    let mut spare = spare.iter();
    let mut refused: Vec<(Choice, BrainEvent)> = Vec::new();
    let mut afresh = false;
    let (mut run, resumed) = loop {
        let Some(asked) = asked(conv, (own, files), &turn, afresh) else {
            return;
        };
        let resume = asked.resume.as_deref();
        let Ok(marks) = guard.start(&turn, (&asked.from, asked.notes), resume) else {
            return fail(conv, &turn, GUARD_UNSAVED, clock());
        };
        let req = TurnRequest {
            bot: home.bot(),
            home: home.root(),
            prompt: &asked.prompt,
            resume,
            config_hash: &turn.config_hash,
            pick: turn.pick.as_ref(),
            owner: turn.initiator.is_none(),
            guard: RunGuard {
                turn: Some(&turn.id),
                marks,
            },
        };
        let run = match guard::begin(spawner, &req) {
            Ok(r) => r,
            Err(why) if why == MARKS_UNKNOWN && !afresh => {
                afresh = true;
                continue;
            }
            Err(why) if why == GUARD_UNSAVED || why == GUARD_UNSET => {
                return fail(conv, &turn, &why, clock());
            }
            Err(_) => return fail(conv, &turn, "brain_unavailable", clock()),
        };
        let (Some(pick), Some(end)) = (turn.pick.clone(), run.refused()) else {
            break (run, asked.resume);
        };
        guard.not_taken(&turn.id);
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
    let mut answered = false;
    while let Some(event) = run.next() {
        if let BrainEvent::Marks(marks) = event {
            if guard.told(&turn, resumed.as_deref(), marks).is_err() {
                return fail(conv, &turn, GUARD_UNSAVED, clock());
            }
            continue;
        }
        if !std::mem::replace(&mut answered, true)
            && event != BrainEvent::Lost
            && is_running(conv, &turn.id)
        {
            guard.is_back(&turn.id, resumed.as_deref());
        }
        if let BrainEvent::Accepted { session: Some(s) } = &event {
            guard.opened(&turn.id, s);
        }
        let Ok(mut c) = conv.lock() else {
            return;
        };
        match c.feed(&turn.id, event, clock()) {
            Ok(t) if t.state == TurnState::Running => {}
            _ => return,
        }
    }
    fail(conv, &turn, "brain_exited", clock());
}

#[derive(Default)]
pub(super) struct Picked {
    pub first: Option<(Choice, Move)>,
    pub spare: Vec<Choice>,
}

pub(super) fn question_of(home: &BotHome, text: &str) -> String {
    let asked = sha256_hex(text.as_bytes());
    format!("question {} {asked}", home.root().display())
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
        (private, now): (bool, i64),
    ) -> Result<Picked, ApiError> {
        let Some((all, holds)) = pooled else {
            return Ok(Picked::default());
        };
        let mut all = brain::narrow(all, &def.brain);
        let private = private && all.iter().any(|pick| has_gate(&pick.tool));
        if private {
            all.retain(|pick| has_gate(&pick.tool));
        }
        let held = |until: i64| match private {
            true => t::bots::assistant_brain_held_private(&clock_text(until, now)),
            false => t::bots::assistant_brain_held().to_string(),
        };
        match brain::pick(&all, holds, last, now) {
            BrainPick::Use { choice, moved } => Ok(Picked {
                spare: brain::spare(&all, holds, &choice, now),
                first: Some((*choice, *moved)),
            }),
            BrainPick::Wait { until } => Err(ApiError::new(ErrorCode::Forbidden, held(until))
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

#[path = "personal_guard.rs"]
pub(super) mod guard;

#[cfg(test)]
#[path = "personal_pins_tests.rs"]
pub(super) mod pins_tests;

#[cfg(all(test, unix))]
#[path = "personal_taint_tests.rs"]
mod taint_tests;
