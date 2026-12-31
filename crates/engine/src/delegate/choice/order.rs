use super::room::{measure, used, week_reset};
use super::{
    Borrowed, Choice, Closed, Cost, Decision, Host, Job, Looked, Offer, Seat, Seen, Usual, Why,
};
use crate::limits::logic::RESET_TIE;
use std::cmp::Ordering;

pub const USUAL_SESSION: f64 = 10.0;
pub const USUAL_WEEK: f64 = 2.0;
const LEAST_SHARE: f64 = 0.05;

struct Queued {
    looked: usize,
    own_maker: bool,
    unknown: bool,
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

fn usual_of(job: &Job, model: &str) -> Usual {
    job.usual
        .iter()
        .find(|usual| usual.model == model)
        .cloned()
        .unwrap_or_else(|| plain_usual(model))
}

fn price(usual: &Usual) -> Option<f64> {
    Some(usual.middle.work? / usual.ends_well.max(LEAST_SHARE))
}

fn own_maker(job: &Job, offer: &Offer) -> bool {
    job.written_by
        .iter()
        .any(|writer| writer.maker == offer.maker)
}

fn wrote(job: &Job, offer: &Offer) -> Option<Seen> {
    let named = |name: &Option<String>| name.as_deref() == Some(offer.model.as_str());
    if job.written_by.iter().any(|writer| named(&writer.model)) {
        return Some(Seen::WroteIt);
    }
    job.written_by
        .iter()
        .any(|writer| writer.model.is_none() && writer.maker == offer.maker)
        .then_some(Seen::MayHaveWrittenIt)
}

fn closed(seat: &Seat, now: f64) -> Option<Seen> {
    match seat.closed? {
        Closed::Off => Some(Seen::Off),
        Closed::SignedOut => Some(Seen::SignedOut),
        Closed::Until(Some(at)) if at <= now => None,
        Closed::Until(until) => Some(Seen::LimitHit(until)),
    }
}

fn look(job: &Job, seats: &[Seat], (seat, offer): (usize, usize), now: f64) -> Looked {
    let (at, taken) = (&seats[seat], &seats[seat].offers[offer]);
    let able = job.needs.iter().all(|need| at.abilities.contains(need));
    let barred = closed(at, now)
        .or_else(|| (!able).then_some(Seen::CannotDo))
        .or_else(|| wrote(job, taken));
    let (seen, room) = match barred {
        Some(seen) => (seen, None),
        None => measure(job, at, &usual_of(job, &taken.model), now),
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
    let tier = |one: &Queued| (one.own_maker, one.unknown);
    queue.sort_by(|a, b| {
        tier(a)
            .cmp(&tier(b))
            .then(soonest(a.reset).total_cmp(&soonest(b.reset)))
    });
    let mut head: Option<((bool, bool), f64)> = None;
    let mut turn = 0;
    for one in &mut queue {
        let own = soonest(one.reset);
        if head.is_none_or(|(first, at)| first != tier(one) || own - at > RESET_TIE) {
            head = Some((tier(one), own));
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
    if first.own_maker != next.own_maker {
        return Why::OtherMaker;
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
    let cost = if room.week_left.is_some() {
        room.week_cost
    } else {
        room.session_cost
    };
    let short = (cost - room.spare?).max(0.0);
    let needed = short.min(room.needed).min(cost);
    Some(Borrowed {
        needed,
        chat: (short.min(cost) - needed).max(0.0),
    })
}

fn least_taken(seats: &[Seat], looked: &[Looked], queue: &[Queued]) -> Option<(usize, Why)> {
    let open: Vec<(usize, Borrowed, Option<f64>)> = queue
        .iter()
        .filter_map(|one| {
            let borrowed = borrow(&looked[one.looked])?;
            let seat = &seats[looked[one.looked].seat];
            let worth = seat.week.or(seat.session).and_then(|window| window.worth);
            Some((one.looked, borrowed, worth))
        })
        .collect();
    let in_work = open.iter().all(|(_, _, worth)| worth.is_some());
    let size = |(_, borrowed, worth): &(usize, Borrowed, Option<f64>)| {
        let percent = borrowed.needed + borrowed.chat;
        worth
            .filter(|_| in_work)
            .map_or(percent, |worth| percent * worth)
    };
    let from_session_chat = |(at, borrowed, _): &(usize, Borrowed, Option<f64>)| {
        borrowed.chat > 0.0
            || matches!(looked[*at].seen, Seen::KeptBack { needed, chat, .. }
                if needed == 0.0 && chat > 0.0)
    };
    open.iter()
        .min_by(|a, b| {
            from_session_chat(a)
                .cmp(&from_session_chat(b))
                .then(size(a).total_cmp(&size(b)))
        })
        .map(|(at, borrowed, _)| (*at, Why::Borrowed(*borrowed)))
}

fn next_try(looked: &[Looked]) -> Option<Option<f64>> {
    let mut wait = false;
    let mut soonest: Option<f64> = None;
    for one in looked {
        let until = match one.seen {
            Seen::Busy | Seen::Crowded | Seen::NotKnown => None,
            Seen::LimitHit(until)
            | Seen::Full(until)
            | Seen::SessionShort(until)
            | Seen::WeekShort(until)
            | Seen::KeptBack { until, .. } => until,
            _ => continue,
        };
        wait = true;
        if let Some(at) = until {
            soonest = Some(soonest.map_or(at, |first| first.min(at)));
        }
    }
    wait.then_some(soonest)
}

pub fn choose(job: &Job, seats: &[Seat], host: Host, now: f64) -> Choice {
    let mut looked: Vec<Looked> = seats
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
                        own_maker: own_maker(job, offer),
                        unknown: seat.session.is_none() && seat.week.is_none(),
                        reset: week_reset(seat, now),
                        turn: 0,
                        price: price(&usual_of(job, &offer.model)),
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
    if picked.is_some() && host.running >= host.most {
        return Choice {
            decision: Decision::Wait {
                until: None,
                host_full: true,
            },
            looked,
        };
    }
    let decision = match picked {
        Some((at, why)) => {
            looked[at].seen = Seen::Taken(why);
            Decision::Take {
                seat: looked[at].seat,
                offer: looked[at].offer,
                why,
            }
        }
        None => match next_try(&looked) {
            Some(until) => Decision::Wait {
                until,
                host_full: false,
            },
            None => Decision::Nobody,
        },
    };
    Choice { decision, looked }
}
