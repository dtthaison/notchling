use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

use super::build_caps::Load;
use super::machine::{Detail, Event, State};
use super::store::{Actor, BotStore, StoreError};
use super::WorkItem;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BuildState {
    pub branch: Option<String>,
    pub worktree: Option<String>,
    pub base_sha: Option<String>,
    pub head_sha: Option<String>,
    pub pr: Option<i64>,
    pub writer_runs: u32,
    pub step_ups: u32,
    pub fix_rounds: u32,
    pub review_rounds: u32,
    pub ci_rounds: u32,
    pub check_ms: u64,
    pub units: f64,
    pub week_share: Option<f64>,
    pub limited: u32,
    pub cut: u32,
    pub slow: Option<u32>,
}

const BUILD_PREFIX: &str = "build:";

fn branch_taken(db: &Connection, repo: &str, branch: &str, item: &str) -> Result<bool, StoreError> {
    Ok(db.query_row(
        "SELECT EXISTS(
             SELECT 1 FROM work_items w LEFT JOIN bot_projects p ON p.project = w.project
             WHERE w.branch = ?1 AND w.id <> ?2
               AND (p.project IS NULL OR lower(p.repo) = lower(?3)))
         OR EXISTS(
             SELECT 1 FROM bot_publishes
             WHERE action = 'push' AND target = lower(?3) || ':' || ?1)",
        params![branch, item, repo],
        |r| r.get(0),
    )?)
}

pub fn build_run_key(item: &str, attempt: i64) -> String {
    format!("{BUILD_PREFIX}{item}:{attempt}")
}

