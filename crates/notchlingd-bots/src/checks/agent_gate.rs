use crate::checks_gate::project_of;
use crate::checks_gate::saved::Turn;
use crate::checks_ops::ChecksOps;
use crate::checks_projects::project_root;
use notchling_work::checks::gate::Outcome;
use notchling_work::checks::turn_gate::{TurnEnd, TurnGate, TurnVerdict};
use serde_json::json;
use std::path::Path;
use std::sync::Weak;
use std::time::Duration;

pub struct AgentGate {
    pub checks: Weak<ChecksOps>,
    pub wait: Duration,
}

impl TurnGate for AgentGate {
    fn ended(&self, end: &TurnEnd) -> TurnVerdict {
        self.checks
            .upgrade()
            .map_or(TurnVerdict::Pass, |checks| checks.turn_gate(end, self.wait))
    }
}

impl ChecksOps {
    pub fn turn_gate(&self, end: &TurnEnd, wait: Duration) -> TurnVerdict {
        let Some(link) = self.gate.link.get() else {
            return TurnVerdict::Pass;
        };
        if !(link.acting)() {
            return TurnVerdict::Pass;
        }
        let Some(root) = Some(Path::new(&end.project))
            .filter(|p| p.is_absolute())
            .and_then(project_of)
        else {
            return TurnVerdict::Pass;
        };
        let project = project_root(&root).display().to_string();
        let Some(mut settings) = self.gate.settings.as_ref().map(|s| s.get(&project)) else {
            return TurnVerdict::Pass;
        };
        if !settings.on && !self.inherit(&root).is_empty() {
            if let Some(now) = self.gate.settings.as_ref().map(|s| s.get(&project)) {
                settings = now;
            }
        }
        if !settings.on {
            return TurnVerdict::Pass;
        }
        let session = format!("{}{}", end.provider.row_prefix(), end.session);
        let event = json!({"cwd": end.project, "tool": end.provider.as_str()});
        let max = settings.retries();
        let begun = self
            .gate
            .book
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .begin(&session, end.retry, max);
        if let Some(why) = begun {
            self.answer(&session, &project, &event, Outcome::Pass(why));
            return TurnVerdict::Pass;
        }
        let turn = if end.retry { Turn::Retry } else { Turn::Fresh };
        let Ok(outcome) = self.gate_outcome(&session, &project, &root, &settings, wait, turn)
        else {
            return TurnVerdict::Pass;
        };
        let verdict = notchling_work::checks::turn_gate_judge::verdict_of(&outcome, max);
        self.answer(&session, &project, &event, outcome);
        verdict
    }
}
