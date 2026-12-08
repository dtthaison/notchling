use super::super::deps::Deps;
use super::super::options::{Options, Tool};
use super::super::outcome::Outcome;
use super::super::quota::{self, Verdict};
use super::super::quota_switch::{try_gate, AccountQuota, Progress, Report};
use super::super::{agy_run, claude_run, codex_run};
use crate::transcript::util::now_secs;
use std::fs::{File, TryLockError};
use std::io::Write;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

pub(super) struct Prepared {
    account: Option<AccountQuota>,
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
    };
    let Some(switch) = deps
        .quota_switch
        .as_ref()
        .filter(|_| deps.reply_limits && options.tool != Tool::Claude)
    else {
        return Some(prepared);
    };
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
    prepared.account = switch.current(options.tool, deadline);
    Some(prepared)
}

pub(super) fn refusal(options: &Options, deps: &Deps, prepared: &Prepared) -> Option<String> {
    if options.tool == Tool::Claude {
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
    let mut retried_on = None;
    let mut resumed = false;
    let mut restart: Option<Options> = None;
    loop {
        options.timeout = deadline.saturating_duration_since(Instant::now());
        let mut outcome = if options.timeout.is_zero() {
            let mut outcome = Outcome::new(options.tool);
            outcome.timed_out = true;
            outcome
        } else {
            match options.tool {
                Tool::Codex => codex_run::run(&options, deps),
                Tool::Claude => claude_run::run(&options, deps),
                Tool::Agy => {
                    super::trust_folder(&options.folder, deps, err);
                    agy_run::run(&options, deps, err)
                }
            }
        };
        let Prepared { account, gate } = prepared;
        drop(gate);
        let prior_account = account.clone();
        let progress = report_hit(
            &options,
            &mut outcome,
            deps,
            account,
            deadline,
            retried_on.is_none(),
        );
        if progress == Progress::Ignored
            && options.tool != Tool::Claude
            && outcome.error.is_none()
            && !outcome.timed_out
        {
            if let (Some(switch), Some(account)) = (&deps.quota_switch, prior_account) {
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
            if super::super::continue_run::failed_to_resume(&outcome)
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
                    if next.account.as_ref().is_some_and(|a| {
                        a.account == account
                            && a.blocked(
                                options.tool,
                                options.model.as_deref().unwrap_or_default(),
                                now,
                            )
                            .is_none()
                    }) && Instant::now() < deadline
                    {
                        retried_on = Some(account);
                        if let Some(again) = super::super::continue_run::resume(&options, &outcome)
                        {
                            restart = Some(super::super::continue_run::restart(&options, &outcome));
                            options = again;
                            resumed = true;
                        }
                        prepared = next;
                        continue;
                    }
                }
            }
        } else if let Progress::NoRoom { tried } = progress {
            outcome.tried_accounts = tried;
        } else if progress == Progress::Pending
            && retried_on.is_none()
            && Instant::now() >= deadline
        {
            outcome.timed_out = true;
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
    wait: bool,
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
            &deps.stop,
            wait,
        );
    }
    if let Some(source) = &deps.quota {
        quota::mark_out(source, options.tool, model, &hit);
    }
    Progress::Ignored
}
