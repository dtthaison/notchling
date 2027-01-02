use std::collections::{BTreeMap, BTreeSet};

use notchling_locale as t;
use serde_json::Value;

use crate::actions::SendFailure;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub setup: String,
    pub hash: String,
    back: Vec<String>,
    stays: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    pub note: Option<String>,
    pub back: Vec<String>,
    pub stays: Vec<String>,
    pub failed: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Undo {
    project: Option<String>,
    plan: Option<Plan>,
    shows_plan: bool,
    moved: bool,
    stale: bool,
    reading: bool,
    unread: Option<String>,
    round: u64,
    running: BTreeSet<String>,
    said: Said,
    left: BTreeMap<String, Said>,
}

fn texts(rows: &Value) -> Vec<String> {
    let rows = rows.as_array().into_iter().flatten();
    let texts = rows.filter_map(|row| row["text"].as_str());
    texts.map(str::to_owned).collect()
}

fn plan_of(reply: &Value) -> Option<Plan> {
    if reply["canUndo"] != true {
        return None;
    }
    Some(Plan {
        setup: reply["setup"].as_str()?.to_owned(),
        hash: reply["plan"].as_str()?.to_owned(),
        back: texts(&reply["goesBack"]),
        stays: texts(&reply["stays"]),
    })
}

impl Said {
    fn of(result: &Value) -> Said {
        Said {
            note: None,
            back: texts(&result["wentBack"]),
            stays: texts(&result["stays"]),
            failed: texts(&result["failed"]),
        }
    }
}

impl Undo {
    fn is_for(&self, project: &str) -> bool {
        self.project.as_deref() == Some(project)
    }

    pub fn wants(&self, project: &str) -> bool {
        let free = !self.shows_plan && !self.is_running();
        !self.is_for(project) || (self.stale && free)
    }

    pub fn age(&mut self) {
        self.stale = true;
    }

    pub fn begin(&mut self, project: &str) -> u64 {
        if !self.is_for(project) {
            let mut left = std::mem::take(&mut self.left);
            *self = Undo {
                project: Some(project.to_owned()),
                round: self.round,
                running: std::mem::take(&mut self.running),
                said: left.remove(project).unwrap_or_default(),
                left,
                ..Undo::default()
            };
        }
        self.stale = false;
        self.reading = true;
        self.round += 1;
        self.round
    }

    pub fn loaded(&mut self, round: u64, reply: Result<Value, SendFailure>) {
        if round != self.round {
            return;
        }
        self.reading = false;
        if self.shows_plan || self.is_running() {
            self.stale = true;
            return;
        }
        let reply = match reply {
            Ok(reply) => reply,
            Err(failure) => {
                self.plan = None;
                self.unread = Some(failure.message);
                return;
            }
        };
        self.unread = None;
        self.plan = plan_of(&reply);
        if std::mem::take(&mut self.moved) {
            self.shows_plan = self.plan.is_some();
            self.said.note = match self.shows_plan {
                true => Some(t::settings::checks_undo_new_plan().to_owned()),
                false => reply["message"].as_str().map(str::to_owned),
            };
        }
    }

    pub fn unread(&self) -> Option<&str> {
        self.unread.as_deref()
    }

    pub fn can_read_again(&self) -> bool {
        self.unread.is_some() && !self.reading && !self.is_running()
    }

    pub fn is_running(&self) -> bool {
        let project = self.project.as_ref();
        project.is_some_and(|project| self.running.contains(project))
    }

    pub fn can_open(&self) -> bool {
        self.plan.is_some() && !self.shows_plan && !self.is_running()
    }

    pub fn tries_again(&self) -> bool {
        self.can_open() && !self.said.failed.is_empty()
    }

    pub fn shown(&self) -> bool {
        let read = self.plan.is_some() || self.unread.is_some();
        read || self.is_running() || self.said != Said::default()
    }

    pub fn shows_plan(&self) -> bool {
        self.shows_plan
    }

    pub fn lines(&self) -> Vec<&str> {
        let plan = self.plan.iter().filter(|_| self.shows_plan);
        let lines = plan.flat_map(|plan| plan.back.iter().chain(&plan.stays));
        lines.map(String::as_str).collect()
    }

    pub fn said(&self) -> &Said {
        &self.said
    }

    pub fn open(&mut self) -> bool {
        if !self.can_open() {
            return false;
        }
        self.said = Said::default();
        self.shows_plan = true;
        true
    }

    pub fn cancel(&mut self) {
        if !self.is_running() {
            self.shows_plan = false;
            self.said = Said::default();
        }
    }

    pub fn begin_undo(&mut self) -> Option<(String, Plan)> {
        if !self.shows_plan || self.is_running() {
            return None;
        }
        let out = self.project.clone().zip(self.plan.clone())?;
        self.running.insert(out.0.clone());
        self.said = Said::default();
        Some(out)
    }

    pub fn finished(&mut self, project: &str, reply: Result<Value, SendFailure>) {
        self.running.remove(project);
        let (said, moved) = match reply {
            Ok(reply) => (Said::of(&reply), false),
            Err(failure) => {
                let data = failure.data.unwrap_or_default();
                let note = Some(failure.message);
                match data["reason"].as_str() {
                    Some("undo_failed") => (Said::of(&data), false),
                    reason => (
                        Said {
                            note,
                            ..Said::default()
                        },
                        reason == Some("changed"),
                    ),
                }
            }
        };
        if !self.is_for(project) {
            self.left.insert(project.to_owned(), said);
            return;
        }
        self.said = said;
        self.moved = moved;
        self.shows_plan = false;
        self.plan = None;
        self.stale = true;
    }
}
