use super::super::deps::Deps;
use super::super::options::{Options, Tool};
use super::super::outcome::{Outcome, LOGIN_NOT_PREPARED, NO_ROOM};
use super::super::pool::{self, PoolAccount};
use super::super::quota::{self, Verdict};
use super::super::quota_switch::{seat_dir, try_gate, AccountQuota, Progress, Report};
use super::super::role_models;
use super::super::target;
use super::super::watchdog::{self, Watch};
use super::private_seat;
use crate::catalog::roles::Roles;
use crate::transcript::util::now_secs;
use std::fs::{File, TryLockError};
use std::io::Write;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

pub(super) struct Prepared {
    pub(super) account: Option<AccountQuota>,
    pub(super) choice: private_seat::Choice,
    gate: Option<File>,
}

impl Prepared {
    pub(super) fn account_id(&self) -> Option<String> {
        self.account.as_ref().map(|a| a.account.clone())
    }
}

pub(super) fn prepare(options: &Options, deps: &Deps, deadline: Instant) -> Option<Prepared> {
    let mut prepared = Prepared {
        account: None,
        gate: None,
        choice: Default::default(),
    };
    if !deps.reply_limits || !target::of(options.tool).uses_seats() {
        return Some(prepared);
    }
    match tool_gate(deps, options.tool, deadline)? {
        Gate::Held(file) => prepared.gate = Some(file),
        Gate::Unread => return Some(prepared),
        Gate::None => {}
    }
    let Some(switch) = deps.quota_switch.as_ref() else {
        return Some(prepared);
    };
    prepared.account = switch.current(options.tool, deadline);
    private_seat::select(options, deps, &mut prepared, deadline);
    Some(prepared)
}

enum Gate {
    Held(File),
    Unread,
    None,
}

fn tool_gate(deps: &Deps, tool: Tool, deadline: Instant) -> Option<Gate> {
    let Some(source) = &deps.quota else {
        return Some(Gate::None);
    };
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() || deps.stop.load(Ordering::SeqCst) {
            return None;
        }
        match try_gate(&source.dir, tool, false) {
            Ok(file) => return Some(Gate::Held(file)),
            Err(TryLockError::WouldBlock) => {
                std::thread::park_timeout(remaining.min(Duration::from_millis(50)));
            }
            Err(TryLockError::Error(_)) => return Some(Gate::Unread),
        }
    }
}

enum Retry {
    Seat(Prepared),
    Unclean,
    Refused(String),
    Never,
}

fn chooses_a_login(tool: Tool, deps: &Deps, deadline: Instant) -> bool {
    let has_logins = |pool: &dyn pool::Pool| !pool.accounts(tool, deadline).is_empty();
    private_seat::by_the_new_choice(deps)
        && target::of(tool).uses_seats()
        && deps.pool.as_deref().is_some_and(has_logins)
}

fn again(
    options: &Options,
    deps: &Deps,
    avoid: &[String],
    deadline: Instant,
    said: &mut Vec<String>,
) -> Option<Prepared> {
    if !chooses_a_login(options.tool, deps, deadline) {
        return prepare(options, deps, deadline);
    }
    match other_seat(options, deps, avoid, deadline, true) {
        Retry::Seat(next) => return Some(next),
        Retry::Refused(why) => said.push(why),
        Retry::Unclean => said.push(crate::words::delegate::choice_logins_taken().to_string()),
        Retry::Never => {}
    }
    None
}

