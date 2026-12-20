use crate::bots_acts::{normalized_schedule, only_of, project_of};
use crate::bots_ops::{bad, need, refuse, store_error, text_of, BotsOps};
use crate::cited::Cited;
use crate::consent_ops::{options, retry_of, ConsentOps, Opening};
use crate::setup_cards::{dry_run, fact, forbidden, session_of, shown};
use notchling_engine::bots::templates;
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::{BotChangeAction, Consent, BOT_CHANGE};
use notchling_engine::organizations::PERSONAL_ID;
use notchling_local_api::{ops, ApiError, Caller};
use serde_json::{json, Map, Value};

pub const PROPOSALS_PER_DAY: u32 = 5;
pub const PURPOSE_CHARS: usize = 200;
const USAGE: &str = "bots.propose takes {\"template\": text, \"project\": text, \"only\": [text]?, \"schedule\": text?, \"purpose\": text?, \"consent\": {...}?, \"dryRun\": bool?}";
const REPO_USAGE: &str = "bots.propose takes {\"project\": text, \"repo\": \"owner/name\", \"root\": absolute path?, \"consent\": {...}?, \"dryRun\": bool?}";
pub(crate) const KEY_REUSED: &str = "That key was used for a different request. Use a new key.";
const CAP: &str = "That is enough bot proposals for today.";

