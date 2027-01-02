use super::room::{measure, used, week_reset};
use super::{
    Borrowed, Choice, Closed, Cost, Decision, Job, Looked, Offer, Seat, Seen, Usual, Wait, Why,
    MOST_WAIT,
};
use crate::limits::logic::RESET_TIE;
use std::cmp::Ordering;

pub const USUAL_SESSION: f64 = 10.0;
pub const USUAL_WEEK: f64 = 2.0;
const LEAST_SHARE: f64 = 0.05;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Tier {
    unknown_main: bool,
    stand_in: bool,
    own_maker: bool,
    unknown: bool,
}

struct Queued {
    looked: usize,
    tier: Tier,
    reset: Option<f64>,
    turn: usize,
    price: Option<f64>,
    used: Option<f64>,
}

pub fn plain_usual(model: &str) -> Usual {
    let cost = Cost {
        work: None,
        session: USUAL_SESSION,
        week: USUAL_WEEK,
    };
    Usual {
        model: model.to_string(),
        middle: cost,
        mark: cost,
        ends_well: 1.0,
    }
}

fn usual_of(job: &Job, seat: &Seat, model: &str) -> Usual {
    seat.usual
        .iter()
        .chain(&job.usual)
        .find(|usual| usual.model == model)
        .cloned()
        .unwrap_or_else(|| plain_usual(model))
}

fn price(usual: &Usual) -> Option<f64> {
    Some(usual.middle.work? / usual.ends_well.max(LEAST_SHARE))
}

fn made_by(maker: &str, seat: &Seat, offer: &Offer) -> bool {
    offer.maker == maker || seat.tool == maker
}

fn tier(job: &Job, seat: &Seat, offer: &Offer) -> Tier {
    let unknown = seat.session.is_none() && seat.week.is_none();
    Tier {
        unknown_main: unknown && seat.main,
        stand_in: offer.stands_in.contains(&job.role),
        own_maker: job
            .written_by
            .iter()
            .any(|writer| writer.maker == offer.maker),
        unknown,
    }
}

fn wrote(job: &Job, seat: &Seat, offer: &Offer) -> Option<Seen> {
    let named = |name: &Option<String>| name.as_deref() == Some(offer.model.as_str());
    if job.written_by.iter().any(|writer| named(&writer.model)) {
        return Some(Seen::WroteIt);
    }
    job.written_by
        .iter()
        .any(|writer| writer.model.is_none() && made_by(&writer.maker, seat, offer))
        .then_some(Seen::MayHaveWrittenIt)
}

pub(super) fn limit(seat: &Seat, now: f64) -> Option<Option<f64>> {
    match seat.closed? {
        Closed::Until(Some(at)) if at <= now => None,
        Closed::Until(until) => Some(until),
        Closed::Off | Closed::SignedOut => None,
    }
}

fn shut(seat: &Seat) -> Option<Seen> {
    match seat.closed? {
        Closed::Off => Some(Seen::Off),
        Closed::SignedOut => Some(Seen::SignedOut),
        Closed::Until(_) => None,
    }
}

fn behind_limit(seen: Seen, until: Option<f64>) -> Seen {
    match (seen, seen.frees_at()) {
        (Seen::TooBig, _) => seen,
        (_, Some(at)) => Seen::LimitHit(until.zip(at).map(|(a, b)| a.max(b))),
        (_, None) => Seen::LimitHit(until),
    }
}

fn look(job: &Job, seats: &[Seat], (seat, offer): (usize, usize), now: f64) -> Looked {
    let (at, taken) = (&seats[seat], &seats[seat].offers[offer]);
    let able = job.needs.iter().all(|need| at.abilities.contains(need));
    let barred = shut(at)
        .or_else(|| (!able).then_some(Seen::CannotDo))
        .or_else(|| wrote(job, at, taken));
    let (seen, room) = match barred {
        Some(seen) => (seen, None),
        None => measure(job, at, &usual_of(job, at, &taken.model), now),
    };
    let (seen, room) = match limit(at, now) {
        Some(until) if barred.is_none() => (behind_limit(seen, until), None),
        _ => (seen, room),
    };
    Looked {
        seat,
        offer,
        seen,
        room,
    }
}

fn in_order(mut queue: Vec<Queued>) -> Vec<Queued> {
    let soonest = |at: Option<f64>| at.unwrap_or(f64::MAX);
    queue.sort_by(|a, b| {
        a.tier
            .cmp(&b.tier)
            .then(soonest(a.reset).total_cmp(&soonest(b.reset)))
    });
    let mut head: Option<(Tier, f64)> = None;
    let mut turn = 0;
    for one in &mut queue {
        let own = soonest(one.reset);
        if head.is_none_or(|(first, at)| first != one.tier || own - at > RESET_TIE) {
            head = Some((one.tier, own));
            turn += 1;
        }
        one.turn = turn;
    }
    let unpriced: Vec<usize> = queue
        .iter()
        .filter(|one| one.price.is_none())
        .map(|one| one.turn)
        .collect();
    let least = |one: &Queued| one.used.unwrap_or(f64::MAX);
    queue.sort_by(|a, b| {
        a.turn
            .cmp(&b.turn)
            .then_with(|| match (a.price, b.price) {
                (Some(x), Some(y)) if !unpriced.contains(&a.turn) => x.total_cmp(&y),
                _ => Ordering::Equal,
            })
            .then(least(a).total_cmp(&least(b)))
            .then(a.looked.cmp(&b.looked))
    });
    queue
}

