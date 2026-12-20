use std::path::{Path, PathBuf};

use notchling_engine::bots::personal::skills::{self, Bundle, CardPart, Origin, Row, SkillError};
use notchling_engine::bots::personal::soul::{self, ASSISTANT_DEF};
use notchling_engine::bots::personal::state::BotState;
use notchling_engine::bots::personal::{self as personal, journal, PersonalError};
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::{BotChangeAction, Consent, BOT_CHANGE};
use notchling_local_api::{ops, ApiError, Caller, OpSpec, Tier};
use notchling_locale::consent as words;
use serde_json::{json, Value};

use super::{refused, PersonalOps};
use crate::bots_ops::{bad, text_of};
use crate::consent_ops::{options, retry_of, Opening};
use crate::setup_cards::{fact, session_of, shown};

const JOURNAL_USAGE: &str = "bots.journal takes {\"bot\": text, \"organization\": text?, \"day\": \"YYYY-MM-DD\"?, \"run\": text?}";
const SKILL_USAGE: &str = "takes {\"bot\": text, \"name\": text, \"organization\": text?}";
const OFF_USAGE: &str = "bots.skill.off takes {\"bot\": text, \"name\": text, \"on\": true or false?, \"organization\": text?}";
const REMOVE_USAGE: &str = "bots.skill.remove takes {\"bot\": text, \"name\": text, \"organization\": text?}; bots.skill.off turns a skill off";
const PROPOSE_USAGE: &str =
    "bots.soul.propose takes {\"bot\": text, \"text\": the new SOUL.md, \"organization\": text?}";
const REVERT_USAGE: &str =
    "bots.soul.revert.request takes {\"bot\": text, \"to\": version, \"organization\": text?}";
const FROM_USAGE: &str = "takes {\"bot\": text, \"from\": \"builtin:<name>\" or an absolute folder path, \"organization\": text?}";

pub(super) fn spec(op: &str) -> Option<OpSpec> {
    match op {
        ops::BOTS_JOURNAL | ops::BOTS_SKILLS | ops::BOTS_SKILL_GET => Some(OpSpec::AGENT_READ),
        ops::BOTS_SKILL_PREVIEW
        | ops::BOTS_SKILL_REQUEST
        | ops::BOTS_SKILL_REMOVE
        | ops::BOTS_SKILL_OFF
        | ops::BOTS_SOUL_PROPOSE
        | ops::BOTS_SOUL_REVERT_REQUEST
        | ops::BOTS_PERSONAL_INSTALL_REQUEST => Some(OpSpec::AGENT_ACTS),
        ops::BOTS_SKILL_INSTALL => Some(OpSpec::APP),
        _ => super::routines_ops::spec(op),
    }
}

pub(super) fn check_base(args: &Value, st: &BotState) -> Result<(), ApiError> {
    match args.get("base").and_then(Value::as_u64) {
        Some(base) if base != u64::from(st.soul_version()) => Err(bad(
            "The soul changed after this card was opened. Ask again.",
        )
        .with_reason("soul_changed")),
        _ => Ok(()),
    }
}

