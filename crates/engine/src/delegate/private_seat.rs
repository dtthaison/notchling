use super::super::agy_target;
use super::super::deps::Deps;
use super::super::options::{Options, Tool};
use super::super::outcome::{Outcome, LOGIN_NOT_PREPARED};
use super::super::pool::{self, Asker, Caps, PoolAccount};
use super::super::quota::Out;
use super::super::quota_switch::{seat_dir, try_gate, AccountQuota, ModelQuota};
use super::super::role_models::Claim;
use super::super::target;
use super::quota_run::Prepared;
use crate::transcript::util::now_secs;
use crate::words::delegate as words;
use std::fs::{File, TryLockError};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const CHOOSING: &str = "choosing";

#[derive(Default)]
pub(super) struct Choice {
    pub private: bool,
    pub chosen: bool,
    pub no_room: bool,
    pub skipped: Vec<(String, String)>,
    pub seat: Option<File>,
    pub turn: Option<File>,
    pub out: Option<Out>,
}

pub(super) fn select(options: &Options, deps: &Deps, prepared: &mut Prepared, deadline: Instant) {
    let Some(pool) = &deps.pool else { return };
    let tool = options.tool;
    let mut rows = pool.accounts(tool, deadline);
    let Some(active) = rows.iter().find(|row| row.active) else {
        return;
    };
    if prepared
        .account
        .as_ref()
        .is_none_or(|a| a.account != active.id)
    {
        return;
    }
    let now = deps.quota.as_ref().map_or_else(now_secs, |s| s.now());
    let model = spent_model(options, deps);
    let room = super::quota_run::refusal(options, deps, prepared).is_none();
    let left_to_the_choice = deps.new_choice && room && active.closed(tool, model, now).is_none();
    let all_out = pool::all_out(tool, model, &rows, now);
    if let Some(out) = all_out.filter(|_| !left_to_the_choice) {
        for row in rows.iter().filter(|row| !row.unnamed()) {
            let reason =
                skipped(tool, row, model, false, now).unwrap_or_else(|| words::seat_full(&row.id));
            prepared.choice.skipped.push((row.id.clone(), reason));
        }
        prepared.choice.no_room = true;
        prepared.choice.out = Some(out);
        prepared.account = None;
        return;
    }
    let rows_can_move = rows.iter().any(|row| !row.active && row.reachable);
    for row in &mut rows {
        row.label.clone_from(&row.id);
        if row.active && room {
            let keeps = |hit: &ModelQuota| deps.new_choice || hit.out.resets_at.is_some();
            row.hits.retain(|hit| rows_can_move && keeps(hit));
        }
        let reason = skipped(tool, row, model, room, now);
        if let Some(reason) = reason.filter(|_| !row.unnamed()) {
            prepared.choice.skipped.push((row.id.clone(), reason));
        }
    }
    let active_ok = rows
        .iter()
        .any(|row| row.active && skipped(tool, row, model, room, now).is_none());
    if active_ok {
        return;
    }
    let mut locked: Vec<String> = Vec::new();
    let best = loop {
        let free: Vec<PoolAccount> = rows
            .iter()
            .filter(|row| !locked.contains(&row.id))
            .cloned()
            .collect();
        let Some(best) = pool::rank(tool, model, &free, None, room, now).best else {
            break pool::rank(tool, model, &rows, None, room, now).best;
        };
        if best.active {
            break Some(best);
        }
        let gate = deps
            .quota
            .as_ref()
            .and_then(|s| seat_dir(&s.dir, tool, &best.id))
            .map(|dir| try_gate(&dir, tool, true));
        match gate {
            Some(Err(TryLockError::WouldBlock)) => locked.push(best.id.clone()),
            Some(Ok(seat)) => {
                prepared.choice.seat = Some(seat);
                break Some(best);
            }
            _ => break Some(best),
        }
    };
    let Some(best) = best else {
        if left_to_the_choice {
            let own = prepared.account_id();
            let skipped = &mut prepared.choice.skipped;
            skipped.retain(|(id, _)| own.as_ref() != Some(id));
            return;
        }
        prepared.choice.no_room = true;
        prepared.account = None;
        return;
    };
    prepared.choice.private = !best.active;
    prepared.account = rows
        .into_iter()
        .find(|row| row.id == best.id)
        .map(|row| AccountQuota {
            account: row.id,
            hits: row.hits,
        });
}

