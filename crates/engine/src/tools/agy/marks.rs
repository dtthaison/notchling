use super::{app_store, summaries};
use rusqlite::{Connection, OpenFlags};
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

const QUERY: &str = "SELECT conversation_id, step_count FROM conversation_summaries";

pub fn lengths(cli_root: &Path, copy_dir: &Path) -> HashMap<String, u64> {
    let app_root = app_store::root_beside(cli_root);
    let mut lengths = read(&app_root, &app_store::copy_dir_in(copy_dir));
    lengths.extend(read(cli_root, copy_dir));
    lengths
}

fn read(root: &Path, copy_dir: &Path) -> HashMap<String, u64> {
    summaries::with_copy(root, copy_dir, Duration::ZERO, |copy| {
        query(copy).unwrap_or_default()
    })
    .unwrap_or_default()
}

fn query(copy: &Path) -> Result<HashMap<String, u64>, rusqlite::Error> {
    let db = Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    let mut statement = db.prepare(QUERY)?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, Option<i64>>(1)?))
    })?;
    Ok(rows
        .flatten()
        .filter_map(|(id, steps)| Some((format!("agy:{id}"), u64::try_from(steps?).ok()?)))
        .collect())
}
