use std::path::Path;

use notchling_engine::bots::personal::skills::{self, Bundle, Origin, Row, SkillError};
use notchling_engine::bots::personal::soul::{self, ASSISTANT_DEF};
use notchling_engine::bots::personal::{self as personal, journal, PersonalError};
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::BotChangeAction;
use notchling_local_api::{ops, ApiError, Caller, OpSpec, Tier};
use serde_json::{json, Value};

use super::{refused, PersonalOps};
use crate::bots_ops::{bad, text_of};
use crate::setup_cards::shown;

const JOURNAL_USAGE: &str = "bots.journal takes {\"bot\": text, \"organization\": text?, \"day\": \"YYYY-MM-DD\"?, \"run\": text?}";
const SKILL_USAGE: &str = "takes {\"bot\": text, \"name\": text, \"organization\": text?}";
const PROPOSE_USAGE: &str =
    "bots.soul.propose takes {\"bot\": text, \"text\": the new SOUL.md, \"organization\": text?}";
const REVERT_USAGE: &str =
    "bots.soul.revert.request takes {\"bot\": text, \"to\": version, \"organization\": text?}";
const FROM_USAGE: &str = "takes {\"bot\": text, \"from\": \"builtin:<name>\" or an absolute folder path, \"organization\": text?}";

pub(super) fn spec(op: &str) -> Option<OpSpec> {
    match op {
        ops::BOTS_JOURNAL | ops::BOTS_SKILLS | ops::BOTS_SKILL_GET => Some(OpSpec::AGENT_READ),
        ops::BOTS_SKILL_REQUEST
        | ops::BOTS_SKILL_REMOVE
        | ops::BOTS_SOUL_PROPOSE
        | ops::BOTS_SOUL_REVERT_REQUEST
        | ops::BOTS_PERSONAL_INSTALL_REQUEST => Some(OpSpec::AGENT_ACTS),
        ops::BOTS_SKILL_INSTALL => Some(OpSpec::APP),
        _ => None,
    }
}

fn skill_refused(e: &SkillError) -> ApiError {
    match e {
        SkillError::Io(m) => ApiError::internal(m.clone()),
        _ => {
            let file = e.file().map(|f| format!(" ({f})")).unwrap_or_default();
            bad(&format!("That skill can't be used: {}{file}.", e.code())).with_reason(e.code())
        }
    }
}

fn row_json(row: &Row) -> Value {
    json!({
        "name": row.name,
        "description": row.description,
        "source": row.source,
        "origin": row.origin,
        "sha256": row.sha256,
        "size": row.size,
        "at": row.at,
        "by": row.by,
        "enabled": row.enabled,
        "originChanged": skills::origin_changed(row),
    })
}

fn source_of(from: &str) -> Result<(Bundle, &'static str, String), ApiError> {
    if let Some(name) = from.strip_prefix("builtin:") {
        let b = skills::builtin(name).ok_or_else(|| skill_refused(&SkillError::NotFound))?;
        return Ok((b, "builtin", String::new()));
    }
    let path = Path::new(from);
    if !path.is_absolute() || from.contains(':') {
        return Err(bad(FROM_USAGE).with_reason("skill_source"));
    }
    let b = skills::read_folder(path).map_err(|e| skill_refused(&e))?;
    Ok((b, "own", from.to_string()))
}

fn unchanged() -> ApiError {
    bad("That is the soul the bot has now.").with_reason("soul_unchanged")
}

fn changes_of(old: &soul::Soul, new: &soul::Soul) -> (Vec<Value>, String) {
    let mut lines = Vec::new();
    let mut rows = Vec::new();
    for (field, from, to) in soul::diff(old, new) {
        rows.push(json!({"field": field, "from": from, "to": to}));
        if field == "body" {
            lines.push("body: changed".to_string());
        } else {
            lines.push(format!("{field}: {from} → {to}"));
        }
    }
    (rows, lines.join("\n"))
}

