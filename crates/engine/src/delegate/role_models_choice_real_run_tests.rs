use super::copy::{copied, Copied, BROKEN, EVENTS};
use super::report::{Report, Side};
use super::*;
use crate::activity::{DbQuery, EventsDb};
use crate::catalog::Catalog;
use crate::cost::account_log::{self, account_at, Entry};
use crate::cost::ledger::{self, Call, Ledger, TOOL_ANTIGRAVITY, TOOL_CLAUDE, TOOL_CODEX};
use crate::delegate::choice::learn::LOOK_BACK;
use crate::delegate::choice::replay::{new_choice, old_choice, replay_all, Chooser, Due, Worths};
use crate::delegate::pool::PoolUse;
use crate::delegate::{claude_account, record_cache, test_support};
use crate::settings::keys::{
    DELEGATE_AGY_ACCOUNTS, DELEGATE_CLAUDE_ACCOUNTS, DELEGATE_CODEX_ACCOUNTS,
};
use crate::tools::acp::fake::FakeSpawner;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

const DAYS: f64 = 14.0;
const MOST_DAYS: f64 = 60.0;
const MOST_SWITCHES: usize = 10_000;
const DAYS_WRONG: &str = "NOTCHLING_REPLAY_DAYS isn't a number of days";
const NO_JOBS: &str = "no delegated jobs in these days";
const NO_SETTINGS: &str = "the settings can't be read";

const TOOLS: [(Tool, &str, &str); 3] = [
    (Tool::Claude, TOOL_CLAUDE, DELEGATE_CLAUDE_ACCOUNTS),
    (Tool::Codex, TOOL_CODEX, DELEGATE_CODEX_ACCOUNTS),
    (Tool::Agy, TOOL_ANTIGRAVITY, DELEGATE_AGY_ACCOUNTS),
];

type Steps = Vec<(String, Vec<(String, String)>)>;
type Switches = Vec<(Tool, Vec<Entry>)>;

pub(super) fn days(given: Option<&str>) -> Result<f64, &'static str> {
    let Some(given) = given else {
        return Ok(DAYS);
    };
    let days = given.trim().parse::<f64>().map_err(|_| DAYS_WRONG)?;
    let fits = days > 0.0 && days <= MOST_DAYS;
    fits.then_some(days).ok_or(DAYS_WRONG)
}

fn offered(roles: &Roles, deps: &Deps) -> (Vec<(Tool, Vec<Offer>)>, Steps) {
    let mut lives = Lives {
        off: switches::off_tools(deps),
        as_marked: true,
        ..Lives::default()
    };
    let (mut offers, mut steps) = (Vec::new(), Vec::new());
    for role in ["code", "read", REVIEW, IMAGE] {
        let mut order: Vec<(String, String)> = Vec::new();
        for step in steps_for(role, roles, deps) {
            let (tool, stand_in) = (step.tool, step.stand_in);
            if lives.off.contains(&tool) {
                continue;
            }
            let Some(one) = settled(role, step, roles, deps, &mut lives) else {
                continue;
            };
            let own = (tool.raw().to_string(), one.model.clone());
            if !order.contains(&own) {
                order.push(own);
            }
            add(&mut offers, tool, (one.model, one.effort), (role, stand_in));
        }
        steps.push((role.to_string(), order));
    }
    (offers, steps)
}

fn calls_of(copy: &Copied, since: f64) -> Result<Vec<Call>, &'static str> {
    let Some(file) = copy.database(ledger::FILE) else {
        return Ok(Vec::new());
    };
    let catalog = Arc::new(Catalog::built_in());
    let ledger = Ledger::open(&file, Vec::new(), catalog).map_err(|_| BROKEN)?;
    Ok(ledger.calls_since(since))
}

fn switches_of(copy: &Copied, keys: &Keys) -> Result<Switches, &'static str> {
    let events = copy.database(EVENTS);
    let events = events.map(|file| EventsDb::open(&file)).transpose();
    let events = events.map_err(|_| BROKEN)?;
    let recorded = |tool: Tool| -> Result<Vec<Entry>, &'static str> {
        let Some(events) = &events else {
            return Ok(Vec::new());
        };
        let wanted = DbQuery {
            kinds: vec!["account.switched".to_string()],
            provider: Some(tool.raw().to_string()),
            limit: MOST_SWITCHES,
            ..DbQuery::default()
        };
        let rows = events.list(&wanted).map_err(|_| BROKEN)?;
        let done = rows.iter().filter(|row| row.outcome == "ok");
        let entry = done.filter_map(|row| {
            Some(Entry {
                at: row.ts as f64 / 1_000.0,
                id: row.went_to()?,
            })
        });
        Ok(entry.collect())
    };
    TOOLS
        .iter()
        .map(|(tool, ..)| {
            let file = match target::of(*tool).claims_account() {
                true => account_log::load(&account_log::path(&copy.data)),
                false => Vec::new(),
            };
            let mut all = account_log::merge(file, recorded(*tool)?);
            for entry in &mut all {
                entry.id = keys.of_account(tool.raw(), &entry.id);
            }
            Ok((*tool, all))
        })
        .collect()
}

