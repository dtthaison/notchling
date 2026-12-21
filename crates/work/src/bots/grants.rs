use rusqlite::{params, OptionalExtension};
use serde_json::Value;

use super::store::{BotStore, StoreError};
use notchling_engine::consent::{BotModelPick, BotPowers};

pub const PUBLISH_ACTIONS: [&str; 8] = [
    "push", "draft_pr", "ready", "issue", "child", "label", "unlabel", "comment",
];
pub const BUILD_NEEDS: [&str; 5] = ["push", "draft_pr", "ready", "label", "comment"];
pub const RENEW_BEFORE_MS: i64 = 2 * 86_400_000;
pub const SHORTCUT_SIZE: &str = "S";
pub const WRITER_TOOL: &str = "claude";

pub fn writer_pick() -> BotModelPick {
    BotModelPick {
        tool: WRITER_TOOL.to_string(),
        model: "sonnet".to_string(),
        effort: "high".to_string(),
    }
}

pub fn step_up_pick() -> BotModelPick {
    BotModelPick {
        tool: "claude".to_string(),
        model: "fable".to_string(),
        effort: "xhigh".to_string(),
    }
}

pub fn default_powers(writer: BotModelPick, step_up: BotModelPick) -> BotPowers {
    BotPowers {
        publish: PUBLISH_ACTIONS.iter().map(|a| a.to_string()).collect(),
        checks: true,
        writer,
        step_up,
    }
}

pub fn valid_actions(actions: &[String]) -> bool {
    !actions.is_empty()
        && actions
            .iter()
            .all(|a| PUBLISH_ACTIONS.contains(&a.as_str()))
}

pub fn writer_runs(pick: &BotModelPick) -> bool {
    pick.tool == WRITER_TOOL
}

pub fn runnable(powers: &BotPowers) -> bool {
    writer_runs(&powers.writer) && writer_runs(&powers.step_up)
}

pub fn covers(powers: &BotPowers) -> bool {
    powers.checks
        && BUILD_NEEDS
            .iter()
            .all(|need| powers.publish.iter().any(|p| p == need))
}

pub fn renewal_due(expires_at: i64, now: i64) -> bool {
    expires_at > now && expires_at - now <= RENEW_BEFORE_MS
}

pub fn card_key(bot: &str, project: &str, expires_at: i64) -> String {
    format!("grant:{bot}:{project}:{expires_at}")
}

pub fn plan_shortcut_applies(on: bool, spec: &Value) -> bool {
    on && spec["size"].as_str() == Some(SHORTCUT_SIZE)
        && spec["outside"].as_bool() == Some(false)
        && spec["protected"].as_array().is_some_and(Vec::is_empty)
        && spec["split"].as_array().is_none_or(Vec::is_empty)
}

#[derive(Clone, Debug, PartialEq)]
pub struct GrantPowers {
    pub card_id: String,
    pub expires_at: i64,
    pub renewed_ms: Option<i64>,
    pub powers: BotPowers,
}

impl BotStore {
    pub fn set_grant_powers(
        &self,
        bot: &str,
        project: &str,
        card_id: &str,
        powers: &BotPowers,
        now: i64,
    ) -> Result<bool, StoreError> {
        let text = serde_json::to_string(powers).unwrap_or_default();
        let changed = self.lock().execute(
            "UPDATE bot_grants SET powers = ?4, renewed_ms = ?5
             WHERE bot = ?1 AND project = ?2 AND card_id = ?3",
            params![bot, project, card_id, text, now],
        )?;
        Ok(changed > 0)
    }

    pub fn grant_powers(
        &self,
        bot: &str,
        project: &str,
        now: i64,
    ) -> Result<Option<GrantPowers>, StoreError> {
        let found = self
            .lock()
            .query_row(
                "SELECT card_id, expires_at, renewed_ms, powers FROM bot_grants
                 WHERE bot = ?1 AND project = ?2 AND expires_at > ?3 AND powers IS NOT NULL
                 ORDER BY expires_at DESC LIMIT 1",
                params![bot, project, now],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, Option<i64>>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                },
            )
            .optional()?;
        Ok(found.and_then(|(card_id, expires_at, renewed_ms, text)| {
            serde_json::from_str(&text).ok().map(|powers| GrantPowers {
                card_id,
                expires_at,
                renewed_ms,
                powers,
            })
        }))
    }

    pub fn set_plan_shortcut(&self, project: &str, on: bool) -> Result<bool, StoreError> {
        let changed = self.lock().execute(
            "UPDATE bot_instances SET plan_shortcut = ?2 WHERE project = ?1",
            params![project, i64::from(on)],
        )?;
        Ok(changed > 0)
    }

    pub fn plan_shortcut(&self, project: &str) -> Result<bool, StoreError> {
        let on: Option<i64> = self.lock().query_row(
            "SELECT MAX(COALESCE(plan_shortcut, 0)) FROM bot_instances WHERE project = ?1",
            params![project],
            |r| r.get(0),
        )?;
        Ok(on.unwrap_or(0) != 0)
    }
}

#[cfg(test)]
#[path = "grants_tests.rs"]
mod tests;