fn card_text(b: &Bundle) -> String {
    let mut text = b.skill_md().to_string();
    for (name, body) in b.files.iter().filter(|(n, _)| n != skills::SKILL_FILE) {
        text.push_str(&format!("\n\n--- {name} ---\n{body}"));
    }
    if !b.dropped.is_empty() {
        text.push_str(&format!(
            "\n\nLeft out, since a bot runs no script or binary: {}",
            b.dropped.join(", ")
        ));
    }
    text
}

impl PersonalOps {
    pub(super) fn call_more(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
    ) -> Result<Value, ApiError> {
        match op {
            ops::BOTS_JOURNAL => self.journal(caller, args),
            ops::BOTS_SKILLS => self.skills(caller, args),
            ops::BOTS_SKILL_GET => self.skill_get(caller, args),
            ops::BOTS_SKILL_REQUEST => self.skill_request(caller, args),
            ops::BOTS_SKILL_INSTALL => self.skill_install(caller, args),
            ops::BOTS_SKILL_REMOVE => self.skill_remove(caller, args),
            ops::BOTS_SOUL_PROPOSE => self.soul_propose(caller, args),
            ops::BOTS_SOUL_REVERT_REQUEST => self.soul_revert_request(caller, args),
            ops::BOTS_PERSONAL_INSTALL_REQUEST => self.install_request(caller, args),
            _ => Err(bad("unknown op")),
        }
    }

    fn journal(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let day = match text_of(args, "day") {
            Some(d) if journal::valid_day(d) => d.to_string(),
            Some(_) => return Err(bad(JOURNAL_USAGE).with_reason("bad_day")),
            None => journal::day_of((self.now)()),
        };
        let run = text_of(args, "run");
        let steps: Vec<Value> = journal::read_day(&home, &day)
            .into_iter()
            .filter(|s| run.is_none_or(|r| s.run == r))
            .map(|s| {
                json!({"at": s.at, "run": s.run, "trigger": s.trigger, "step": s.step, "label": s.label})
            })
            .collect();
        Ok(json!({
            "bot": home.bot(),
            "day": day,
            "days": journal::days(&home),
            "steps": steps,
        }))
    }

    fn skills(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let rows = skills::load_rows(&self.data, &home).map_err(|e| skill_refused(&e))?;
        let builtin: Vec<&str> = skills::BUILTIN.iter().map(|(n, _)| *n).collect();
        Ok(json!({
            "bot": home.bot(),
            "skills": rows.iter().map(row_json).collect::<Vec<_>>(),
            "index": skills::index(&rows),
            "max": skills::MAX_SKILLS,
            "builtin": builtin,
        }))
    }

    fn skill_get(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let name = text_of(args, "name").ok_or_else(|| bad(SKILL_USAGE))?;
        let rows = skills::load_rows(&self.data, &home).map_err(|e| skill_refused(&e))?;
        let row = rows
            .iter()
            .find(|r| r.name == name)
            .ok_or_else(|| skill_refused(&SkillError::NotFound))?;
        let b = skills::read_installed(&home, row).map_err(|e| skill_refused(&e))?;
        let files: Vec<&str> = b.files.iter().map(|(n, _)| n.as_str()).collect();
        let text = match text_of(args, "file") {
            Some(f) => b
                .files
                .iter()
                .find(|(n, _)| n == f)
                .map(|(_, t)| t.clone())
                .ok_or_else(|| skill_refused(&SkillError::NotFound))?,
            None => b.skill_md().to_string(),
        };
        Ok(json!({"bot": home.bot(), "skill": row_json(row), "files": files, "text": text}))
    }

