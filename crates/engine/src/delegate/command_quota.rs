use super::super::deps::Deps;
use super::super::options::{Options, Tool};
use super::super::outcome::Outcome;
use super::super::quota::{self, Verdict};
use super::super::quota_switch::{try_gate, AccountQuota, Progress, Report};
use super::super::{agy_run, claude_run, codex_run};
use super::private_seat;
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
    if !deps.reply_limits || options.tool == Tool::Claude {
        return Some(prepared);
    }
    if let Some(source) = &deps.quota {
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() || deps.stop.load(Ordering::SeqCst) {
                return None;
            }
            match try_gate(&source.dir, options.tool, false) {
                Ok(file) => {
                    prepared.gate = Some(file);
                    break;
                }
                Err(TryLockError::WouldBlock) => {
                    std::thread::park_timeout(remaining.min(Duration::from_millis(50)));
                }
                Err(TryLockError::Error(_)) => return Some(prepared),
            }
        }
    }
    let Some(switch) = deps.quota_switch.as_ref() else {
        return Some(prepared);
    };
    prepared.account = switch.current(options.tool, deadline);
    private_seat::select(options, deps, &mut prepared, deadline);
    Some(prepared)
}

pub(super) fn refusal(options: &Options, deps: &Deps, prepared: &Prepared) -> Option<String> {
    if options.tool == Tool::Claude || prepared.choice.private || prepared.choice.no_room {
        return None;
    }
    let now = deps.quota.as_ref().map_or_else(now_secs, |s| s.now());
    let model = options.model.as_deref().unwrap_or_default();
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
    started: Instant,
    deadline: Instant,
    err: &mut dyn Write,
) -> Outcome {
    let mut tried = Vec::new();
    let mut attempts = Vec::new();
    let mut skipped = Vec::new();
    let mut retried_on = None;
    let mut resumed = false;
    let mut restart: Option<Options> = None;
    let mut moving: Option<(String, String)> = None;
    loop {
        options.timeout = deadline.saturating_duration_since(Instant::now());
        let account_id = prepared.account_id();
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
            outcome.error = Some(notchling_locale::delegate::pool_none_has_room().into());
            outcome.code = Some("no_room".into());
            outcome
        } else if options.timeout.is_zero() {
            let mut outcome = Outcome::new(options.tool);
            outcome.timed_out = true;
            outcome
        } else {
            match options.tool {
                Tool::Codex | Tool::Agy => {
                    if let Some(id) = &account_id {
                        if let Some(recorder) = &deps.recorder {
                            recorder.learned(Some(id), None, None);
                        }
                        if !tried.contains(id) {
                            tried.push(id.clone());
                        }
                        attempts.push(id.clone());
                    }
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
                        if out.code.as_deref() == Some("login_prepare_failed") {
                            if let (Some(switch), Some((from, model))) =
                                (&deps.quota_switch, moved_from)
                            {
                                switch.unmoved(options.tool, &from, &model, deadline);
                            }
                            attempts.pop();
                            skipped.push(notchling_locale::delegate::seat_unavailable(id));
                            retried_on = None;
                        }
                        resumed &= restart.is_some();
                        out
                    } else if options.tool == Tool::Agy {
                        super::trust_folder(&options.folder, deps, err);
                        agy_run::run(&options, deps, err)
                    } else {
                        codex_run::run(&options, deps)
                    }
                }
                Tool::Claude => claude_run::run(&options, deps),
            }
        };
        let Prepared { account, gate, .. } = prepared;
        drop(gate);
        let prior_account = account.clone();
        let progress = report_hit(&options, &mut outcome, deps, account, deadline);
        if progress == Progress::Ignored
            && options.tool != Tool::Claude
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
        if let Some(restart) = restart.take() {
            if outcome.code.is_none()
                && super::super::continue_run::failed_to_resume(&outcome)
                && progress == Progress::Ignored
                && !deps.stop.load(Ordering::SeqCst)
                && Instant::now() < deadline
            {
                if let Some(next) = prepare(&restart, deps, deadline) {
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
                let why = notchling_locale::delegate::seat_full(id);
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
                if let Some(next) = prepare(&options, deps, deadline) {
                    let now = deps.quota.as_ref().map_or_else(now_secs, |s| s.now());
                    let seat = next
                        .account
                        .as_ref()
                        .filter(|a| a.account == account || next.choice.private)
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
            outcome.code = Some("no_room".into());
            for id in all {
                if !tried.contains(&id) {
                    skipped.push(notchling_locale::delegate::seat_unavailable(&id));
                    tried.push(id);
                }
            }
        }
        if options.tool != Tool::Claude {
            outcome.account = attempts.last().cloned();
            outcome.attempt_accounts = attempts;
            outcome.tried_accounts = tried;
            outcome.skipped_accounts = skipped;
        }
        outcome.retried_on = retried_on;
        outcome.resumed = resumed && outcome.retried_on.is_some();
        outcome.seconds = started.elapsed().as_secs_f64();
        return outcome;
    }
}

fn report_hit(
    options: &Options,
    outcome: &mut Outcome,
    deps: &Deps,
    account: Option<AccountQuota>,
    deadline: Instant,
) -> Progress {
    if !deps.reply_limits
        || options.tool == Tool::Claude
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