pub(super) fn refusal(options: &Options, deps: &Deps, prepared: &Prepared) -> Option<String> {
    if !target::of(options.tool).uses_seats() || prepared.choice.private || prepared.choice.no_room
    {
        return None;
    }
    let now = deps.quota.as_ref().map_or_else(now_secs, |s| s.now());
    let model = private_seat::spent_model(options, deps);
    let cached = deps.quota.as_ref().and_then(|s| s.load(options.tool));
    let verdict = quota::verdict(cached.as_ref(), options.tool, model, now);
    let fresh_room_at = cached
        .as_ref()
        .filter(|q| verdict == Verdict::Room && now - q.fetched <= quota::FRESH_AGE_SECS)
        .map(|q| q.fetched);
    let blocked = prepared.account.as_ref().and_then(|a| {
        a.hits
            .iter()
            .filter(|hit| {
                hit.applies(options.tool, model, now)
                    && !fresh_room_at.is_some_and(|fetched| {
                        hit.recorded_at.is_none_or(|recorded| fetched > recorded)
                    })
            })
            .max_by(|a, b| a.expires_at.total_cmp(&b.expires_at))
            .map(|hit| hit.out.clone())
    });
    let out = blocked.or(match verdict {
        Verdict::Out(out) => Some(out),
        Verdict::Room | Verdict::SignedOut => None,
    })?;
    Some(quota::refusal(
        options.tool,
        options.model.as_deref(),
        &out,
        now,
    ))
}

