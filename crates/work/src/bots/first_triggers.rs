use rusqlite::{params, Connection, TransactionBehavior};

use super::store::{BotStore, StoreError};
use super::templates::{self, BotSpec};

fn spec_of(template: &str, bot: &str) -> Option<&'static BotSpec> {
    templates::find(template)?
        .bots
        .iter()
        .find(|b| b.bot == bot)
}

impl BotStore {
    pub(super) fn mark_had_triggers(
        db: &Connection,
        bot: &str,
        project: &str,
    ) -> Result<(), StoreError> {
        db.execute(
            "UPDATE bot_instances SET had_triggers = 1 WHERE bot = ?1 AND project = ?2",
            params![bot, project],
        )?;
        Ok(())
    }

    pub fn give_first_triggers(&self, now: i64) -> Result<Vec<(String, String)>, StoreError> {
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let waiting: Vec<(String, String, String, bool)> = {
            let mut query = tx.prepare(
                "SELECT i.project, i.bot, i.template_id,
                        EXISTS(SELECT 1 FROM bot_triggers t
                               WHERE t.bot = i.bot AND t.project = i.project)
                 FROM bot_instances i WHERE i.had_triggers IS NULL
                 ORDER BY i.project, i.bot",
            )?;
            let rows = query.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            rows.collect::<Result<_, _>>()?
        };
        let mut given = Vec::new();
        for (project, bot, template, has) in waiting {
            let Some(spec) = spec_of(&template, &bot).filter(|s| s.enabled) else {
                continue;
            };
            if spec.was_locked && !has {
                for trigger in spec.triggers(&project, now) {
                    Self::add_trigger_in(&tx, &trigger)?;
                }
                given.push((project.clone(), bot.clone()));
            }
            Self::mark_had_triggers(&tx, &bot, &project)?;
        }
        tx.commit()?;
        Ok(given)
    }
}
