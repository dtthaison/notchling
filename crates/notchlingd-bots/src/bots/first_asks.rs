use notchling_engine::delegate::deps::Deps;
use notchling_engine::delegate::role_models::{Asked, Found};
use notchling_engine::transcript::util::now_secs;
use std::cell::RefCell;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

const LONGEST: f64 = 86_400.0;

type Pick = (String, String, String);
type Job = (String, String);
pub type JobKey = Option<(String, Option<u64>)>;

static TURNS: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static JOBS: RefCell<Vec<(String, u64)>> = const { RefCell::new(Vec::new()) };
}

#[must_use]
pub struct OnJob(PhantomData<*const ()>);

pub fn on_job(job: impl Into<String>) -> OnJob {
    let job = job.into();
    JOBS.with_borrow_mut(|jobs| {
        let same = jobs.last().filter(|(last, _)| *last == job);
        let turn = same.map(|(_, turn)| *turn);
        let turn = turn.unwrap_or_else(|| TURNS.fetch_add(1, Ordering::SeqCst));
        jobs.push((job, turn));
    });
    OnJob(PhantomData)
}

impl Drop for OnJob {
    fn drop(&mut self) {
        JOBS.with_borrow_mut(|jobs| jobs.pop());
    }
}

fn this_job(role: &str) -> Option<(Job, u64)> {
    let last = JOBS.with_borrow(|jobs| jobs.last().cloned());
    last.map(|(job, turn)| ((job, role.to_string()), turn))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Decided {
    pub pick: Pick,
    pub asked: Asked,
}

impl From<Pick> for Decided {
    fn from(pick: Pick) -> Decided {
        let asked = Asked::default();
        Decided { pick, asked }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Said {
    pub picks: Vec<Decided>,
    pub waits: bool,
}

impl Said {
    pub fn of(role: &str, deps: &Deps, found: Found) -> Said {
        let asked = match deps.new_choice {
            true => Asked {
                role: Some(role.to_string()),
                ..deps.asked.clone()
            },
            false => Asked::default(),
        };
        let decided = |pick: Pick| Decided {
            pick,
            asked: asked.clone(),
        };
        Said {
            picks: found.picks.into_iter().map(decided).collect(),
            waits: found.waits,
        }
    }

    pub fn can_start_later(&self) -> bool {
        self.waits || !self.picks.is_empty()
    }

    pub fn plain(&self) -> Vec<Pick> {
        self.picks.iter().map(|one| one.pick.clone()).collect()
    }
}

struct First {
    at: f64,
    began: Option<u64>,
}

struct Made {
    job: Job,
    at: f64,
    picks: Vec<Decided>,
}

#[derive(Default)]
struct Kept {
    first: HashMap<Job, First>,
    made: Vec<Made>,
}

impl Kept {
    fn first_of(&mut self, job: &Job, turn: u64) -> Option<f64> {
        let first = self.first.get(job)?;
        if first.began.is_some_and(|began| began != turn) {
            self.first.remove(job);
            return None;
        }
        Some(first.at)
    }
}

#[derive(Default)]
pub struct FirstAsks {
    kept: Mutex<Kept>,
    on: AtomicBool,
}

impl FirstAsks {
    fn all(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn kept(&self, now: f64) -> MutexGuard<'_, Kept> {
        let recent = |at: f64| (0.0..LONGEST).contains(&(now - at));
        let mut kept = self.all();
        kept.first.retain(|_, first| recent(first.at));
        kept.made.retain(|made| recent(made.at));
        kept
    }

    pub fn of(&self, role: &str, now: f64) -> Option<f64> {
        let (job, turn) = this_job(role)?;
        self.kept(now).first_of(&job, turn)
    }

    pub fn key(&self, role: &str) -> JobKey {
        let (job, turn) = this_job(role).filter(|_| self.on.load(Ordering::SeqCst))?;
        let first = self.all().first_of(&job, turn);
        Some((job.0, first.map(|first| first as u64)))
    }

    pub fn waits(&self, role: &str, now: f64) {
        let Some((job, turn)) = this_job(role) else {
            return;
        };
        let mut kept = self.kept(now);
        if kept.first_of(&job, turn).is_none() {
            let (at, began) = (now.floor(), None);
            kept.first.insert(job, First { at, began });
        }
    }

    pub fn starts(&self) {
        let Some(((started, _), turn)) = this_job("") else {
            return;
        };
        for ((job, _), first) in &mut self.all().first {
            if *job == started {
                first.began = Some(turn);
            }
        }
    }

    pub fn forgets(&self, role: &str) {
        if let Some((job, _)) = this_job(role) {
            self.all().first.remove(&job);
        }
    }

    pub fn decides(&self, role: &str, picks: &[Decided], now: f64) {
        let Some((job, _)) = this_job(role) else {
            return;
        };
        let mut kept = self.kept(now);
        kept.made.retain(|made| made.job != job);
        kept.made.push(Made {
            job,
            at: now.floor(),
            picks: picks.to_vec(),
        });
    }

    pub fn decided(&self, role: Option<&str>, is: impl Fn(&Pick) -> bool) -> Option<Asked> {
        let ((job, _), _) = this_job("")?;
        let kept = self.all();
        let of_it = |(own, its): &Job| *own == job && role.is_none_or(|role| role == its);
        let made = kept.made.iter().rev().filter(|made| of_it(&made.job));
        let mut picks = made.flat_map(|made| &made.picks);
        let own = picks.find(|one| is(&one.pick));
        own.map(|one| one.asked.clone())
    }

    pub fn flags(&self, role: &str, now: f64) -> Vec<String> {
        if !self.on.load(Ordering::SeqCst) {
            return Vec::new();
        }
        let asked = Asked {
            role: Some(role.to_string()),
            waiting_since: self.of(role, now),
            ..Asked::default()
        };
        asked.flags()
    }

    pub fn asking(&self, role: &str, deps: &Deps, ask: impl FnOnce(&Deps) -> Said) -> Said {
        self.on.store(deps.new_choice, Ordering::SeqCst);
        if !deps.new_choice {
            return ask(deps);
        }
        let now = clock(deps);
        let mut deps = deps.clone();
        deps.asked.waiting_since = self.of(role, now);
        let said = ask(&deps);
        self.decides(role, &said.picks, now);
        match said.picks.is_empty() {
            true if said.waits => self.waits(role, now),
            true => self.forgets(role),
            false => {}
        }
        said
    }
}

pub fn clock(deps: &Deps) -> f64 {
    let source = deps.quota.as_ref();
    source.map_or_else(now_secs, |source| source.now())
}

#[cfg(test)]
#[path = "first_asks_tests.rs"]
pub(crate) mod tests;
