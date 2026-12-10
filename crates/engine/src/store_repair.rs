use rusqlite::Connection;

pub(super) fn columns_of(db: &Connection, table: &str) -> Result<Vec<String>, String> {
    let mut query = db
        .prepare(&format!("PRAGMA table_info({table})"))
        .map_err(|e| e.to_string())?;
    let names = query
        .query_map([], |r| r.get::<_, String>(1))
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    Ok(names)
}

pub(super) fn personal_bots(db: &Connection, version: i64) -> Result<(), String> {
    if version != 20 {
        return Ok(());
    }
    if columns_of(db, "bot_souls")?.iter().any(|c| c == "project") {
        db.execute_batch(
            "ALTER TABLE bot_souls RENAME TO bot_souls_old;
             CREATE TABLE bot_souls (
                 organization TEXT NOT NULL, bot TEXT NOT NULL, n INTEGER NOT NULL,
                 sha256 TEXT NOT NULL, by TEXT NOT NULL, at_ms INTEGER NOT NULL,
                 text TEXT NOT NULL, avatar TEXT,
                 PRIMARY KEY (organization, bot, n));
             INSERT OR IGNORE INTO bot_souls
                 (organization, bot, n, sha256, by, at_ms, text, avatar)
                 SELECT substr(project, 10), bot, n, sha256, by, at_ms, text, avatar
                 FROM bot_souls_old WHERE project LIKE 'personal:%';
             DROP TABLE bot_souls_old;",
        )
        .map_err(|e| e.to_string())?;
    }
    let instance = columns_of(db, "bot_instances")?;
    if instance.iter().any(|c| c == "kind") {
        db.execute_batch(
            "INSERT OR IGNORE INTO bot_personal
                 (organization, bot, installed_hash, installed_ms, installed_by, paused)
                 SELECT organization, bot, COALESCE(installed_hash, template_hash),
                        COALESCE(installed_ms, 0), COALESCE(installed_by, 'owner'), paused
                 FROM bot_instances WHERE kind = 'personal';
             DELETE FROM bot_instances WHERE kind = 'personal';",
        )
        .map_err(|e| e.to_string())?;
    }
    for column in ["kind", "installed_hash", "installed_ms", "installed_by"] {
        if instance.iter().any(|c| c == column) {
            db.execute_batch(&format!("ALTER TABLE bot_instances DROP COLUMN {column}"))
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