    fn skill_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.switch.check()?;
        let from = text_of(args, "from").ok_or_else(|| bad(FROM_USAGE))?;
        let (home, _) = self.open(caller, args)?;
        let (bundle, source, origin) = source_of(from)?;
        if caller.tier == Tier::App {
            let mut inner = args.clone();
            inner["from"] = json!(from);
            return self.skill_install(caller, &inner);
        }
        self.consent()?;
        let sha = {
            let lock = self.lock_of(&home)?;
            let _held = lock.lock().map_err(|_| ApiError::internal("lock"))?;
            skills::stage(&self.data, &home, &bundle).map_err(|e| skill_refused(&e))?
        };
        let stable = json!({"op": ops::BOTS_SKILL_REQUEST, "bot": home.bot(),
            "organization": home.organization(), "sha256": sha});
        let apply = json!({"op": ops::BOTS_SKILL_INSTALL, "args": {
            "bot": home.bot(), "organization": home.organization(), "staged": sha,
            "source": source, "origin": origin}});
        let row = self.card(
            caller,
            args,
            BotChangeAction::Skill,
            (home.organization(), home.bot()),
            stable,
            apply,
            &card_text(&bundle),
        )?;
        Ok(json!({
            "applied": false,
            "name": bundle.name,
            "sha256": sha,
            "dropped": bundle.dropped,
            "warnings": bundle.warnings,
            "card": shown(self.consent()?, &row),
        }))
    }

    fn skill_install(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let lock = self.lock_of(&home)?;
        let _held = lock.lock().map_err(|_| ApiError::internal("lock"))?;
        let (home, mut st) = notchling_engine::bots::personal::load(
            &self.store,
            &self.data,
            home.organization(),
            home.bot(),
        )
        .map_err(|e| refused(&e))?;
        let (bundle, source, origin, staged) =
            match (text_of(args, "staged"), text_of(args, "from")) {
                (Some(sha), None) => {
                    let b = skills::take_staged(&self.data, &home, sha)
                        .map_err(|e| skill_refused(&e))?;
                    let source = match text_of(args, "source") {
                        Some("own") => "own",
                        _ => "builtin",
                    };
                    let origin = text_of(args, "origin").unwrap_or("").to_string();
                    (b, source, origin, Some(sha.to_string()))
                }
                (None, Some(from)) => {
                    let (b, source, origin) = source_of(from)?;
                    (b, source, origin, None)
                }
                _ => return Err(bad(FROM_USAGE)),
            };
        if let Some(name) = text_of(args, "name") {
            if name != bundle.name {
                return Err(skill_refused(&SkillError::Changed));
            }
        }
        let card = text_of(args, "consentId");
        let row = skills::install(
            &self.store,
            &self.data,
            (&home, &mut st),
            &bundle,
            &Origin {
                source,
                origin: &origin,
                by: if card.is_some() { "card" } else { "owner" },
                card,
                now: (self.now)(),
            },
        )
        .map_err(|e| skill_refused(&e))?;
        if let Some(sha) = staged {
            let _ = std::fs::remove_file(skills::staged_path(&self.data, &home, &sha));
        }
        Ok(
            json!({"bot": home.bot(), "skill": row_json(&row), "dropped": bundle.dropped,
            "warnings": bundle.warnings}),
        )
    }

    fn skill_remove(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let name = text_of(args, "name").ok_or_else(|| bad(SKILL_USAGE))?;
        let lock = self.lock_of(&home)?;
        let _held = lock.lock().map_err(|_| ApiError::internal("lock"))?;
        let enable = args.get("enabled").and_then(Value::as_bool);
        if args.get("off").and_then(Value::as_bool) == Some(true) || enable == Some(false) {
            let row = skills::set_enabled(&self.data, &home, name, false)
                .map_err(|e| skill_refused(&e))?;
            return Ok(json!({"bot": home.bot(), "skill": row_json(&row), "removed": false}));
        }
        if enable == Some(true) {
            if caller.tier != Tier::App {
                return Err(bad("Only the owner turns a skill back on.").with_reason("app_only"));
            }
            let row = skills::set_enabled(&self.data, &home, name, true)
                .map_err(|e| skill_refused(&e))?;
            return Ok(json!({"bot": home.bot(), "skill": row_json(&row), "removed": false}));
        }
        let (home, mut st) = notchling_engine::bots::personal::load(
            &self.store,
            &self.data,
            home.organization(),
            home.bot(),
        )
        .map_err(|e| refused(&e))?;
        let row = skills::remove(&self.store, &self.data, (&home, &mut st), name)
            .map_err(|e| skill_refused(&e))?;
        Ok(json!({"bot": home.bot(), "skill": row_json(&row), "removed": true}))
    }

    fn soul_propose(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.switch.check()?;
        let text = text_of(args, "text").ok_or_else(|| bad(PROPOSE_USAGE))?;
        let (home, _) = self.open(caller, args)?;
        let new =
            soul::parse(text, &self.reserved()).map_err(|e| refused(&PersonalError::Soul(e)))?;
        let old = personal::current_soul(&home).map_err(|e| refused(&e))?;
        let (changes, lines) = changes_of(&old, &new);
        if changes.is_empty() {
            return Err(unchanged());
        }
        if caller.tier == Tier::App {
            return self.soul_apply(caller, args);
        }
        let stable = json!({"op": ops::BOTS_SOUL_PROPOSE, "bot": home.bot(),
            "organization": home.organization(), "sha256": sha256_hex(text.as_bytes())});
        let apply = json!({"op": ops::BOTS_SOUL_APPLY, "args": {
            "bot": home.bot(), "organization": home.organization(), "text": text}});
        let shown_text = format!("{lines}\n\n{}\n\n{text}", soul::CARD_LINE);
        let row = self.card(
            caller,
            args,
            BotChangeAction::Soul,
            (home.organization(), home.bot()),
            stable,
            apply,
            &shown_text,
        )?;
        Ok(json!({"applied": false, "changes": changes, "card": shown(self.consent()?, &row)}))
    }

    fn soul_revert_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.switch.check()?;
        let to = args
            .get("to")
            .and_then(Value::as_u64)
            .ok_or_else(|| bad(REVERT_USAGE))?;
        let (home, st) = self.open(caller, args)?;
        let version = st
            .version(to as u32)
            .ok_or_else(|| refused(&PersonalError::NoVersion))?;
        if to as u32 == st.soul_version() {
            return Err(unchanged());
        }
        if caller.tier == Tier::App {
            return self.soul_apply(caller, args);
        }
        let old = personal::current_soul(&home).map_err(|e| refused(&e))?;
        let new = soul::parse(&version.text, &[]).map_err(|e| refused(&PersonalError::Soul(e)))?;
        let (changes, lines) = changes_of(&old, &new);
        let stable = json!({"op": ops::BOTS_SOUL_REVERT_REQUEST, "bot": home.bot(),
            "organization": home.organization(), "to": to});
        let apply = json!({"op": ops::BOTS_SOUL_APPLY, "args": {
            "bot": home.bot(), "organization": home.organization(), "to": to}});
        let shown_text = format!(
            "Go back to version {to}.\n{lines}\n\n{}\n\n{}",
            soul::CARD_LINE,
            version.text
        );
        let row = self.card(
            caller,
            args,
            BotChangeAction::Soul,
            (home.organization(), home.bot()),
            stable,
            apply,
            &shown_text,
        )?;
        Ok(
            json!({"applied": false, "to": to, "changes": changes, "card": shown(self.consent()?, &row)}),
        )
    }

    fn install_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        if caller.tier == Tier::App {
            return self.install(args);
        }
        self.switch.check()?;
        if text_of(args, "template").is_some_and(|t| t != "assistant") {
            return Err(
                bad("Only the Assistant can be set up this way.").with_reason("no_template")
            );
        }
        let def =
            personal::def::parse(ASSISTANT_DEF).map_err(|e| refused(&PersonalError::Def(e)))?;
        let org = self.org(caller, args)?;
        if personal::canonical_org(&def.organization) != org {
            return Err(refused(&PersonalError::NotInstalled).with_reason("wrong_organization"));
        }
        if personal::load(&self.store, &self.data, &org, &def.name).is_ok() {
            return Err(refused(&PersonalError::Exists));
        }
        let stable = json!({"op": ops::BOTS_PERSONAL_INSTALL_REQUEST, "template": "assistant",
            "organization": org});
        let apply = json!({"op": ops::BOTS_PERSONAL_INSTALL, "args": {"template": "assistant"}});
        let row = self.card(
            caller,
            args,
            BotChangeAction::Personal,
            (&org, &def.name),
            stable,
            apply,
            "the built-in Assistant, with no grants and no triggers",
        )?;
        Ok(json!({"applied": false, "card": shown(self.consent()?, &row)}))
    }
}
