use super::{error, store::Run};
use crate::checks_ops::ChecksOps;
use crate::checks_sets::required_path;
use crate::inbox_ops::{Responder, Why};
use notchling_engine::inbox::{Action, ActionId, Item, Kind, State};
use notchling_local_api::{ApiError, Caller, ErrorCode, Tier};
use notchling_locale::inbox as t;
use notchling_work::checks::config::sha256_hex;
use notchling_work::checks::ledger::DAY_MS;
use notchling_work::checks::nightly::{Finding, Window};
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
    why: Why,
}

impl Responder for Change {
    fn answered(&self, _item: &Item, action: ActionId) -> bool {
        if action != ActionId::Choice1 {
            return action == ActionId::Choice2;
        }
        let Some(checks) = self.checks.upgrade() else {
            return self.why.refuse(t::refused_stopping());
        };
        let Some(store) = &checks.nightly.store else {
            return self.why.refuse(t::refused_not_saved());
        };
        let root = Path::new(&self.project);
        if !checks.nightly.org(root).is_ok_and(|org| org == self.org) {
            return self.why.refuse(t::refused_organization());
        }
        if store.window(&self.project, &self.org).ok() != Some(self.previous) {
            return self.why.refuse(t::refused_hours());
        }
        let saved = store
            .set_window(&self.project, &self.org, self.window)
            .is_ok();
        self.why.done_or(saved, t::refused_not_saved())
    }

    fn refusal_note(&self) -> Option<String> {
        self.why.take()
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
        let base = format!(
            "checks-window:{}",
            sha256_hex(json!([project, org, window]).to_string().as_bytes())
        );
        let decided = inbox
            .items()
            .iter()
            .filter(|i| i.state != State::Open && i.id.starts_with(&format!("{base}:")))
            .count();
        let item = Item {
            id: format!("{base}:{decided}"),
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
            why: Why::default(),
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
        let result = store.morning(day, hour < 9).and_then(|groups| {
            for (org, runs) in groups {
                let later = store.digested(day, &org)?;
                let name = self.nightly.org_name(&org);
                inbox.raise(digest(&org, &name, &runs, day, later, now), None);
                let jobs: Vec<&str> = runs.iter().map(|r| r.job.as_str()).collect();
                store.mark(day, &jobs)?;
            }
            Ok(())
        });
        *self
            .nightly
            .digest_error
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = result.err();
    }

    pub(super) fn ask_run_now(&self, root: &Path) -> Result<Value, ApiError> {
        let project = root.display().to_string();
        let org = self.nightly.org(root)?;
        let store = self.nightly.store()?;
        let now = (self.clock)();
        let recent = store
            .since(&project, &org, now - super::SINCE_MS)
            .map_err(ApiError::internal)?;
        if super::cooling(&recent, now) {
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
            why: Why::default(),
        };
        let card = inbox.raise(item, Some(Arc::new(responder)));
        Ok(json!({"card":card,"pending":true,"project":project}))
    }
}

struct RunNow {
    checks: Weak<ChecksOps>,
    project: String,
    org: String,
    why: Why,
}

fn not_run(error: &ApiError) -> &'static str {
    if error.code == ErrorCode::NeedsApproval {
        return t::refused_run_approve();
    }
    let reason = error.data.as_ref().and_then(|d| d["reason"].as_str());
    match reason {
        Some("busy" | "cooldown") => t::refused_run_recent(),
        Some("cluster_off") => t::refused_cluster_off(),
        _ => t::refused_not_started(),
    }
}

impl Responder for RunNow {
    fn answered(&self, item: &Item, action: ActionId) -> bool {
        if action != ActionId::Choice1 {
            return action == ActionId::Choice2;
        }
        let Some(checks) = self.checks.upgrade() else {
            return self.why.refuse(t::refused_stopping());
        };
        let root = Path::new(&self.project);
        if !checks.nightly.org(root).is_ok_and(|org| org == self.org) {
            return self.why.refuse(t::refused_organization());
        }
        let jobs = match checks.schedule(root, true) {
            Ok(sent) => sent["jobs"].as_array().is_some_and(|j| !j.is_empty()),
            Err(error) => return self.why.refuse(not_run(&error)),
        };
        if jobs {
            return true;
        }
        let mut card = item.clone();
        card.detail = t::nightly_run_none().into();
        card.note = None;
        let again = Arc::new(RunNow {
            checks: self.checks.clone(),
            project: self.project.clone(),
            org: self.org.clone(),
            why: Why::default(),
        });
        if let Some(inbox) = checks.gate.inbox.get().cloned() {
            let _ = std::thread::Builder::new()
                .name("nightly-run-now".into())
                .spawn(move || {
                    inbox.raise(card, Some(again));
                });
        }
        false
    }

    fn refusal_note(&self) -> Option<String> {
        self.why.take()
    }
}

fn digest(org: &str, name: &str, runs: &[Run], day: i64, later: bool, now: i64) -> Item {
    let id = match runs.first().filter(|_| later) {
        Some(first) => format!("checks-nightly:{org}:{day}:{}", first.job),
        None => format!("checks-nightly:{org}:{day}"),
    };
    let mut projects = BTreeMap::new();
    let mut private = std::collections::BTreeSet::<&str>::new();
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
        .chain(private.into_iter().map(t::nightly_private))
        .collect::<Vec<_>>()
        .join("\n");
    Item {
        id,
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
