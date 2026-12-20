use crate::bots_ops::{bad, need, refuse, store_error, Clock};
use crate::consent_ops::{options, retry_of, Handler, Opening};
use crate::outputs_ops::{
    output_error, output_json, path_error, OutputsOps, REMOVALS_PER_DAY, RUN_CAP,
};
use crate::outputs_path::read_inside;
use crate::setup_cards::{dry_run, fact, session_of, shown};
use notchling_engine::bots::outputs::{
    parse_id, Extra, NewOutput, OutputError, OutputStore, Trust, MAX_OUTPUT,
};
use notchling_engine::bots::outputs_scan::{class_of_kind, sniff};
use notchling_engine::bots::{BotStore, TaskStatus};
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::Consent;
use notchling_events::kinds::choices::Answerer;
use notchling_local_api::{ops, ApiError, Caller, Tier};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

pub const OUTPUT_CHANGE: &str = "output_change";
const NAME_CHARS: usize = 80;
const ADD_USAGE: &str = "work.output.add takes {\"id\": item id, \"path\": text, \"kind\": text}";
const KEY_REUSED: &str = "That key was used for a different request. Use a new key.";

impl OutputsOps {
    pub(crate) fn register_cards(&self) {
        let handler = RemoveCard {
            store: self.bots.store.clone(),
            outputs: self.outputs.clone(),
            now: self.bots.now.clone(),
        };
        self.bots.consent.register(OUTPUT_CHANGE, Arc::new(handler));
    }

    pub(crate) fn add(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.bots.gate()?;
        let id = need(args, "id", ADD_USAGE)?;
        let path = need(args, "path", ADD_USAGE)?;
        let kind = need(args, "kind", ADD_USAGE)?;
        let none = || bad("There is no such item.").with_reason("no_item");
        let item = self
            .bots
            .store
            .get_item(id)
            .map_err(store_error)?
            .ok_or_else(none)?;
        self.bots
            .visible(caller, &item.project)
            .map_err(|_| none())?;
        let run = self
            .bots
            .lease_run(caller, &item.id)
            .ok_or_else(|| refuse("Only the run that holds the item may do that.", "no_lease"))?;
        let class = class_of_kind(kind)
            .ok_or_else(|| bad("That kind of output is not kept.").with_reason("bad_kind"))?;
        let who = self.bots.consent.who(caller);
        let bases: Vec<PathBuf> = who.folder.iter().map(PathBuf::from).collect();
        if bases.is_empty() {
            return Err(refuse(
                "Notchling does not know the folder of this run.",
                "no_folder",
            ));
        }
        let held = self
            .bots
            .store
            .count_outputs_of_run(&run)
            .map_err(store_error)?;
        if held >= RUN_CAP {
            return Err(refuse("That run has saved enough outputs.", "cap")
                .with_field("capPerRun", json!(RUN_CAP)));
        }
        let bytes = read_inside(&bases, path, class.input_cap()).map_err(path_error)?;
        let mime = if class.binary() {
            sniff(class, &bytes).ok_or_else(|| output_error(OutputError::Shape))?
        } else {
            class.mime()
        };
        let (bot, trigger) = self
            .bots
            .store
            .output_run_bot(&run)
            .map_err(store_error)?
            .unwrap_or_default();
        let new = NewOutput {
            kind,
            mime,
            run: &run,
            item: Some(&item.id),
            bot: &bot,
            project: &item.project,
            trust: Trust::Bot,
            created_ms: self.bots.now(),
        };
        let name = PathBuf::from(path)
            .file_name()
            .map(|n| {
                n.to_string_lossy()
                    .chars()
                    .take(NAME_CHARS)
                    .collect::<String>()
            })
            .filter(|n| !n.is_empty());
        let step = self
            .bots
            .store
            .list_tasks(&item.id)
            .map_err(store_error)?
            .into_iter()
            .find(|t| t.status == TaskStatus::Doing)
            .map(|t| t.title.chars().take(NAME_CHARS).collect::<String>());
        let extra = Extra {
            trigger: trigger.as_deref(),
            name: name.as_deref(),
            step: step.as_deref(),
            ..Extra::default()
        };
        let saved = self
            .outputs
            .save(&self.bots.store, &new, &extra, &bytes)
            .map_err(output_error)?;
        if class.binary() {
            let _ = self.outputs.preview(
                &self.bots.store,
                saved.n,
                self.thumbs.as_ref(),
                self.bots.now(),
            );
        }
        let row = self
            .bots
            .store
            .output(saved.n)
            .map_err(store_error)?
            .ok_or_else(|| ApiError::internal("the output row is gone"))?;
        Ok(json!({
            "output": output_json(&row),
            "maxBytes": MAX_OUTPUT,
            "cut": saved.cut,
            "fresh": saved.fresh,
        }))
    }