#[derive(Default)]
pub(super) struct Missing {
    pub chat: f64,
    pub unpriced: usize,
}

pub(super) struct Bill<'a> {
    pub calls: &'a [Call],
    pub logged: &'a [claude_log::Entry],
    pub switches: &'a [(Tool, Vec<Entry>)],
}

impl Bill<'_> {
    pub fn of_sessions(&self) -> HashMap<String, f64> {
        let mut logged: HashMap<String, f64> = HashMap::new();
        for one in self.logged {
            if let Some((session, cost)) = one.session.as_ref().zip(one.cost_usd) {
                *logged.entry(session.clone()).or_default() += cost;
            }
        }
        let mut all: HashMap<String, f64> = HashMap::new();
        for one in self.calls {
            *all.entry(one.session.clone()).or_default() += one.cost.unwrap_or_default();
        }
        all.extend(logged);
        all
    }

    pub fn spent(&self, records: &Records<'_>) -> (Vec<Spent>, Missing) {
        let mut stays: HashMap<&str, Vec<(f64, String)>> = HashMap::new();
        let mut accounts: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
        for job in records.jobs {
            let Some(session) = job.session.as_deref() else {
                continue;
            };
            for row in records.rows(job).jobs {
                if !row.account.is_empty() {
                    let own = accounts.entry(&job.tool).or_default();
                    own.insert(row.account.clone());
                }
                stays
                    .entry(session)
                    .or_default()
                    .push((row.began, row.account));
            }
        }
        let (mut all, mut missing) = (Vec::new(), Missing::default());
        let stay = |session: &str, at: f64| {
            let own = stays.get(session)?;
            let on = own.iter().rev().find(|(began, _)| *began <= at);
            Some(on.or(own.first())?.1.clone())
        };
        let in_use = |tool: Tool, at: f64| {
            let log = self.switches.iter().find(|(of, _)| *of == tool);
            let own = log.map(|(_, log)| account_at(at, log)).unwrap_or_default();
            let only = || {
                let all = accounts.get(tool.raw()).filter(|all| all.len() == 1)?;
                all.first().cloned()
            };
            match own.is_empty() {
                true => only().unwrap_or_default(),
                false => own,
            }
        };
        for call in self.calls {
            let Some((tool, ..)) = TOOLS.iter().find(|(_, name, _)| *name == call.tool) else {
                continue;
            };
            let Some(work) = call.cost else {
                missing.unpriced += 1;
                continue;
            };
            let job = stay(&call.session, call.ts);
            let chat = job.is_none();
            let account = job.unwrap_or_else(|| in_use(*tool, call.ts));
            if account.is_empty() {
                missing.chat += if chat { work } else { 0.0 };
                continue;
            }
            all.push(Spent {
                tool: *tool,
                account,
                model: call.model.clone(),
                at: call.ts,
                work,
                chat,
            });
        }
        let seen: BTreeSet<&str> = self.calls.iter().map(|one| one.session.as_str()).collect();
        for one in self.logged {
            let session = one.session.as_deref().unwrap_or_default();
            let Some(work) = one.cost_usd.filter(|_| !seen.contains(session)) else {
                continue;
            };
            let tool = Tool::Claude;
            let own = || records.keys.of_account(tool.raw(), &one.account);
            all.push(Spent {
                tool,
                account: stay(session, one.at).unwrap_or_else(own),
                model: one.model.clone().unwrap_or_default(),
                at: one.at,
                work,
                chat: false,
            });
        }
        (all, missing)
    }
}

fn reads_of(records: &Records<'_>) -> Vec<Read> {
    let mut all = Vec::new();
    for job in records.jobs {
        let Some(tool) = Tool::from_name(&job.tool) else {
            continue;
        };
        let key = |name: &str| records.keys.of_account(&job.tool, name);
        for time in log::times_of(job, records.now) {
            let rows = log::all_readings_of(&time, &key).into_iter();
            all.extend(rows.map(|row| Read { tool, row }));
        }
    }
    all
}

