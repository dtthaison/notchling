use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{params, Connection, OpenFlags, OptionalExtension};

pub use crate::sql_error::{io_failed, once_more_on_io, sql_text};

pub const DB_NAME: &str = "notchling.db";

pub(crate) const SCHEMA: i64 = 23;

#[path = "store_repair.rs"]
mod repair;

const BUSY: Duration = Duration::from_secs(5);

pub fn db_path(data_dir: &Path) -> PathBuf {
    data_dir.join(DB_NAME)
}

pub fn exists(data_dir: &Path) -> bool {
    db_path(data_dir).is_file()
}

pub fn open(data_dir: &Path) -> Result<Connection, String> {
    open_db(&db_path(data_dir), &migrate)
}

pub fn open_db(
    path: &Path,
    migrate: &dyn Fn(&Connection) -> Result<(), String>,
) -> Result<Connection, String> {
    if let Some(parent) = path.parent() {
        if !parent.is_dir() {
            notchling_platform::files::ensure_private_dir(parent).map_err(|e| e.to_string())?;
        }
    }
    refuse_link(path)?;
    let fresh = !path.exists();
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(path, flags).map_err(sql_text)?;
    if fresh {
        private(path)?;
    }
    db.busy_timeout(BUSY).map_err(sql_text)?;
    retry_busy(|| db.pragma_update(None, "journal_mode", "WAL"))?;
    db.pragma_update(None, "synchronous", "NORMAL")
        .map_err(sql_text)?;
    migrate(&db)?;
    Ok(db)
}

fn retry_busy<T>(mut step: impl FnMut() -> rusqlite::Result<T>) -> Result<T, String> {
    let until = std::time::Instant::now() + BUSY;
    loop {
        match step() {
            Ok(v) => return Ok(v),
            Err(rusqlite::Error::SqliteFailure(e, _))
                if matches!(
                    e.code,
                    rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
                ) && std::time::Instant::now() < until =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => return Err(sql_text(e)),
        }
    }
}

pub fn open_existing(data_dir: &Path) -> Result<Option<Connection>, String> {
    if !exists(data_dir) {
        refuse_link(&db_path(data_dir))?;
        return Ok(None);
    }
    open(data_dir).map(Some)
}

fn refuse_link(path: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(format!(
            "refusing to open a database through a symlink: {}",
            path.display()
        )),
        _ => Ok(()),
    }
}

#[cfg(unix)]
fn private(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        .map_err(|e| e.to_string())
}

#[cfg(not(unix))]
fn private(_path: &Path) -> Result<(), String> {
    Ok(())
}

