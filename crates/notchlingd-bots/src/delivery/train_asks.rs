use crate::cited::Cited;
use crate::consent_ops::{options, retry_of, ConsentOps, Handler, Opening};
use crate::delivery_ops::{no_project, project_arg};
use crate::delivery_train::merge_ops::{named, why};
use crate::delivery_train::ops::DeliveryTrainOps;
use crate::delivery_train::permission_ops::name_of;
use crate::op_group::OpGroup;
use crate::setup_cards::{dry_run, fact, forbidden, session_of, shown};
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::{Consent, DELIVERY_TRAIN};
use notchling_engine::forge::permission::Permission;
use notchling_local_api::{ops, ApiError, Caller, OpSpec, Tier};
use notchling_work::delivery::autonomy::Level;
use notchling_work::delivery::shadow::{self, Entry};
use notchling_work::delivery::train::store;
use notchling_work::github::Repo;
use serde_json::{json, Value};
use std::sync::{Arc, Weak};

pub const USAGE: &str =
    "delivery.train.ask takes {\"reason\": why the train should run, \"project\"?: \"owner/repo\"}";
const KEY_REUSED: &str = "That key was used for a different request. Use a new key.";
const NEEDS_REASON: &str = "Say why with --reason: the card shows it to the user.";
const NOTHING: &str = "The train is on and nothing is held, so there is nothing to ask.";
const MERGE_ON: &str = "The merge switch is on already.";
const MAX_LISTED: usize = 20;
const SEVERAL: &str = "More than one project is held. Say which with --project owner/repo.";

pub struct DeliveryTrainAsks {
    me: Weak<DeliveryTrainAsks>,
    consent: Arc<ConsentOps>,
    ops: Arc<DeliveryTrainOps>,
}

pub fn cites(op: &str, args: &Value) -> bool {
    matches!(
        op,
        ops::DELIVERY_TRAIN_RUN
            | ops::DELIVERY_TRAIN_RESUME
            | ops::DELIVERY_MERGE_ON
            | ops::DELIVERY_PERMISSION_ON
    ) && args.get("consentId").is_some_and(|id| !id.is_null())
}

fn bad(text: &str) -> ApiError {
    ApiError::bad_request(text.to_string())
}

fn line_of(entry: &Entry, level: Level) -> Value {
    let judged = entry.at(level).unwrap_or_default();
    fact(
        "consent-delivery-merge-disagreement",
        json!({
            "project": entry.project,
            "pull": entry.pull,
            "would": if judged.would_merge { "yes" } else { "no" },
            "because": judged.because.join(", "),
            "end": entry.end.key(),
        }),
    )
}

struct Plan {
    action: &'static str,
    op: &'static str,
    inner: Value,
    target: String,
    line: &'static str,
    vars: Value,
}

impl DeliveryTrainAsks {
    pub fn new(consent: Arc<ConsentOps>, ops: Arc<DeliveryTrainOps>) -> Arc<DeliveryTrainAsks> {
        let asks = Arc::new_cyclic(|me| DeliveryTrainAsks {
            me: me.clone(),
            consent: consent.clone(),
            ops,
        });
        consent.register(DELIVERY_TRAIN, Arc::new(Apply(asks.me.clone())));
        asks
    }

    fn held_reason(&self, repo: &Repo) -> Option<String> {
        store::load(self.ops.train().data_dir(), &repo.full())
            .ok()
            .flatten()
            .and_then(|state| state.holds.project)
    }

    fn held(&self) -> Vec<(Repo, String)> {
        self.ops
            .train()
            .repos()
            .into_iter()
            .filter_map(|repo| self.held_reason(&repo).map(|why| (repo, why)))
            .collect()
    }

