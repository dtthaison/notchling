use super::*;
use crate::accounts::mask_email;
use crate::delegate::choice::{Room, Seen, Why, BUSY_AT, FULL_AT};
use crate::limits::text::{clock, Zone};
use crate::words::delegate as words;

pub struct Row {
    tool: String,
    model: String,
    effort: String,
    account: Option<(String, String)>,
    state: &'static str,
    reason: String,
    until: Option<f64>,
    room: Option<Room>,
}

pub struct Explained {
    role: String,
    shown: bool,
    in_use: bool,
    again: Again,
    rows: Vec<Row>,
}

impl Explained {
    pub fn only_shown(self) -> Explained {
        Explained {
            in_use: false,
            again: Again::default(),
            ..self
        }
    }
}

pub(super) fn clock_at(at: f64, now: f64) -> String {
    clock(at, now, Zone::LOCAL)
}

fn percent(value: f64) -> String {
    format!("{}", value.max(0.0).ceil() as i64)
}

pub fn why(why: Why, now: f64) -> String {
    match why {
        Why::OnlyOne => words::choice_why_only().to_string(),
        Why::ResetsFirst(at) => words::choice_why_resets(&clock_at(at, now)),
        Why::Cheaper => words::choice_why_cheaper().to_string(),
        Why::LeastUsed => words::choice_why_least_used().to_string(),
        Why::OtherMaker => words::choice_why_other_maker().to_string(),
        Why::NoOtherMaker => words::choice_why_no_other_maker().to_string(),
        Why::Marked => words::choice_why_marked().to_string(),
        Why::Known => words::choice_why_known().to_string(),
        Why::SparesMain => words::choice_why_spares_main().to_string(),
        Why::Borrowed(taken) if taken.needed > 0.0 && taken.chat > 0.0 => {
            words::choice_why_borrowed_both(&percent(taken.needed), &percent(taken.chat))
        }
        Why::Borrowed(taken) if taken.chat > 0.0 => {
            words::choice_why_borrowed_chat(&percent(taken.chat))
        }
        Why::Borrowed(taken) => words::choice_why_borrowed(&percent(taken.needed)),
    }
}

fn state(seen: Seen, now: f64) -> (&'static str, String, Option<f64>) {
    let plain = |name, text: &str| (name, text.to_string(), None);
    let timed = |name, text: String, until: Option<f64>| {
        let said = match until.filter(|at| *at > now) {
            Some(at) => words::choice_until(&text, &clock_at(at, now)),
            None => text,
        };
        (name, said, until)
    };
    match seen {
        Seen::Taken(reason) => ("taken", words::choice_taken(&why(reason, now)), None),
        Seen::Fits => plain("fits", words::choice_fits()),
        Seen::CannotDo => plain("cannotDo", words::choice_cannot_do()),
        Seen::WroteIt => plain("wroteIt", words::choice_wrote_it()),
        Seen::MayHaveWrittenIt => plain("mayHaveWrittenIt", words::choice_may_have_written()),
        Seen::Off => plain("off", words::choice_off()),
        Seen::SignedOut => plain("signedOut", words::choice_signed_out()),
        Seen::LimitHit(until) => timed("limitHit", words::choice_limit_hit().to_string(), until),
        Seen::Full(until) => timed("full", words::choice_full(&percent(FULL_AT)), until),
        Seen::Busy => ("busy", words::choice_busy(&percent(BUSY_AT)), None),
        Seen::Crowded => plain("crowded", words::choice_crowded()),
        Seen::NotKnown => plain("notKnown", words::choice_not_known()),
        Seen::TooBig => plain("tooBig", words::choice_too_big()),
        Seen::SessionShort(until) => timed(
            "sessionShort",
            words::choice_session_short().to_string(),
            until,
        ),
        Seen::WeekShort(until) => timed("weekShort", words::choice_week_short().to_string(), until),
        Seen::KeptBack {
            needed,
            chat,
            until,
        } => timed(
            "keptBack",
            words::choice_kept(&percent(needed), &percent(chat)),
            until,
        ),
    }
}

const SHOWN_ID: usize = 8;

pub(super) fn shown_account(account: &PoolAccount) -> (String, String) {
    let id = match account.id.contains('@') {
        true => mask_email(&account.id),
        false => account.id.chars().take(SHOWN_ID).collect(),
    };
    let label = match account.label.contains('@') {
        true => mask_email(&account.label),
        false if account.label == account.id => id.clone(),
        false => account.label.clone(),
    };
    (id, label)
}

pub(super) fn explain(
    role: &str,
    table: &Table,
    looked: &[Looked],
    again: Again,
    shown: bool,
    now: f64,
) -> Explained {
    let rows = looked
        .iter()
        .map(|one| {
            let (tool, account) = &table.accounts[one.seat];
            let offer = &table.places[one.seat].offers[one.offer];
            let (state, reason, until) = state(one.seen, now);
            Row {
                tool: tool.raw().to_string(),
                model: offer.model.clone(),
                effort: offer.effort.clone(),
                account: account.as_ref().map(shown_account),
                state,
                reason,
                until,
                room: one.room,
            }
        })
        .collect();
    Explained {
        role: role.to_string(),
        shown,
        in_use: true,
        again,
        rows,
    }
}

fn row_json(row: &Row) -> Value {
    let mut v = json!({
        "tool": row.tool,
        "model": row.model,
        "effort": row.effort,
        "state": row.state,
        "reason": row.reason,
    });
    if let Some((id, label)) = &row.account {
        v["account"] = id.clone().into();
        v["accountLabel"] = label.clone().into();
    }
    if let Some(until) = row.until {
        v["until"] = until.into();
    }
    if let Some(room) = &row.room {
        v["room"] = json!({
            "sessionLeft": room.session_left,
            "weekLeft": room.week_left,
            "needed": room.needed,
            "chat": room.chat,
            "spare": room.spare,
            "sessionCost": room.session_cost,
            "weekCost": room.week_cost,
        });
    }
    v
}

pub fn add_json(found: &Found, into: &mut Value) {
    let Some(explained) = &found.explained else {
        return;
    };
    if found.error.is_some() {
        let again = explained.again;
        for (name, at) in [("tryAgainAt", again.at), ("urgentFrom", again.urgent_from)] {
            if let Some(at) = at {
                into[name] = at.into();
            }
        }
        if let Some(since) = again.waiting_since {
            into["waitingSince"] = (since as i64).into();
        }
    }
    if explained.shown {
        into["candidates"] = explained.rows.iter().map(row_json).collect();
        into["choiceInUse"] = explained.in_use.into();
    }
}

pub fn lines(found: &Found) -> Vec<String> {
    let Some(explained) = found.explained.as_ref().filter(|e| e.shown) else {
        return Vec::new();
    };
    let title = match explained.in_use {
        true => words::choice_candidates(&explained.role),
        false => words::choice_candidates_only_shown(&explained.role),
    };
    let rows = explained.rows.iter().map(|row| {
        let what = [&row.tool, &row.model, &row.effort]
            .into_iter()
            .filter(|part| !part.is_empty())
            .cloned()
            .collect::<Vec<String>>()
            .join(" ");
        let said = match &row.account {
            Some((_, label)) => words::choice_candidate(&what, label, &row.reason),
            None => words::choice_candidate_alone(&what, &row.reason),
        };
        format!("  {said}")
    });
    std::iter::once(title).chain(rows).collect()
}