pub(super) fn run(
    mut options: Options,
    deps: &Deps,
    mut prepared: Prepared,
    (started, deadline): (Instant, Instant),
    (watch, misses): (&Watch, &mut Vec<Outcome>),
    err: &mut dyn Write,
) -> Outcome {
    let mut tried = Vec::new();
    let mut attempts = Vec::new();
    let mut skipped = Vec::new();
    let mut retried_on = None;
    let mut resumed = false;
    let mut restart: Option<Options> = None;
    let mut moving: Option<(String, String)> = None;
    let mut first_stall: Option<(String, Duration)> = None;
    let mut moved_to: Option<Tool> = None;
    let outer = deps;
    loop {
        let dog = watch.dog();
        let watched = dog
            .as_ref()
            .map(|dog| watchdog::watched(outer, dog, watch.tick));
        let deps = watched.as_ref().map_or(outer, |(scoped, _)| scoped);
        options.timeout = deadline.saturating_duration_since(Instant::now());
        let account_id = prepared.account_id();
        let turn = prepared.choice.turn.take();
        if let Some(id) = &account_id {
            if !prepared.choice.private && !tried.contains(id) {
                tried.push(id.clone());
            }
        }
        for (id, why) in &prepared.choice.skipped {
            if !tried.contains(id) {
                tried.push(id.clone());
            }
            if !skipped.contains(why) {
                skipped.push(why.clone());
            }
        }
        let mut outcome = if prepared.choice.no_room {
            let mut outcome = Outcome::new(options.tool);
            outcome.model.clone_from(&options.model);
            outcome.error = Some(match &prepared.choice.out {
                Some(out) => quota::refusal(
                    options.tool,
                    options.model.as_deref(),
                    out,
                    deps.quota.as_ref().map_or_else(now_secs, |s| s.now()),
                ),
                None => crate::words::delegate::pool_none_has_room().into(),
            });
            outcome.code = Some(NO_ROOM.into());
            outcome
        } else if options.timeout.is_zero() {
            let mut outcome = Outcome::new(options.tool);
            outcome.timed_out = true;
            outcome
        } else {
            if let Some(meter) = &deps.meter {
                meter.on_plan(options.tool, account_id.as_deref());
            }
            let target = target::of(options.tool);
            if target.uses_seats() {
                if let Some(id) = &account_id {
                    if let Some(recorder) = &deps.recorder {
                        recorder.learned(Some(id), None, None);
                    }
                    if !tried.contains(id) {
                        tried.push(id.clone());
                    }
                    attempts.push(id.clone());
                }
                drop(turn);
                let moved_from = moving.take();
                let seat = prepared.choice.seat.take();
                if let Some(id) = account_id.as_deref().filter(|_| prepared.choice.private) {
                    let out = private_seat::run_private(
                        &options,
                        deps,
                        id,
                        seat,
                        deadline,
                        &mut restart,
                        err,
                    );
                    if out.code.as_deref() == Some(LOGIN_NOT_PREPARED) {
                        if let (Some(switch), Some((from, model))) =
                            (&deps.quota_switch, moved_from)
                        {
                            switch.unmoved(options.tool, &from, &model, deadline);
                        }
                        attempts.pop();
                        skipped.push(crate::words::delegate::seat_unavailable(id));
                        retried_on = None;
                    }
                    resumed &= restart.is_some();
                    out
                } else {
                    target.run(&options, deps, err)
                }
            } else {
                drop(turn);
                target.run(&options, deps, err)
            }
        };
        drop(watched);
        let deps = outer;
        let stalled = dog
            .as_ref()
            .and_then(|dog| dog.stalled())
            .filter(|_| !deps.stop.load(Ordering::SeqCst))
            .filter(|_| outcome.error.is_some() || outcome.timed_out);
        let ended_clean = match (&dog, stalled) {
            (Some(dog), Some(_)) => dog.end_all(),
            _ => false,
        };
        drop(dog);
        if let Some(quiet) = stalled {
            watchdog::mark(&mut outcome, quiet);
            outcome.ended_unclean = !ended_clean;
        }
        let private = prepared.choice.private && account_id.is_some();
        let launched = !prepared.choice.no_room;
        let Prepared { account, gate, .. } = prepared;
        drop(gate);
        let prior_account = account.clone();
        let progress = if launched {
            report_hit(&options, &mut outcome, deps, account, deadline)
        } else {
            Progress::Ignored
        };
        if outcome.error.is_some() || outcome.timed_out {
            let spent = limit_used_up(&options, &outcome, deps, private, &progress);
            outcome.limit_used_up |= spent;
        }
        if progress == Progress::Ignored
            && target::of(options.tool).uses_seats()
            && outcome.error.is_none()
            && !outcome.timed_out
        {
            if let (Some(switch), Some(account)) = (&deps.quota_switch, &prior_account) {
                let now = deps.quota.as_ref().map_or_else(now_secs, |s| s.now());
                let model = outcome
                    .model
                    .as_deref()
                    .or(options.model.as_deref())
                    .unwrap_or_default();
                if account.blocked(options.tool, model, now).is_some() {
                    switch.cleared(options.tool, &account.account, model, deadline);
                }
            }
        }
        if let Some(quiet) = stalled.filter(|_| first_stall.is_none()) {
            let retry = other_seat(&options, deps, &attempts, deadline, ended_clean);
            match retry {
                Retry::Seat(next) => {
                    let mut missed = outcome.clone();
                    missed.account.clone_from(&account_id);
                    missed.attempt_accounts.clone_from(&attempts);
                    misses.push(missed);
                    first_stall = Some((account_id.clone().unwrap_or_default(), quiet));
                    retried_on = next.account_id();
                    let mut fresh = restart.take().unwrap_or_else(|| options.clone());
                    fresh.session = None;
                    options = fresh;
                    resumed = false;
                    prepared = next;
                    continue;
                }
                Retry::Unclean => {
                    outcome
                        .warnings
                        .push(crate::words::delegate::stalled_not_retried(
                            account_id.as_deref().unwrap_or("-"),
                            &(quiet.as_secs() / 60).to_string(),
                        ));
                }
                Retry::Refused(_) | Retry::Never => {
                    match other_tool(&options, deps, deadline, ended_clean) {
                        Ok((fresh, next)) => {
                            let mut missed = outcome.clone();
                            missed.account.clone_from(&account_id);
                            missed.attempt_accounts.clone_from(&attempts);
                            misses.push(missed);
                            first_stall = Some((account_id.clone().unwrap_or_default(), quiet));
                            moved_to = Some(fresh.tool);
                            retried_on = next
                                .account_id()
                                .or_else(|| Some(fresh.tool.raw().to_string()));
                            restart = None;
                            options = fresh;
                            resumed = false;
                            attempts = Vec::new();
                            match &deps.recorder {
                                Some(recorder) if deps.new_choice => recorder.moves_to(&options),
                                Some(recorder) => recorder.drop_account(),
                                None => {}
                            }
                            prepared = next;
                            continue;
                        }
                        Err(elsewhere) => {
                            let here = match retry {
                                Retry::Refused(why) => Some(why),
                                _ => None,
                            };
                            outcome.warnings.extend(elsewhere.or(here));
                        }
                    }
                }
            }
        }
        if let Some(restart) = restart.take() {
            if outcome.code.is_none()
                && super::super::continue_run::failed_to_resume(&outcome)
                && progress == Progress::Ignored
                && !deps.stop.load(Ordering::SeqCst)
                && Instant::now() < deadline
            {
                let before = &attempts[..attempts.len().saturating_sub(1)];
                let said = &mut outcome.warnings;
                if let Some(next) = again(&restart, deps, before, deadline, said) {
                    options = restart;
                    resumed = false;
                    prepared = next;
                    continue;
                }
            }
        }
        if matches!(
            progress,
            Progress::Switched { .. } | Progress::NoRoom { .. }
        ) {
            if let Some(id) = &account_id {
                let why = crate::words::delegate::seat_full(id);
                if !skipped.contains(&why) {
                    skipped.push(why);
                }
            }
        }
        if let Progress::Switched { account } = progress {
            if retried_on.is_none()
                && !deps.stop.load(Ordering::SeqCst)
                && Instant::now() < deadline
            {
                if options.model.is_none() {
                    options.model.clone_from(&outcome.model);
                }
                let said = &mut outcome.warnings;
                if let Some(next) = again(&options, deps, &attempts, deadline, said) {
                    let now = deps.quota.as_ref().map_or_else(now_secs, |s| s.now());
                    let chosen = next.choice.chosen || next.choice.private;
                    let seat = next
                        .account
                        .as_ref()
                        .filter(|a| a.account == account || chosen)
                        .map(|a| a.account.clone());
                    if next.account.as_ref().is_some_and(|a| {
                        seat.as_deref() == Some(a.account.as_str())
                            && a.blocked(
                                options.tool,
                                options.model.as_deref().unwrap_or_default(),
                                now,
                            )
                            .is_none()
                    }) && Instant::now() < deadline
                    {
                        retried_on = seat.or(Some(account));
                        moving = prior_account.as_ref().map(|from| {
                            (
                                from.account.clone(),
                                options.model.clone().unwrap_or_default(),
                            )
                        });
                        if let Some(again) = super::super::continue_run::resume(&options, &outcome)
                        {
                            let fresh = super::super::continue_run::restart(&options, &outcome);
                            if options.tool == Tool::Codex && !next.choice.private {
                                options = fresh;
                            } else {
                                restart = Some(fresh);
                                options = again;
                                resumed = true;
                            }
                        }
                        prepared = next;
                        continue;
                    }
                }
            }
            if let (Some(switch), Some(from)) = (&deps.quota_switch, &prior_account) {
                let model = outcome
                    .model
                    .as_deref()
                    .or(options.model.as_deref())
                    .unwrap_or_default();
                switch.unmoved(options.tool, &from.account, model, deadline);
            }
        } else if let Progress::NoRoom { tried: all } = progress {
            outcome.code = Some(NO_ROOM.into());
            for id in all {
                if !tried.contains(&id) {
                    skipped.push(crate::words::delegate::seat_unavailable(&id));
                    tried.push(id);
                }
            }
        }
        if target::of(options.tool).uses_seats() {
            outcome.account = attempts.last().cloned();
            outcome.attempt_accounts = attempts;
            outcome.tried_accounts = tried;
            outcome.skipped_accounts = skipped;
        }
        outcome.retried_on = retried_on;
        outcome.resumed = resumed && outcome.retried_on.is_some();
        outcome.seconds = started.elapsed().as_secs_f64();
        outcome.private_seat = private && target::of(options.tool).uses_seats();
        if let Some((first, quiet)) = &first_stall {
            let minutes = (quiet.as_secs() / 60).to_string();
            outcome
                .warnings
                .push(match (&outcome.retried_on, moved_to) {
                    (_, Some(tool)) => {
                        crate::words::delegate::stalled_moved_tool(first, &minutes, tool.title())
                    }
                    (Some(next), None) => {
                        crate::words::delegate::stalled_retried(first, &minutes, next)
                    }
                    (None, None) => crate::words::delegate::stalled_retry_failed(first, &minutes),
                });
            if outcome.quiet_secs.is_none() {
                outcome.quiet_secs = Some(quiet.as_secs());
            }
        }
        return outcome;
    }
}

