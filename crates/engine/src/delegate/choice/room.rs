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
    pub session_chat: f64,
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

#[derive(Clone, Copy)]
struct Windows {
    session: Option<Open>,
    week: Option<Open>,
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
        left: FULL_AT - used - window.share(held),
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

impl Windows {
    fn of(seat: &Seat, now: f64) -> Windows {
        Windows {
            session: seat.session.map(|window| {
                let fresh = about_to_reset(window, now);
                open(window, seat.held_session, fresh, SESSION_DAYS, now)
            }),
            week: seat
                .week
                .map(|window| open(window, seat.held_week, false, WEEK_DAYS, now)),
        }
    }

    fn known(&self) -> impl Iterator<Item = Open> {
        self.session.into_iter().chain(self.week)
    }

    fn last_day(&self) -> f64 {
        self.week.map_or(1.0, |week| week.days.clamp(0.0, 1.0))
    }
}

fn forecast(usual: Amount, busy: Amount, open: &Open) -> f64 {
    let window = open.window;
    window.share(usual) * (open.days - 1.0).max(0.0)
        + window.share(busy) * open.days.clamp(0.0, 1.0)
}

fn kept_of_main(kept: Kept, open: &Open, last_day: f64) -> f64 {
    match kept {
        Kept::Nothing => 0.0,
        Kept::Share(percent) => percent * last_day,
        Kept::Daily { usual, busy } => forecast(usual, busy, open),
    }
}

fn kept_of_session(kept: Kept, open: &Open, last_day: f64) -> f64 {
    match kept {
        Kept::Nothing => 0.0,
        Kept::Share(percent) => percent * last_day,
        Kept::Daily { usual, busy } => forecast(usual, busy, open) * last_day,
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

pub(super) fn one_fits(seat: &Seat, usual: &Usual, now: f64) -> bool {
    let windows = Windows::of(seat, now);
    let fits = |open: Option<Open>, cost: Amount| {
        open.is_none_or(|open| !open.full && open.window.share(cost) <= open.left + ROUNDING)
    };
    fits(windows.session, usual.mark.in_session()) && fits(windows.week, usual.mark.in_week())
}

pub(super) fn measure(job: &Job, seat: &Seat, usual: &Usual, now: f64) -> (Seen, Option<Room>) {
    let windows = Windows::of(seat, now);
    let crowded = seat.most.is_some_and(|most| seat.running >= most);
    if windows.known().next().is_none() {
        let seen = match (job.known_only, crowded) {
            (true, _) => Seen::NotKnown,
            (false, true) => Seen::Crowded,
            (false, false) => Seen::Fits,
        };
        return (seen, None);
    }
    let room = room_of(seat, usual, &windows);
    let seen = verdict(job, &room, &windows);
    let may_start = seen == Seen::Fits || (job.urgent && matches!(seen, Seen::KeptBack { .. }));
    let taken = windows
        .known()
        .map(|open| FULL_AT - open.left)
        .fold(0.0, f64::max);
    let seen = match may_start {
        true if crowded => Seen::Crowded,
        true if seat.running >= 1 && taken >= BUSY_AT => Seen::Busy,
        _ => seen,
    };
    (seen, Some(room))
}

fn room_of(seat: &Seat, usual: &Usual, windows: &Windows) -> Room {
    let cost =
        |open: Option<Open>, amount: Amount| open.map_or(0.0, |open| open.window.share(amount));
    let last_day = windows.last_day();
    let main = windows.week.or(windows.session);
    let kept = |kept: Kept| main.map_or(0.0, |open| kept_of_main(kept, &open, last_day));
    let (needed, chat) = (kept(seat.needed), kept(seat.chat));
    Room {
        session_left: windows.session.map(|open| open.left),
        week_left: windows.week.map(|open| open.left),
        needed,
        chat,
        session_chat: windows
            .session
            .filter(|_| windows.week.is_some())
            .map_or(0.0, |open| kept_of_session(seat.chat, &open, last_day)),
        spare: main.map(|open| open.left - needed - chat),
        session_cost: cost(windows.session, usual.mark.in_session()),
        week_cost: cost(windows.week, usual.mark.in_week()),
    }
}

fn verdict(job: &Job, room: &Room, windows: &Windows) -> Seen {
    let short = |cost: f64, left: f64| cost > left + ROUNDING;
    if short(room.session_cost, FULL_AT) || short(room.week_cost, FULL_AT) {
        return Seen::TooBig;
    }
    let resets = |open: Option<Open>| open.and_then(|open| open.window.resets_at);
    let mut blocks: Vec<(Seen, Option<f64>)> = windows
        .known()
        .filter(|open| open.full)
        .map(|open| (Seen::Full(None), open.window.resets_at))
        .collect();
    let too_little = |open: Option<Open>, cost: f64| {
        open.is_some_and(|open| !open.full && short(cost, open.left))
    };
    if too_little(windows.week, room.week_cost) {
        blocks.push((Seen::WeekShort(None), resets(windows.week)));
    }
    if too_little(windows.session, room.session_cost) {
        blocks.push((Seen::SessionShort(None), resets(windows.session)));
    }
    let main_cost = match windows.week {
        Some(_) => room.week_cost,
        None => room.session_cost,
    };
    let keeps = |needed: f64, chat: f64| Seen::KeptBack {
        needed,
        chat,
        until: None,
    };
    if !job.special && room.spare.is_some_and(|spare| short(main_cost, spare)) {
        let until = resets(windows.week.or(windows.session));
        blocks.push((keeps(room.needed, room.chat), until));
    }
    let after_chat = room.session_left.map(|left| left - room.session_chat);
    if !job.special && after_chat.is_some_and(|left| short(room.session_cost, left)) {
        blocks.push((keeps(0.0, room.session_chat), resets(windows.session)));
    }
    let Some((first, _)) = blocks.first() else {
        return Seen::Fits;
    };
    let latest = blocks
        .iter()
        .map(|(_, at)| *at)
        .reduce(|a, b| a.zip(b).map(|(a, b)| a.max(b)));
    first.until(latest.flatten())
}
