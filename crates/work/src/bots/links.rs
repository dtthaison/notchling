use rusqlite::{params, Connection};

use super::store::{BotStore, StoreError};

pub const LINK_KINDS: [&str; 4] = ["issue", "pr", "commit", "url"];
pub const LINKS_PER_ITEM: usize = 20;
const REF_CHARS: usize = 120;

pub fn clean_link(kind: &str, reference: &str) -> Option<(String, String)> {
    let kind = kind.trim();
    let reference = reference.trim();
    let fine = !reference.is_empty()
        && reference.chars().count() <= REF_CHARS
        && reference.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(
                    c,
                    '.' | '_' | '/' | '#' | ':' | '-' | '@' | '%' | '?' | '=' | '&'
                )
        });
    (LINK_KINDS.contains(&kind) && fine).then(|| (kind.to_string(), reference.to_string()))
}

impl BotStore {
    pub(super) fn link_in(
        db: &Connection,
        item: &str,
        kind: &str,
        reference: &str,
        now: i64,
    ) -> rusqlite::Result<bool> {
        let held: i64 = db.query_row(
            "SELECT COUNT(*) FROM work_links WHERE item = ?1",
            params![item],
            |r| r.get(0),
        )?;
        if held as usize >= LINKS_PER_ITEM {
            return Ok(false);
        }
        Ok(db.execute(
            "INSERT OR IGNORE INTO work_links (item, kind, ref, at_ms) VALUES (?1, ?2, ?3, ?4)",
            params![item, kind, reference, now],
        )? > 0)
    }

    pub fn add_link(
        &self,
        item: &str,
        kind: &str,
        reference: &str,
        now: i64,
    ) -> Result<bool, StoreError> {
        Ok(Self::link_in(&self.lock(), item, kind, reference, now)?)
    }

    pub fn links(&self, item: &str) -> Result<Vec<(String, String)>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(
            "SELECT kind, ref FROM work_links WHERE item = ?1 ORDER BY at_ms, kind, ref",
        )?;
        let rows = query.query_map(params![item], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::WorkItem;

    #[test]
    fn links_are_typed_and_plain() {
        assert!(clean_link("issue", "#12").is_some());
        assert!(clean_link("pr", "acme/app#7").is_some());
        assert!(clean_link("shell", "x").is_none());
        assert!(clean_link("url", "has space").is_none());
        assert!(clean_link("url", &"a".repeat(121)).is_none());
    }

    #[test]
    fn a_link_is_kept_once_and_capped() {
        let store = BotStore::in_memory_for_tests();
        store
            .insert_item(&WorkItem::new("w-1", "p", "bug", "t", 1))
            .unwrap();
        assert!(store.add_link("w-1", "issue", "#1", 5).unwrap());
        assert!(!store.add_link("w-1", "issue", "#1", 6).unwrap());
        for n in 2..=LINKS_PER_ITEM {
            assert!(store.add_link("w-1", "issue", &format!("#{n}"), 7).unwrap());
        }
        assert!(!store.add_link("w-1", "issue", "#99", 8).unwrap());
        assert_eq!(store.links("w-1").unwrap().len(), LINKS_PER_ITEM);
    }
}
