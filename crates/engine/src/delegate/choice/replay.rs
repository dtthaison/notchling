use super::learn::{Learned, Special};
use super::{choose, plain_usual, Amount, Closed, Decision, Host, Job, Seat, Window, Writer, DAY};
use crate::delegate::options::Tool;
use crate::delegate::pool::{settle, PoolAccount};
use crate::delegate::quota::Verdict;
use crate::delegate::target;
use serde::{Deserialize, Serialize};

pub const STEP: f64 = 600.0;
const SESSION: f64 = 5.0 * 3_600.0;
const WEEK: f64 = 7.0 * DAY;
const WHOLE: f64 = 100.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Due {
    pub at: f64,
    pub role: String,
    #[serde(default)]
    pub needs: Vec<String>,
    #[serde(default)]
    pub special: bool,
    #[serde(default)]
    pub urgent: bool,
    #[serde(default)]
    pub maker: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    pub takes: f64,
    pub work: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub seat: Seat,
    pub session_work: f64,
    pub week_work: f64,
    pub week_used: f64,
    pub week_resets_at: f64,
    pub later_resets: Vec<f64>,
    pub chat: Vec<(f64, f64)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Score {
    pub lost: f64,
    pub limits_met: u32,
    pub limits_met_by_jobs: u32,
    pub reviews: u32,
    pub reviews_elsewhere: u32,
    pub done: u32,
    pub open: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Finished {
    pub due: usize,
    pub seat: usize,
    pub offer: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Replayed {
    pub score: Score,
    pub finished: Vec<Finished>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Worths {
    Shipped,
    Exact,
}

pub type Chooser<'a> = &'a dyn Fn(&Job, &mut [Seat], Host, f64) -> Option<(usize, usize)>;

struct Live {
    session: f64,
    session_ends: Option<f64>,
    week: f64,
    week_ends: f64,
}

struct Running {
    due: usize,
    seat: usize,
    offer: usize,
    left: f64,
    rate: f64,
}

impl Live {
    fn of(plan: &Plan) -> Live {
        Live {
            session: 0.0,
            session_ends: None,
            week: plan.week_used,
            week_ends: plan.week_resets_at,
        }
    }

    fn reset(&mut self, plan: &Plan, now: f64) -> f64 {
        if self.session_ends.is_some_and(|at| at <= now) {
            self.session = 0.0;
            self.session_ends = None;
        }
        let mut lost = 0.0;
        while self.week_ends <= now {
            lost += (plan.week_work - self.week).max(0.0);
            self.week = 0.0;
            let next = plan.later_resets.iter().find(|at| **at > self.week_ends);
            self.week_ends = next.copied().unwrap_or(self.week_ends + WEEK);
        }
        lost
    }

    fn spend(&mut self, plan: &Plan, work: f64, now: f64) -> bool {
        let fits = self.session + work <= plan.session_work && self.week + work <= plan.week_work;
        if fits {
            self.session += work;
            self.week += work;
            self.session_ends = self.session_ends.or(Some(now + SESSION));
        }
        fits
    }

    fn seat(&self, plan: &Plan, left: f64, running: u32, worths: Worths) -> Seat {
        let window = |used: f64, whole: f64, resets_at: Option<f64>| {
            Some(Window {
                used: used / whole * WHOLE,
                resets_at,
                worth: (worths == Worths::Exact).then_some(whole / WHOLE),
            })
        };
        let usual = plain_usual("").mark;
        let held = |usual: Amount| match worths {
            Worths::Shipped => usual.times(f64::from(running)),
            Worths::Exact => Amount::work(left, 0.0),
        };
        Seat {
            session: window(self.session, plan.session_work, self.session_ends),
            week: window(self.week, plan.week_work, Some(self.week_ends)),
            held_session: held(usual.in_session()),
            held_week: held(usual.in_week()),
            running,
            ..plan.seat.clone()
        }
    }
}

fn job_of(due: &Due) -> Job {
    Job {
        role: due.role.clone(),
        needs: due.needs.clone(),
        special: due.special,
        urgent: due.urgent,
        known_only: false,
        written_by: due
            .maker
            .iter()
            .map(|maker| Writer {
                maker: maker.clone(),
                model: due.author.clone(),
            })
            .collect(),
        usual: Vec::new(),
    }
}

pub fn replay(
    plans: &[Plan],
    due: &[Due],
    span: (f64, f64),
    worths: Worths,
    pick: Chooser<'_>,
) -> Score {
    replay_all(plans, due, span, worths, pick).score
}

pub fn replay_all(
    plans: &[Plan],
    due: &[Due],
    (from, to): (f64, f64),
    worths: Worths,
    pick: Chooser<'_>,
) -> Replayed {
    let mut score = Score::default();
    let mut finished = Vec::new();
    let mut live: Vec<Live> = plans.iter().map(Live::of).collect();
    let mut running: Vec<Running> = Vec::new();
    let mut waiting: Vec<usize> = Vec::new();
    let mut arrived = 0;
    let mut order: Vec<usize> = (0..due.len()).collect();
    order.sort_by(|a, b| due[*a].at.total_cmp(&due[*b].at));
    for step in 0..((to - from) / STEP).ceil() as usize {
        let now = from + step as f64 * STEP;
        for (own, plan) in live.iter_mut().zip(plans) {
            score.lost += own.reset(plan, now);
            for (_, work) in plan
                .chat
                .iter()
                .filter(|(at, _)| (now..now + STEP).contains(at))
            {
                score.limits_met += u32::from(!own.spend(plan, *work, now));
            }
        }
        let mut still = Vec::new();
        for mut one in std::mem::take(&mut running) {
            let work = one.rate.min(one.left);
            if !live[one.seat].spend(&plans[one.seat], work, now) {
                score.limits_met += 1;
                score.limits_met_by_jobs += 1;
                waiting.push(one.due);
                continue;
            }
            one.left -= work;
            if one.left > f64::EPSILON {
                still.push(one);
                continue;
            }
            let job = &due[one.due];
            score.done += 1;
            finished.push(Finished {
                due: one.due,
                seat: one.seat,
                offer: one.offer,
            });
            if job.maker.is_some() {
                let maker = &plans[one.seat].seat.offers[one.offer].maker;
                score.reviews += 1;
                score.reviews_elsewhere += u32::from(job.maker.as_ref() != Some(maker));
            }
        }
        running = still;
        while order.get(arrived).is_some_and(|at| due[*at].at <= now) {
            waiting.push(order[arrived]);
            arrived += 1;
        }
        for at in std::mem::take(&mut waiting) {
            let mut seats: Vec<Seat> = live
                .iter()
                .enumerate()
                .map(|(seat, own)| {
                    let own_jobs = running.iter().filter(|one| one.seat == seat);
                    let left = own_jobs.clone().map(|one| one.left).sum();
                    own.seat(&plans[seat], left, own_jobs.count() as u32, worths)
                })
                .collect();
            let host = Host {
                running: running.len() as u32,
                ..Host::default()
            };
            match pick(&job_of(&due[at]), &mut seats, host, now) {
                Some((seat, offer)) => running.push(Running {
                    due: at,
                    seat,
                    offer,
                    left: due[at].work,
                    rate: due[at].work / (due[at].takes / STEP).max(1.0),
                }),
                None => waiting.push(at),
            }
        }
    }
    score.open = (waiting.len() + running.len()) as u32;
    Replayed { score, finished }
}

pub fn new_choice<'a>(
    learned: &'a Learned,
    kinds: &'a [Special],
    main_maker: Option<&'a str>,
) -> impl Fn(&Job, &mut [Seat], Host, f64) -> Option<(usize, usize)> + 'a {
    move |job, seats, host, now| {
        learned.fill(seats, kinds, main_maker, now);
        let job = learned.job(job.clone(), seats);
        match choose(&job, seats, host, now).decision {
            Decision::Take { seat, offer, .. } => Some((seat, offer)),
            _ => None,
        }
    }
}

fn account(seat: &Seat) -> PoolAccount {
    PoolAccount {
        id: seat.id.clone(),
        label: seat.id.clone(),
        active: seat.main,
        reachable: true,
        off: seat.closed == Some(Closed::Off),
        session: seat.session.map(|window| window.used),
        week: seat.week.map(|window| window.used),
        jobs: seat.running,
        gemini_jobs: seat.most.map_or(0, |_| seat.running),
        resets_at: seat.session.and_then(|window| window.resets_at),
        week_resets_at: seat.week.and_then(|window| window.resets_at),
        ..PoolAccount::default()
    }
}

pub fn old_choice<'a>(
    steps: impl Fn(&str) -> &'a [(&'a str, &'a str)] + 'a,
) -> impl Fn(&Job, &mut [Seat], Host, f64) -> Option<(usize, usize)> + 'a {
    move |job, seats, host, now| {
        if host.running >= host.most {
            return None;
        }
        steps(&job.role).iter().find_map(|(tool, model)| {
            let of = Tool::from_name(tool)?;
            let offers = |seat: &&Seat| {
                seat.tool == *tool && seat.offers.iter().any(|offer| offer.model == *model)
            };
            let own: Vec<PoolAccount> = seats.iter().filter(offers).map(account).collect();
            let wrote = target::of(of).claims_account()
                && job
                    .written_by
                    .iter()
                    .any(|writer| writer.model.as_deref() == Some(model));
            if own.is_empty() || wrote {
                return None;
            }
            let id = settle(of, model, &own, Verdict::Room, now).1?.id;
            let seat = seats
                .iter()
                .position(|seat| seat.id == id && offers(&seat))?;
            let offer = seats[seat]
                .offers
                .iter()
                .position(|offer| offer.model == *model)?;
            Some((seat, offer))
        })
    }
}
