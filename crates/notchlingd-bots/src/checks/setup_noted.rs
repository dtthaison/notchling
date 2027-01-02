use super::setup::{check_hook_reply, Installer};
use super::setup_queue::QueuedJob;
use crate::checks_ops::ChecksOps;
use crate::install_ops::InstallOps;
use crate::setup_cards::forbidden;
use notchling_local_api::{ApiError, Caller};
use notchling_locale as t;
use notchling_work::checks::gate::ProjectGate;
use notchling_work::checks::undo::{Approved, GateWrote, Hooked, Record, Setups};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Busy {
    Setup,
    Undo,
}

#[derive(Default)]
pub struct Undo {
    pub(crate) records: Option<Setups>,
    pub(crate) stops: Arc<Stops>,
    pub(crate) remove_hook: OnceLock<Installer>,
    busy: Mutex<BTreeMap<String, Busy>>,
}

impl Undo {
    pub(crate) fn new(data_dir: Option<&Path>) -> Undo {
        Undo {
            records: data_dir.map(Setups::new),
            ..Undo::default()
        }
    }

    fn marks(&self) -> MutexGuard<'_, BTreeMap<String, Busy>> {
        self.busy.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn busy(&self, project: &str) -> Option<Busy> {
        self.marks().get(project).copied()
    }

    pub(crate) fn all(&self) -> Vec<Record> {
        let all = self.records.as_ref().and_then(|all| all.all().ok());
        all.unwrap_or_default()
    }

    pub(crate) fn undone(&self) -> BTreeSet<String> {
        let all = self.all().into_iter().filter(|r| r.undone_ms.is_some());
        all.map(|r| r.setup).collect()
    }
}

pub(crate) struct Held<'a> {
    ops: &'a ChecksOps,
    project: String,
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        let held = self.ops.upgrades.undo.marks().remove(&self.project);
        if held == Some(Busy::Undo) {
            self.ops.pump_later(self.project.clone());
        }
    }
}

type Flags = Vec<(String, Arc<AtomicBool>)>;

#[derive(Default)]
pub(crate) struct Stops {
    running: Mutex<Flags>,
    ended: Condvar,
}

pub(crate) struct Running {
    stops: Arc<Stops>,
    pub(crate) flag: Arc<AtomicBool>,
}

impl Running {
    pub(crate) fn stopped(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let ours = |flag: &Arc<AtomicBool>| Arc::ptr_eq(flag, &self.flag);
        self.stops.hold().retain(|(_, flag)| !ours(flag));
        self.stops.ended.notify_all();
    }
}

impl Stops {
    fn hold(&self) -> MutexGuard<'_, Flags> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn enter(self: &Arc<Self>, job: &str) -> Running {
        let flag = Arc::new(AtomicBool::new(false));
        self.hold().push((job.to_string(), flag.clone()));
        Running {
            stops: self.clone(),
            flag,
        }
    }

    pub(crate) fn stop(&self, job: &str, within: Duration) -> bool {
        let running = self.hold();
        for (_, flag) in running.iter().filter(|(name, _)| name == job) {
            flag.store(true, Ordering::SeqCst);
        }
        let there = |all: &mut Flags| all.iter().any(|(name, _)| name == job);
        let waited = self.ended.wait_timeout_while(running, within, there);
        let (running, late) = waited.unwrap_or_else(|e| e.into_inner());
        drop(running);
        !late.timed_out()
    }
}

pub(crate) struct Noted<'a> {
    records: Option<&'a Setups>,
    setup: String,
}

impl Noted<'_> {
    pub(crate) fn note(&self, edit: impl FnOnce(&mut Record)) {
        if let Some(records) = self.records {
            let _ = records.change(&self.setup, edit);
        }
    }

    pub(crate) fn gate(&self, before: ProjectGate, after: ProjectGate) {
        self.note(|r| r.gate = Some(GateWrote { before, after }));
    }
}

impl ChecksOps {
    pub fn link_remove_hook(&self, remove: Installer) {
        let _ = self.upgrades.undo.remove_hook.set(remove);
    }

    pub(crate) fn hold_setup(&self, project: &str, busy: Busy) -> Result<Held<'_>, ApiError> {
        let mut marks = self.upgrades.undo.marks();
        if marks.contains_key(project) {
            return Err(forbidden(t::settings::checks_undo_busy(), "busy"));
        }
        marks.insert(project.to_string(), busy);
        Ok(Held {
            ops: self,
            project: project.to_string(),
        })
    }

    pub(crate) fn begin_noted(&self, setup: &str, project: &str) {
        if let Some(records) = &self.upgrades.undo.records {
            let _ = records.begin(setup, project, (self.clock)());
        }
    }

    pub(crate) fn noted(&self, setup: &str) -> Noted<'_> {
        Noted {
            records: self.upgrades.undo.records.as_ref(),
            setup: setup.to_string(),
        }
    }

    pub(crate) fn noted_pending(
        &self,
        project: &str,
        sets: &BTreeMap<String, String>,
    ) -> Noted<'_> {
        let waits = |r: &Record| r.project == project && r.pending.as_ref() == Some(sets);
        let ours = self.upgrades.undo.all().into_iter().rev().find(waits);
        self.noted(&ours.map(|r| r.setup).unwrap_or_default())
    }

    pub(crate) fn undoes(&self, waited: &QueuedJob) -> bool {
        let undo = &self.upgrades.undo;
        undo.busy(&waited.project) == Some(Busy::Undo) || undo.undone().contains(&waited.consent_id)
    }

    pub(crate) fn approve_noted(
        &self,
        caller: &Caller,
        body: &Value,
        noted: &Noted<'_>,
    ) -> Result<Value, ApiError> {
        let word = |key: &str| body[key].as_str().unwrap_or_default().to_string();
        let (project, set, hash) = (word("path"), word("set"), word("hash"));
        let given = || {
            let held = self.sets.approvals_ref()?.get(&project, &set, &hash)?;
            (held.hash == hash).then_some(held.at)
        };
        if given().is_some() {
            return self.approve_op(caller, body);
        }
        let ours = Approved {
            set: set.clone(),
            hash: hash.clone(),
            at: None,
        };
        noted.note(|r| r.approvals.push(ours));
        let done = self.approve_op(caller, body);
        let at = given().filter(|_| done.is_ok());
        noted.note(|r| match r.approvals.last_mut() {
            Some(last) if at.is_some() => last.at = at,
            _ => drop(r.approvals.pop()),
        });
        done
    }

    pub fn follow_hook(&self, install: &InstallOps) {
        let me = self.me.clone();
        install.link_gate_moved(Box::new(move |was, now| {
            let Some(checks) = me.upgrade() else {
                return;
            };
            if let Some(records) = &checks.upgrades.undo.records {
                let _ = records.hook_moved(was, now);
            }
        }));
    }

    pub(crate) fn hook_noted(
        &self,
        install: &Installer,
        noted: &Noted<'_>,
    ) -> Result<Value, ApiError> {
        let _held = self.hook_held();
        self.hook_noted_held(install, noted)
    }

    pub(crate) fn hook_noted_held(
        &self,
        install: &Installer,
        noted: &Noted<'_>,
    ) -> Result<Value, ApiError> {
        let install = || install().and_then(check_hook_reply);
        if self.gate_slot() == Some(true) {
            return install();
        }
        noted.note(|r| r.hook = Some(Hooked::default()));
        let done = install();
        let mark = self.gate_mark().filter(|_| done.is_ok());
        let ours = done.is_ok().then_some(Hooked { mark });
        noted.note(|r| r.hook = ours);
        done
    }
}