fn other_tool(
    options: &Options,
    deps: &Deps,
    deadline: Instant,
    clean: bool,
) -> Result<(Options, Prepared), Option<String>> {
    if !clean || deps.stop.load(Ordering::SeqCst) || Instant::now() >= deadline {
        return Err(None);
    }
    if !options.write && options.out.is_some() {
        return Err(None);
    }
    let guess = if options.write { "code" } else { "review" };
    let named = deps.asked.role.as_deref().filter(|role| !role.is_empty());
    let role = named.filter(|_| deps.new_choice).unwrap_or(guess);
    let scoped = deps.new_choice.then(|| Deps {
        asked: role_models::Asked {
            role: Some(role.to_string()),
            ..deps.asked.clone()
        },
        ..deps.clone()
    });
    let deps = scoped.as_ref().unwrap_or(deps);
    let roles = Roles::load(deps.catalog_file.as_deref());
    let found = role_models::find_elsewhere(role, &roles, deps, options.tool);
    if found.error.is_some() {
        let now = deps.quota.as_ref().map_or_else(now_secs, |s| s.now());
        return Err(found.waits.then(|| private_seat::no_room(deps, now)));
    }
    let picked = found.picks.iter().find_map(|(name, model, effort)| {
        Tool::from_name(name)
            .filter(|tool| *tool != options.tool)
            .filter(|tool| target::of(*tool).availability(deps).is_ready())
            .map(|tool| (tool, model.clone(), effort.clone()))
    });
    let Some((tool, model, effort)) = picked else {
        return Err(None);
    };
    let mut next = options.clone();
    next.tool = tool;
    next.model = Some(model).filter(|m| !m.is_empty());
    next.effort = Some(effort).filter(|e| !e.is_empty());
    next.session = None;
    if chooses_a_login(tool, deps, deadline) {
        return match other_seat(&next, deps, &[], deadline, true) {
            Retry::Seat(prepared) => Ok((next, prepared)),
            Retry::Refused(why) => Err(Some(why)),
            Retry::Unclean => Err(Some(
                crate::words::delegate::choice_logins_taken().to_string(),
            )),
            Retry::Never => Err(None),
        };
    }
    match prepare(&next, deps, deadline) {
        Some(prepared) if !prepared.choice.no_room => Ok((next, prepared)),
        _ => Err(None),
    }
}