    fn plan(&self, project: Option<Repo>) -> Result<Plan, ApiError> {
        let train = self.ops.train();
        if !train.switch().is_on() {
            return match project {
                Some(repo) => Ok(Plan {
                    action: "on",
                    op: ops::DELIVERY_TRAIN_RUN,
                    inner: json!({"project": repo.full()}),
                    target: repo.full(),
                    line: "consent-delivery-train-on",
                    vars: json!({"project": repo.full()}),
                }),
                None if train.repos().is_empty() => Err(no_project()),
                None => Ok(Plan {
                    action: "on",
                    op: ops::DELIVERY_TRAIN_RUN,
                    inner: json!({}),
                    target: "all".to_string(),
                    line: "consent-delivery-train-on-all",
                    vars: json!({}),
                }),
            };
        }
        let (repo, why) = match project {
            Some(repo) => match self.held_reason(&repo) {
                Some(why) => (repo, why),
                None => return Err(bad(NOTHING).with_reason("already_on")),
            },
            None => {
                let mut held = self.held();
                match held.len() {
                    0 => return Err(bad(NOTHING).with_reason("already_on")),
                    1 => held.remove(0),
                    _ => return Err(bad(SEVERAL)),
                }
            }
        };
        Ok(Plan {
            action: "resume",
            op: ops::DELIVERY_TRAIN_RESUME,
            inner: json!({"project": repo.full()}),
            target: repo.full(),
            line: "consent-delivery-train-resume",
            vars: json!({"project": repo.full(), "held": why}),
        })
    }