fn most_read<'a>(read: impl Iterator<Item = &'a Read>) -> String {
    let mut pools: BTreeMap<&str, usize> = BTreeMap::new();
    for one in read {
        *pools.entry(&one.row.pool).or_default() += 1;
    }
    let most = pools.into_iter().max_by_key(|(_, count)| *count);
    most.map(|(pool, _)| pool.to_string()).unwrap_or_default()
}

pub(super) fn seats_of(
    accounts: &[(Tool, String)],
    offers: &[(Tool, Vec<Offer>)],
    read: &[Read],
    (deps, keys, now): (&Deps, &Keys, f64),
) -> Vec<Place> {
    let building = Building {
        role: REVIEW,
        deps,
        learned: &Learned::default(),
        keys,
        chat: None,
        now,
    };
    let settings = deps.settings_file();
    let mut seats = Vec::new();
    for (tool, account) in accounts {
        let Some((_, offers)) = offers.iter().find(|(of, _)| of == tool) else {
            continue;
        };
        let of_tool = || read.iter().filter(|one| one.tool == *tool);
        let names: Vec<&str> = offers
            .iter()
            .filter_map(|offer| pool_name(*tool, target::spends(*tool, &offer.model)))
            .collect();
        let pools: BTreeSet<&str> = of_tool()
            .map(|one| one.row.pool.as_str())
            .filter(|pool| names.iter().any(|name| pool_matches(name, pool)))
            .collect();
        let listed = TOOLS
            .iter()
            .filter(|(of, ..)| of == tool)
            .flat_map(|(.., key)| claude_account::enabled_in(settings.as_deref(), key))
            .collect::<Vec<String>>();
        let on = listed
            .iter()
            .any(|name| keys.of_account(tool.raw(), name) == *account);
        let any = listed.is_empty() && !target::of(*tool).claims_account();
        let own = PoolAccount {
            id: account.clone(),
            reachable: true,
            off: !(on || any),
            pools: pools
                .iter()
                .map(|name| PoolUse {
                    name: name.to_string(),
                    session: Some(0.0),
                    week: Some(0.0),
                    ..PoolUse::default()
                })
                .collect(),
            ..PoolAccount::default()
        };
        for mut place in building.of_account(*tool, &own, offers) {
            if !pools.contains(place.pool.as_str()) {
                place.pool = most_read(of_tool().filter(|one| one.row.account == *account));
            }
            seats.push(place);
        }
    }
    seats
}

fn learning<'a>(
    past: &'a Past<'a>,
    kinds: &'a [Special],
    main_maker: Option<&'a str>,
) -> impl Fn(&Job, &mut [Place], Host, f64) -> Option<(usize, usize)> + 'a {
    let kept: RefCell<Option<(f64, Learned)>> = RefCell::new(None);
    move |job, seats, host, now| {
        let cutoff = (now / HOUR).floor() * HOUR;
        let mut kept = kept.borrow_mut();
        if kept.as_ref().is_none_or(|(at, _)| *at != cutoff) {
            *kept = Some((cutoff, learn(&past.before(cutoff), cutoff)));
        }
        let (_, learned) = kept.as_ref()?;
        let taken = new_choice(learned, kinds, main_maker)(job, seats, host, now);
        taken
    }
}

fn accounts_of(
    records: &Records<'_>,
    spent: &[Spent],
    (from, to): (f64, f64),
) -> Vec<(Tool, String)> {
    let mut all: BTreeSet<(usize, String)> = BTreeSet::new();
    let place = |tool: Tool| TOOLS.iter().position(|(of, ..)| *of == tool);
    for job in records.jobs {
        let Some(at) = Tool::from_name(&job.tool).and_then(place) else {
            continue;
        };
        let rows = records.rows(job).jobs.into_iter();
        let own = rows.filter(|row| row.ended >= from && !row.account.is_empty());
        all.extend(own.map(|row| (at, row.account)));
    }
    for one in spent.iter().filter(|one| (from..to).contains(&one.at)) {
        all.extend(place(one.tool).map(|at| (at, one.account.clone())));
    }
    all.into_iter()
        .map(|(at, own)| (TOOLS[at].0, own))
        .collect()
}