fn other_seat(
    options: &Options,
    deps: &Deps,
    avoid: &[String],
    deadline: Instant,
    clean: bool,
) -> Retry {
    let Some(pool) = deps.pool.as_ref() else {
        return Retry::Never;
    };
    if !target::of(options.tool).uses_seats()
        || deps.stop.load(Ordering::SeqCst)
        || Instant::now() >= deadline
    {
        return Retry::Never;
    }
    let tool = options.tool;
    let turn = match private_seat::turn_to_choose(tool, deps, deadline) {
        Ok(turn) => turn,
        Err(none) => return Retry::Refused(none.why().to_string()),
    };
    let now = deps.quota.as_ref().map_or_else(now_secs, |s| s.now());
    let model = private_seat::spent_model(options, deps);
    let all = pool.accounts(tool, deadline);
    let rows: Vec<PoolAccount> = all
        .iter()
        .filter(|row| !avoid.contains(&row.id))
        .cloned()
        .map(|mut row| {
            row.label.clone_from(&row.id);
            row
        })
        .collect();
    let room = rows.iter().filter(|row| row.active).all(|active| {
        let on_active = Prepared {
            account: Some(AccountQuota {
                account: active.id.clone(),
                hits: active.hits.clone(),
            }),
            choice: private_seat::Choice::default(),
            gate: None,
        };
        refusal(options, deps, &on_active).is_none()
    });
    let waits = deps.new_choice && rows.iter().any(|row| row.may_have_room(tool, model, now));
    let free: Vec<PoolAccount> = rows
        .into_iter()
        .filter(|row| private_seat::open(tool, row, (model, room), now, deps))
        .collect();
    let best = match deps.new_choice {
        true => {
            let logins = (&all[..], free.clone());
            private_seat::chosen_again(options, deps, logins, room, (now, deadline))
        }
        false => {
            let ranking = pool::rank(tool, model, &free, None, room, now);
            ranking.best.map(|best| best.id)
        }
    };
    let Some(row) = best.and_then(|id| free.into_iter().find(|row| row.id == id)) else {
        return match waits {
            true => Retry::Refused(private_seat::no_room(deps, now)),
            false => Retry::Never,
        };
    };
    if !clean {
        return Retry::Unclean;
    }
    let gate = if deps.reply_limits {
        match tool_gate(deps, tool, deadline) {
            Some(Gate::Held(file)) => Some(file),
            Some(Gate::Unread | Gate::None) => None,
            None => return Retry::Unclean,
        }
    } else {
        None
    };
    let seat = if row.active {
        None
    } else {
        let Some(dir) = deps
            .quota
            .as_ref()
            .and_then(|s| seat_dir(&s.dir, tool, &row.id))
        else {
            return Retry::Never;
        };
        match try_gate(&dir, tool, true) {
            Ok(seat) => Some(seat),
            Err(TryLockError::WouldBlock) if deps.new_choice => {
                drop((turn, gate));
                let avoid = [avoid, &[row.id]].concat();
                return match other_seat(options, deps, &avoid, deadline, clean) {
                    Retry::Never => Retry::Unclean,
                    next => next,
                };
            }
            Err(_) => return Retry::Unclean,
        }
    };
    Retry::Seat(Prepared {
        choice: private_seat::Choice {
            private: !row.active,
            chosen: deps.new_choice,
            seat,
            turn,
            ..Default::default()
        },
        account: Some(AccountQuota {
            account: row.id,
            hits: row.hits,
        }),
        gate,
    })
}

