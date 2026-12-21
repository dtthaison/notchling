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

pub(super) fn skill_rows(db: &Connection, version: i64) -> Result<(), String> {
    let Some(data) = db
        .path()
        .filter(|p| !p.is_empty() && version > 0 && version < 22)
        .and_then(|p| std::path::Path::new(p).parent().map(|d| d.to_path_buf()))
    else {
        return Ok(());
    };
    let mut query = db
        .prepare("SELECT organization, bot FROM bot_personal")
        .map_err(|e| e.to_string())?;
    let bots = query
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    for (org, bot) in bots {
        let path = data
            .join("bot-history")
            .join(&org)
            .join(&bot)
            .join("skills.json");
        let Some(rows) = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Vec<serde_json::Value>>(&b).ok())
        else {
            continue;
        };
        for row in rows {
            let text = |k: &str| {
                row.get(k)
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string()
            };
            let number = |k: &str| row.get(k).and_then(|v| v.as_i64()).unwrap_or(0);
            if !crate::bots::personal::slug::valid_slug(&text("name"), 64)
                || text("sha256").is_empty()
            {
                continue;
            }
            db.execute(
                "INSERT OR IGNORE INTO bot_skills (organization, bot, name, description, source,
                     origin, sha256, size, at_ms, by, card, enabled)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                rusqlite::params![
                    org,
                    bot,
                    text("name"),
                    text("description"),
                    text("source"),
                    text("origin"),
                    text("sha256"),
                    number("size"),
                    number("at"),
                    text("by"),
                    row.get("card").and_then(|v| v.as_str()),
                    row.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true),
                ],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
