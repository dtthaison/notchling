use rusqlite::{params, OptionalExtension};

use super::model::{EventKind, LogEvent};
use super::store::{BotStore, StoreError};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub run: String,
    pub item: String,
    pub outcome: String,
    pub summary: String,
    pub result_sha: Option<String>,
    pub question: Option<String>,
    pub choices: Option<String>,
    pub at: i64,
}

fn report_of(r: &rusqlite::Row<'_>) -> rusqlite::Result<Report> {
    Ok(Report {
        run: r.get(0)?,
        item: r.get(1)?,
        outcome: r.get(2)?,
        summary: r.get(3)?,
        result_sha: r.get(4)?,
        question: r.get(5)?,
        choices: r.get(6)?,
        at: r.get(7)?,
    })
}

const COLUMNS: &str = "run, item, outcome, summary, result_sha, question, choices, at_ms";

impl BotStore {
    pub fn put_report(&self, report: &Report, by: &str) -> Result<(Report, bool), StoreError> {
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let earlier = tx
            .query_row(
                &format!("SELECT {COLUMNS} FROM work_reports WHERE run = ?1"),
                params![report.run],
                report_of,
            )
            .optional()?;
        if let Some(first) = earlier {
            return Ok((first, false));
        }
        tx.execute(
            "INSERT INTO work_reports (run, item, outcome, summary, result_sha, question, choices, at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                report.run,
                report.item,
                report.outcome,
                report.summary,
                report.result_sha,
                report.question,
                report.choices,
                report.at
            ],
        )?;
        Self::log(
            &tx,
            &LogEvent {
                n: 0,
                by: by.to_string(),
                card: None,
                device: None,
                item: report.item.clone(),
                at: report.at,
                kind: EventKind::Reported,
                from: None,
                to: None,
                run: Some(report.run.clone()),
                count: None,
            },
        )?;
        tx.commit()?;
        Ok((report.clone(), true))
    }

    pub fn reports(&self, item: &str) -> Result<Vec<Report>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(&format!(
            "SELECT {COLUMNS} FROM work_reports WHERE item = ?1 ORDER BY at_ms, run"
        ))?;
        let rows = query.query_map(params![item], report_of)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::WorkItem;

    fn report(run: &str, summary: &str) -> Report {
        Report {
            run: run.into(),
            item: "w-1".into(),
            outcome: "pass".into(),
            summary: summary.into(),
            result_sha: None,
            question: None,
            choices: None,
            at: 9,
        }
    }

    #[test]
    fn one_row_for_each_run_and_a_repeat_answers_the_first() {
        let store = BotStore::in_memory_for_tests();
        store
            .insert_item(&WorkItem::new("w-1", "p", "bug", "t", 1))
            .unwrap();
        let (first, fresh) = store.put_report(&report("r1", "one"), "run").unwrap();
        assert!(fresh);
        let (again, fresh) = store.put_report(&report("r1", "two"), "run").unwrap();
        assert!(!fresh);
        assert_eq!(again, first);
        store.put_report(&report("r2", "three"), "run").unwrap();
        assert_eq!(store.reports("w-1").unwrap().len(), 2);
        let events = store.events("w-1").unwrap();
        assert_eq!(
            events
                .iter()
                .filter(|e| e.kind == EventKind::Reported)
                .count(),
            2
        );
    }
}