fn why_first(queue: &[Queued]) -> Why {
    let Some((first, rest)) = queue.split_first() else {
        return Why::OnlyOne;
    };
    let Some(next) = rest.first() else {
        return Why::OnlyOne;
    };
    let (own, other) = (first.tier, next.tier);
    if own.unknown_main != other.unknown_main {
        return Why::SparesMain;
    }
    if own.stand_in != other.stand_in {
        return Why::Marked;
    }
    if own.own_maker != other.own_maker {
        return Why::OtherMaker;
    }
    if own.unknown != other.unknown {
        return Why::Known;
    }
    if first.turn != next.turn {
        return first.reset.map_or(Why::LeastUsed, Why::ResetsFirst);
    }
    match (first.price, next.price) {
        (Some(own), Some(other)) if own < other => Why::Cheaper,
        _ => Why::LeastUsed,
    }
}

fn borrow(looked: &Looked) -> Option<Borrowed> {
    if !matches!(looked.seen, Seen::KeptBack { .. }) {
        return None;
    }
    let room = looked.room?;
    let cost = match room.week_left {
        Some(_) => room.week_cost,
        None => room.session_cost,
    };
    let taken = (cost - room.spare?).clamp(0.0, cost);
    let needed = taken.min(room.needed);
    let of_session = room
        .session_left
        .filter(|_| room.week_left.is_some())
        .map_or(0.0, |left| {
            let after_chat = left - room.session_chat;
            (room.session_cost - after_chat).clamp(0.0, room.session_cost)
        });
    Some(Borrowed {
        needed,
        chat: (taken - needed).max(of_session),
    })
}

fn least_taken(seats: &[Seat], looked: &[Looked], queue: &[Queued]) -> Option<(usize, Why)> {
    let open: Vec<(&Queued, Borrowed, Option<f64>)> = queue
        .iter()
        .filter_map(|one| {
            let borrowed = borrow(&looked[one.looked])?;
            let seat = &seats[looked[one.looked].seat];
            let worth = seat.week.or(seat.session).and_then(|window| window.worth);
            Some((one, borrowed, worth))
        })
        .collect();
    let in_work = open.iter().all(|(_, _, worth)| worth.is_some());
    let size = |(_, borrowed, worth): &(&Queued, Borrowed, Option<f64>)| {
        let percent = borrowed.needed + borrowed.chat;
        worth
            .filter(|_| in_work)
            .map_or(percent, |worth| percent * worth)
    };
    let last = |(one, borrowed, _): &(&Queued, Borrowed, Option<f64>)| {
        (one.tier.stand_in, borrowed.chat > 0.0)
    };
    open.iter()
        .min_by(|a, b| last(a).cmp(&last(b)).then(size(a).total_cmp(&size(b))))
        .map(|(one, borrowed, _)| (one.looked, Why::Borrowed(*borrowed)))
}

fn next_try(looked: &[Looked]) -> Option<Wait> {
    let after_a_job = |one: &Looked| matches!(one.seen, Seen::Busy | Seen::Crowded);
    if looked.iter().any(after_a_job) {
        return Some(Wait::JobEnds);
    }
    let soonest = looked
        .iter()
        .filter_map(|one| one.seen.frees_at().flatten())
        .reduce(f64::min);
    if let Some(at) = soonest {
        return Some(Wait::Reset(at));
    }
    looked
        .iter()
        .any(|one| one.seen == Seen::NotKnown || one.seen.frees_at().is_some())
        .then_some(Wait::Unknown)
}

