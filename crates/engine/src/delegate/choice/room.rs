use super::{Amount, Job, Kept, Seat, Seen, Usual, Window, BUSY_AT, DAY, FRESH_SOON, FULL_AT};

const WHOLE: f64 = 100.0;
const WEEK_DAYS: f64 = 7.0;
const SESSION_DAYS: f64 = 5.0 / 24.0;
const ROUNDING: f64 = 1e-6;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Room {
    pub session_left: Option<f64>,
    pub week_left: Option<f64>,
    pub needed: f64,
    pub chat: f64,
    pub spare: Option<f64>,
    pub session_cost: f64,
    pub week_cost: f64,
}

#[derive(Clone, Copy)]
struct Open {
    window: Window,
    left: f64,
    full: bool,
    days: f64,
}

fn current(window: Window, now: f64) -> Window {
    match window.resets_at {
        Some(at) if at <= now => Window {
            used: 0.0,
            resets_at: None,
            ..window
        },
        _ => window,
    }
}

fn open(window: Window, held: Amount, fresh: bool, whole_days: f64, now: f64) -> Open {
    let window = current(window, now);
    let used = if fresh { 0.0 } else { window.used };
    Open {
        window,
        left: WHOLE - used - window.share(held),
        full: used >= FULL_AT,
        days: window.resets_at.map_or(whole_days, |at| (at - now) / DAY),
    }
}

fn about_to_reset(window: Window, now: f64) -> bool {
    window.used < WHOLE
        && window
            .resets_at
            .is_some_and(|at| at > now && at - now <= FRESH_SOON)
}

fn kept(kept: Kept, open: &Open) -> f64 {
    match kept {
        Kept::Nothing => 0.0,
        Kept::Share(percent) => percent,
        Kept::Daily { usual, busy } => {
            let window = open.window;
            window.share(usual) * (open.days - 1.0).max(0.0)
                + window.share(busy) * open.days.clamp(0.0, 1.0)
        }
    }
}

pub(super) fn week_reset(seat: &Seat, now: f64) -> Option<f64> {
    seat.week.and_then(|week| current(week, now).resets_at)
}

pub(super) fn used(seat: &Seat, now: f64) -> Option<f64> {
    seat.session
        .into_iter()
        .chain(seat.week)
        .map(|window| current(window, now).used)
        .reduce(f64::max)
}

pub(super) fn measure(job: &Job, seat: &Seat, usual: &Usual, now: f64) -> (Seen, Option<Room>) {
    if seat.most.is_some_and(|most| seat.running >= most) {
        return (Seen::Crowded, None);
    }
    let session = seat.session.map(|window| {
        let fresh = about_to_reset(window, now);
        open(window, seat.held_session, fresh, SESSION_DAYS, now)
    });
    let week = seat
        .week
        .map(|window| open(window, seat.held_week, false, WEEK_DAYS, now));
    if session.is_none() && week.is_none() {
        let seen = match job.known_only {
            true => Seen::NotKnown,
            false => Seen::Fits,
        };
        return (seen, None);
    }
    let full_until = [session, week]
        .into_iter()
        .flatten()
        .filter(|open| open.full)
        .map(|open| open.window.resets_at)
        .reduce(|a, b| a.zip(b).map(|(a, b)| a.max(b)));
    if let Some(until) = full_until {
        return (Seen::Full(until), None);
    }
    let left_least = [session, week]
        .into_iter()
        .flatten()
        .map(|open| open.left)
        .fold(WHOLE, f64::min);
    if seat.running >= 1 && WHOLE - left_least >= BUSY_AT {
        return (Seen::Busy, None);
    }
    fit(job, seat, usual, session, week)
}

fn fit(
    job: &Job,
    seat: &Seat,
    usual: &Usual,
    session: Option<Open>,
    week: Option<Open>,
) -> (Seen, Option<Room>) {
    let cost = |open: &Option<Open>, amount: Amount| {
        open.as_ref().map_or(0.0, |open| open.window.share(amount))
    };
    let session_cost = cost(&session, usual.mark.in_session());
    let week_cost = cost(&week, usual.mark.in_week());
    let main_window = week.as_ref().or(session.as_ref());
    let needed = main_window.map_or(0.0, |open| kept(seat.needed, open));
    let chat = main_window.map_or(0.0, |open| kept(seat.chat, open));
    let room = Room {
        session_left: session.map(|open| open.left),
        week_left: week.map(|open| open.left),
        needed,
        chat,
        spare: main_window.map(|open| open.left - needed - chat),
        session_cost,
        week_cost,
    };
    let seen = verdict(job, seat, &room, session, week);
    (seen, Some(room))
}

fn verdict(job: &Job, seat: &Seat, room: &Room, session: Option<Open>, week: Option<Open>) -> Seen {
    let short = |cost: f64, left: f64| cost > left + ROUNDING;
    if short(room.session_cost, WHOLE) || short(room.week_cost, WHOLE) {
        return Seen::TooBig;
    }
    if let Some(week) = week.filter(|open| short(room.week_cost, open.left)) {
        return Seen::WeekShort(week.window.resets_at);
    }
    if let Some(session) = session.filter(|open| short(room.session_cost, open.left)) {
        return Seen::SessionShort(session.window.resets_at);
    }
    if job.special {
        return Seen::Fits;
    }
    let cost = if week.is_some() {
        room.week_cost
    } else {
        room.session_cost
    };
    if room.spare.is_some_and(|spare| short(cost, spare)) {
        return Seen::KeptBack {
            needed: room.needed,
            chat: room.chat,
            until: week.or(session).and_then(|open| open.window.resets_at),
        };
    }
    let session_chat = session
        .filter(|_| week.is_some())
        .map(|open| (kept(seat.chat, &open), open));
    match session_chat {
        Some((chat, open)) if short(room.session_cost, open.left - chat) => Seen::KeptBack {
            needed: 0.0,
            chat,
            until: open.window.resets_at,
        },
        _ => Seen::Fits,
    }
}