impl BotStore {
    pub fn build_attempts(&self, item: &str) -> Result<super::plan_runs::Attempts, StoreError> {
        let prefix = format!("{BUILD_PREFIX}{item}:");
        let (ended, failed): (i64, Option<i64>) = self.lock().query_row(
            "SELECT COUNT(*), SUM(outcome = 'failed' AND started_ms >= COALESCE(
                 (SELECT MAX(at_ms) FROM work_events WHERE item = ?2 AND to_state = 'queued'), 0))
             FROM bot_runs
             WHERE substr(idem_key, 1, length(?1)) = ?1 AND ended_ms IS NOT NULL",
            params![prefix, item],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(super::plan_runs::Attempts {
            ended,
            failed: failed.unwrap_or(0),
        })
    }

    pub fn builds_ended_for(&self, item: &str, run: &str, why: &str) -> Result<u32, StoreError> {
        let prefix = format!("{BUILD_PREFIX}{item}:");
        let count = self.lock().query_row(
            "SELECT COUNT(*) FROM bot_runs
             WHERE substr(idem_key, 1, length(?1)) = ?1 AND id <> ?3
               AND substr(note, 1, length(?4)) = ?4
               AND started_ms >= COALESCE(
                 (SELECT MAX(at_ms) FROM work_events WHERE item = ?2 AND to_state = 'queued'), 0)",
            params![prefix, item, run, why],
            |r| r.get(0),
        )?;
        Ok(count)
    }

    pub fn build_state(&self, id: &str) -> Result<BuildState, StoreError> {
        let found = self
            .lock()
            .query_row(
                "SELECT branch, worktree, base_sha, head_sha, pr,
                        COALESCE(writer_runs, 0), COALESCE(step_ups, 0),
                        COALESCE(fix_rounds, 0), COALESCE(review_rounds, 0),
                        COALESCE(ci_rounds, 0), COALESCE(check_ms, 0),
                        COALESCE(units, 0), week_share,
                        COALESCE(limited_runs, 0), COALESCE(cut_runs, 0), slow_round
                 FROM work_items WHERE id = ?1",
                params![id],
                |r| {
                    Ok(BuildState {
                        branch: r.get(0)?,
                        worktree: r.get(1)?,
                        base_sha: r.get(2)?,
                        head_sha: r.get(3)?,
                        pr: r.get(4)?,
                        writer_runs: r.get::<_, i64>(5)?.max(0) as u32,
                        step_ups: r.get::<_, i64>(6)?.max(0) as u32,
                        fix_rounds: r.get::<_, i64>(7)?.max(0) as u32,
                        review_rounds: r.get::<_, i64>(8)?.max(0) as u32,
                        ci_rounds: r.get::<_, i64>(9)?.max(0) as u32,
                        check_ms: r.get::<_, i64>(10)?.max(0) as u64,
                        units: r.get(11)?,
                        week_share: r.get(12)?,
                        limited: r.get::<_, i64>(13)?.max(0) as u32,
                        cut: r.get::<_, i64>(14)?.max(0) as u32,
                        slow: r.get::<_, Option<i64>>(15)?.map(|n| n.max(0) as u32),
                    })
                },
            )
            .optional()?;
        Ok(found.unwrap_or_default())
    }

    pub fn save_build_state(&self, id: &str, s: &BuildState) -> Result<(), StoreError> {
        self.lock().execute(
            "UPDATE work_items SET branch = ?2, worktree = ?3, base_sha = ?4, head_sha = ?5,
                 pr = ?6, writer_runs = ?7, step_ups = ?8, fix_rounds = ?9, review_rounds = ?10,
                 ci_rounds = ?11, check_ms = ?12, units = ?13, week_share = ?14,
                 limited_runs = ?15, cut_runs = ?16, slow_round = ?17
             WHERE id = ?1",
            params![
                id,
                s.branch,
                s.worktree,
                s.base_sha,
                s.head_sha,
                s.pr,
                s.writer_runs,
                s.step_ups,
                s.fix_rounds,
                s.review_rounds,
                s.ci_rounds,
                s.check_ms as i64,
                s.units,
                s.week_share,
                s.limited,
                s.cut,
                s.slow,
            ],
        )?;
        Ok(())
    }

    pub fn times_queued_again(&self, item: &str) -> Result<u32, StoreError> {
        Ok(self.lock().query_row(
            "SELECT COUNT(*) FROM work_events
             WHERE item = ?1 AND from_state = 'stuck' AND to_state = 'queued'",
            params![item],
            |r| r.get(0),
        )?)
    }

    pub fn queued_again_in(&self, project: &str) -> Result<u32, StoreError> {
        Ok(self.lock().query_row(
            "SELECT COUNT(*) FROM work_events e JOIN work_items w ON w.id = e.item
             WHERE w.project = ?1 AND e.from_state = 'stuck' AND e.to_state = 'queued'",
            params![project],
            |r| r.get(0),
        )?)
    }

    pub fn claim_branch(
        &self,
        repo: &str,
        wanted: &str,
        most: u32,
        item: &str,
    ) -> Result<Option<String>, StoreError> {
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let numbered = (2..=most).map(|n| format!("{wanted}-{n}"));
        for branch in std::iter::once(wanted.to_string()).chain(numbered) {
            if branch_taken(&tx, repo, &branch, item)? {
                continue;
            }
            let saved = tx.execute(
                "UPDATE work_items SET branch = ?2 WHERE id = ?1",
                params![item, branch],
            )?;
            if saved != 1 {
                return Err(StoreError::Missing);
            }
            tx.commit()?;
            return Ok(Some(branch));
        }
        Ok(None)
    }

    pub fn queue_again(
        &self,
        id: &str,
        pinned: &str,
        now: i64,
        run: Option<&str>,
        actor: &Actor,
    ) -> Result<bool, StoreError> {
        self.queue_as((id, pinned, false), now, run, actor)
    }

    pub fn queue_on_a_new_branch(
        &self,
        id: &str,
        pinned: &str,
        now: i64,
        run: Option<&str>,
        actor: &Actor,
    ) -> Result<bool, StoreError> {
        self.queue_as((id, pinned, true), now, run, actor)
    }

    fn queue_as(
        &self,
        (id, pinned, new_branch): (&str, &str, bool),
        now: i64,
        run: Option<&str>,
        actor: &Actor,
    ) -> Result<bool, StoreError> {
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let kept: Option<(Option<String>, bool)> = tx
            .query_row(
                "SELECT park_step, branch IS NOT NULL FROM work_items
                 WHERE id = ?1 AND state = 'stuck' AND pinned_sha = ?2
                   AND spec IS NOT NULL AND worktree IS NOT NULL",
                params![id, pinned],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((step, branched)) = kept else {
            return Ok(false);
        };
        let step = match step.as_deref().and_then(Detail::parse) {
            Some(Detail::Ci) if new_branch => Some(Detail::Publishing),
            step => step,
        };
        if step.is_none() && !branched {
            return Ok(false);
        }
        let mut events = vec![Event::QueuedLabel, Event::PlanKept];
        if step.is_some_and(|s| s.fits(State::Review)) {
            events.push(Event::BuildPassed);
        }
        events.extend(step.map(Event::Step));
        for event in events {
            Self::apply_in(&tx, id, event, now, run, actor)?;
        }
        tx.execute(
            "UPDATE work_items SET writer_runs = 0, step_ups = 0, fix_rounds = 0,
                 review_rounds = 0, ci_rounds = 0, check_ms = 0, limited_runs = 0,
                 cut_runs = 0, told_cause = NULL,
                 branch = CASE WHEN ?2 THEN NULL ELSE branch END,
                 pr = CASE WHEN ?2 THEN NULL ELSE pr END
             WHERE id = ?1",
            params![id, new_branch],
        )?;
        tx.commit()?;
        Ok(true)
    }

    pub fn replace_item(
        &self,
        old: &str,
        new: &WorkItem,
        run: Option<&str>,
        actor: &Actor,
    ) -> Result<(), StoreError> {
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        Self::apply_in(&tx, old, Event::Closed, new.created, run, actor)?;
        Self::insert_in(&tx, new)?
            .map_err(|id| StoreError::Db(format!("{id} holds the same issue")))?;
        tx.commit()?;
        Ok(())
    }

    pub fn build_load(&self, project: &str, now: i64, day_ms: i64) -> Result<Load, StoreError> {
        let db = self.lock();
        let owner = format!("{project}:");
        let started: i64 = db.query_row(
            "SELECT COUNT(*) FROM (
                 SELECT item, MIN(started_ms) AS first FROM bot_runs
                 WHERE substr(idem_key, 1, length(?1)) = ?1
                   AND substr(trigger_id, 1, length(?2)) = ?2 AND item IS NOT NULL
                 GROUP BY item) WHERE first >= ?3",
            params![BUILD_PREFIX, owner, now - day_ms],
            |r| r.get(0),
        )?;
        let building: i64 = db.query_row(
            "SELECT COUNT(*) FROM work_items
             WHERE project = ?1 AND state = 'building' AND COALESCE(writer_runs, 0) > 0",
            params![project],
            |r| r.get(0),
        )?;
        let waiting: i64 = db.query_row(
            "SELECT COUNT(*) FROM work_items
             WHERE project = ?1 AND pr IS NOT NULL
               AND state IN ('review', 'waiting_for_you:merge')",
            params![project],
            |r| r.get(0),
        )?;
        Ok(Load {
            started_today: started.max(0) as u32,
            building: building.max(0) as u32,
            prs_waiting: waiting.max(0) as u32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::build_caps::{admit_new, Capped, DAY_MS};
    use crate::bots::{EventKind, LogEvent, Outcome, Run, State};

    fn item(store: &BotStore, id: &str, state: State, writer_runs: u32, pr: Option<i64>) {
        let mut item = WorkItem::new(id, "p", "bug", "t", 1);
        item.state = state;
        store.insert_item(&item).unwrap();
        store
            .save_build_state(
                id,
                &BuildState {
                    writer_runs,
                    pr,
                    ..BuildState::default()
                },
            )
            .unwrap();
    }

    fn run(store: &BotStore, id: &str, item: &str, n: i64, at: i64) {
        store
            .start_run(&Run {
                id: id.into(),
                item: Some(item.into()),
                trigger: Some("p:builder:build_bug:building".into()),
                machine: "local".into(),
                tool: "agy".into(),
                model: "m".into(),
                idem_key: build_run_key(item, n),
                started: at,
                ended: None,
                outcome: None,
            })
            .unwrap();
    }

    #[test]
    fn state_round_trips_and_defaults_to_empty() {
        let store = BotStore::in_memory_for_tests();
        item(&store, "w-1", State::Building, 0, None);
        assert_eq!(store.build_state("w-1").unwrap(), BuildState::default());
        let s = BuildState {
            branch: Some("agent/1-x".into()),
            head_sha: Some("abc".into()),
            pr: Some(9),
            writer_runs: 3,
            step_ups: 1,
            fix_rounds: 2,
            check_ms: 5,
            units: 1.5,
            week_share: Some(0.2),
            limited: 2,
            cut: 1,
            slow: Some(0),
            ..BuildState::default()
        };
        store.save_build_state("w-1", &s).unwrap();
        assert_eq!(store.build_state("w-1").unwrap(), s);
        assert_eq!(store.build_state("missing").unwrap(), BuildState::default());
    }

    #[test]
    fn an_item_is_replaced_whole_or_not_at_all() {
        let store = BotStore::in_memory_for_tests();
        item(&store, "old", State::Stuck, 1, None);
        let mut fresh = WorkItem::new("new", "p", "bug", "t", 9);
        fresh.state = State::Queued;
        fresh.dedupe_key = Some("issue:5".into());
        let mut held = WorkItem::new("held", "p", "bug", "t", 1);
        held.state = State::Building;
        held.dedupe_key = Some("issue:5".into());
        store.insert_item(&held).unwrap();
        let by = Actor::code();
        let state = |id: &str| store.get_item(id).unwrap().map(|i| i.state);
        assert!(store.replace_item("old", &fresh, None, &by).is_err());
        assert_eq!((state("old"), state("new")), (Some(State::Stuck), None));
        store.apply_by("held", Event::Closed, 5, None, &by).unwrap();
        store.replace_item("old", &fresh, None, &by).unwrap();
        assert_eq!(
            (state("old"), state("new")),
            (Some(State::Closed), Some(State::Queued))
        );
        assert!(store.replace_item("old", &fresh, None, &by).is_err());
    }

    #[test]
    fn load_counts_new_items_building_items_and_prs_waiting() {
        let store = BotStore::in_memory_for_tests();
        let now = 10 * DAY_MS;
        for (n, id) in ["a", "b", "c", "d"].iter().enumerate() {
            item(&store, id, State::Building, 1, None);
            run(&store, &format!("r{n}"), id, 0, now - 1_000);
        }
        item(&store, "old", State::Building, 1, None);
        run(&store, "ro1", "old", 0, now - 2 * DAY_MS);
        run(&store, "ro2", "old", 1, now - 1_000);
        item(&store, "pr1", State::Review, 1, Some(5));
        item(
            &store,
            "pr2",
            State::WaitingForYou(crate::bots::Ask::Merge),
            1,
            Some(6),
        );
        item(&store, "pr3", State::Done, 1, Some(7));
        let load = store.build_load("p", now, DAY_MS).unwrap();
        assert_eq!(load.started_today, 4);
        assert_eq!(load.building, 5);
        assert_eq!(load.prs_waiting, 2);
        assert_eq!(admit_new(&load), Err(Capped::NewToday));
    }

    #[test]
    fn attempts_count_only_ended_build_runs_of_that_item() {
        let store = BotStore::in_memory_for_tests();
        item(&store, "w-1", State::Building, 0, None);
        run(&store, "a", "w-1", 0, 5);
        store.end_run("a", 6, Outcome::Failed).unwrap();
        run(&store, "b", "w-1", 1, 7);
        let got = store.build_attempts("w-1").unwrap();
        assert_eq!((got.ended, got.failed), (1, 1));
        assert_eq!(store.build_attempts("w-10").unwrap().ended, 0);
    }

    #[test]
    fn runs_that_ended_for_the_same_reason_count_from_the_last_time_it_was_queued() {
        let store = BotStore::in_memory_for_tests();
        item(&store, "w-1", State::Building, 0, None);
        for (n, id, note) in [
            (0, "a", "slow_base"),
            (1, "b", "slow_full"),
            (2, "c", "disk"),
            (3, "now", "slow_full"),
        ] {
            run(&store, id, "w-1", n, 5 + n);
            store.set_run_note(id, note).unwrap();
        }
        let ended = |item: &str, why: &str| store.builds_ended_for(item, "now", why).unwrap();
        assert_eq!((ended("w-1", "slow"), ended("w-1", "disk")), (2, 1));
        assert_eq!((ended("w-1", "fetch"), ended("w-10", "slow")), (0, 0));
        let queued = LogEvent {
            n: 0,
            by: "code".into(),
            card: None,
            device: None,
            item: "w-1".into(),
            at: 6,
            kind: EventKind::Transitioned,
            from: Some(State::Stuck),
            to: Some(State::Queued),
            run: None,
            count: None,
        };
        store.append_event(&queued).unwrap();
        assert_eq!((ended("w-1", "slow"), ended("w-1", "disk")), (1, 1));
    }
}
