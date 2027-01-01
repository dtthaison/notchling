use super::learn::{Learned, Special};
use super::{
    ask_again, choose, plain_usual, Again, Amount, Closed, Decision, Host, Job, Seat, Seen, Wait,
    Window, Writer, DAY,
};
use crate::delegate::options::Tool;
use crate::delegate::pool::{next_login, settle, PoolAccount};
use crate::delegate::quota::{Out, Verdict};
use crate::delegate::quota_switch::ModelQuota;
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
    pub refused: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Finished {
    pub due: usize,
    pub seat: usize,
    pub offer: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Refusal {
    pub wait: Option<Wait>,
    pub again: Again,
    pub seen: Vec<(usize, Seen)>,
}

pub type Answer = Result<(usize, usize), Refusal>;

#[derive(Clone, Debug, PartialEq)]
pub struct Waited {
    pub due: usize,
    pub secs: f64,
    pub refused: Option<Refusal>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StillOpen {
    pub due: usize,
    pub age: f64,
    pub runs: bool,
    pub refused: Option<Refusal>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Replayed {
    pub score: Score,
    pub finished: Vec<Finished>,
    pub waited: Vec<Waited>,
    pub open: Vec<StillOpen>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Worths {
    Shipped,
    Exact,
}

pub type Chooser<'a> = &'a dyn Fn(&Job, &mut [Seat], Host, f64) -> Answer;

struct Live {
    session: f64,
    session_ends: Option<f64>,
    week: f64,
    week_ends: f64,
    closed: Option<f64>,
}

struct Running {
    asker: Asker,
    seat: usize,
    offer: usize,
    left: f64,
    rate: f64,
}

struct Asker {
    due: usize,
    since: f64,
    waited: f64,
    started: bool,
    first: Option<Refusal>,
    last: Option<Refusal>,
    waiting_since: Option<f64>,
    next: Option<f64>,
}

impl Asker {
    fn of(due: usize, now: f64) -> Asker {
        Asker {
            due,
            since: now,
            waited: 0.0,
            started: false,
            first: None,
            last: None,
            waiting_since: None,
            next: None,
        }
    }

    fn asks(&self, now: f64) -> bool {
        self.next.is_none_or(|at| at <= now)
    }

    fn job(&self, due: &Due) -> Job {
        Job {
            waiting_since: self.waiting_since,
            ..job_of(due)
        }
    }

    fn refuse(&mut self, refusal: Refusal) {
        self.waiting_since = refusal.again.waiting_since.or(self.waiting_since);
        self.next = refusal.again.at;
        if !self.started {
            self.first.get_or_insert_with(|| refusal.clone());
        }
        self.last = Some(refusal);
    }

    fn start(&mut self, now: f64) {
        self.waited += now - self.since;
        self.started = true;
        (self.last, self.next) = (None, None);
    }

    fn told(self) -> Waited {
        Waited {
            due: self.due,
            secs: self.waited,
            refused: self.first,
        }
    }
}

impl Live {
    fn of(plan: &Plan) -> Live {
        Live {
            session: 0.0,
            session_ends: None,
            week: plan.week_used,
            week_ends: plan.week_resets_at,
            closed: None,
        }
    }

    fn reset(&mut self, plan: &Plan, now: f64) -> f64 {
        if self.session_ends.is_some_and(|at| at <= now) {
            self.session = 0.0;
            self.session_ends = None;
        }
        self.closed = self.closed.filter(|at| *at > now);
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
        let ends = [
            (self.session + work > plan.session_work)
                .then(|| self.session_ends.unwrap_or(now + SESSION)),
            (self.week + work > plan.week_work).then_some(self.week_ends),
        ];
        if let Some(until) = ends.into_iter().flatten().reduce(f64::max) {
            self.closed = Some(self.closed.map_or(until, |at| at.max(until)));
            return false;
        }
        self.session += work;
        self.week += work;
        self.session_ends = self.session_ends.or(Some(now + SESSION));
        true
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
            closed: plan
                .seat
                .closed
                .or(self.closed.map(|at| Closed::Until(Some(at)))),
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
        waiting_since: None,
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
    let mut waiting: Vec<Asker> = Vec::new();
    let mut waited: Vec<Waited> = Vec::new();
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
                one.asker.since = now;
                waiting.push(one.asker);
                continue;
            }
            one.left -= work;
            if one.left > f64::EPSILON {
                still.push(one);
                continue;
            }
            let job = &due[one.asker.due];
            score.done += 1;
            finished.push(Finished {
                due: one.asker.due,
                seat: one.seat,
                offer: one.offer,
            });
            if job.maker.is_some() {
                let maker = &plans[one.seat].seat.offers[one.offer].maker;
                score.reviews += 1;
                score.reviews_elsewhere += u32::from(job.maker.as_ref() != Some(maker));
            }
            waited.push(one.asker.told());
        }
        running = still;
        while order.get(arrived).is_some_and(|at| due[*at].at <= now) {
            waiting.push(Asker::of(order[arrived], now));
            arrived += 1;
        }
        for mut asker in std::mem::take(&mut waiting) {
            if !asker.asks(now) {
                waiting.push(asker);
                continue;
            }
            let job = &due[asker.due];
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
            match pick(&asker.job(job), &mut seats, host, now) {
                Ok((seat, offer)) => {
                    asker.start(now);
                    running.push(Running {
                        asker,
                        seat,
                        offer,
                        left: job.work,
                        rate: job.work / (job.takes / STEP).max(1.0),
                    });
                }
                Err(refusal) => {
                    asker.refuse(refusal);
                    waiting.push(asker);
                }
            }
        }
    }
    let late = order[arrived..].iter().filter(|at| due[**at].at < to);
    waiting.extend(late.map(|at| Asker::of(*at, due[*at].at)));
    score.open = (waiting.len() + running.len()) as u32;
    for asker in &mut waiting {
        asker.waited += to - asker.since;
    }
    let mut open = Vec::new();
    let waiting = waiting.into_iter().map(|asker| (asker, false));
    let running = running.into_iter().map(|one| (one.asker, true));
    for (asker, runs) in waiting.chain(running) {
        open.push(StillOpen {
            due: asker.due,
            age: to - due[asker.due].at,
            runs,
            refused: asker.last.clone(),
        });
        waited.push(asker.told());
    }
    score.refused = waited.iter().filter(|one| one.refused.is_some()).count() as u32;
    Replayed {
        score,
        finished,
        waited,
        open,
    }
}

pub fn new_choice<'a>(
    learned: &'a Learned,
    kinds: &'a [Special],
    main_maker: Option<&'a str>,
) -> impl Fn(&Job, &mut [Seat], Host, f64) -> Answer + 'a {
    move |job, seats, host, now| {
        learned.fill(seats, kinds, main_maker, now);
        let job = learned.job(job.clone(), seats);
        let choice = choose(&job, seats, host, now);
        let wait = match choice.decision {
            Decision::Take { seat, offer, .. } => return Ok((seat, offer)),
            Decision::Wait(wait) => Some(wait),
            Decision::Nobody => None,
        };
        let seen = choice.looked.iter().map(|one| (one.seat, one.seen));
        Err(Refusal {
            wait,
            again: ask_again(&job, seats, host, now, &choice),
            seen: seen.collect(),
        })
    }
}

