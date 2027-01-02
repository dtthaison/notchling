use crate::checks_gate_run::TreeState;
use crate::checks_ops::ChecksOps;
use notchling_work::checks::gate::{Outcome, PassReason};
use notchling_work::checks::repo::repo_of;
use notchling_work::checks::runner::Verdict;
use notchling_work::checks::saved::{estimate, Kind, Sample, WEEK_MS};
use notchling_work::delivery::train::history;
use serde_json::{json, Value};
use std::path::Path;

#[derive(Clone, Copy)]
pub(crate) enum Turn {
    Fresh,
    Retry,
    Aborted,
}

fn red_head<'a>(
    events: &'a [history::Event],
    tree: &TreeState,
    now: i64,
) -> Option<(&'a str, i64)> {
    events.iter().rev().find_map(|e| {
        let at = i64::try_from(e.at).ok()?.checked_mul(1000)?;
        let head = e.sha.as_deref()?;
        let reason = e.reason.as_deref()?;
        if e.kind != history::Kind::Ejected
            || head.is_empty()
            || !(0..WEEK_MS).contains(&(now - at))
            || !(reason.starts_with("failed ") || reason.starts_with("broke "))
        {
            return None;
        }
        let edited = tree.dirty && tree.head == head;
        let committed = tree.parent.as_deref() == Some(head) && tree.committed_ms >= at;
        (edited || committed).then_some((head, at))
    })
}

impl ChecksOps {
    pub(super) fn measure(
        &self,
        project: &str,
        session: &str,
        turn: Turn,
        outcome: &Outcome,
        verdict: Verdict,
        tree: Option<&TreeState>,
    ) {
        let (Some(store), Some(tokens)) = (self.gate.saved.as_ref(), self.gate.turn_tokens.get())
        else {
            return;
        };
        let now = (self.clock)();
        let prior = {
            let mut blocked = self.gate.blocked.lock().unwrap_or_else(|e| e.into_inner());
            let prior = blocked.remove(session);
            if matches!(outcome, Outcome::Block { .. }) {
                if blocked.len() >= crate::checks_turn_end::MAX_FED {
                    blocked.clear();
                }
                blocked.insert(session.to_string(), (project.to_string(), now));
            }
            prior
        };
        if verdict != Verdict::Pass || *outcome != Outcome::Pass(PassReason::Green) {
            return;
        }
        let (kind, since, head) = match turn {
            Turn::Aborted => return,
            Turn::Retry => {
                let Some((_, since)) = prior.filter(|(folder, _)| folder == project) else {
                    return;
                };
                (Kind::GateFix, since, None)
            }
            Turn::Fresh => {
                let (Some(tree), Some(data)) = (tree, self.mistakes.data_dir.as_deref()) else {
                    return;
                };
                let Some(repo) = repo_of(Path::new(project)) else {
                    return;
                };
                let Ok(events) = history::load(data, Some(&repo)) else {
                    return;
                };
                let Some((head, at)) = red_head(&events, tree, now) else {
                    return;
                };
                if store.history(project).ci_heads.iter().any(|h| h == head) {
                    return;
                }
                (Kind::CiFix, at, Some(head.to_owned()))
            }
        };
        let Some(tokens) = tokens(session, kind, since).filter(|n| *n > 0) else {
            return;
        };
        let sample = Sample { at_ms: now, tokens };
        if let Some(head) = head {
            let _ = store.record_ci(project, &head, sample);
        } else {
            let _ = store.record(project, kind, sample);
        }
    }

    pub(super) fn with_stats(&self, row: Value) -> Value {
        let folder = row["project"].as_str().map(str::to_string);
        self.with_stats_in(row, folder.as_deref().unwrap_or_default())
    }

    pub(super) fn with_stats_in(&self, mut row: Value, folder: &str) -> Value {
        if let (Some(project), Some(store)) = (row["project"].as_str(), &self.gate.saved) {
            if let Some(saved) = estimate(&store.history(project), (self.clock)()) {
                row["saved"] = json!(saved);
            }
        }
        if let Some(name) = self.queued_on(folder) {
            row["waitingFor"] = json!(name);
        }
        self.with_warm(row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_recent_ci_ejection_on_the_edited_head_or_the_fix_parent_matches() {
        let mut event = history::Event {
            at: 10,
            kind: history::Kind::Ejected,
            project: "octo/demo".into(),
            sha: Some("red".into()),
            prs: vec![7],
            reason: Some("failed unit twice".into()),
            waited: Vec::new(),
            lines: 0,
            unattended: false,
        };
        let mut tree = TreeState {
            head: "red".into(),
            ..Default::default()
        };
        let found = |e: &history::Event, t: &TreeState, at| {
            red_head(std::slice::from_ref(e), t, at).is_some()
        };
        assert!(!found(&event, &tree, 11_000));
        tree.dirty = true;
        assert!(found(&event, &tree, 11_000));
        assert!(!found(&event, &tree, 9_000));
        assert!(!found(&event, &tree, 10_000 + WEEK_MS));
        tree.head = "new".into();
        assert!(!found(&event, &tree, 11_000));
        tree.parent = Some("red".into());
        assert!(!found(&event, &tree, 11_000));
        tree.committed_ms = 10_100;
        assert!(found(&event, &tree, 11_000));
        event.reason = Some("merge conflict".into());
        assert!(!found(&event, &tree, 11_000));
        event.reason = Some("broke unit in a batch of 2".into());
        assert!(found(&event, &tree, 11_000));
        event.kind = history::Kind::Landed;
        assert!(!found(&event, &tree, 11_000));
    }
}
