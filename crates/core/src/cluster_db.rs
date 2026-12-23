use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};

use crate::db_gate::{self, ClusterDb};
use crate::store;

pub const CLUSTER_DIR: &str = "cluster";
pub const CLUSTER_DB: &str = "cluster.db";
pub const CLUSTER_SCHEMA: u32 = 1;

fn db_path(dir: &Path) -> PathBuf {
    dir.join(CLUSTER_DB)
}

fn newer() -> String {
    "cluster.db is from a newer Notchling".to_string()
}

fn migrate(db: &Connection) -> Result<(), String> {
    let version: i64 = db
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .map_err(store::sql_text)?;
    if version > i64::from(CLUSTER_SCHEMA) {
        return Err(newer());
    }
    if version == i64::from(CLUSTER_SCHEMA) {
        return Ok(());
    }
    db.execute_batch(&format!(
        "BEGIN IMMEDIATE;
         CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS state (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS members (id TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS jobs (
             id TEXT PRIMARY KEY, key TEXT NOT NULL UNIQUE, value TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS journal (
             seq INTEGER PRIMARY KEY, at_ms INTEGER NOT NULL,
             term INTEGER NOT NULL, command TEXT NOT NULL);
         PRAGMA user_version = {CLUSTER_SCHEMA};
         COMMIT;"
    ))
    .map_err(store::sql_text)
}

fn stored_version(path: &Path) -> Result<i64, String> {
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(store::sql_text)?;
    db.pragma_query_value(None, "user_version", |r| r.get(0))
        .map_err(store::sql_text)
}

pub fn open(dir: &Path, create: bool) -> Result<Option<ClusterDb>, String> {
    let opened = db_gate::enter(dir)?;
    let path = db_path(dir);
    match std::fs::symlink_metadata(&path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(format!(
                    "refusing to open a database through a symlink: {}",
                    path.display()
                ));
            }
            if stored_version(&path)? > i64::from(CLUSTER_SCHEMA) {
                return Err(newer());
            }
        }
        Err(_) if !create => return Ok(None),
        Err(_) => {}
    }
    store::open_db(&path, &migrate).map(|db| Some(ClusterDb::new(db, opened)))
}

const INBOX_TABLE: &str = "CREATE TABLE IF NOT EXISTS inbox (
    id TEXT PRIMARY KEY, value TEXT NOT NULL, updated_ms INTEGER NOT NULL)";

pub fn open_inbox(dir: &Path, create: bool) -> Result<Option<ClusterDb>, String> {
    let Some(db) = open(dir, create)? else {
        return Ok(None);
    };
    db.execute_batch(INBOX_TABLE).map_err(store::sql_text)?;
    Ok(Some(db))
}