pub(super) fn spent_model<'a>(options: &'a Options, deps: &Deps) -> &'a str {
    let model = options.model.as_deref().unwrap_or_default();
    match deps.new_choice {
        true => target::spends(options.tool, model),
        false => model,
    }
}

#[derive(Debug)]
pub enum NoTurn {
    Late,
    Closed,
}

impl NoTurn {
    pub fn why(&self) -> &'static str {
        match self {
            NoTurn::Late => words::choice_no_turn(),
            NoTurn::Closed => words::choice_turn_closed(),
        }
    }
}

pub(super) fn by_the_new_choice(deps: &Deps) -> bool {
    deps.new_choice && deps.pool.is_some()
}

pub(super) fn turn_to_choose(
    tool: Tool,
    deps: &Deps,
    deadline: Instant,
) -> Result<Option<File>, NoTurn> {
    let Some(source) = deps.quota.as_ref().filter(|_| by_the_new_choice(deps)) else {
        return Ok(None);
    };
    turn_at(&source.dir, tool, &deps.stop, deadline)
}

pub(super) fn no_room(deps: &Deps, now: f64) -> String {
    let none = words::pool_none_has_room();
    match deps.asked.since(now) {
        Some(since) => {
            let again = words::choice_waiting_since(&format!("{since:.0}"));
            format!("{none}; {again}")
        }
        None => none.to_string(),
    }
}

pub(super) fn turn_at(
    quota_dir: &Path,
    tool: Tool,
    stop: &AtomicBool,
    deadline: Instant,
) -> Result<Option<File>, NoTurn> {
    take(tool, &quota_dir.join(CHOOSING), stop, deadline)
}

fn claim<'a>(options: &Options, deps: &'a Deps, deadline: Instant) -> Option<Claim<'a>> {
    let pool = deps.pool.as_ref()?;
    let others = target::TOOLS.iter().map(|target| target.tool());
    Some(Claim {
        catalog_file: deps.catalog_file.as_deref()?,
        asked: deps.asked.clone(),
        write: options.write,
        chat: deps.caller_tool,
        others: others
            .filter(|tool| *tool != options.tool)
            .map(|tool| (tool, pool.accounts(tool, deadline)))
            .filter(|(tool, rows)| !rows.is_empty() || Claim::counts(*tool, deps))
            .collect(),
    })
}

pub(super) fn open(
    tool: Tool,
    row: &PoolAccount,
    (model, room): (&str, bool),
    now: f64,
    deps: &Deps,
) -> bool {
    match deps.new_choice {
        true => (room || !row.active) && row.closed(tool, model, now).is_none(),
        false => skipped(tool, row, model, room, now).is_none(),
    }
}

fn has_room(
    options: &Options,
    claim: &Claim<'_>,
    (own, rows): (&str, &[PoolAccount]),
    now: f64,
) -> bool {
    let one_at_a_time = !target::of(options.tool).takes_account();
    let mut rows = rows.to_vec();
    for row in &mut rows {
        if row.id == own {
            row.hits.clear();
        } else {
            row.off |= one_at_a_time;
        }
    }
    let asker = Asker {
        caller: None,
        model: options.model.as_deref().unwrap_or_default(),
        caps: Caps::OWN,
    };
    let ranking = claim.rank_on(Some(own), options.tool, &rows, asker, now);
    ranking.best.is_some()
}

pub(super) fn chosen_again(
    options: &Options,
    deps: &Deps,
    (rows, mut open): (&[PoolAccount], Vec<PoolAccount>),
    room: bool,
    (now, deadline): (f64, Instant),
) -> Option<String> {
    let model = spent_model(options, deps);
    let Some(claim) = claim(options, deps, deadline) else {
        open.retain(|row| skipped(options.tool, row, model, room, now).is_none());
        let best = pool::rank(options.tool, model, &open, None, room, now).best;
        return best.map(|best| best.id);
    };
    let kept = deps.recorder.as_ref().map(|recorder| recorder.kept());
    let own = kept.filter(|kept| kept.tool == options.tool.raw());
    let counted_on = own.and_then(|kept| kept.account);
    let mut rows = rows.to_vec();
    for row in &mut rows {
        if counted_on.as_ref() == Some(&row.id) {
            row.jobs = row.jobs.saturating_sub(1);
        }
    }
    while let Some(first) = open.first() {
        let best = pool::rank(options.tool, model, &open, None, room, now).best;
        let next = best.map_or_else(|| first.id.clone(), |best| best.id);
        if has_room(options, &claim, (&next, &rows), now) {
            return Some(next);
        }
        open.retain(|row| row.id != next);
    }
    None
}

