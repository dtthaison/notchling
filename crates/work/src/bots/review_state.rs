use rusqlite::{params, OptionalExtension};

use super::review::Verdict;
use super::store::{BotStore, StoreError};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectRepo {
    pub project: String,
    pub repo: String,
    pub root: String,
    pub trusted: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Poll {
    pub etag: Option<String>,
    pub state: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewRow {
    pub project: String,
    pub repo: String,
    pub pull: u64,
    pub head_sha: String,
    pub run: String,
    pub output: String,
    pub verdict: String,
    pub total: u32,
    pub high: u32,
    pub medium: u32,
    pub low: u32,
    pub too_large: bool,
    pub created_ms: i64,
    pub model: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Feedback {
    pub digest: String,
    pub project: String,
    pub useful: bool,
    pub findings: u32,
    pub at_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Precision {
    pub useful: u32,
    pub not_useful: u32,
}

const REVIEW_PREFIX: &str = "bot-review:";

pub fn review_key(project: &str, repo: &str, pull: u64, head_sha: &str) -> String {
    format!("{REVIEW_PREFIX}{project}:{repo}#{pull}@{head_sha}")
}

fn review_of(r: &rusqlite::Row<'_>) -> rusqlite::Result<ReviewRow> {
    Ok(ReviewRow {
        project: r.get(0)?,
        repo: r.get(1)?,
        pull: r.get::<_, i64>(2)? as u64,
        head_sha: r.get(3)?,
        run: r.get(4)?,
        output: r.get(5)?,
        verdict: r.get(6)?,
        total: r.get(7)?,
        high: r.get(8)?,
        medium: r.get(9)?,
        low: r.get(10)?,
        too_large: r.get(11)?,
        created_ms: r.get(12)?,
        model: r.get(13)?,
    })
}

pub(super) fn owner(
    db: &rusqlite::Connection,
    project: &str,
) -> Result<Option<String>, StoreError> {
    let (first, last): (Option<String>, Option<String>) = db.query_row(
        "SELECT min(organization), max(organization) FROM bot_instances WHERE project=?1",
        [project],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if first != last {
        return Err(StoreError::Db("ambiguous_organization".into()));
    }
    Ok(first)
}

pub(super) fn require_owner(
    db: &rusqlite::Connection,
    repo: &str,
    project: &str,
    mine: &str,
) -> Result<(), StoreError> {
    let conflict:bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM bot_projects p LEFT JOIN bot_instances i ON i.project=p.project
        WHERE lower(p.repo)=lower(?1) AND p.project<>?2 AND coalesce(i.organization,?3)<>?4)",
        params![repo,project,notchling_engine::organizations::PERSONAL_ID,mine],|r|r.get(0))?;
    if conflict {
        return Err(StoreError::Db("repo_in_other_organization".into()));
    }
    Ok(())
}

impl BotStore {
    pub fn repo_owner(&self, repo: &str) -> Result<Option<(String, String)>, StoreError> {
        let mut db = self.lock();
        let tx = db.transaction()?;
        let project:Option<String>=tx.query_row("SELECT project FROM bot_projects WHERE lower(repo)=lower(?1) ORDER BY project LIMIT 1",[repo],|r|r.get(0)).optional()?;
        let Some(project) = project else {
            return Ok(None);
        };
        let org = owner(&tx, &project)?
            .unwrap_or_else(|| notchling_engine::organizations::PERSONAL_ID.to_string());
        require_owner(&tx, repo, &project, &org)?;
        Ok(Some((project, org)))
    }

    pub fn set_project_repo(&self, p: &ProjectRepo) -> Result<(), StoreError> {
        let mut connection = self.lock();
        let db = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mine = owner(&db, &p.project)?
            .unwrap_or_else(|| notchling_engine::organizations::PERSONAL_ID.to_string());
        require_owner(&db, &p.repo, &p.project, &mine)?;
        let trusted = serde_json::to_string(&p.trusted).unwrap_or_else(|_| "[]".into());
        db.execute(
            "INSERT INTO bot_projects (project, repo, root, trusted) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(project) DO UPDATE SET repo = ?2, root = ?3, trusted = ?4",
            params![p.project, p.repo, p.root, trusted],
        )?;
        db.commit()?;
        Ok(())
    }

    pub fn project_repo(&self, project: &str) -> Result<Option<ProjectRepo>, StoreError> {
        let db = self.lock();
        let row = db
            .query_row(
                "SELECT project, repo, root, trusted FROM bot_projects WHERE project = ?1",
                params![project],
                |r| {
                    let trusted: String = r.get(3)?;
                    Ok(ProjectRepo {
                        project: r.get(0)?,
                        repo: r.get(1)?,
                        root: r.get(2)?,
                        trusted: serde_json::from_str(&trusted).unwrap_or_default(),
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn projects_for_repo(&self, repo: &str) -> Result<Vec<String>, StoreError> {
        let db = self.lock();
        let mut stmt = db.prepare(
            "SELECT project FROM bot_projects WHERE lower(repo) = lower(?1) ORDER BY project",
        )?;
        let rows = stmt.query_map(params![repo], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<String>>>()?)
    }

    pub fn project_for_repo(&self, repo: &str) -> Result<Option<ProjectRepo>, StoreError> {
        let project: Option<String> = self
            .lock()
            .query_row(
                "SELECT project FROM bot_projects WHERE lower(repo) = lower(?1) ORDER BY project LIMIT 1",
                params![repo],
                |r| r.get(0),
            )
            .optional()?;
        match project {
            Some(project) => self.project_repo(&project),
            None => Ok(None),
        }
    }

    pub fn poll(&self, bot: &str, project: &str) -> Result<Poll, StoreError> {
        let db = self.lock();
        let row = db
            .query_row(
                "SELECT etag, state FROM bot_poll WHERE bot = ?1 AND project = ?2",
                params![bot, project],
                |r| {
                    Ok(Poll {
                        etag: r.get(0)?,
                        state: r.get(1)?,
                    })
                },
            )
            .optional()?;
        Ok(row.unwrap_or_default())
    }

    pub fn set_poll(&self, bot: &str, project: &str, poll: &Poll) -> Result<(), StoreError> {
        let db = self.lock();
        db.execute(
            "INSERT INTO bot_poll (bot, project, etag, state) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(bot, project) DO UPDATE SET etag = ?3, state = ?4",
            params![bot, project, poll.etag, poll.state],
        )?;
        Ok(())
    }

    pub fn has_review(
        &self,
        project: &str,
        repo: &str,
        pull: u64,
        head_sha: &str,
    ) -> Result<bool, StoreError> {
        let db = self.lock();
        let found: Option<i64> = db
            .query_row(
                "SELECT n FROM bot_reviews
                 WHERE project = ?1 AND repo = ?2 AND pull = ?3 AND head_sha = ?4",
                params![project, repo, pull as i64, head_sha],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    pub fn add_review(&self, r: &ReviewRow) -> Result<bool, StoreError> {
        let db = self.lock();
        let added = db.execute(
            "INSERT INTO bot_reviews
                 (project, repo, pull, head_sha, run, output, verdict, total, high, medium, low,
                  too_large, created_ms, model)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
             ON CONFLICT(project, repo, pull, head_sha) DO UPDATE SET
                 run = ?5, output = ?6, verdict = ?7, total = ?8, high = ?9, medium = ?10,
                 low = ?11, too_large = ?12, created_ms = ?13, model = ?14, digested_ms = NULL
             WHERE bot_reviews.verdict = 'failed' AND excluded.verdict <> 'failed'",
            params![
                r.project,
                r.repo,
                r.pull as i64,
                r.head_sha,
                r.run,
                r.output,
                r.verdict,
                r.total,
                r.high,
                r.medium,
                r.low,
                r.too_large,
                r.created_ms,
                r.model
            ],
        )?;
        Ok(added > 0)
    }

    pub fn has_head_review(&self, project: &str, head_sha: &str) -> Result<bool, StoreError> {
        let db = self.lock();
        let found: Option<i64> = db
            .query_row(
                "SELECT n FROM bot_reviews WHERE project = ?1 AND head_sha = ?2 LIMIT 1",
                params![project, head_sha],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    pub fn last_reviewed_ms(&self, project: &str) -> Result<Option<i64>, StoreError> {
        let db = self.lock();
        let found: Option<i64> = db
            .query_row(
                "SELECT created_ms FROM bot_reviews
                 WHERE project = ?1 AND too_large = 0 AND verdict NOT IN ('failed', 'too_large')
                 ORDER BY created_ms DESC, n DESC LIMIT 1",
                [project],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found)
    }

    pub fn add_pipeline_review(&self, r: &ReviewRow) -> Result<bool, StoreError> {
        let db = self.lock();
        let added = db.execute(
            "INSERT OR IGNORE INTO bot_reviews
                 (project, repo, pull, head_sha, run, output, verdict, total, high, medium, low,
                  too_large, created_ms, digested_ms, model)
             VALUES (?1, '', 0, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, ?10, ?10, ?11)",
            params![
                r.project,
                r.head_sha,
                r.run,
                r.output,
                r.verdict,
                r.total,
                r.high,
                r.medium,
                r.low,
                r.created_ms,
                r.model
            ],
        )?;
        Ok(added > 0)
    }

    pub fn undigested_reviews(&self, project: &str) -> Result<Vec<ReviewRow>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(
            "SELECT project, repo, pull, head_sha, run, output, verdict, total, high, medium, low,
                    too_large, created_ms, model
             FROM bot_reviews WHERE project = ?1 AND digested_ms IS NULL ORDER BY n",
        )?;
        let rows = query.query_map(params![project], review_of)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn latest_reviews(&self, project: &str, limit: u32) -> Result<Vec<ReviewRow>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(
            "SELECT project, repo, pull, head_sha, run, output, verdict, total, high, medium, low,
                    too_large, created_ms, model
             FROM bot_reviews
             WHERE project = ?1 AND pull > 0 AND n IN (
                 SELECT MAX(n) FROM bot_reviews WHERE project = ?1 AND pull > 0
                 GROUP BY repo, pull)
             ORDER BY n DESC LIMIT ?2",
        )?;
        let rows = query.query_map(params![project, limit], review_of)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn review_of_head(
        &self,
        repo: &str,
        pull: u64,
        head_sha: &str,
    ) -> Result<Option<ReviewRow>, StoreError> {
        let db = self.lock();
        Ok(db
            .query_row(
                "SELECT project, repo, pull, head_sha, run, output, verdict, total, high, medium,
                        low, too_large, created_ms, model
                 FROM bot_reviews
                 WHERE lower(repo) = lower(?1) AND pull = ?2 AND head_sha = ?3
                 ORDER BY too_large, (verdict = ?4 AND total = 0),
                          (trim(coalesce(model, '')) = ''), created_ms DESC, project
                 LIMIT 1",
                params![repo, pull as i64, head_sha, Verdict::Merge.as_str()],
                review_of,
            )
            .optional()?)
    }

    pub fn review_at(
        &self,
        project: &str,
        repo: &str,
        pull: u64,
        head_sha: &str,
    ) -> Result<Option<ReviewRow>, StoreError> {
        let db = self.lock();
        Ok(db
            .query_row(
                "SELECT project, repo, pull, head_sha, run, output, verdict, total, high, medium,
                        low, too_large, created_ms, model
                 FROM bot_reviews
                 WHERE project = ?1 AND repo = ?2 AND pull = ?3 AND head_sha = ?4",
                params![project, repo, pull as i64, head_sha],
                review_of,
            )
            .optional()?)
    }

    pub fn feedback_of(&self, digest: &str) -> Result<Option<bool>, StoreError> {
        let db = self.lock();
        Ok(db
            .query_row(
                "SELECT useful FROM bot_review_feedback WHERE digest = ?1",
                params![digest],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn mark_digested(&self, project: &str, at_ms: i64) -> Result<usize, StoreError> {
        let db = self.lock();
        Ok(db.execute(
            "UPDATE bot_reviews SET digested_ms = ?2 WHERE project = ?1 AND digested_ms IS NULL",
            params![project, at_ms],
        )?)
    }

    pub fn mark_digested_through(
        &self,
        project: &str,
        at_ms: i64,
        through_ms: i64,
    ) -> Result<usize, StoreError> {
        let db = self.lock();
        Ok(db.execute(
            "UPDATE bot_reviews SET digested_ms = ?2
             WHERE project = ?1 AND digested_ms IS NULL AND created_ms <= ?3",
            params![project, at_ms, through_ms],
        )?)
    }

    pub fn record_feedback(&self, f: &Feedback) -> Result<bool, StoreError> {
        let db = self.lock();
        let added = db.execute(
            "INSERT INTO bot_review_feedback (digest, project, useful, findings, at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(digest) DO UPDATE SET
                 useful = excluded.useful, findings = excluded.findings, at_ms = excluded.at_ms
             WHERE useful != excluded.useful",
            params![f.digest, f.project, f.useful, f.findings, f.at_ms],
        )?;
        Ok(added > 0)
    }

    pub fn precision(&self, project: &str) -> Result<Precision, StoreError> {
        let db = self.lock();
        let (useful, not_useful): (Option<i64>, Option<i64>) = db.query_row(
            "SELECT SUM(CASE WHEN useful THEN findings ELSE 0 END),
                    SUM(CASE WHEN useful THEN 0 ELSE findings END)
             FROM bot_review_feedback WHERE project = ?1 AND substr(digest, 1, ?2) = ?3",
            params![project, REVIEW_PREFIX.len() as i64, REVIEW_PREFIX],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(Precision {
            useful: useful.unwrap_or(0) as u32,
            not_useful: not_useful.unwrap_or(0) as u32,
        })
    }
}