    pub(crate) fn remove(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let row = self.row_of(caller, args)?;
        if row.removed() {
            return Err(bad("That output was removed already.").with_reason("removed"));
        }
        if caller.tier == Tier::App {
            let changed = self
                .outputs
                .remove(&self.bots.store, row.n, self.bots.now())
                .map_err(output_error)?;
            return Ok(json!({"id": row.id(), "removed": changed}));
        }
        self.bots.gate()?;
        let who = self.bots.consent.who(caller);
        let session = session_of(&who)?;
        let id = row.id();
        let (reason, expires_in_ms, key) = options(args);
        let digest = sha256_hex(json!({"id": id}).to_string().as_bytes());
        let request = json!({"op": ops::OUTPUTS_REMOVE, "action": "remove", "digest": digest});
        if !dry_run(args) {
            if let Some(key) = key.as_deref().filter(|k| !k.is_empty()) {
                match self.bots.consent.earlier(caller, OUTPUT_CHANGE, key)? {
                    Some(first) if first.request == request => {
                        return Ok(shown(&self.bots.consent, &first))
                    }
                    Some(_) => return Err(bad(KEY_REUSED).with_reason("key_reused")),
                    None => {}
                }
            }
        }
        let opening = Opening {
            parts: None,
            kind: OUTPUT_CHANGE,
            target: id.clone(),
            request,
            change: json!({"action": "remove", "id": id, "kind": row.kind,
                "bot": row.bot, "project": row.project, "size": row.size,
                "name": row.name, "step": row.step}),
            facts: json!([
                fact(
                    "consent-output-remove",
                    json!({"id": id, "kind": row.kind, "bot": row.bot})
                ),
                fact("consent-output-remove-record", json!({"id": id})),
            ]),
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if dry_run(args) {
            let would = self.bots.consent.would(&opening)?;
            return Ok(
                json!({"dryRun": true, "op": ops::OUTPUTS_REMOVE, "would": "ask",
                "change": opening.change, "request": would, "error": null}),
            );
        }
        let quota = format!("session:{session}");
        if !self
            .bots
            .store
            .take_quota(&quota, "output_remove", REMOVALS_PER_DAY, self.bots.now())
            .map_err(store_error)?
        {
            return Err(refuse("That is enough removal requests for today.", "cap")
                .with_field("capPerDay", json!(REMOVALS_PER_DAY)));
        }
        let opened = self.bots.consent.open(caller, opening)?;
        Ok(shown(&self.bots.consent, opened.row()))
    }
}

pub(crate) struct RemoveCard {
    pub(crate) store: Arc<BotStore>,
    pub(crate) outputs: Arc<OutputStore>,
    pub(crate) now: Clock,
}

impl RemoveCard {
    pub(crate) fn live_row(&self, target: &str) -> Result<i64, String> {
        let n = parse_id(target).ok_or("that is not an output")?;
        match self.store.output(n) {
            Ok(Some(row)) if !row.removed() => Ok(n),
            Ok(Some(_)) => Err("the output was removed meanwhile".to_string()),
            Ok(None) => Err("the output is gone".to_string()),
            Err(e) => Err(e.to_string()),
        }
    }

    pub(crate) fn apply_removal(&self, target: &str) -> Result<Value, String> {
        let n = self.live_row(target)?;
        let changed = self
            .outputs
            .remove(&self.store, n, (self.now)())
            .map_err(|e| e.to_string())?;
        Ok(json!({"id": target, "removed": changed}))
    }
}

impl Handler for RemoveCard {
    fn recheck(&self, row: &Consent) -> Result<(), String> {
        self.live_row(&row.target).map(|_| ())
    }

    fn apply(
        &self,
        row: &Consent,
        _by: Option<Answerer>,
        _device: Option<&str>,
    ) -> Result<Value, String> {
        self.apply_removal(&row.target)
    }
}