fn skill_refused(e: &SkillError) -> ApiError {
    match e {
        SkillError::Io(m) => ApiError::internal(m.clone()),
        _ => {
            let file = e
                .file()
                .map(|f| format!(" ({})", skills::shown_name(f)))
                .unwrap_or_default();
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
    if !path.is_absolute() {
        return Err(bad(FROM_USAGE).with_reason("skill_source"));
    }
    let b = skills::read_folder(path).map_err(|e| skill_refused(&e))?;
    Ok((b, "own", from.to_string()))
}

fn within(path: &Path, root: &Path) -> bool {
    match (path.canonicalize(), root.canonicalize()) {
        (Ok(p), Ok(r)) => p.starts_with(&r) && p != r,
        _ => false,
    }
}

fn unchanged() -> ApiError {
    bad("That is the soul the bot has now.").with_reason("soul_unchanged")
}

fn changes_of(old: &soul::Soul, new: &soul::Soul) -> (Vec<Value>, Vec<CardPart>) {
    let mut lines = Vec::new();
    let mut rows = Vec::new();
    for (field, from, to) in soul::diff(old, new) {
        rows.push(json!({"field": field, "from": from, "to": to}));
        if field == "body" {
            lines.push(CardPart::Line(words::bots_soul_body().to_string()));
            let diff = notchling_engine::cost_profile::diff::unified("SOUL.md", &from, &to);
            lines.push(CardPart::Quote(diff));
        } else {
            lines.push(CardPart::Line(words::bots_soul_field(
                field,
                &skills::shown_name(&from),
                &skills::shown_name(&to),
            )));
        }
    }
    (rows, lines)
}

fn parts_json(parts: &[CardPart]) -> Value {
    parts
        .iter()
        .map(|p| match p {
            CardPart::Line(text) => json!({"kind": "line", "text": text}),
            CardPart::Quote(text) => json!({"kind": "quote", "text": skills::escaped(text)}),
        })
        .collect()
}

fn soul_card(head: Vec<String>, lines: Vec<CardPart>) -> Value {
    let mut parts: Vec<CardPart> = head.into_iter().map(CardPart::Line).collect();
    parts.extend(lines);
    parts.push(CardPart::Line(
        words::bots_soul_grants_nothing().to_string(),
    ));
    parts_json(&parts)
}

impl PersonalOps {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn card(
        &self,
        caller: &Caller,
        args: &Value,
        action: BotChangeAction,
        (organization, bot): (&str, &str),
        stable: Value,
        apply: Value,
        text: &str,
    ) -> Result<Consent, ApiError> {
        self.card_with(
            caller,
            args,
            action,
            (organization, bot),
            (stable, apply),
            json!({"bot": bot, "text": text}),
            false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn card_with(
        &self,
        caller: &Caller,
        args: &Value,
        action: BotChangeAction,
        (organization, bot): (&str, &str),
        (stable, apply): (Value, Value),
        shown: Value,
        private: bool,
    ) -> Result<Consent, ApiError> {
        let mut change = json!({"action": action, "apply": apply});
        if private {
            change["private"] = json!(true);
        }
        let consent = self.consent()?;
        let session = session_of(&consent.who(caller))?;
        let request = Self::request_of(action, &stable);
        if let Some(first) = self.prior(caller, args, &request)? {
            return Ok(first);
        }
        self.take_quota(&session, action)?;
        let (reason, expires_in_ms, key) = options(args);
        let opening = Opening {
            parts: None,
            kind: BOT_CHANGE,
            target: format!("{}:{organization}/{bot}", action.line()),
            request,
            change,
            facts: json!([fact(action.line(), shown)]),
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        Ok(consent.open(caller, opening)?.row().clone())
    }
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
            ops::BOTS_SKILL_PREVIEW => self.skill_preview(caller, args),
            ops::BOTS_SKILL_REQUEST => self.skill_request(caller, args),
            ops::BOTS_SKILL_INSTALL => self.skill_install(caller, args),
            ops::BOTS_SKILL_REMOVE => self.skill_remove(caller, args),
            ops::BOTS_SKILL_OFF => self.skill_off(caller, args),
            ops::BOTS_SOUL_PROPOSE => self.soul_propose(caller, args),
            ops::BOTS_SOUL_REVERT_REQUEST => self.soul_revert_request(caller, args),
            ops::BOTS_PERSONAL_INSTALL_REQUEST => self.install_request(caller, args),
            _ => self.call_routines(caller, op, args),
        }
    }

    pub fn set_skill_home(&self, path: PathBuf) {
        let _ = self.skill_home.set(path);
    }

    fn agent_may_read(&self, caller: &Caller, from: &str) -> Result<(String, bool), ApiError> {
        if from.starts_with("builtin:") {
            return Ok((from.to_string(), true));
        }
        let path = Path::new(from);
        if !path.is_absolute() {
            return Err(bad(FROM_USAGE).with_reason("skill_source"));
        }
        let outside = || {
            bad("An agent may give a skill only from the owner's skills folder or its own project.")
                .with_reason("skill_source_outside")
        };
        let real = path.canonicalize().map_err(|_| outside())?;
        let own = self.skill_home.get().is_some_and(|home| {
            real.parent().map(Path::to_path_buf).is_some()
                && real.parent() == home.canonicalize().ok().as_deref()
        });
        let project = self.consent.get().is_some_and(|c| {
            let who = c.who(caller);
            who.verified
                && who
                    .root
                    .as_deref()
                    .is_some_and(|root| within(&real, Path::new(root)))
        });
        if own || project {
            return Ok((real.to_string_lossy().into_owned(), project && !own));
        }
        Err(outside())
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

    fn sweep_skills(&self, home: &personal::BotHome) -> Result<(), ApiError> {
        let Some(consent) = self.consent.get() else {
            return Ok(());
        };
        skills::sweep_staged(&self.data, home, |card| {
            consent
                .find_row(card)
                .map(|row| row.is_some_and(|row| !row.state.closed()))
                .unwrap_or(true)
        })
        .map_err(|e| skill_refused(&e))?;
        Ok(())
    }

    fn skills(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let rows = skills::load_rows(&self.store, &home).map_err(|e| skill_refused(&e))?;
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
        let rows = skills::load_rows(&self.store, &home).map_err(|e| skill_refused(&e))?;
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
        let (read, text) = match caller.tier {
            Tier::App => (from.to_string(), true),
            _ => self.agent_may_read(caller, from)?,
        };
        let (bundle, source, origin) = source_of(&read)?;
        if caller.tier == Tier::App {
            let mut inner = args.clone();
            inner["from"] = json!(from);
            return self.skill_install(caller, &inner);
        }
        self.consent()?;
        let rows = skills::load_rows(&self.store, &home).map_err(|e| skill_refused(&e))?;
        let now = rows.iter().find(|r| r.name == bundle.name);
        if now.is_some_and(|r| r.sha256 == bundle.sha256()) {
            return Err(bad("The bot has this skill already.").with_reason("skill_unchanged"));
        }
        let replaced = now.and_then(|r| skills::read_installed(&home, r).ok());
        let base = now.map(|r| r.sha256.clone()).unwrap_or_default();
        let sha = {
            let lock = self.lock_of(&home)?;
            let _held = lock.lock().map_err(|_| ApiError::internal("lock"))?;
            self.sweep_skills(&home)?;
            if skills::staged_count(&self.data, &home) >= skills::MAX_STAGED {
                return Err(bad("Too many skill cards are waiting. Answer some first.")
                    .with_reason("skills_staged_full"));
            }
            skills::stage(&self.data, &home, &bundle, None).map_err(|e| skill_refused(&e))?
        };
        let stable = json!({"op": ops::BOTS_SKILL_REQUEST, "bot": home.bot(),
            "organization": home.organization(), "sha256": sha, "base": base});
        let apply = json!({"op": ops::BOTS_SKILL_INSTALL, "args": {
            "bot": home.bot(), "organization": home.organization(), "staged": sha,
            "source": source, "origin": origin, "base": base}});
        let parts = skills::card_parts(home.bot(), &bundle, replaced.as_ref());
        let row = self.card_with(
            caller,
            args,
            BotChangeAction::Skill,
            (home.organization(), home.bot()),
            (stable, apply),
            json!({"bot": home.bot(), "parts": parts_json(&parts)}),
            !text,
        )?;
        skills::stage(&self.data, &home, &bundle, Some(&row.id)).map_err(|e| skill_refused(&e))?;
        Ok(json!({
            "applied": false,
            "name": bundle.name,
            "sha256": sha,
            "replaces": replaced.is_some(),
            "dropped": bundle.dropped,
            "warnings": bundle.warnings,
            "card": shown(self.consent()?, &row),
        }))
    }

    fn skill_preview(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let from = text_of(args, "from").ok_or_else(|| bad(FROM_USAGE))?;
        let (home, _) = self.open(caller, args)?;
        let (read, text) = match caller.tier {
            Tier::App => (from.to_string(), true),
            _ => {
                self.switch.check()?;
                self.agent_may_read(caller, from)?
            }
        };
        let (bundle, _, _) = source_of(&read)?;
        let rows = skills::load_rows(&self.store, &home).map_err(|e| skill_refused(&e))?;
        let now = rows.iter().find(|r| r.name == bundle.name);
        if !text {
            let files: Vec<String> = bundle
                .files
                .iter()
                .map(|(name, _)| skills::shown_name(name))
                .collect();
            return Ok(json!({
                "bot": home.bot(),
                "name": bundle.name,
                "sha256": bundle.sha256(),
                "replaces": now.is_some(),
                "base": now.map(|r| r.sha256.clone()).unwrap_or_default(),
                "files": files,
                "text": false,
            }));
        }
        let replaced = now.and_then(|r| skills::read_installed(&home, r).ok());
        let parts = parts_json(&skills::card_parts(home.bot(), &bundle, replaced.as_ref()));
        Ok(json!({
            "bot": home.bot(),
            "name": bundle.name,
            "sha256": bundle.sha256(),
            "replaces": now.is_some(),
            "base": now.map(|r| r.sha256.clone()).unwrap_or_default(),
            "dropped": bundle.dropped,
            "warnings": bundle.warnings,
            "parts": parts,
        }))
    }

    fn skill_install(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        if args.get("preview").is_some() {
            return Err(
                bad("Preview a skill with bots.skill.preview.").with_reason("use_skill_preview")
            );
        }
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
        match args.get("sha256") {
            None => {}
            Some(Value::String(want)) if *want == bundle.sha256() => {}
            Some(Value::String(_)) => return Err(skill_refused(&SkillError::Changed)),
            Some(_) => return Err(bad(FROM_USAGE).with_reason("bad_sha256")),
        }
        if let Some(base) = text_of(args, "base") {
            let rows = skills::load_rows(&self.store, &home).map_err(|e| skill_refused(&e))?;
            let now = rows
                .iter()
                .find(|r| r.name == bundle.name)
                .map(|r| r.sha256.as_str())
                .unwrap_or("");
            if now != base {
                return Err(skill_refused(&SkillError::Changed));
            }
        }
        let card = text_of(args, "consentId");
        let row = skills::install(
            &self.store,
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

    fn skill_off(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let on = match args.get("on") {
            None => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err(bad(OFF_USAGE)),
        };
        self.set_skill(caller, args, on)
    }

    fn set_skill(&self, caller: &Caller, args: &Value, on: bool) -> Result<Value, ApiError> {
        let name = text_of(args, "name").ok_or_else(|| bad(OFF_USAGE))?;
        if caller.tier != Tier::App {
            self.switch.check()?;
            if on {
                return Err(bad("Only the owner turns a skill back on.").with_reason("app_only"));
            }
        }
        let (home, _) = self.open(caller, args)?;
        let lock = self.lock_of(&home)?;
        let _held = lock.lock().map_err(|_| ApiError::internal("lock"))?;
        let row =
            skills::set_enabled(&self.store, &home, name, on).map_err(|e| skill_refused(&e))?;
        Ok(json!({"bot": home.bot(), "skill": row_json(&row), "removed": false}))
    }

    fn skill_remove(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let name = text_of(args, "name").ok_or_else(|| bad(REMOVE_USAGE))?;
        if args.get("off").is_some() {
            return Err(bad(REMOVE_USAGE).with_reason("use_skill_off"));
        }
        if let Some(enabled) = args.get("enabled") {
            return match (caller.tier, enabled) {
                (Tier::App, Value::Bool(on)) => self.set_skill(caller, args, *on),
                _ => Err(bad(REMOVE_USAGE).with_reason("use_skill_off")),
            };
        }
        let (home, _) = self.open(caller, args)?;
        let rows = skills::load_rows(&self.store, &home).map_err(|e| skill_refused(&e))?;
        let row = rows
            .iter()
            .find(|r| r.name == name)
            .ok_or_else(|| skill_refused(&SkillError::NotFound))?;
        if caller.tier != Tier::App {
            self.switch.check()?;
            let stable = json!({"op": ops::BOTS_SKILL_REMOVE, "bot": home.bot(),
                "organization": home.organization(), "name": name, "sha256": row.sha256});
            let apply = json!({"op": ops::BOTS_SKILL_REMOVE, "args": {
                "bot": home.bot(), "organization": home.organization(), "name": name,
                "sha256": row.sha256}});
            let card = self.card(
                caller,
                args,
                BotChangeAction::SkillRemove,
                (home.organization(), home.bot()),
                stable,
                apply,
                &skills::shown_name(name),
            )?;
            return Ok(json!({"applied": false, "card": shown(self.consent()?, &card)}));
        }
        if text_of(args, "sha256").is_some_and(|sha| sha != row.sha256) {
            return Err(skill_refused(&SkillError::Changed));
        }
        let lock = self.lock_of(&home)?;
        let _held = lock.lock().map_err(|_| ApiError::internal("lock"))?;
        let (home, mut st) = notchling_engine::bots::personal::load(
            &self.store,
            &self.data,
            home.organization(),
            home.bot(),
        )
        .map_err(|e| refused(&e))?;
        let row =
            skills::remove(&self.store, (&home, &mut st), name).map_err(|e| skill_refused(&e))?;
        Ok(json!({"bot": home.bot(), "skill": row_json(&row), "removed": true}))
    }

    fn soul_propose(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.switch.check()?;
        let text = text_of(args, "text").ok_or_else(|| bad(PROPOSE_USAGE))?;
        let (home, st) = self.open(caller, args)?;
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
        let base = st.soul_version();
        let stable = json!({"op": ops::BOTS_SOUL_PROPOSE, "bot": home.bot(),
            "organization": home.organization(), "sha256": sha256_hex(text.as_bytes()),
            "base": base});
        let apply = json!({"op": ops::BOTS_SOUL_APPLY, "args": {
            "bot": home.bot(), "organization": home.organization(), "text": text,
            "base": base}});
        let parts = soul_card(vec![words::bots_soul_base(&base.to_string())], lines);
        let row = self.card_with(
            caller,
            args,
            BotChangeAction::Soul,
            (home.organization(), home.bot()),
            (stable, apply),
            json!({"bot": home.bot(), "parts": parts}),
            false,
        )?;
        Ok(
            json!({"applied": false, "base": base, "changes": changes, "card": shown(self.consent()?, &row)}),
        )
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
        let base = st.soul_version();
        let stable = json!({"op": ops::BOTS_SOUL_REVERT_REQUEST, "bot": home.bot(),
            "organization": home.organization(), "to": to, "base": base});
        let apply = json!({"op": ops::BOTS_SOUL_APPLY, "args": {
            "bot": home.bot(), "organization": home.organization(), "to": to, "base": base}});
        let parts = soul_card(
            vec![
                words::bots_soul_back(&to.to_string()),
                words::bots_soul_base(&base.to_string()),
            ],
            lines,
        );
        let row = self.card_with(
            caller,
            args,
            BotChangeAction::Soul,
            (home.organization(), home.bot()),
            (stable, apply),
            json!({"bot": home.bot(), "parts": parts}),
            false,
        )?;
        Ok(
            json!({"applied": false, "to": to, "base": base, "changes": changes, "card": shown(self.consent()?, &row)}),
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
            words::bots_personal_what(),
        )?;
        Ok(json!({"applied": false, "card": shown(self.consent()?, &row)}))
    }
}

pub(super) fn masked(v: Value) -> Value {
    match v {
        Value::Array(a) => Value::Array(a.into_iter().map(masked).collect()),
        Value::Object(o) => Value::Object(
            o.into_iter()
                .map(|(k, v)| match v {
                    Value::String(s) if matches!(k.as_str(), "text" | "reply" | "reason") => {
                        let s = crate::search_redact::mask(&s);
                        (k, Value::String(s))
                    }
                    v => (k, masked(v)),
                })
                .collect(),
        ),
        other => other,
    }
}
