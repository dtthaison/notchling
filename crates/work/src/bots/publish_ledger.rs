use super::{BotStore, StoreError};
use rusqlite::{params, OptionalExtension};
use serde::Serialize;

const FIELDS: &str = "key, item, action, target, state, sha, number, url, created_ms, error";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Row {
    pub key: String,
    pub item: String,
    pub action: String,
    pub target: String,
    pub state: String,
    pub sha: Option<String>,
    pub number: Option<u64>,
    pub url: Option<String>,
    pub at: i64,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResultRef {
    pub number: Option<u64>,
    pub url: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pushed {
    pub all: Vec<String>,
    pub last: Option<String>,
}

#[derive(Clone, Copy)]
pub struct Scope<'a> {
    pub organization: &'a str,
    pub project: &'a str,
    pub item: &'a str,
    pub state: &'a str,
    pub attempt: i64,
    pub step: &'a str,
    pub index: Option<u32>,
    pub run: Option<&'a str>,
}

pub struct Intent<'a> {
    pub key: &'a str,
    pub scope: Scope<'a>,
    pub action: &'a str,
    pub target: &'a str,
    pub sha: Option<&'a str>,
    pub now: i64,
}

pub struct Query<'a> {
    pub organization: Option<&'a str>,
    pub item: Option<&'a str>,
    pub project: Option<&'a str>,
    pub limit: u32,
    pub before: Option<(i64, &'a str)>,
}

pub(super) fn read(r: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    Ok(Row {
        key: r.get(0)?,
        item: r.get(1)?,
        action: r.get(2)?,
        target: r.get(3)?,
        state: r.get(4)?,
        sha: r.get(5)?,
        number: r
            .get::<_, Option<i64>>(6)?
            .and_then(|n| u64::try_from(n).ok()),
        url: r.get(7)?,
        at: r.get(8)?,
        error: r.get(9)?,
    })
}

impl BotStore {
    pub(super) fn publish_intent(&self, i: Intent<'_>) -> Result<Option<Row>, StoreError> {
        let db = self.lock();
        let s = i.scope;
        db.execute(
            "INSERT INTO bot_publishes (key, organization, project, item, run, action, target, state, sha, created_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'intent', ?8, ?9) ON CONFLICT(key) DO NOTHING",
            params![i.key, s.organization, s.project, s.item, s.run, i.action, i.target, i.sha, i.now],
        )?;
        Ok(db.query_row(
            &format!("SELECT {FIELDS} FROM bot_publishes WHERE key=?1 AND organization=?2 AND project=?3
                      AND item=?4 AND action=?5 AND target=?6 AND sha IS ?7"),
            params![i.key, s.organization, s.project, s.item, i.action, i.target, i.sha],
            read,
        ).optional()?)
    }

    pub(super) fn publish_finish(
        &self,
        row: &Row,
        now: i64,
        state: &str,
        result: &ResultRef,
        error: Option<&str>,
    ) -> Result<Row, StoreError> {
        let db = self.lock();
        Ok(db.query_row(
            &format!(
                "UPDATE bot_publishes SET state=?2, number=?3, url=?4, error=?5, done_ms=?6
                      WHERE key=?1 RETURNING {FIELDS}"
            ),
            params![
                row.key,
                state,
                result.number.map(|n| n as i64),
                result.url,
                error,
                now
            ],
            read,
        )?)
    }

    pub fn publishes(&self, q: Query<'_>) -> Result<Vec<Row>, StoreError> {
        let db = self.lock();
        let mut stmt = db.prepare(&format!(
            "SELECT {FIELDS} FROM bot_publishes WHERE (?1 IS NULL OR organization=?1)
             AND (?2 IS NULL OR item=?2) AND (?3 IS NULL OR project=?3)
             AND (?4 IS NULL OR (created_ms,key)<(?4,?5))
             ORDER BY created_ms DESC, key DESC LIMIT ?6"
        ))?;
        let (at, key) = q.before.unzip();
        let rows = stmt.query_map(
            params![
                q.organization,
                q.item,
                q.project,
                at,
                key,
                q.limit.clamp(1, 201)
            ],
            read,
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn pushed(
        &self,
        organization: &str,
        item: &str,
        target: &str,
    ) -> Result<Pushed, StoreError> {
        let db = self.lock();
        let mut stmt = db.prepare(
            "SELECT sha, state FROM bot_publishes
             WHERE organization=?1 AND item=?2 AND action='push' AND target=?3 AND sha IS NOT NULL
             ORDER BY created_ms DESC, rowid DESC",
        )?;
        let rows = stmt.query_map(params![organization, item, target], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut found = Pushed::default();
        for row in rows {
            let (sha, state) = row?;
            if found.last.is_none() && state == "done" {
                found.last = Some(sha.clone());
            }
            found.all.push(sha);
        }
        Ok(found)
    }

    pub fn filed_issue(
        &self,
        organization: &str,
        project: &str,
        repo: &crate::github::Repo,
        number: u64,
        item: Option<&str>,
    ) -> Result<Option<String>, StoreError> {
        let db = self.lock();
        let repo = repo.full().to_ascii_lowercase();
        Ok(db
            .query_row(
                "SELECT item FROM bot_publishes WHERE organization=?1 AND project=?2 AND number=?3
             AND state='done' AND ((action='issue' AND target=?4)
             OR (action='child' AND instr(target,?4||'#')=1))
             AND (?5 IS NULL OR item=?5) ORDER BY created_ms, key LIMIT 1",
                params![organization, project, number as i64, repo, item],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn attach_filed_issue(&self, item: &str, number: u64, now: i64) -> Result<(), StoreError> {
        let db = self.lock();
        db.execute(
            "UPDATE work_items SET issue=?2, origin='proposal', updated_ms=?3, rev=rev+1
             WHERE id=?1 AND state='waiting_for_you:issue' AND issue IS NULL",
            params![item, number as i64, now],
        )?;
        Ok(())
    }

    pub fn reconcile_filed_issues(
        &self,
        project: Option<&str>,
        now: i64,
    ) -> Result<(), StoreError> {
        self.lock().execute(
            "WITH filed AS (
                SELECT w.id, min(p.number) AS number
                FROM work_items w
                JOIN bot_projects repo ON repo.project=w.project
                JOIN bot_publishes p ON p.item=w.id AND p.project=w.project
                    AND p.organization=w.organization AND p.target=lower(repo.repo)
                WHERE w.state='waiting_for_you:issue' AND w.issue IS NULL
                    AND (?1 IS NULL OR w.project=?1)
                    AND p.action='issue' AND p.state='done' AND p.number>0
                GROUP BY w.id HAVING count(DISTINCT p.number)=1
             )
             UPDATE work_items AS w SET issue=filed.number, origin='proposal', updated_ms=?2, rev=rev+1
             FROM filed WHERE w.id=filed.id",
            params![project, now],
        )?;
        Ok(())
    }
}