fn limit_used_up(
    options: &Options,
    outcome: &Outcome,
    deps: &Deps,
    private: bool,
    progress: &Progress,
) -> bool {
    let now = deps.quota.as_ref().map_or_else(now_secs, |s| s.now());
    let model = outcome.model.as_deref().or(options.model.as_deref());
    let model = model.unwrap_or_default();
    let cache_is_of_its_seat = !private && target::of(options.tool).uses_seats();
    matches!(
        progress,
        Progress::Switched { .. } | Progress::NoRoom { .. }
    ) || outcome.code.as_deref() == Some(NO_ROOM)
        || outcome
            .error
            .as_deref()
            .is_some_and(|said| quota::detect(said).is_some())
        || (cache_is_of_its_seat
            && deps.quota.as_ref().is_some_and(|source| {
                quota::used_up(source.load(options.tool), options.tool, model, now)
            }))
}

fn report_hit(
    options: &Options,
    outcome: &mut Outcome,
    deps: &Deps,
    account: Option<AccountQuota>,
    deadline: Instant,
) -> Progress {
    if !deps.reply_limits
        || !target::of(options.tool).uses_seats()
        || outcome.timed_out
        || deps.stop.load(Ordering::SeqCst)
    {
        return Progress::Ignored;
    }
    let Some(hit) = outcome
        .error
        .as_deref()
        .and_then(quota::detect)
        .or_else(|| {
            outcome
                .error
                .is_none()
                .then(|| quota::detect(&outcome.reply))
                .flatten()
        })
    else {
        return Progress::Ignored;
    };
    let now = deps.quota.as_ref().map_or_else(now_secs, |s| s.now());
    let model = outcome.model.as_deref().or(options.model.as_deref());
    let out = quota::out_of(options.tool, model, &hit, now);
    outcome.error = Some(quota::refusal(options.tool, model, &out, now));
    outcome.code = Some(NO_ROOM.into());
    if let (Some(switch), Some(account)) = (&deps.quota_switch, account) {
        return switch.report(
            options.tool,
            Report {
                account: account.account,
                model: model.map(str::to_owned),
                hit,
            },
            deadline,
        );
    }
    if let Some(source) = &deps.quota {
        quota::mark_out(source, options.tool, model, &hit);
    }
    Progress::Ignored
}

#[cfg(test)]
#[path = "command_move_tests.rs"]
mod move_tests;

#[cfg(test)]
#[path = "command_again_tests.rs"]
mod again_tests;

#[cfg(test)]
#[path = "command_turn_tests.rs"]
mod turn_tests;
