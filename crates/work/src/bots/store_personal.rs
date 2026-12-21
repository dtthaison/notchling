use rusqlite::{params, OptionalExtension};

use super::personal::skills::Row;
use super::personal::state::{BotState, SoulVersion};
use super::store::{BotStore, StoreError};

impl BotStore {
    pub fn save_personal(
        &self,
        organization: &str,
        bot: &str,
        st: &BotState,
    ) -> Result<(), StoreError> {
        let mut db = self.lock();
        let tx = db.transaction()?;
        tx.execute(
            "INSERT INTO bot_personal
                 (organization, bot, installed_hash, installed_ms, installed_by, paused)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(organization, bot) DO UPDATE SET
                 installed_hash = ?3, installed_ms = ?4, installed_by = ?5, paused = ?6",
            params![
                organization,
                bot,
                st.installed_hash,
                st.installed_at,
                st.installed_by,
                st.paused
            ],
        )?;
        tx.execute(
            "DELETE FROM bot_souls WHERE organization = ?1 AND bot = ?2",
            params![organization, bot],
        )?;
        for v in &st.soul {
            tx.execute(
                "INSERT INTO bot_souls (organization, bot, n, sha256, by, at_ms, text, avatar)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    organization,
                    bot,
                    v.n,
                    v.sha256,
                    v.by,
                    v.at,
                    v.text,
                    v.avatar
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load_skills(&self, organization: &str, bot: &str) -> Result<Vec<Row>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(
            "SELECT name, description, source, origin, sha256, size, at_ms, by, card, enabled
             FROM bot_skills WHERE organization = ?1 AND bot = ?2 ORDER BY name",
        )?;
        let rows = query.query_map(params![organization, bot], |r| {
            Ok(Row {
                name: r.get(0)?,
                description: r.get(1)?,
                source: r.get(2)?,
                origin: r.get(3)?,
                sha256: r.get(4)?,
                size: r.get::<_, i64>(5)? as usize,
                at: r.get(6)?,
                by: r.get(7)?,
                card: r.get(8)?,
                enabled: r.get(9)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn commit_skills(
        &self,
        organization: &str,
        bot: &str,
        rows: &[Row],
        installed_hash: &str,
    ) -> Result<(), StoreError> {
        let mut db = self.lock();
        let tx = db.transaction()?;
        let pinned = tx.execute(
            "UPDATE bot_personal SET installed_hash = ?3 WHERE organization = ?1 AND bot = ?2",
            params![organization, bot, installed_hash],
        )?;
        if pinned != 1 {
            return Err(StoreError::Missing);
        }
        tx.execute(
            "DELETE FROM bot_skills WHERE organization = ?1 AND bot = ?2",
            params![organization, bot],
        )?;
        for row in rows {
            tx.execute(
                "INSERT INTO bot_skills (organization, bot, name, description, source, origin,
                     sha256, size, at_ms, by, card, enabled)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    organization,
                    bot,
                    row.name,
                    row.description,
                    row.source,
                    row.origin,
                    row.sha256,
                    row.size as i64,
                    row.at,
                    row.by,
                    row.card,
                    row.enabled
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn set_skill_enabled(
        &self,
        organization: &str,
        bot: &str,
        name: &str,
        enabled: bool,
    ) -> Result<bool, StoreError> {
        let db = self.lock();
        let n = db.execute(
            "UPDATE bot_skills SET enabled = ?4 WHERE organization = ?1 AND bot = ?2 AND name = ?3",
            params![organization, bot, name, enabled],
        )?;
        Ok(n == 1)
    }

    pub fn remove_personal(&self, organization: &str, bot: &str) -> Result<(), StoreError> {
        let mut db = self.lock();
        let tx = db.transaction()?;
        tx.execute(
            "DELETE FROM bot_skills WHERE organization = ?1 AND bot = ?2",
            params![organization, bot],
        )?;
        tx.execute(
            "DELETE FROM bot_souls WHERE organization = ?1 AND bot = ?2",
            params![organization, bot],
        )?;
        tx.execute(
            "DELETE FROM bot_personal WHERE organization = ?1 AND bot = ?2",
            params![organization, bot],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn load_personal(
        &self,
        organization: &str,
        bot: &str,
    ) -> Result<Option<BotState>, StoreError> {
        let db = self.lock();
        let head = db
            .query_row(
                "SELECT installed_hash, installed_ms, installed_by, paused FROM bot_personal
                 WHERE organization = ?1 AND bot = ?2",
                params![organization, bot],
                |r| {
                    Ok(BotState {
                        installed_hash: r.get(0)?,
                        installed_at: r.get(1)?,
                        installed_by: r.get(2)?,
                        paused: r.get(3)?,
                        soul: Vec::new(),
                    })
                },
            )
            .optional()?;
        let Some(mut st) = head else {
            return Ok(None);
        };
        let mut query = db.prepare(
            "SELECT n, sha256, by, at_ms, text, avatar FROM bot_souls
             WHERE organization = ?1 AND bot = ?2 ORDER BY n",
        )?;
        let souls = query.query_map(params![organization, bot], |r| {
            Ok(SoulVersion {
                n: r.get(0)?,
                sha256: r.get(1)?,
                by: r.get(2)?,
                at: r.get(3)?,
                text: r.get(4)?,
                avatar: r.get(5)?,
            })
        })?;
        st.soul = souls.collect::<Result<_, _>>()?;
        Ok(Some(st))
    }

    pub fn list_personal(&self) -> Result<Vec<(String, String)>, StoreError> {
        let db = self.lock();
        let mut query =
            db.prepare("SELECT organization, bot FROM bot_personal ORDER BY organization, bot")?;
        let rows = query.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}
