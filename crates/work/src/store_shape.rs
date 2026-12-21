use rusqlite::Connection;

pub(super) fn shape(db: &Connection) -> (Vec<String>, Vec<String>) {
    let mut tables = db
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
        .expect("tables");
    let names: Vec<String> = tables
        .query_map([], |r| r.get(0))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("names");
    let mut columns = Vec::new();
    for name in names {
        let mut info = db
            .prepare(&format!("PRAGMA table_info({name})"))
            .expect("info");
        let rows: Vec<String> = info
            .query_map([], |r| {
                Ok(format!(
                    "{name}.{} {} {} {:?} {}",
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, i64>(5)?
                ))
            })
            .expect("rows")
            .collect::<Result<_, _>>()
            .expect("columns");
        columns.extend(rows);
    }
    columns.sort();
    let mut indexes = db
        .prepare(
            "SELECT name || ' ' || sql FROM sqlite_master WHERE type = 'index' AND sql IS NOT NULL",
        )
        .expect("indexes");
    let mut found: Vec<String> = indexes
        .query_map([], |r| r.get(0))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("indexes");
    found.sort();
    (columns, found)
}