pub(crate) fn migrate(db: &Connection) -> Result<(), String> {
    let version: i64 = db
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if version >= SCHEMA {
        return add_missing_columns(db);
    }
    retry_busy(|| {
        db.execute_batch(
            "BEGIN IMMEDIATE;
         CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS drafts (
             row_id TEXT PRIMARY KEY, text TEXT NOT NULL, updated_ms INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS docs (name TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS inbox (
             id TEXT PRIMARY KEY, value TEXT NOT NULL, updated_ms INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS outbox (
             n INTEGER PRIMARY KEY AUTOINCREMENT,
             id TEXT NOT NULL UNIQUE,
             session TEXT NOT NULL,
             tool TEXT NOT NULL,
             kind TEXT NOT NULL,
             text TEXT NOT NULL,
             options TEXT,
             via TEXT NOT NULL,
             state TEXT NOT NULL,
             why TEXT,
             clear_box INTEGER NOT NULL DEFAULT 0,
             queued_ms INTEGER NOT NULL,
             updated_ms INTEGER NOT NULL,
             attempt_ms INTEGER,
             seen_before INTEGER,
             queued_before INTEGER,
             tries INTEGER NOT NULL DEFAULT 0,
             next_ms INTEGER,
             noticed_ms INTEGER,
             anchor_file TEXT,
             anchor_slack_ms INTEGER,
             aside_at_ms INTEGER,
             aside_ms INTEGER,
             hold_ms INTEGER,
             joined INTEGER NOT NULL DEFAULT 0,
             awaited INTEGER NOT NULL DEFAULT 0,
             strike INTEGER NOT NULL DEFAULT 0,
             done_from INTEGER,
             woke INTEGER NOT NULL DEFAULT 0,
             unsent INTEGER NOT NULL DEFAULT 0,
             handed INTEGER NOT NULL DEFAULT 0
         );
         CREATE INDEX IF NOT EXISTS outbox_session ON outbox(session, n);
         CREATE INDEX IF NOT EXISTS outbox_age ON outbox(queued_ms);
         CREATE TABLE IF NOT EXISTS asks (
             n INTEGER PRIMARY KEY AUTOINCREMENT,
             id TEXT NOT NULL UNIQUE,
             key TEXT NOT NULL,
             session TEXT NOT NULL,
             session_id TEXT,
             asker TEXT NOT NULL,
             agent_id TEXT,
             label TEXT,
             agent_type TEXT,
             model TEXT,
             tool_use_id TEXT,
             folder TEXT,
             branch TEXT,
             question TEXT NOT NULL,
             choices TEXT,
             main_may_answer INTEGER NOT NULL DEFAULT 0,
             mode TEXT NOT NULL,
             deadline_ms INTEGER,
             pid INTEGER NOT NULL,
             pid_start INTEGER,
             state TEXT NOT NULL,
             answer TEXT,
             choice INTEGER,
             by TEXT,
             inbox_id TEXT,
             created_ms INTEGER NOT NULL,
             updated_ms INTEGER NOT NULL,
             closed_ms INTEGER
         );
         CREATE INDEX IF NOT EXISTS asks_session ON asks(session, n);
         CREATE INDEX IF NOT EXISTS asks_state ON asks(state);
         CREATE TABLE IF NOT EXISTS consents (
             n INTEGER PRIMARY KEY AUTOINCREMENT,
             id TEXT NOT NULL UNIQUE,
             kind TEXT NOT NULL,
             target TEXT NOT NULL,
             change TEXT NOT NULL,
             facts TEXT NOT NULL,
             parts TEXT,
             parts_allowed TEXT,
             reason TEXT,
             note TEXT,
             session TEXT,
             tool TEXT NOT NULL,
             verified INTEGER NOT NULL DEFAULT 0,
             root TEXT,
             folder TEXT,
             organization TEXT,
             pid INTEGER NOT NULL,
             pid_start INTEGER,
             idem_key TEXT,
             request TEXT NOT NULL DEFAULT 'null',
             extended INTEGER NOT NULL DEFAULT 0,
             state TEXT NOT NULL,
             answer_on TEXT NOT NULL,
             applied_by TEXT NOT NULL,
             created_ms INTEGER NOT NULL,
             expires_ms INTEGER NOT NULL,
             answered_ms INTEGER,
             by TEXT,
             used_ms INTEGER,
             used_op_id TEXT,
             result TEXT,
             closed_ms INTEGER
         );
         CREATE INDEX IF NOT EXISTS consents_state ON consents(state);
         CREATE INDEX IF NOT EXISTS consents_session ON consents(session, n);
         CREATE UNIQUE INDEX IF NOT EXISTS consents_retry
             ON consents(json_extract(change, '$.retryOf'))
             WHERE json_extract(change, '$.retryOf') IS NOT NULL;
         CREATE TABLE IF NOT EXISTS bot_instances (
             bot TEXT NOT NULL,
             project TEXT NOT NULL,
             organization TEXT NOT NULL,
             level TEXT NOT NULL,
             follow TEXT NOT NULL,
             template_id TEXT NOT NULL,
             template_version INTEGER NOT NULL,
             template_hash TEXT NOT NULL,
             PRIMARY KEY (bot, project));
         CREATE INDEX IF NOT EXISTS bot_instances_level ON bot_instances(level);
         CREATE TABLE IF NOT EXISTS bot_personal (
             organization TEXT NOT NULL, bot TEXT NOT NULL,
             installed_hash TEXT NOT NULL, installed_ms INTEGER NOT NULL,
             installed_by TEXT NOT NULL, paused INTEGER NOT NULL DEFAULT 0,
             PRIMARY KEY (organization, bot));
         CREATE TABLE IF NOT EXISTS bot_souls (
             organization TEXT NOT NULL, bot TEXT NOT NULL, n INTEGER NOT NULL,
             sha256 TEXT NOT NULL, by TEXT NOT NULL, at_ms INTEGER NOT NULL,
             text TEXT NOT NULL, avatar TEXT,
             PRIMARY KEY (organization, bot, n));
         CREATE TABLE IF NOT EXISTS bot_skills (organization TEXT NOT NULL, bot TEXT NOT NULL, name TEXT NOT NULL, description TEXT NOT NULL, source TEXT NOT NULL, origin TEXT NOT NULL,
             sha256 TEXT NOT NULL, size INTEGER NOT NULL, at_ms INTEGER NOT NULL, by TEXT NOT NULL, card TEXT, enabled INTEGER NOT NULL, PRIMARY KEY (organization, bot, name));
         CREATE TABLE IF NOT EXISTS bot_grants (
             bot TEXT NOT NULL,
             project TEXT NOT NULL,
             card_id TEXT NOT NULL,
             tools TEXT NOT NULL,
             paths TEXT NOT NULL,
             network TEXT NOT NULL,
             commands TEXT NOT NULL,
             expires_at INTEGER NOT NULL,
             PRIMARY KEY (bot, project, card_id));
         CREATE TABLE IF NOT EXISTS bot_triggers (
             id TEXT PRIMARY KEY,
             bot TEXT NOT NULL,
             project TEXT NOT NULL,
             kind TEXT NOT NULL,
             expr TEXT,
             tz TEXT,
             at_ms INTEGER,
             event TEXT,
             recipe TEXT NOT NULL,
             hours_start INTEGER,
             hours_end INTEGER,
             overlap TEXT NOT NULL,
             catch_up TEXT NOT NULL,
             budget_share INTEGER NOT NULL,
             on_flag INTEGER NOT NULL,
             since_ms INTEGER NOT NULL,
             last_fired_ms INTEGER);
         CREATE INDEX IF NOT EXISTS bot_triggers_bot ON bot_triggers(bot, project);
         CREATE TABLE IF NOT EXISTS bot_runs (
             id TEXT PRIMARY KEY,
             item TEXT,
             trigger_id TEXT,
             machine TEXT NOT NULL,
             tool TEXT NOT NULL,
             model TEXT NOT NULL,
             idem_key TEXT NOT NULL UNIQUE,
             started_ms INTEGER NOT NULL,
             ended_ms INTEGER,
             outcome TEXT);
         CREATE INDEX IF NOT EXISTS bot_runs_trigger ON bot_runs(trigger_id, started_ms);
         CREATE TABLE IF NOT EXISTS work_items (
             id TEXT PRIMARY KEY,
             project TEXT NOT NULL,
             parent TEXT,
             kind TEXT NOT NULL,
             title TEXT NOT NULL,
             state TEXT NOT NULL,
             owner TEXT,
             priority TEXT NOT NULL,
             dedupe_key TEXT,
             links TEXT NOT NULL,
             created_ms INTEGER NOT NULL,
             updated_ms INTEGER NOT NULL);
         DROP INDEX IF EXISTS work_items_dedupe;
         CREATE UNIQUE INDEX IF NOT EXISTS work_items_open_key
             ON work_items(project, dedupe_key)
             WHERE dedupe_key IS NOT NULL AND state NOT IN ('done', 'closed');
         CREATE INDEX IF NOT EXISTS work_items_state ON work_items(project, state);
         CREATE TABLE IF NOT EXISTS work_tasks (
             item TEXT NOT NULL,
             id TEXT NOT NULL,
             title TEXT NOT NULL,
             status TEXT NOT NULL,
             ord INTEGER NOT NULL,
             PRIMARY KEY (item, id));
         CREATE TABLE IF NOT EXISTS work_leases (
             item TEXT PRIMARY KEY,
             holder TEXT NOT NULL,
             heartbeat_ms INTEGER NOT NULL,
             expires_ms INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS work_events (
             n INTEGER PRIMARY KEY AUTOINCREMENT,
             item TEXT NOT NULL,
             at_ms INTEGER NOT NULL,
             kind TEXT NOT NULL,
             from_state TEXT,
             to_state TEXT,
             run TEXT,
             count INTEGER);
         CREATE INDEX IF NOT EXISTS work_events_item ON work_events(item, n);
         CREATE TABLE IF NOT EXISTS work_notes (
             n INTEGER PRIMARY KEY AUTOINCREMENT,
             item TEXT NOT NULL,
             at_ms INTEGER NOT NULL,
             kind TEXT NOT NULL,
             by TEXT NOT NULL,
             text TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS work_notes_item ON work_notes(item, n);
         CREATE TABLE IF NOT EXISTS bot_quota (
             who TEXT NOT NULL,
             day INTEGER NOT NULL,
             kind TEXT NOT NULL,
             used INTEGER NOT NULL,
             PRIMARY KEY (who, day, kind));
         CREATE TABLE IF NOT EXISTS bot_priority (
             project TEXT PRIMARY KEY,
             priority TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS bot_projects (
             project TEXT PRIMARY KEY,
             repo TEXT NOT NULL,
             root TEXT NOT NULL,
             trusted TEXT NOT NULL DEFAULT '[]');
         CREATE TABLE IF NOT EXISTS bot_poll (
             bot TEXT NOT NULL,
             project TEXT NOT NULL,
             etag TEXT,
             state TEXT NOT NULL,
             PRIMARY KEY (bot, project));
         CREATE TABLE IF NOT EXISTS bot_reviews (
             n INTEGER PRIMARY KEY AUTOINCREMENT,
             project TEXT NOT NULL,
             repo TEXT NOT NULL,
             pull INTEGER NOT NULL,
             head_sha TEXT NOT NULL,
             run TEXT NOT NULL,
             output TEXT NOT NULL,
             verdict TEXT NOT NULL,
             total INTEGER NOT NULL,
             high INTEGER NOT NULL,
             medium INTEGER NOT NULL,
             low INTEGER NOT NULL,
             too_large INTEGER NOT NULL,
             created_ms INTEGER NOT NULL,
             digested_ms INTEGER,
             UNIQUE (project, repo, pull, head_sha));
         CREATE TABLE IF NOT EXISTS bot_review_feedback (
             digest TEXT PRIMARY KEY,
             project TEXT NOT NULL,
             useful INTEGER NOT NULL,
             findings INTEGER NOT NULL,
             at_ms INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS bot_outputs (
             n INTEGER PRIMARY KEY AUTOINCREMENT,
             sha TEXT NOT NULL,
             kind TEXT NOT NULL,
             mime TEXT NOT NULL,
             size INTEGER NOT NULL,
             run TEXT NOT NULL,
             item TEXT,
             bot TEXT NOT NULL,
             project TEXT NOT NULL,
             trust TEXT NOT NULL,
             created_ms INTEGER NOT NULL,
             pinned INTEGER NOT NULL DEFAULT 0);
         CREATE INDEX IF NOT EXISTS bot_outputs_sha ON bot_outputs(sha);
         CREATE INDEX IF NOT EXISTS bot_outputs_run ON bot_outputs(run);
         CREATE TABLE IF NOT EXISTS bot_run_sessions (
             run TEXT NOT NULL,
             session TEXT NOT NULL,
             tool TEXT NOT NULL,
             pid INTEGER,
             bound_ms INTEGER NOT NULL,
             PRIMARY KEY (run, session));
         CREATE INDEX IF NOT EXISTS bot_run_sessions_session ON bot_run_sessions(session);
         CREATE TABLE IF NOT EXISTS work_links (
             item TEXT NOT NULL,
             kind TEXT NOT NULL,
             ref TEXT NOT NULL,
             at_ms INTEGER NOT NULL,
             PRIMARY KEY (item, kind, ref));
         CREATE TABLE IF NOT EXISTS work_reports (
             run TEXT PRIMARY KEY,
             item TEXT NOT NULL,
             outcome TEXT NOT NULL,
             summary TEXT NOT NULL,
             result_sha TEXT,
             question TEXT,
             choices TEXT,
             at_ms INTEGER NOT NULL);
         CREATE INDEX IF NOT EXISTS work_reports_item ON work_reports(item, at_ms);
         CREATE TABLE IF NOT EXISTS bot_publishes (
             key TEXT PRIMARY KEY, organization TEXT NOT NULL, project TEXT NOT NULL,
             item TEXT NOT NULL, run TEXT, action TEXT NOT NULL, target TEXT NOT NULL,
             state TEXT NOT NULL, sha TEXT, number INTEGER, url TEXT, error TEXT,
             created_ms INTEGER NOT NULL, done_ms INTEGER);
         CREATE INDEX IF NOT EXISTS bot_publishes_item ON bot_publishes(item, created_ms);
         CREATE TABLE IF NOT EXISTS bot_issue_policy (
             project TEXT PRIMARY KEY, policy TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS bot_issues (
             repo TEXT NOT NULL, number INTEGER NOT NULL, organization TEXT NOT NULL,
             project TEXT NOT NULL, title_key TEXT NOT NULL, title TEXT NOT NULL,
             filer TEXT NOT NULL, decision TEXT NOT NULL, why TEXT NOT NULL,
             created_ms INTEGER NOT NULL, decided_ms INTEGER NOT NULL,
             PRIMARY KEY (repo, number));
         CREATE INDEX IF NOT EXISTS bot_issues_project ON bot_issues(project, created_ms);
         CREATE TABLE IF NOT EXISTS bot_verdicts (
             repo TEXT NOT NULL, number INTEGER NOT NULL, project TEXT NOT NULL,
             class TEXT NOT NULL, outcome TEXT NOT NULL, detail TEXT NOT NULL,
             duplicate_of INTEGER, missing TEXT NOT NULL, test TEXT, issue_hash TEXT NOT NULL,
             created_ms INTEGER NOT NULL, PRIMARY KEY (repo, number));
         CREATE INDEX IF NOT EXISTS bot_verdicts_project ON bot_verdicts(project, created_ms);
         CREATE TABLE IF NOT EXISTS bot_checks (
             id TEXT PRIMARY KEY, organization TEXT NOT NULL, project TEXT NOT NULL,
             item TEXT NOT NULL, run TEXT, sha TEXT NOT NULL, kind TEXT NOT NULL,
             attempt INTEGER NOT NULL, node TEXT, job TEXT, state TEXT NOT NULL,
             summary TEXT, outputs TEXT, started_ms INTEGER, ended_ms INTEGER);
         CREATE INDEX IF NOT EXISTS bot_checks_item ON bot_checks(item, sha);
         CREATE TABLE IF NOT EXISTS bot_marks (
             organization TEXT NOT NULL, node TEXT NOT NULL, kind TEXT NOT NULL,
             at_once INTEGER NOT NULL DEFAULT 1, set_ms INTEGER NOT NULL,
             PRIMARY KEY (organization, node, kind));
         CREATE TABLE IF NOT EXISTS work_requests (caller TEXT NOT NULL,
             op TEXT NOT NULL,
             key TEXT NOT NULL,
             args_sha TEXT NOT NULL,
             reply TEXT NOT NULL,
             at_ms INTEGER NOT NULL,
             PRIMARY KEY (caller, op, key));",
        )
    })?;
    let finished = crate::checks::nightly::create_tables(db)
        .and_then(|()| add_missing_columns(db))
        .and_then(|()| if version < 16 { backfill(db) } else { Ok(()) })
        .and_then(|()| repair::personal_bots(db, version))
        .and_then(|()| repair::skill_rows(db, version))
        .and_then(|()| {
            db.execute_batch(&format!("PRAGMA user_version = {SCHEMA}; COMMIT;"))
                .map_err(|e| e.to_string())
        });
    if finished.is_err() {
        let _ = db.execute_batch("ROLLBACK");
    }
    finished
}

const ADDED_COLUMNS: &[(&str, &str, &str)] = &[
    ("outbox", "anchor_file", "TEXT"),
    ("outbox", "anchor_slack_ms", "INTEGER"),
    ("outbox", "aside_at_ms", "INTEGER"),
    ("outbox", "aside_ms", "INTEGER"),
    ("outbox", "hold_ms", "INTEGER"),
    ("outbox", "joined", "INTEGER NOT NULL DEFAULT 0"),
    ("outbox", "awaited", "INTEGER NOT NULL DEFAULT 0"),
    ("outbox", "strike", "INTEGER NOT NULL DEFAULT 0"),
    ("outbox", "done_from", "INTEGER"),
    ("outbox", "woke", "INTEGER NOT NULL DEFAULT 0"),
    ("outbox", "unsent", "INTEGER NOT NULL DEFAULT 0"),
    ("outbox", "handed", "INTEGER NOT NULL DEFAULT 0"),
    ("consents", "request", "TEXT NOT NULL DEFAULT 'null'"),
    ("consents", "extended", "INTEGER NOT NULL DEFAULT 0"),
    ("consents", "note", "TEXT"),
    ("bot_instances", "paused", "INTEGER NOT NULL DEFAULT 0"),
    ("work_items", "organization", "TEXT NOT NULL DEFAULT ''"),
    ("work_items", "origin", "TEXT NOT NULL DEFAULT 'agent'"),
    ("work_items", "detail", "TEXT"),
    ("work_items", "since_ms", "INTEGER"),
    ("work_items", "rev", "INTEGER NOT NULL DEFAULT 0"),
    ("work_items", "seen", "INTEGER NOT NULL DEFAULT 1"),
    ("work_items", "size", "TEXT"),
    ("work_items", "proposed_by", "TEXT"),
    ("work_items", "issue", "INTEGER"),
    ("work_items", "pinned_sha", "TEXT"),
    ("work_items", "closed_ms", "INTEGER"),
    ("work_items", "until_ms", "INTEGER"),
    ("work_items", "attempt", "INTEGER NOT NULL DEFAULT 0"),
    ("work_items", "held", "INTEGER NOT NULL DEFAULT 0"),
    ("work_items", "spec", "TEXT"),
    ("work_events", "by", "TEXT NOT NULL DEFAULT 'code'"),
    ("work_events", "card", "TEXT"),
    ("work_events", "device", "TEXT"),
    ("work_notes", "for_bot", "TEXT"),
    ("work_notes", "used_by", "TEXT"),
    ("work_notes", "used_ms", "INTEGER"),
    ("work_notes", "device", "TEXT"),
    ("bot_outputs", "trigger_id", "TEXT"),
    ("bot_outputs", "keep", "TEXT NOT NULL DEFAULT 'text'"),
    ("bot_outputs", "masked", "INTEGER NOT NULL DEFAULT 0"),
    ("bot_outputs", "removed_ms", "INTEGER"),
    ("bot_outputs", "place", "TEXT NOT NULL DEFAULT 'home'"),
    ("bot_outputs", "name", "TEXT"),
    ("bot_outputs", "step", "TEXT"),
    ("work_items", "branch", "TEXT"),
    ("work_items", "worktree", "TEXT"),
    ("work_items", "base_sha", "TEXT"),
    ("work_items", "head_sha", "TEXT"),
    ("work_items", "pr", "INTEGER"),
    ("work_items", "writer_runs", "INTEGER DEFAULT 0"),
    ("work_items", "step_ups", "INTEGER DEFAULT 0"),
    ("work_items", "fix_rounds", "INTEGER DEFAULT 0"),
    ("work_items", "review_rounds", "INTEGER DEFAULT 0"),
    ("work_items", "ci_rounds", "INTEGER DEFAULT 0"),
    ("work_items", "check_ms", "INTEGER DEFAULT 0"),
    ("work_items", "units", "REAL DEFAULT 0"),
    ("work_items", "week_share", "REAL"),
    ("work_items", "park_step", "TEXT"),
    ("work_items", "notice_ms", "INTEGER"),
    ("bot_grants", "powers", "TEXT"),
    ("bot_grants", "renewed_ms", "INTEGER"),
    ("bot_runs", "step", "TEXT"),
    ("bot_runs", "delegate", "TEXT"),
    ("bot_runs", "units", "REAL"),
    ("bot_outputs", "duration_ms", "INTEGER"),
    ("bot_outputs", "width", "INTEGER"),
    ("bot_outputs", "height", "INTEGER"),
    ("bot_outputs", "preview", "TEXT"),
    ("bot_outputs", "generated", "INTEGER DEFAULT 0"),
    ("bot_outputs", "check_id", "TEXT"),
    ("bot_instances", "plan_shortcut", "INTEGER DEFAULT 0"),
];

fn backfill(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "UPDATE work_items SET organization = COALESCE(
             (SELECT organization FROM bot_instances i WHERE i.project = work_items.project LIMIT 1),
             '')
         WHERE organization = '';
         UPDATE work_items SET since_ms = updated_ms WHERE since_ms IS NULL;",
    )
    .map_err(|e| e.to_string())
}

fn add_missing_columns(db: &Connection) -> Result<(), String> {
    for (table, column, kind) in ADDED_COLUMNS {
        let names = repair::columns_of(db, table)?;
        if names.is_empty() || names.iter().any(|name| name == column) {
            continue;
        }
        match retry_busy(|| {
            db.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind}"))
        }) {
            Ok(()) => {}
            Err(e) if e.contains("duplicate column") => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

pub fn meta(db: &Connection, key: &str) -> Result<Option<String>, String> {
    db.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())
}

pub fn set_meta(db: &Connection, key: &str, value: &str) -> Result<(), String> {
    db.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

pub fn drafts(data_dir: &Path) -> Result<HashMap<String, String>, String> {
    let Some(db) = open_existing(data_dir)? else {
        return Ok(HashMap::new());
    };
    let mut query = db
        .prepare("SELECT row_id, text FROM drafts WHERE text <> ''")
        .map_err(|e| e.to_string())?;
    let rows = query
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
}

pub fn put_draft(data_dir: &Path, row_id: &str, text: &str, now_ms: i64) -> Result<(), String> {
    if text.is_empty() && !exists(data_dir) {
        return Ok(());
    }
    let db = open(data_dir)?;
    let changed = if text.is_empty() {
        db.execute("DELETE FROM drafts WHERE row_id = ?1", [row_id])
    } else {
        db.execute(
            "INSERT INTO drafts (row_id, text, updated_ms) VALUES (?1, ?2, ?3)
             ON CONFLICT(row_id) DO UPDATE SET text = excluded.text, updated_ms = excluded.updated_ms",
            params![row_id, text, now_ms],
        )
    };
    changed.map(|_| ()).map_err(|e| e.to_string())
}

pub fn settings(data_dir: &Path) -> Result<HashMap<String, String>, String> {
    let Some(db) = open_existing(data_dir)? else {
        return Ok(HashMap::new());
    };
    let mut query = db
        .prepare("SELECT key, value FROM settings")
        .map_err(|e| e.to_string())?;
    let rows = query
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
}

pub fn put_setting(data_dir: &Path, key: &str, value: &str) -> Result<(), String> {
    update_settings(data_dir, None, &[(key.to_owned(), value.to_owned())], &[])
}

pub fn remove_setting(data_dir: &Path, key: &str) -> Result<(), String> {
    update_settings(data_dir, None, &[], &[key.to_owned()])
}

pub fn update_settings(
    data_dir: &Path,
    seed: Option<&[(String, String)]>,
    puts: &[(String, String)],
    removes: &[String],
) -> Result<(), String> {
    if seed.is_none() && puts.is_empty() && (removes.is_empty() || !exists(data_dir)) {
        return Ok(());
    }
    let mut db = open(data_dir)?;
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let put = "INSERT INTO settings (key, value) VALUES (?1, ?2)
               ON CONFLICT(key) DO UPDATE SET value = excluded.value";
    if let Some(seed) = seed {
        let any: bool = tx
            .query_row("SELECT EXISTS (SELECT 1 FROM settings)", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if !any {
            for (key, value) in seed {
                tx.execute(put, params![key, value])
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    for (key, value) in puts {
        tx.execute(put, params![key, value])
            .map_err(|e| e.to_string())?;
    }
    for key in removes {
        tx.execute("DELETE FROM settings WHERE key = ?1", [key])
            .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())
}

pub fn doc(data_dir: &Path, name: &str) -> Result<Option<String>, String> {
    let Some(db) = open_existing(data_dir)? else {
        return Ok(None);
    };
    db.query_row("SELECT value FROM docs WHERE name = ?1", [name], |r| {
        r.get(0)
    })
    .optional()
    .map_err(|e| e.to_string())
}

pub fn put_doc(data_dir: &Path, name: &str, value: &str) -> Result<(), String> {
    update_doc(data_dir, name, |_| Ok(Some(value.to_owned()))).map(|_| ())
}

pub fn update_doc(
    data_dir: &Path,
    name: &str,
    change: impl FnOnce(Option<String>) -> Result<Option<String>, String>,
) -> Result<Option<String>, String> {
    let mut db = open(data_dir)?;
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let old: Option<String> = tx
        .query_row("SELECT value FROM docs WHERE name = ?1", [name], |r| {
            r.get(0)
        })
        .optional()
        .map_err(|e| e.to_string())?;
    let new = change(old)?;
    match &new {
        Some(v) => tx.execute(
            "INSERT INTO docs (name, value) VALUES (?1, ?2)
             ON CONFLICT(name) DO UPDATE SET value = excluded.value",
            params![name, v],
        ),
        None => tx.execute("DELETE FROM docs WHERE name = ?1", [name]),
    }
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(new)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocChange {
    Keep,
    Set(String),
    Remove,
}

pub fn update_docs(
    data_dir: &Path,
    names: &[&str],
    change: impl FnOnce(&[Option<String>]) -> Result<Vec<DocChange>, String>,
) -> Result<(), String> {
    let mut db = open(data_dir)?;
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let mut old = Vec::with_capacity(names.len());
    for name in names {
        let row: Option<String> = tx
            .query_row("SELECT value FROM docs WHERE name = ?1", [name], |r| {
                r.get(0)
            })
            .optional()
            .map_err(|e| e.to_string())?;
        old.push(row);
    }
    let changes = change(&old)?;
    if changes.len() != names.len() {
        return Err("a change for every document is needed".into());
    }
    for (name, change) in names.iter().zip(&changes) {
        match change {
            DocChange::Keep => Ok(0),
            DocChange::Set(v) => tx.execute(
                "INSERT INTO docs (name, value) VALUES (?1, ?2)
                 ON CONFLICT(name) DO UPDATE SET value = excluded.value",
                params![name, v],
            ),
            DocChange::Remove => tx.execute("DELETE FROM docs WHERE name = ?1", [name]),
        }
        .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())
}

pub fn import_file(
    data_dir: &Path,
    name: &str,
    old: &Path,
    valid: impl Fn(&str) -> bool,
) -> Result<bool, String> {
    if std::fs::symlink_metadata(old).map_or(true, |m| !m.is_file()) {
        return Ok(false);
    }
    let Ok(text) = std::fs::read_to_string(old) else {
        return Ok(false);
    };
    if !valid(&text) {
        return Ok(false);
    }
    update_doc(data_dir, name, |row| Ok(Some(row.unwrap_or(text))))?;
    std::fs::remove_file(old).map_err(|e| e.to_string())?;
    Ok(true)
}

#[cfg(test)]
#[path = "store_v16_tests.rs"]
mod store_v16_tests;
#[cfg(test)]
#[path = "store_v17_tests.rs"]
mod store_v17_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::testutil::TempDir;

    #[test]
    fn drafts_are_kept_one_row_each_and_reading_makes_nothing() {
        let tmp = TempDir::new("store-drafts");
        let dir = tmp.path("data");
        assert!(drafts(&dir).unwrap().is_empty());
        put_draft(&dir, "job-1", "", 1).unwrap();
        assert!(!dir.exists(), "reading and clearing make no database");
        put_draft(&dir, "job-1", "half a reply\nline two", 1).unwrap();
        put_draft(&dir, "codex:s1", "fix the build", 2).unwrap();
        put_draft(&dir, "job-1", "half a reply, longer", 3).unwrap();
        assert_eq!(
            drafts(&dir).unwrap(),
            HashMap::from([
                ("job-1".to_owned(), "half a reply, longer".to_owned()),
                ("codex:s1".to_owned(), "fix the build".to_owned()),
            ])
        );
        put_draft(&dir, "job-1", "", 4).unwrap();
        assert_eq!(drafts(&dir).unwrap().len(), 1);
    }

    #[test]
    fn settings_are_a_row_each_and_reading_or_forgetting_makes_nothing() {
        let tmp = TempDir::new("store-settings");
        let dir = tmp.path("data");
        assert!(settings(&dir).unwrap().is_empty());
        remove_setting(&dir, "showPet").unwrap();
        assert!(!dir.exists(), "reading and forgetting make no database");
        put_setting(&dir, "showPet", "false").unwrap();
        put_setting(&dir, "notchWidth", "\"large\"").unwrap();
        put_setting(&dir, "showPet", "true").unwrap();
        assert_eq!(
            settings(&dir).unwrap(),
            HashMap::from([
                ("showPet".to_owned(), "true".to_owned()),
                ("notchWidth".to_owned(), "\"large\"".to_owned()),
            ])
        );
        remove_setting(&dir, "showPet").unwrap();
        assert_eq!(settings(&dir).unwrap().len(), 1);
    }

    #[test]
    fn the_seed_goes_in_only_while_there_are_no_settings() {
        let tmp = TempDir::new("store-seed");
        let dir = tmp.path("data");
        let row = |k: &str, v: &str| (k.to_owned(), v.to_owned());
        let first = [row("a", "1"), row("b", "2")];
        update_settings(&dir, Some(&first), &[row("c", "3")], &["a".to_owned()]).unwrap();
        assert_eq!(
            settings(&dir).unwrap(),
            HashMap::from([row("b", "2"), row("c", "3")])
        );
        update_settings(&dir, Some(&[row("z", "9")]), &[row("d", "4")], &[]).unwrap();
        assert_eq!(settings(&dir).unwrap().len(), 3);
        assert!(!settings(&dir).unwrap().contains_key("z"));
    }

    #[test]
    fn writers_of_different_settings_at_once_both_keep_theirs() {
        let tmp = TempDir::new("store-settings-writers");
        let dir = tmp.path("data");
        std::thread::scope(|scope| {
            for t in 0..6 {
                let dir = dir.clone();
                scope.spawn(move || {
                    for i in 0..10 {
                        put_setting(&dir, &format!("key{t}"), &i.to_string()).unwrap();
                    }
                });
            }
        });
        let all = settings(&dir).unwrap();
        assert_eq!(all.len(), 6);
        assert!(all.values().all(|v| v == "9"));
    }

    #[test]
    fn documents_change_in_one_transaction_and_reading_makes_nothing() {
        let tmp = TempDir::new("store-docs");
        let dir = tmp.path("data");
        assert_eq!(doc(&dir, "limits").unwrap(), None);
        assert!(!dir.exists(), "reading makes no database");
        put_doc(&dir, "limits", r#"{"a":1}"#).unwrap();
        assert_eq!(doc(&dir, "limits").unwrap().as_deref(), Some(r#"{"a":1}"#));
        assert!(update_doc(&dir, "limits", |_| Err("no".into())).is_err());
        assert_eq!(
            doc(&dir, "limits").unwrap().as_deref(),
            Some(r#"{"a":1}"#),
            "a failed change writes nothing"
        );
        update_doc(&dir, "limits", |_| Ok(None)).unwrap();
        assert_eq!(doc(&dir, "limits").unwrap(), None);
    }

    #[test]
    fn concurrent_updates_of_one_document_lose_nothing() {
        let tmp = TempDir::new("store-docs-writers");
        let dir = tmp.path("data");
        std::thread::scope(|scope| {
            for _ in 0..6 {
                let dir = dir.clone();
                scope.spawn(move || {
                    for _ in 0..10 {
                        update_doc(&dir, "n", |old| {
                            let n: i64 = old.as_deref().unwrap_or("0").parse().unwrap();
                            Ok(Some((n + 1).to_string()))
                        })
                        .unwrap();
                    }
                });
            }
        });
        assert_eq!(doc(&dir, "n").unwrap().as_deref(), Some("60"));
    }

    #[test]
    fn an_old_file_moves_in_once_and_a_bad_one_stays() {
        let tmp = TempDir::new("store-import");
        let dir = tmp.path("data");
        let old = tmp.write("data/limits.json", r#"{"v":1}"#);
        assert!(import_file(&dir, "limits", &old, |t| t.starts_with('{')).unwrap());
        assert!(!old.exists());
        assert_eq!(doc(&dir, "limits").unwrap().as_deref(), Some(r#"{"v":1}"#));

        let again = tmp.write("data/limits.json", r#"{"v":2}"#);
        assert!(import_file(&dir, "limits", &again, |_| true).unwrap());
        assert_eq!(
            doc(&dir, "limits").unwrap().as_deref(),
            Some(r#"{"v":1}"#),
            "the row already there wins"
        );

        let bad = tmp.write("data/other.json", "not json");
        assert!(!import_file(&dir, "other", &bad, |t| t.starts_with('{')).unwrap());
        assert!(bad.exists());
        assert_eq!(doc(&dir, "other").unwrap(), None);
        let missing = tmp.path("data/missing.json");
        assert!(!import_file(&dir, "none", &missing, |_| true).unwrap());
    }

    #[test]
    fn two_writers_at_once_both_keep_their_rows() {
        let tmp = TempDir::new("store-writers");
        let dir = tmp.path("data");
        std::thread::scope(|scope| {
            for t in 0..6 {
                let dir = dir.clone();
                scope.spawn(move || {
                    for i in 0..10 {
                        put_draft(&dir, &format!("row-{t}"), &format!("text {i}"), i).unwrap();
                    }
                });
            }
        });
        let all = drafts(&dir).unwrap();
        assert_eq!(all.len(), 6);
        assert!(all.values().all(|t| t == "text 9"));
    }

    #[cfg(unix)]
    #[test]
    fn the_database_is_private_and_a_link_in_its_place_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = TempDir::new("store-mode");
        let dir = tmp.path("data");
        put_draft(&dir, "a", "b", 1).unwrap();
        let mode = |p: PathBuf| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(db_path(&dir)), 0o600);
        assert_eq!(mode(dir.clone()), 0o700);

        let other = tmp.path("other");
        std::fs::create_dir_all(&other).unwrap();
        let victim = tmp.write("victim.db", "mine");
        std::os::unix::fs::symlink(&victim, db_path(&other)).unwrap();
        assert!(put_draft(&other, "a", "b", 1).is_err());
        assert!(drafts(&other).is_err());
        assert_eq!(std::fs::read_to_string(victim).unwrap(), "mine");
    }
}

#[cfg(test)]
#[path = "store_v18_tests.rs"]
mod store_v18_tests;
#[cfg(test)]
#[path = "store_v19_tests.rs"]
mod store_v19_tests;
#[cfg(test)]
#[path = "store_v20_tests.rs"]
mod store_v20_tests;
#[cfg(test)]
#[path = "store_v21_tests.rs"]
mod store_v21_tests;
#[cfg(test)]
#[path = "store_v22_tests.rs"]
mod store_v22_tests;
#[cfg(test)]
#[path = "store_v23_tests.rs"]
mod store_v23_tests;
