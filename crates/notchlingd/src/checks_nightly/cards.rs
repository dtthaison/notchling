use super::{error, store::Run};
use crate::checks_ops::ChecksOps;
use crate::checks_sets::required_path;
use crate::inbox_ops::Responder;
use notchling_engine::checks::config::sha256_hex;
use notchling_engine::checks::ledger::DAY_MS;
use notchling_engine::checks::nightly::{Finding, Window};
use notchling_engine::inbox::{Action, ActionId, Item, Kind, State};
use notchling_local_api::{ApiError, Caller, Tier};
use notchling_locale::inbox as t;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Weak};

struct Change {
    checks: Weak<ChecksOps>,
    project: String,
    org: String,
    previous: Window,
    window: Window,
}

impl Responder for Change {
    fn answered(&self, _item: &Item, action: ActionId) -> bool {
        if action != ActionId::Choice1 {
            return action == ActionId::Choice2;
        }
        let Some(checks) = self.checks.upgrade() else {
            return false;
        };
        let Some(store) = &checks.nightly.store else {
            return false;
        };
        let root = Path::new(&self.project);
        checks.nightly.org(root).is_ok_and(|org| org == self.org)
            && store.window(&self.project, &self.org).ok() == Some(self.previous)
            && store
                .set_window(&self.project, &self.org, self.window)
                .is_ok()
    }
}

impl ChecksOps {
    pub(crate) fn nightly_window(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let root = required_path(args, "checks.nightly.window")?;
        let project = root.display().to_string();
        let org = self.nightly.org(&root)?;
        let store = self.nightly.store()?;
        let previous = store.window(&project, &org).map_err(ApiError::internal)?;
        let start = args["start"].as_str().unwrap_or_default();
        let end = args["end"].as_str().unwrap_or_default();
        let window =
            Window::parse(start, end).ok_or_else(|| ApiError::bad_request("invalid_window"))?;
        if previous == window || caller.tier == Tier::App {
            store
                .set_window(&project, &org, window)
                .map_err(ApiError::internal)?;
            return Ok(json!({"project":project,"window":window.times()}));
        }
        let inbox = self.gate.inbox.get().ok_or_else(|| error("no_inbox"))?;
        let now = (self.clock)();
        let item = Item {
            id: format!(
                "checks-window:{}",
                sha256_hex(json!([project, org, window]).to_string().as_bytes())
            ),
            kind: Kind::Notice,
            title: t::nightly_window_title().into(),
            detail: t::nightly_window_detail(&project, start, end),
            created_ms: now,
            expires_ms: Some(now + DAY_MS),
            actions: vec![
                Action {
                    id: ActionId::Choice1,
                    label: t::nightly_apply().into(),
                    primary: true,
                },
                Action {
                    id: ActionId::Choice2,
                    label: t::evals_not_now().into(),
                    primary: false,
                },
            ],
            state: State::Open,
            ..Default::default()
        };
        let responder = Change {
            checks: self.me.clone(),
            project,
            org,
            previous,
            window,
        };
        let card = inbox.raise(item, Some(Arc::new(responder)));
        Ok(json!({"card":card,"pending":true,"window":previous.times(),"requested":window.times()}))
    }

    pub(super) fn morning(&self, now: i64, local: i64) {
        let hour = local.rem_euclid(DAY_MS) / 3_600_000;
        if !(6..12).contains(&hour) {
            return;
        }
        let Some(inbox) = self.gate.inbox.get() else {
            return;
        };
        let Some(store) = &self.nightly.store else {
            return;
        };
        let day = local.div_euclid(DAY_MS);
        let Ok(groups) = store.morning(day, hour < 9) else {
            return;
        };
        for (org, runs) in groups {
            let name = self.nightly.org_name(&org);
            inbox.raise(digest(&org, &name, &runs, day, now), None);
            let jobs: Vec<&str> = runs.iter().map(|r| r.job.as_str()).collect();
            let _ = store.mark(day, &jobs);
        }
    }

    pub(super) fn ask_run_now(&self, root: &Path) -> Result<Value, ApiError> {
        let project = root.display().to_string();
        let org = self.nightly.org(root)?;
        let store = self.nightly.store()?;
        let now = (self.clock)();
        let recent = store.recent(&project, &org).map_err(ApiError::internal)?;
        if recent
            .iter()
            .any(|r| r.manual && now.saturating_sub(r.started_ms) < super::COOLDOWN_MS)
        {
            return Err(error("cooldown"));
        }
        let inbox = self.gate.inbox.get().ok_or_else(|| error("no_inbox"))?;
        let manual = recent.iter().filter(|r| r.manual).count();
        let item = Item {
            id: format!(
                "checks-run-now:{}",
                sha256_hex(
                    json!([project, org, now.div_euclid(DAY_MS), manual])
                        .to_string()
                        .as_bytes()
                )
            ),
            kind: Kind::Notice,
            title: t::nightly_run_title().into(),
            detail: t::nightly_run_detail(&project),
            created_ms: now,
            expires_ms: Some(now + DAY_MS),
            actions: vec![
                Action {
                    id: ActionId::Choice1,
                    label: t::nightly_run().into(),
                    primary: true,
                },
                Action {
                    id: ActionId::Choice2,
                    label: t::evals_not_now().into(),
                    primary: false,
                },
            ],
            state: State::Open,
            ..Default::default()
        };
        let responder = RunNow {
            checks: self.me.clone(),
            project: project.clone(),
            org,
        };
        let card = inbox.raise(item, Some(Arc::new(responder)));
        Ok(json!({"card":card,"pending":true,"project":project}))
    }
}

struct RunNow {
    checks: Weak<ChecksOps>,
    project: String,
    org: String,
}

impl Responder for RunNow {
    fn answered(&self, _item: &Item, action: ActionId) -> bool {
        if action != ActionId::Choice1 {
            return action == ActionId::Choice2;
        }
        let Some(checks) = self.checks.upgrade() else {
            return false;
        };
        let root = Path::new(&self.project);
        checks.nightly.org(root).is_ok_and(|org| org == self.org)
            && checks.schedule(root, true).is_ok()
    }
}

fn digest(org: &str, name: &str, runs: &[Run], day: i64, now: i64) -> Item {
    let mut projects = BTreeMap::new();
    let mut private = std::collections::BTreeSet::new();
    for run in runs {
        if super::PROBLEMS.contains(&run.state.as_str()) {
            private.insert(&run.repo);
            continue;
        }
        let (jobs, failed, missed, crashes) = projects.entry(&run.repo).or_insert((0, 0, 0, 0));
        *jobs += 1;
        if run.state != "pass" {
            *failed += 1
        }
        for finding in &run.findings {
            match finding {
                Finding::Mutant { .. } => *missed += 1,
                Finding::Fuzz { .. } => *crashes += 1,
            }
        }
    }
    let detail = projects
        .into_iter()
        .map(|(repo, (jobs, failed, missed, crashes))| {
            t::nightly_summary(repo, jobs, failed, missed, crashes)
        })
        .chain(private.into_iter().map(|repo| t::nightly_private(repo)))
        .collect::<Vec<_>>()
        .join("\n");
    Item {
        id: format!("checks-nightly:{org}:{day}"),
        kind: Kind::Notice,
        title: t::nightly_title(name),
        detail,
        created_ms: now,
        expires_ms: Some(now + 7 * DAY_MS),
        actions: vec![Action {
            id: ActionId::Done,
            label: t::checks_gate_dismiss().into(),
            primary: false,
        }],
        state: State::Open,
        ..Default::default()
    }
}