pub fn urgent_helps(job: &Job, seats: &[Seat], now: f64) -> bool {
    let takes = |job: &Job| {
        let decision = choose(job, seats, now).decision;
        matches!(decision, Decision::Take { .. })
    };
    let urgent = Job {
        urgent: true,
        ..job.clone()
    };
    !job.at(now).urgent && !takes(job) && takes(&urgent)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Again {
    pub at: Option<f64>,
    pub urgent_from: Option<f64>,
    pub waiting_since: Option<f64>,
}

pub fn ask_again(job: &Job, seats: &[Seat], now: f64, choice: &Choice) -> Again {
    let reset = match choice.decision {
        Decision::Wait(Wait::Reset(at)) => Some(at),
        _ => None,
    };
    let waits = matches!(choice.decision, Decision::Wait(_));
    let waiting_since = (waits && !job.urgent).then(|| job.since(now));
    if !urgent_helps(job, seats, now) {
        return Again {
            at: reset,
            urgent_from: None,
            waiting_since,
        };
    }
    let urgent_from = job.since(now) + MOST_WAIT;
    let opens =
        |one: &&Looked| matches!(one.seen, Seen::KeptBack { .. } | Seen::Busy | Seen::Crowded);
    let session = |one: &Looked| seats[one.seat].session?.resets_at;
    let resets = choice.looked.iter().filter(opens).filter_map(session);
    let next = resets
        .filter(|at| *at > now)
        .chain(reset)
        .fold(urgent_from, f64::min);
    let after_a_job = choice.decision == Decision::Wait(Wait::JobEnds);
    Again {
        at: (!after_a_job).then_some(next),
        urgent_from: Some(urgent_from),
        waiting_since,
    }
}

fn at_the_default(seats: &[Seat], looked: &[Looked]) -> Vec<Seat> {
    let plain = plain_usual("").mark;
    let mut seats = seats.to_vec();
    for one in looked.iter().filter(|one| one.seen == Seen::TooBig) {
        let Seat { usual, offers, .. } = &mut seats[one.seat];
        let model = &offers[one.offer].model;
        for usual in usual.iter_mut().filter(|usual| usual.model == *model) {
            usual.middle = Cost {
                work: usual.middle.work,
                ..plain
            };
            usual.mark = plain;
        }
    }
    seats
}

pub fn choose(job: &Job, seats: &[Seat], now: f64) -> Choice {
    let job = &job.at(now);
    let choice = weigh(job, seats, now);
    let no_other = |choice: &Choice| {
        matches!(
            choice.decision,
            Decision::Take {
                why: Why::NoOtherMaker,
                ..
            }
        )
    };
    let fits = |choice: &Choice| matches!(choice.decision, Decision::Take { .. });
    let own_maker = no_other(&choice);
    let settled = fits(&choice) && !own_maker;
    if settled || choice.looked.iter().all(|one| one.seen != Seen::TooBig) {
        return choice;
    }
    let again = weigh(job, &at_the_default(seats, &choice.looked), now);
    let better = match own_maker {
        true => !no_other(&again),
        false => fits(&again),
    };
    if better {
        again
    } else {
        choice
    }
}

fn weigh(job: &Job, seats: &[Seat], now: f64) -> Choice {
    let looked: Vec<Looked> = seats
        .iter()
        .enumerate()
        .flat_map(|(at, seat)| {
            seat.offers
                .iter()
                .enumerate()
                .filter(|(_, offer)| offer.roles.contains(&job.role))
                .map(move |(offer, _)| (at, offer))
        })
        .map(|at| look(job, seats, at, now))
        .collect();
    let may_have = |one: &Looked| one.seen == Seen::MayHaveWrittenIt;
    let barred = looked.iter().any(may_have);
    let choice = decide(job, seats, now, looked);
    if !barred || settled_soon(job, choice.decision, now) {
        return choice;
    }
    let mut named = job.clone();
    named.written_by.retain(|writer| writer.model.is_some());
    let looked = choice.looked.into_iter().map(|one| match may_have(&one) {
        true => look(&named, seats, (one.seat, one.offer), now),
        false => one,
    });
    let mut choice = decide(job, seats, now, looked.collect());
    if let Decision::Take { why, .. } = &mut choice.decision {
        *why = Why::NoOtherMaker;
        for one in &mut choice.looked {
            if matches!(one.seen, Seen::Taken(_)) {
                one.seen = Seen::Taken(*why);
            }
        }
    }
    choice
}

fn settled_soon(job: &Job, decision: Decision, now: f64) -> bool {
    match decision {
        Decision::Take { .. } => true,
        Decision::Wait(Wait::JobEnds) => !job.urgent,
        Decision::Wait(Wait::Reset(at)) => !job.urgent && at - now <= MOST_WAIT,
        Decision::Wait(Wait::Unknown) | Decision::Nobody => false,
    }
}

fn decide(job: &Job, seats: &[Seat], now: f64, mut looked: Vec<Looked>) -> Choice {
    let queued = |fits: &dyn Fn(&Seen) -> bool| {
        in_order(
            looked
                .iter()
                .enumerate()
                .filter(|(_, one)| fits(&one.seen))
                .map(|(at, one)| {
                    let seat = &seats[one.seat];
                    let offer = &seat.offers[one.offer];
                    Queued {
                        looked: at,
                        tier: tier(job, seat, offer),
                        reset: week_reset(seat, now),
                        turn: 0,
                        price: price(&usual_of(job, seat, &offer.model)),
                        used: used(seat, now),
                    }
                })
                .collect(),
        )
    };
    let queue = queued(&|seen| *seen == Seen::Fits);
    let picked = match queue.first() {
        Some(first) => Some((first.looked, why_first(&queue))),
        None if job.urgent => {
            let kept = queued(&|seen| matches!(seen, Seen::KeptBack { .. }));
            least_taken(seats, &looked, &kept)
        }
        None => None,
    };
    let decision = match picked {
        Some((at, why)) => {
            looked[at].seen = Seen::Taken(why);
            Decision::Take {
                seat: looked[at].seat,
                offer: looked[at].offer,
                why,
            }
        }
        None => next_try(&looked).map_or(Decision::Nobody, Decision::Wait),
    };
    Choice { decision, looked }
}