impl BotsOps {
    pub(crate) fn propose(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        if args.get("template").is_none() && args.get("repo").is_some() {
            return self.propose_repository(caller, args);
        }
        self.gate()?;
        let who = self.consent.who(caller);
        let session = session_of(&who)?;
        let name = need(args, "template", USAGE)?;
        let project = project_of(args, USAGE)?;
        let template = templates::find(name)
            .ok_or_else(|| bad("There is no such template.").with_reason("no_template"))?;
        let only = only_of(args)?;
        if only
            .iter()
            .any(|o| !template.bots.iter().any(|b| b.bot == o.as_str()))
        {
            return Err(bad("The template has no such bot.").with_reason("no_bot"));
        }
        let purpose = match args.get("purpose").filter(|p| !p.is_null()) {
            Some(Value::String(text)) if text.chars().count() <= PURPOSE_CHARS => {
                Some(text.trim().to_string()).filter(|t| !t.is_empty())
            }
            Some(_) => {
                return Err(bad(&format!(
                    "The purpose is at most {PURPOSE_CHARS} characters."
                ))
                .with_reason("bad_value"))
            }
            None => None,
        };
        let first = template
            .bots
            .iter()
            .find(|b| only.is_empty() || only.iter().any(|o| o == b.bot));
        let schedule = match (args.get("schedule").filter(|s| !s.is_null()), first) {
            (Some(schedule), Some(first)) => Some(normalized_schedule(
                first.bot,
                &project,
                first.recipe,
                schedule,
                self.now(),
            )?),
            _ => None,
        };
        let organization = who
            .organization
            .clone()
            .unwrap_or_else(|| PERSONAL_ID.to_string());
        let mut apply = Map::new();
        apply.insert("template".into(), json!(name));
        apply.insert("project".into(), json!(project));
        apply.insert("organization".into(), json!(organization));
        if !only.is_empty() {
            apply.insert("only".into(), json!(only));
        }
        if let Some(schedule) = &schedule {
            apply.insert("schedule".into(), schedule.clone());
        }
        let count = template
            .bots
            .iter()
            .filter(|b| only.is_empty() || only.iter().any(|o| o == b.bot))
            .count();
        let (reason, expires_in_ms, key) = options(args);
        let request_args =
            json!({"template": name, "project": project, "only": only, "schedule": schedule});
        let digest = sha256_hex(request_args.to_string().as_bytes());
        let request =
            json!({"op": ops::BOTS_PROPOSE, "action": BotChangeAction::Install, "digest": digest});
        if !dry_run(args) {
            if let Some(key) = key.as_deref().filter(|k| !k.is_empty()) {
                match self.consent.earlier(caller, BOT_CHANGE, key)? {
                    Some(first) if first.request == request => {
                        return Ok(shown(&self.consent, &first))
                    }
                    Some(_) => {
                        return Err(bad(KEY_REUSED).with_reason("key_reused"));
                    }
                    None => {}
                }
            }
        }
        let opening = Opening {
            parts: None,
            kind: BOT_CHANGE,
            target: format!("{name}:{project}"),
            request,
            change: json!({"action": BotChangeAction::Install,
                "apply": {"op": ops::BOTS_INSTALL, "args": Value::Object(apply)}}),
            facts: json!([fact(
                BotChangeAction::Install.line(),
                json!({"template": name, "count": count})
            )]),
            reason: purpose.or(reason),
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if dry_run(args) {
            let would = self.consent.would(&opening)?;
            return Ok(
                json!({"dryRun": true, "op": ops::BOTS_PROPOSE, "would": "ask",
                "change": opening.change, "request": would, "error": null}),
            );
        }
        let quota = format!("session:{session}");
        if !self
            .store
            .take_quota(&quota, "propose", PROPOSALS_PER_DAY, self.now())
            .map_err(store_error)?
        {
            return Err(refuse(CAP, "cap").with_field("capPerDay", json!(PROPOSALS_PER_DAY)));
        }
        let opened = self.consent.open(caller, opening)?;
        Ok(shown(&self.consent, opened.row()))
    }

    fn propose_repository(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.gate()?;
        let who = self.consent.who(caller);
        let session = session_of(&who)?;
        let project = project_of(args, REPO_USAGE)?;
        self.visible(caller, &project)?;
        if self
            .store
            .list_instances(Some(&project), None)
            .map_err(store_error)?
            .is_empty()
        {
            return Err(bad("There is no such project.").with_reason("no_project"));
        }
        let mapping = self
            .mapping_of(&project, text_of(args, "repo"), text_of(args, "root"))?
            .ok_or_else(|| bad(REPO_USAGE))?;
        if mapping.root.chars().count() > PURPOSE_CHARS {
            return Err(bad(&format!(
                "The folder is at most {PURPOSE_CHARS} characters."
            ))
            .with_reason("bad_value"));
        }
        let (reason, expires_in_ms, key) = options(args);
        let request_args = json!({"project": project, "repo": mapping.repo, "root": mapping.root});
        let digest = sha256_hex(request_args.to_string().as_bytes());
        let request = json!({"op": ops::BOTS_PROPOSE, "action": BotChangeAction::Repository, "digest": digest});
        if !dry_run(args) {
            if let Some(key) = key.as_deref().filter(|k| !k.is_empty()) {
                match self.consent.earlier(caller, BOT_CHANGE, key)? {
                    Some(first) if first.request == request => {
                        return Ok(shown(&self.consent, &first))
                    }
                    Some(_) => return Err(bad(KEY_REUSED).with_reason("key_reused")),
                    None => {}
                }
            }
        }
        let opening = Opening {
            parts: None,
            kind: BOT_CHANGE,
            target: format!("repository:{project}"),
            request,
            change: json!({"action": BotChangeAction::Repository,
                "apply": {"op": ops::PROJECTS_SET, "args": request_args}}),
            facts: json!([fact(
                BotChangeAction::Repository.line(),
                json!({"project": project, "repo": mapping.repo})
            )]),
            reason: text_of(args, "purpose").map(str::to_string).or(reason),
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if dry_run(args) {
            let would = self.consent.would(&opening)?;
            return Ok(
                json!({"dryRun": true, "op": ops::BOTS_PROPOSE, "would": "ask",
                "change": opening.change, "request": would, "error": null}),
            );
        }
        let quota = format!("session:{session}");
        if !self
            .store
            .take_quota(&quota, "propose", PROPOSALS_PER_DAY, self.now())
            .map_err(store_error)?
        {
            return Err(refuse(CAP, "cap").with_field("capPerDay", json!(PROPOSALS_PER_DAY)));
        }
        let opened = self.consent.open(caller, opening)?;
        Ok(shown(&self.consent, opened.row()))
    }
}

fn narrowed(op: &str, stored: &Consent, given: &Value) -> Value {
    let key = "ownerTurnsOnly";
    let mut out = given.clone();
    let was = stored.change["apply"]["args"].get(key);
    if op == ops::BOTS_SECRET_SHARE
        && given.get(key) == Some(&json!(true))
        && was == Some(&json!(false))
    {
        out[key] = json!(false);
    }
    out
}

pub(crate) fn take_card(
    consent: &ConsentOps,
    caller: &Caller,
    op: &str,
    args: &Value,
) -> Result<(String, Value), ApiError> {
    ConsentOps::app_only(caller)?;
    let id = text_of(args, "consentId")
        .ok_or_else(|| bad("consentId is the card's id"))?
        .to_string();
    let mut given = args.clone();
    if let Some(map) = given.as_object_mut() {
        map.remove("consentId");
    }
    let stored = consent
        .get_row(&id)
        .map_err(|_| forbidden("That request is gone.", "needs_consent"))?;
    if stored.kind != BOT_CHANGE
        || stored.change["apply"] != json!({"op": op, "args": narrowed(op, &stored, &given)})
    {
        return Err(forbidden(
            "That request is for something else.",
            "needs_consent",
        ));
    }
    consent.take_for_app(caller, &id, BOT_CHANGE, Some(&stored.target))?;
    given["cardId"] = json!(id);
    Ok((id, given))
}

impl Cited for BotsOps {
    fn claims(&self, op: &str, args: &Value) -> bool {
        (op == ops::BOTS_INSTALL
            || op == ops::PROJECTS_SET
            || op == ops::BOTS_GRANT_REQUEST
            || op == ops::BOTS_RENEW_REQUEST
            || op == ops::BOTS_MARK_SET
            || op == ops::BOTS_REPLAY
            || op == ops::BOTS_TRIGGER_ADD
            || op == ops::BOTS_TRIGGER_UPDATE
            || op == ops::BOTS_TRIGGER_REMOVE
            || op == ops::BOTS_LEVEL_SET
            || op == ops::BOTS_PUBLISH_PROBE)
            && args.get("consentId").is_some_and(|id| !id.is_null())
    }

    fn apply(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
        run: &dyn Fn(&Value) -> Result<Value, ApiError>,
    ) -> Result<Value, ApiError> {
        apply_card(&self.consent, caller, op, args, run)
    }
}

pub(crate) fn apply_card(
    consent: &ConsentOps,
    caller: &Caller,
    op: &str,
    args: &Value,
    run: &dyn Fn(&Value) -> Result<Value, ApiError>,
) -> Result<Value, ApiError> {
    let (id, given) = take_card(consent, caller, op, args)?;
    let row = consent.get_row(&id)?;
    match run(&given) {
        Ok(result) => {
            consent.finish_use(
                &row,
                Ok(json!({"action": row.change["action"], "done": true, "result": result})),
            );
            Ok(result)
        }
        Err(e) => {
            consent.finish_use(&row, Err(e.message.clone()));
            Err(e)
        }
    }
}