pub(super) fn replayed(folder: &Path, days: f64, now: f64) -> Result<String, &'static str> {
    let copy = copied(folder)?;
    let span = (now - days * DAY, now);
    let rig = test_support::rig(FakeSpawner::new());
    let deps = Deps {
        catalog_file: Some(copy.data.join("catalog.json")),
        ..rig.deps.clone()
    };
    let settings = deps.settings_file().ok_or(NO_SETTINGS)?;
    crate::settings::Settings::open(&settings).map_err(|_| NO_SETTINGS)?;
    let roles = Roles::load(deps.catalog_file.as_deref());
    let (offers, steps) = offered(&roles, &deps);
    let reviewers: Vec<String> = offers
        .iter()
        .flat_map(|(_, offers)| offers)
        .filter(|offer| offer.roles.iter().any(|role| role == REVIEW))
        .map(|offer| offer.model.clone())
        .collect();
    let keys = Keys::with_emails(&copy.data);
    let listed = record_cache::read_now(&copy.data.join(record::FOLDER));
    let logged = claude_log::load(&copy.data.join(claude_log::FILE_NAME));
    let costs = logged
        .iter()
        .filter_map(|entry| Some((entry.session.clone()?, entry.cost_usd?)))
        .collect();
    let records = Records {
        jobs: &listed.list,
        costs: &costs,
        reviewers: &reviewers,
        keys: &keys,
        now,
    };
    let calls = calls_of(&copy, span.0 - LOOK_BACK)?;
    let switches = switches_of(&copy, &keys)?;
    let bill = Bill {
        calls: &calls,
        logged: &logged,
        switches: &switches,
    };
    let chat = chat_tool(&deps);
    let of_sessions = bill.of_sessions();
    let world = World {
        offers: &offers,
        main_maker: chat.map(Tool::raw),
        spent: &of_sessions,
    };
    let (asked, without_plan) = asked(&records, &world, span);
    if asked.is_empty() {
        return Err(NO_JOBS);
    }
    let (spent, missing) = bill.spent(&records);
    let read = reads_of(&records);
    let accounts = accounts_of(&records, &spent, span);
    let seats = seats_of(&accounts, &offers, &read, (&deps, &keys, now));
    let known = asked.iter().filter(|one| one.known);
    let usual = plans::median(known.map(|one| one.due.work).collect()).unwrap_or(1.0);
    let (plans, sizes) = plans_of(seats, &read, &spent, usual, span);

    let mains = switches.iter().find(|(tool, _)| Some(*tool) == chat);
    let in_chat = |pick: Chooser<'_>, job: &Job, seats: &mut [Place], host: Host, now: f64| {
        for seat in seats.iter_mut() {
            seat.main = mains.is_some_and(|(tool, log)| {
                tool.raw() == seat.tool && account_at(now, log) == seat.key
            });
        }
        pick(job, seats, host, now)
    };
    let order: Vec<(&str, Vec<(&str, &str)>)> = steps
        .iter()
        .map(|(role, own)| {
            let own = own.iter().map(|(a, b)| (a.as_str(), b.as_str()));
            (role.as_str(), own.collect())
        })
        .collect();
    let of_role = |role: &str| {
        let own = order.iter().find(|(own, _)| *own == role);
        own.map_or(&[][..], |(_, steps)| steps.as_slice())
    };
    let kinds = [REVIEW, IMAGE].map(|kind| Special {
        role: kind.to_string(),
        needs: needs_of(kind),
        by_another: is_review(kind),
    });
    let past = Past::of(&records);
    let (old, new) = (
        old_choice(of_role),
        learning(&past, &kinds, world.main_maker),
    );
    let due: Vec<Due> = asked.iter().map(|one| one.due.clone()).collect();
    let run = |pick: Chooser<'_>| {
        let pick = |job: &Job, seats: &mut [Place], host: Host, now: f64| {
            in_chat(pick, job, seats, host, now)
        };
        replay_all(&plans, &due, span, Worths::Shipped, &pick)
    };
    let (old, new) = (run(&old), run(&new));
    let first = records.jobs.iter().map(Delegation::began);
    let before = (span.0 - first.fold(span.0, f64::min)) / DAY;
    let report = Report {
        days,
        before,
        without_plan,
        unread: listed.unread,
        asked: &asked,
        accounts: &accounts,
        plans: &plans,
        sizes: &sizes,
        missing: &missing,
        old: Side::of(&old, &plans, &due),
        new: Side::of(&new, &plans, &due),
    };
    Ok(report.text())
}