fn met(seat: &Seat) -> Option<ModelQuota> {
    let Some(Closed::Until(resets_at)) = seat.closed else {
        return None;
    };
    Some(ModelQuota {
        model: None,
        out: Out {
            pool: Tool::from_name(&seat.tool)?.title().to_string(),
            what: String::new(),
            resets_at,
        },
        expires_at: resets_at.unwrap_or(f64::MAX),
        recorded_at: None,
    })
}

fn account(seat: &Seat) -> PoolAccount {
    PoolAccount {
        id: seat.id.clone(),
        label: seat.id.clone(),
        active: seat.main,
        reachable: true,
        off: seat.closed == Some(Closed::Off),
        hits: met(seat).into_iter().collect(),
        session: seat.session.map(|window| window.used),
        week: seat.week.map(|window| window.used),
        jobs: seat.running,
        gemini_jobs: seat.most.map_or(0, |_| seat.running),
        resets_at: seat.session.and_then(|window| window.resets_at),
        week_resets_at: seat.week.and_then(|window| window.resets_at),
        ..PoolAccount::default()
    }
}

pub fn one_login(seats: &mut [Seat], in_use: &dyn Fn(&Seat) -> bool, now: f64) {
    let offers = |seat: &Seat, tool: Tool, model: &str| {
        let own = seat.offers.iter().any(|offer| offer.model == model);
        own && seat.tool == tool.raw()
    };
    let mut named: Vec<(Tool, String, String)> = Vec::new();
    for seat in seats.iter() {
        let tool = Tool::from_name(&seat.tool);
        let Some(tool) = tool.filter(|tool| !target::of(*tool).takes_account()) else {
            continue;
        };
        for offer in &seat.offers {
            let model = &offer.model;
            if named.iter().any(|(of, own, _)| *of == tool && own == model) {
                continue;
            }
            let logins: Vec<PoolAccount> = seats
                .iter()
                .filter(|seat| offers(seat, tool, model))
                .map(|seat| PoolAccount {
                    active: in_use(seat),
                    ..account(seat)
                })
                .collect();
            let active = logins.iter().find(|login| login.active);
            let login = next_login(tool, model, &logins, true, now)
                .or_else(|| active.map(|login| login.id.clone()));
            named.extend(login.map(|login| (tool, model.clone(), login)));
        }
    }
    for seat in seats {
        for offer in &mut seat.offers {
            let other = named.iter().any(|(tool, model, login)| {
                tool.raw() == seat.tool && *model == offer.model && *login != seat.id
            });
            if other {
                offer.roles.clear();
            }
        }
    }
}

pub fn old_choice<'a>(
    steps: impl Fn(&str) -> &'a [(&'a str, &'a str)] + 'a,
) -> impl Fn(&Job, &mut [Seat], Host, f64) -> Answer + 'a {
    move |job, seats, _, now| {
        let taken = steps(&job.role).iter().find_map(|(tool, model)| {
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
        });
        taken.ok_or_else(Refusal::default)
    }
}
