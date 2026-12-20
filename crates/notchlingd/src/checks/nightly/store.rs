use notchling_engine::checks::last_runs::LastRun;
use notchling_engine::checks::nightly::{Finding, Window};
use notchling_engine::store::{open, sql_text};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Run {
    pub job: String,
    pub project: String,
    pub organization: String,
    pub repo: String,
    pub set: String,
    pub trigger: String,
    pub commit: String,
    pub machine: String,
    pub node: String,
    pub hash: String,
    pub indices: Vec<usize>,
    pub steps: Vec<String>,
    pub manual: bool,
    pub night: i64,
    pub started_ms: i64,
    pub finished_ms: Option<i64>,
    pub state: String,
    pub result: Option<LastRun>,
    pub findings: Vec<Finding>,
}

pub(super) struct Store {
    pub data: PathBuf,
}

fn packed(row: &Run) -> Result<String, String> {
    serde_json::to_string(row).map_err(|e| e.to_string())
}

fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Run> {
    let json: String = row.get(0)?;
    serde_json::from_str(&json).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })
}

impl Store {
    pub fn new(data: &Path) -> Self {
        Self { data: data.into() }
    }

    pub fn window(&self, project: &str, org: &str) -> Result<Window, String> {
        let db = open(&self.data)?;
        db.query_row(
            "SELECT start,end FROM checks_windows WHERE project=? AND organization=?",
            params![project, org],
            |row| {
                Ok(Window {
                    start: row.get(0)?,
                    end: row.get(1)?,
                })
            },
        )
        .optional()
        .map(|w| w.unwrap_or_default())
        .map_err(sql_text)
    }

    pub fn set_window(&self, project: &str, org: &str, w: Window) -> Result<(), String> {
        open(&self.data)?.execute("INSERT OR REPLACE INTO checks_windows(project,organization,start,end) VALUES(?,?,?,?)",
            params![project,org,w.start,w.end]).map_err(sql_text)?;
        Ok(())
    }

    pub fn reserve(&self, run: &Run) -> Result<bool, String> {
        let db = open(&self.data)?;
        db.execute("INSERT OR IGNORE INTO checks_runs(id,project,organization,set_name,trigger,commit_sha,machine,started_ms,row_json)
            VALUES(?,?,?,?,?,?,?,?,?)",params![run.job,run.project,run.organization,run.set,run.trigger,run.commit,run.machine,run.started_ms,packed(run)?])
            .map(|n|n==1).map_err(sql_text)
    }

    pub fn finish(&self, run: &Run) -> Result<(), String> {
        open(&self.data)?.execute("UPDATE checks_runs SET finished_ms=?,row_json=? WHERE id=? AND finished_ms IS NULL",
            params![run.finished_ms,packed(run)?,run.job]).map_err(sql_text)?;
        Ok(())
    }

    pub fn recent(&self, project: &str, org: &str) -> Result<Vec<Run>, String> {
        let db = open(&self.data)?;
        let mut stmt=db.prepare("SELECT row_json FROM checks_runs WHERE trigger='nightly' AND project=? AND organization=? ORDER BY started_ms DESC LIMIT 128").map_err(sql_text)?;
        let rows = stmt
            .query_map(params![project, org], read)
            .map_err(sql_text)?;
        rows.collect::<Result<_, _>>().map_err(sql_text)
    }

    pub fn since(&self, project: &str, org: &str, since_ms: i64) -> Result<Vec<Run>, String> {
        let db = open(&self.data)?;
        let mut stmt = db
            .prepare(
                "SELECT row_json FROM checks_runs WHERE trigger='nightly' AND project=?
                 AND organization=? AND started_ms>=? ORDER BY started_ms DESC",
            )
            .map_err(sql_text)?;
        let rows = stmt
            .query_map(params![project, org, since_ms], read)
            .map_err(sql_text)?;
        rows.collect::<Result<_, _>>().map_err(sql_text)
    }

    pub fn digested(&self, day: i64, org: &str) -> Result<bool, String> {
        open(&self.data)?
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM checks_runs WHERE digest_day=? AND organization=?)",
                params![day, org],
                |row| row.get(0),
            )
            .map_err(sql_text)
    }

    pub fn pending(&self) -> Result<Vec<Run>, String> {
        let db = open(&self.data)?;
        let mut stmt=db.prepare("SELECT row_json FROM checks_runs WHERE trigger='nightly' AND finished_ms IS NULL ORDER BY started_ms").map_err(sql_text)?;
        let rows = stmt.query_map([], read).map_err(sql_text)?;
        rows.collect::<Result<_, _>>().map_err(sql_text)
    }

    pub fn morning(&self, day: i64, hold: bool) -> Result<BTreeMap<String, Vec<Run>>, String> {
        let db = open(&self.data)?;
        let mut groups = BTreeMap::<String, Vec<Run>>::new();
        let mut stmt = db
            .prepare(
                "SELECT row_json FROM checks_runs WHERE trigger='nightly' AND finished_ms IS NOT NULL
                 AND digest_day IS NULL
                 AND NOT (?2=1 AND organization IN
                     (SELECT organization FROM checks_runs WHERE digest_day=?1))
                 AND NOT ((?2=1 OR organization IN
                         (SELECT organization FROM checks_runs WHERE digest_day=?1))
                     AND organization IN (SELECT organization FROM checks_runs
                         WHERE trigger='nightly' AND finished_ms IS NULL))
                 ORDER BY started_ms",
            )
            .map_err(sql_text)?;
        let rows = stmt.query_map(params![day, hold], read).map_err(sql_text)?;
        for row in rows {
            let run = row.map_err(sql_text)?;
            groups
                .entry(run.organization.clone())
                .or_default()
                .push(run);
        }
        Ok(groups)
    }

    pub fn mark(&self, day: i64, jobs: &[&str]) -> Result<(), String> {
        let mut db = open(&self.data)?;
        let tx = db.transaction().map_err(sql_text)?;
        for job in jobs {
            tx.execute(
                "UPDATE checks_runs SET digest_day=? WHERE id=? AND digest_day IS NULL",
                params![day, job],
            )
            .map_err(sql_text)?;
        }
        tx.commit().map_err(sql_text)
    }
}