    fn request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let who = self.consent.who(caller);
        session_of(&who)?;
        let (reason, expires_in_ms, key) = options(args);
        if reason
            .as_deref()
            .map(str::trim)
            .unwrap_or_default()
            .is_empty()
        {
            return Err(bad(NEEDS_REASON).with_reason("bad_value"));
        }
        let project = match project_arg(args)? {
            Some(name) => Some(self.ops.resolve(&name)?),
            None => None,
        };
        let plan = self.plan(project)?;
        let digest = sha256_hex(plan.inner.to_string().as_bytes());
        let request =
            json!({"op": ops::DELIVERY_TRAIN_ASK, "action": plan.action, "digest": digest});
        if !dry_run(args) {
            if let Some(key) = key.as_deref().filter(|k| !k.is_empty()) {
                match self.consent.earlier(caller, DELIVERY_TRAIN, key)? {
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
            kind: DELIVERY_TRAIN,
            target: plan.target.clone(),
            request,
            change: json!({
                "action": plan.action,
                "project": plan.target,
                "apply": {"op": plan.op, "args": plan.inner},
            }),
            facts: json!([fact(plan.line, plan.vars)]),
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if dry_run(args) {
            let would = self.consent.would(&opening)?;
            return Ok(json!({"dryRun": true, "op": ops::DELIVERY_TRAIN_ASK,
                "would": "ask", "change": opening.change, "request": would, "error": null}));
        }
        let opened = self.consent.open(caller, opening)?;
        Ok(shown(&self.consent, opened.row()))
    }

    fn merge_facts(&self, project: &str, report: &shadow::Report) -> Vec<Value> {
        let level = self.ops.train().level_run_at(project);
        let compared = report.at(level);
        let count = &compared.counts;
        let level_line = match level {
            Level::Full => "consent-delivery-merge-level-full",
            Level::Ask | Level::Tiered => "consent-delivery-merge-level-tiered",
        };
        let mut facts = vec![
            fact(
                "consent-delivery-merge-on",
                json!({
                    "project": project,
                    "days": report.days, "seen": count.seen, "agree": count.agree,
                    "disagree": count.disagree, "open": count.open,
                }),
            ),
            fact(level_line, json!({})),
        ];
        facts.extend(
            compared
                .disagreements
                .iter()
                .take(MAX_LISTED)
                .map(|entry| line_of(entry, level)),
        );
        if compared.disagreements.len() > MAX_LISTED {
            facts.push(fact(
                "consent-delivery-merge-more",
                json!({"count": compared.disagreements.len() - MAX_LISTED}),
            ));
        }
        facts
    }

    fn request_merge(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        if caller.tier != Tier::App {
            session_of(&self.consent.who(caller))?;
        }
        let (reason, expires_in_ms, key) = options(args);
        if reason
            .as_deref()
            .map(str::trim)
            .unwrap_or_default()
            .is_empty()
        {
            return Err(bad(NEEDS_REASON).with_reason("bad_value"));
        }
        let train = self.ops.train();
        let project = project_arg(args)?.ok_or_else(no_project)?;
        let repo = Repo::parse(&project)
            .ok()
            .filter(|repo| train.repos().contains(repo))
            .ok_or_else(|| bad(&format!("{project} is not one of your projects")))?;
        let project = repo.full();
        if train.merge_switch(&project).is_on() {
            return Err(bad(MERGE_ON).with_reason("already_on"));
        }
        let (report, missing) = train
            .merge_state(&project)
            .map_err(|e| ApiError::internal(format!("the shadow record can't be read: {e}")))?;
        if !missing.is_empty() {
            return Err(forbidden(
                &format!("The merge switch can't be turned on yet. {}", why(&missing)),
                "conditions_missing",
            )
            .with_field("missing", json!(named(&missing))));
        }
        let inner = json!({"project": project});
        let digest = sha256_hex(inner.to_string().as_bytes());
        let request = json!({"op": ops::DELIVERY_MERGE_ASK, "action": "merge", "project": project, "digest": digest});
        if !dry_run(args) {
            if let Some(key) = key.as_deref().filter(|k| !k.is_empty()) {
                match self.consent.earlier(caller, DELIVERY_TRAIN, key)? {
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
            kind: DELIVERY_TRAIN,
            target: format!("merge:{project}"),
            request,
            change: json!({
                "action": "merge",
                "project": project,
                "apply": {"op": ops::DELIVERY_MERGE_ON, "args": inner},
            }),
            facts: json!(self.merge_facts(&project, &report)),
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if dry_run(args) {
            let would = self.consent.would(&opening)?;
            return Ok(json!({"dryRun": true, "op": ops::DELIVERY_MERGE_ASK,
                "would": "ask", "change": opening.change, "request": would, "error": null}));
        }
        let opened = self.consent.open(caller, opening)?;
        Ok(shown(&self.consent, opened.row()))
    }

    fn request_permission(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let permission = name_of(args)?;
        if permission == Permission::Merge {
            return self.request_merge(caller, args);
        }
        if caller.tier != Tier::App {
            session_of(&self.consent.who(caller))?;
        }
        let (reason, expires_in_ms, key) = options(args);
        if reason
            .as_deref()
            .map(str::trim)
            .unwrap_or_default()
            .is_empty()
        {
            return Err(bad(NEEDS_REASON).with_reason("bad_value"));
        }
        let train = self.ops.train();
        let project = project_arg(args)?.ok_or_else(no_project)?;
        let repo = Repo::parse(&project)
            .ok()
            .filter(|repo| train.repos().contains(repo))
            .ok_or_else(|| bad(&format!("{project} is not one of your projects")))?;
        let project = repo.full();
        if train.permission_switch(&project, permission).is_on() {
            return Err(
                bad(notchling_locale::delivery::switch_already_on()).with_reason("already_on")
            );
        }
        let inner = json!({"project": project, "name": permission.key()});
        let digest = sha256_hex(inner.to_string().as_bytes());
        let request = json!({"op": ops::DELIVERY_PERMISSION_ASK, "action": "permission", "project": project, "name": permission.key(), "digest": digest});
        if !dry_run(args) {
            if let Some(key) = key.as_deref().filter(|k| !k.is_empty()) {
                match self.consent.earlier(caller, DELIVERY_TRAIN, key)? {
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
            kind: DELIVERY_TRAIN,
            target: format!("permission:{project}:{}", permission.key()),
            request,
            change: json!({
                "action": "permission",
                "project": project,
                "name": permission.key(),
                "apply": {"op": ops::DELIVERY_PERMISSION_ON, "args": inner},
            }),
            facts: json!([fact(
                "consent-delivery-permission-on",
                json!({"project": project, "permission": permission.key(), "detail": permission.detail()})
            )]),
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if dry_run(args) {
            let would = self.consent.would(&opening)?;
            return Ok(json!({"dryRun": true, "op": ops::DELIVERY_PERMISSION_ASK,
                "would": "ask", "change": opening.change, "request": would, "error": null}));
        }
        let opened = self.consent.open(caller, opening)?;
        Ok(shown(&self.consent, opened.row()))
    }

    fn still_fits(&self, row: &Consent) -> Result<(), String> {
        let train = self.ops.train();
        match row.change["action"].as_str() {
            Some("permission") => {
                let project = row.change["project"].as_str().unwrap_or_default();
                match row.change["name"].as_str().and_then(Permission::parse) {
                    Some(p) if train.permission_switch(project, p).is_on() => {
                        Err(notchling_locale::delivery::still_switch_on().to_string())
                    }
                    Some(_) => Ok(()),
                    None => Err(notchling_locale::delivery::still_switch_unknown().to_string()),
                }
            }
            Some("merge")
                if train
                    .merge_switch(row.change["project"].as_str().unwrap_or_default())
                    .is_on() =>
            {
                Err("the merge switch is on already".to_string())
            }
            Some("merge") => {
                let (_, missing) =
                    train.merge_state(row.change["project"].as_str().unwrap_or_default())?;
                if missing.is_empty() {
                    Ok(())
                } else {
                    Err(why(&missing))
                }
            }
            Some("on") if train.switch().is_on() => Err("the train is on already".to_string()),
            Some("on") => Ok(()),
            Some("resume") => {
                let name = row.change["project"].as_str().unwrap_or_default();
                let held = Repo::parse(name)
                    .ok()
                    .is_some_and(|repo| self.held_reason(&repo).is_some());
                if held {
                    Ok(())
                } else {
                    Err(format!("{name} is not held any more"))
                }
            }
            _ => Err("that is not a delivery train request".to_string()),
        }
    }

    fn apply(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
        run: &dyn Fn(&Value) -> Result<Value, ApiError>,
    ) -> Result<Value, ApiError> {
        ConsentOps::app_only(caller)?;
        let id = args
            .get("consentId")
            .and_then(Value::as_str)
            .ok_or_else(|| bad(USAGE))?;
        let mut given = args.clone();
        if let Some(map) = given.as_object_mut() {
            map.remove("consentId");
        }
        let stored = self
            .consent
            .get_row(id)
            .map_err(|_| forbidden("That request is gone.", "needs_consent"))?;
        if stored.kind != DELIVERY_TRAIN
            || stored.change["apply"] != json!({"op": op, "args": given})
        {
            return Err(forbidden(
                "That request is for something else.",
                "needs_consent",
            ));
        }
        let row = self
            .consent
            .take_for_app(caller, id, DELIVERY_TRAIN, Some(&stored.target))?;
        if let Err(why) = self.still_fits(&row) {
            self.consent.withdraw_use(&row);
            return Err(forbidden(&format!("It no longer fits: {why}."), "stale"));
        }
        match run(&given) {
            Ok(result) => {
                self.consent.finish_use(
                    &row,
                    Ok(json!({"action": row.change["action"], "project": row.change["project"], "done": true})),
                );
                Ok(result)
            }
            Err(e) => {
                self.consent.finish_use(&row, Err(e.message.clone()));
                Err(e)
            }
        }
    }
}

struct Apply(Weak<DeliveryTrainAsks>);

impl Handler for Apply {
    fn recheck(&self, row: &Consent) -> Result<(), String> {
        match self.0.upgrade() {
            Some(asks) => asks.still_fits(row),
            None => Err("stopping".to_string()),
        }
    }
}

impl OpGroup for DeliveryTrainAsks {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::DELIVERY_TRAIN_ASK | ops::DELIVERY_MERGE_ASK | ops::DELIVERY_PERMISSION_ASK => {
                Some(OpSpec::AGENT_ACTS)
            }
            _ => None,
        }
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::DELIVERY_TRAIN_ASK => self.request(caller, args),
            ops::DELIVERY_MERGE_ASK => self.request_merge(caller, args),
            ops::DELIVERY_PERMISSION_ASK => self.request_permission(caller, args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}

impl Cited for DeliveryTrainAsks {
    fn claims(&self, op: &str, args: &Value) -> bool {
        cites(op, args)
    }

    fn apply(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
        run: &dyn Fn(&Value) -> Result<Value, ApiError>,
    ) -> Result<Value, ApiError> {
        DeliveryTrainAsks::apply(self, caller, op, args, run)
    }
}
