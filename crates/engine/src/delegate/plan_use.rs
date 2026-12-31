use super::addresses::Keys;
use super::deps::Deps;
use super::options::Tool;
use super::pool::{Pool, PoolAccount};
use super::record::{PlanUse, Recorder};
use super::role_models::chat_tool;
use crate::transcript::util::now_secs;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

const READ_WITHIN: Duration = Duration::from_secs(1);

#[derive(Clone)]
pub struct Plans {
    pub pool: Arc<dyn Pool>,
    pub account: Option<String>,
}

impl Plans {
    pub fn of(pool: Arc<dyn Pool>) -> Plans {
        Plans {
            pool,
            account: None,
        }
    }
}

#[derive(Clone)]
pub(super) struct Gauge {
    plans: Option<Plans>,
    chat: Option<Tool>,
    keys: Arc<Keys>,
}

impl Gauge {
    pub(super) fn of(deps: &Deps) -> Gauge {
        let all = deps.pool.clone().map(Plans::of);
        let data = deps.catalog_file.as_deref().and_then(Path::parent);
        Gauge {
            plans: deps.plans.clone().or(all),
            chat: chat_tool(deps),
            keys: Arc::new(data.map(Keys::of).unwrap_or_default()),
        }
    }

    pub(super) fn account(&self, tool: Tool) -> Option<String> {
        let named = self.plans.as_ref()?.account.as_ref()?;
        Some(self.keys.of_account(tool.raw(), named))
    }

    fn used(
        &self,
        tool: Tool,
        rows: &[PoolAccount],
        model: &str,
        account: Option<&str>,
    ) -> Option<PlanUse> {
        let key = |id: &str| self.keys.of_account(tool.raw(), id);
        let row = match account {
            Some(name) => rows
                .iter()
                .find(|row| row.label == name || key(&row.id) == key(name)),
            None => rows.iter().find(|row| row.active),
        }?;
        let mut seen = row.plan_use(tool, model)?;
        seen.account = key(&row.id);
        seen.chat = self.chat == Some(tool) && (row.active || row.asking);
        Some(seen)
    }
}

type Told = Receiver<Vec<PoolAccount>>;

struct Stay {
    tool: Tool,
    account: Option<String>,
    model: Option<String>,
    start: Told,
    end: Option<Told>,
}

pub struct Meter {
    gauge: Gauge,
    recorder: Arc<Recorder>,
    stays: Mutex<Vec<Stay>>,
}

impl Meter {
    pub(super) fn open(gauge: Gauge, recorder: Arc<Recorder>, tool: Tool) -> Meter {
        let account = recorder.kept().account;
        let meter = Meter {
            gauge,
            recorder,
            stays: Mutex::default(),
        };
        let first = meter.stay(tool, account);
        meter.lock().push(first);
        meter
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Stay>> {
        self.stays.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn ask(&self, tool: Tool, heard: impl FnOnce(&[PoolAccount]) + Send + 'static) -> Told {
        let (tell, told) = mpsc::channel();
        if let Some(plans) = &self.gauge.plans {
            let pool = plans.pool.clone();
            std::thread::spawn(move || {
                let rows = pool.accounts(tool, Instant::now() + READ_WITHIN);
                heard(&rows);
                let _ = tell.send(rows);
            });
        }
        told
    }

    fn stay(&self, tool: Tool, account: Option<String>) -> Stay {
        let (gauge, recorder, name) = (self.gauge.clone(), self.recorder.clone(), account.clone());
        let before = recorder.kept();
        let (model, left) = (before.model, before.earlier_plans.len());
        let start = self.ask(tool, move |rows| {
            let model = model.unwrap_or_default();
            let seen = gauge.used(tool, rows, &model, name.as_deref());
            recorder.save(|r| {
                if r.earlier_plans.len() == left && r.use_at_end.is_none() {
                    r.use_at_start = seen;
                }
            });
        });
        Stay {
            tool,
            account,
            model: None,
            start,
            end: None,
        }
    }

    pub(super) fn on_plan(&self, tool: Tool, account: Option<&str>) {
        let mut stays = self.lock();
        let Some(last) = stays.last_mut() else {
            return;
        };
        let key = |id: &str| self.gauge.keys.of_account(tool.raw(), id);
        let moved = account.is_some_and(|id| last.account.as_deref().map(key) != Some(key(id)));
        if last.tool == tool && !moved {
            return;
        }
        last.model = self.recorder.kept().model;
        last.end = Some(self.ask(last.tool, |_| {}));
        let own = last.account.as_deref();
        let left = own.map(|id| self.gauge.keys.of_account(last.tool.raw(), id));
        self.recorder
            .save(|r| r.leave_plan(left.as_deref(), now_secs()));
        let next = self.stay(tool, account.map(String::from));
        stays.push(next);
    }

    fn read(&self, stay: Stay, until: Instant) -> (Option<PlanUse>, Option<PlanUse>) {
        let hear = |told: Told| {
            let left = until.saturating_duration_since(Instant::now());
            told.recv_timeout(left).unwrap_or_default()
        };
        let model = stay.model.unwrap_or_default();
        let used = |rows: &[PoolAccount], account: Option<&str>| {
            self.gauge.used(stay.tool, rows, &model, account)
        };
        let start = used(&hear(stay.start), stay.account.as_deref());
        let own = start.as_ref().map(|seen| seen.account.clone());
        let own = own.or(stay.account);
        let end = stay.end.and_then(|told| used(&hear(told), own.as_deref()));
        (start, end)
    }

    pub(super) fn close(&self) {
        let mut stays = std::mem::take(&mut *self.lock());
        let Some(last) = stays.last_mut().filter(|_| self.gauge.plans.is_some()) else {
            return;
        };
        last.model = self.recorder.kept().model;
        last.end = Some(self.ask(last.tool, |_| {}));
        let until = Instant::now() + READ_WITHIN;
        let mut read: Vec<_> = stays
            .into_iter()
            .map(|stay| self.read(stay, until))
            .collect();
        let last = read.pop().unwrap_or_default();
        self.recorder.save(|r| {
            let run = r.earlier_plans.len().saturating_sub(read.len());
            for (left, (start, end)) in r.earlier_plans.iter_mut().skip(run).zip(read) {
                if let Some(seen) = &start {
                    left.account.clone_from(&seen.account);
                }
                (left.start, left.end) = (start, end);
            }
            (r.use_at_start, r.use_at_end) = last;
        });
    }
}

#[cfg(test)]
#[path = "plan_use_tests.rs"]
mod tests;