pub(super) fn refused_by_the_new_choice(
    options: &Options,
    deps: &Deps,
    prepared: &Prepared,
    deadline: Instant,
) -> Option<String> {
    let pool = deps.pool.as_ref().filter(|_| deps.new_choice)?;
    let own = prepared.account_id()?;
    let now = deps.quota.as_ref().map_or_else(now_secs, |s| s.now());
    let rows = pool.accounts(options.tool, deadline);
    rows.iter().find(|row| row.id == own)?;
    let claim = claim(options, deps, deadline)?;
    let refused = !has_room(options, &claim, (&own, &rows), now);
    refused.then(|| no_room(deps, now))
}

pub(super) fn skipped(
    tool: Tool,
    row: &PoolAccount,
    model: &str,
    room: bool,
    now: f64,
) -> Option<String> {
    if row.off {
        Some(words::pool_off(&row.id))
    } else if row.signed_out {
        Some(words::seat_signed_out(&row.id))
    } else if !row.reachable {
        Some(words::seat_unavailable(&row.id))
    } else if (row.active && !room)
        || row.hits.iter().any(|hit| hit.applies(tool, model, now))
        || row
            .used_for(tool, model)
            .is_some_and(|used| used >= pool::FULL_AT)
    {
        Some(words::seat_full(&row.id))
    } else {
        row.capped(tool, model)
    }
}

fn take(
    tool: Tool,
    dir: &Path,
    stop: &AtomicBool,
    deadline: Instant,
) -> Result<Option<File>, NoTurn> {
    while !stop.load(Ordering::SeqCst) {
        if Instant::now() >= deadline {
            return Err(NoTurn::Late);
        }
        match try_gate(dir, tool, true) {
            Ok(file) => return Ok(Some(file)),
            Err(TryLockError::WouldBlock) => std::thread::park_timeout(
                deadline
                    .saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(50)),
            ),
            Err(TryLockError::Error(_)) => return Err(NoTurn::Closed),
        }
    }
    Ok(None)
}

pub(super) fn run_private(
    options: &Options,
    deps: &Deps,
    account: &str,
    seat: Option<File>,
    deadline: Instant,
    restart: &mut Option<Options>,
    err: &mut dyn std::io::Write,
) -> Outcome {
    let failure = || {
        let mut out = Outcome::new(options.tool);
        out.error = Some(if options.tool == Tool::Agy {
            words::agy_not_prepared().into()
        } else {
            words::codex_home_failed(account)
        });
        out.code = Some(LOGIN_NOT_PREPARED.into());
        out.timed_out = Instant::now() >= deadline;
        out
    };
    let Some(switch) = &deps.quota_switch else {
        return failure();
    };
    let Some(dir) = deps
        .quota
        .as_ref()
        .and_then(|s| seat_dir(&s.dir, options.tool, account))
    else {
        return failure();
    };
    let waited = || take(options.tool, &dir, &deps.stop, deadline);
    let Some(seat) = seat.or_else(|| waited().ok().flatten()) else {
        return failure();
    };
    if options.tool == Tool::Agy {
        let mut scoped = deps.clone();
        let mut next = options.clone();
        next.timeout = deadline.saturating_duration_since(Instant::now());
        let finish = match switch.agy_home(account, &next, &mut scoped) {
            Ok(finish) => finish,
            Err(message) => {
                let mut out = failure();
                out.error = Some(message);
                return out;
            }
        };
        next.timeout = deadline.saturating_duration_since(Instant::now());
        let mut out = if next.timeout.is_zero()
            || deps.stop.load(Ordering::SeqCst)
            || scoped.agy_home.is_none()
        {
            failure()
        } else {
            super::trust_folder(&next.folder, &scoped, err);
            agy_target::run_through(&next, &scoped, err)
        };
        if !finish(&mut out, err) {
            out.error = Some(words::agy_save_failed().into());
            out.code = Some("login_save_failed".into());
        }
        return out;
    }
    super::codex_seat::run(
        options,
        deps,
        account,
        (&dir, &seat),
        deadline,
        (restart, err),
        failure,
    )
}

#[cfg(test)]
#[path = "private_seat_choice_tests.rs"]
mod choice_tests;
