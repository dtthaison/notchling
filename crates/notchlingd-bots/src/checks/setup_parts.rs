use super::setup::{retries_of, warm_of, Missing, WriteSpec, NIGHTLY, SET_UP, WORKTREE_NO_FILE};
use super::{bad, setup_failed, ChecksAsks, KEY_REUSED};
use crate::checks_sets::find;
use crate::checks_upgrades::job_taken;
use crate::consent_ops::{options, retry_of, ConsentOps, Opening};
use crate::setup_cards::{dry_run, fact, forbidden, shown};
use notchling_engine::consent::{Consent, CHECKS_SETUP};
use notchling_local_api::{ops, ApiError, Caller};
use notchling_locale as t;
use notchling_work::checks::config::{self, CONFIG_PATH};
use notchling_work::checks::item_title;
use notchling_work::checks::upgrades::{
    brief, fitting, item_state, job, packages_for, Job, VERSION,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub const CHECKS_PART: &str = "checks";
pub const JOB_PART_PREFIX: &str = "job:";
pub const MAX_JOBS: usize = 8;
pub const MAX_TICKED_SMALL: usize = 3;

pub(super) fn wants_parts(args: &Value) -> bool {
    args.get("withParts").and_then(Value::as_bool) == Some(true)
        || args.get("parts").is_some_and(|v| !v.is_null())
        || args.get("noJobs").and_then(Value::as_bool) == Some(true)
}

fn job_part_id(id: &str) -> String {
    format!("{JOB_PART_PREFIX}{id}")
}

fn parse_parts_filter(args: &Value) -> Result<Option<BTreeSet<String>>, ApiError> {
    let Some(raw) = args.get("parts").filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let Some(list) = raw.as_array() else {
        return Err(bad("parts is a list of part ids").with_reason("bad_value"));
    };
    let mut out = BTreeSet::new();
    for entry in list {
        let Some(id) = entry.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
            return Err(bad("parts is a list of part ids").with_reason("bad_value"));
        };
        if id == CHECKS_PART {
            out.insert(id.to_string());
        } else if let Some(job_id) = id.strip_prefix(JOB_PART_PREFIX) {
            if job(job_id).is_none() {
                return Err(bad(&format!("unknown setup part: {id}")).with_reason("unknown_part"));
            }
            out.insert(id.to_string());
        } else {
            return Err(bad(&format!("unknown setup part: {id}")).with_reason("unknown_part"));
        }
    }
    if out.is_empty() {
        return Err(bad("parts must name at least one part").with_reason("bad_value"));
    }
    Ok(Some(out))
}

fn job_title(spec: &Job) -> String {
    let key = format!("consent-checks-setup-job-title-{}", spec.item);
    t::lookup(&key)
        .map(|text| text.get().to_string())
        .or_else(|| item_title(&spec.item).map(str::to_string))
        .unwrap_or_else(|| spec.id.clone())
}

fn job_why(spec: &Job) -> String {
    let key = format!("consent-checks-setup-job-why-{}", spec.item);
    t::lookup(&key)
        .map(|text| text.get().to_string())
        .unwrap_or_else(|| t::consent::checks_setup_job_why_default(&job_title(spec)))
}

fn checks_network_word(loaded: &config::Loaded, sets: &[(String, String)]) -> &'static str {
    let mut any_net = false;
    let mut any_loopback = false;
    for (name, _) in sets {
        if let Ok((set, _)) = find(loaded, name) {
            any_net |= set.network;
            any_loopback |= set.loopback;
        }
    }
    if any_net {
        t::consent::checks_network_on()
    } else if any_loopback {
        t::consent::checks_network_loopback()
    } else {
        t::consent::checks_network_off()
    }
}

fn checks_why(loaded: &config::Loaded, missing: &Missing, write: Option<&WriteSpec>) -> String {
    let sets: Vec<String> = missing.sets.iter().map(|(name, _)| name.clone()).collect();
    let set_list = if sets.is_empty() {
        t::consent::checks_none().to_string()
    } else {
        sets.join(", ")
    };
    let network = checks_network_word(loaded, &missing.sets);
    let mut out = t::consent::checks_setup_part_checks_why(&set_list, network);
    if write.is_some() {
        out.push(' ');
        out.push_str(&t::consent::checks_setup_part_checks_write(CONFIG_PATH));
    }
    out
}

fn checks_part_hash(write: Option<&WriteSpec>, sets: &[Value], missing: &Missing) -> String {
    let file_sha = write.map(|spec| spec.sha256.as_str());
    config::sha256_hex(
        json!({
            "file": file_sha,
            "sets": sets,
            "gate": missing.gate,
            "hook": missing.hook,
        })
        .to_string()
        .as_bytes(),
    )
}

impl ChecksAsks {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn setup_parts_request(
        &self,
        caller: &Caller,
        args: &Value,
        root: &Path,
        loaded: &config::Loaded,
        write: Option<WriteSpec>,
        worktree_missing: bool,
    ) -> Result<Value, ApiError> {
        let filter = parse_parts_filter(args)?;
        let no_jobs = args.get("noJobs").and_then(Value::as_bool) == Some(true);
        let retries = retries_of(args)?;
        let warm = warm_of(args)?;
        let project = root.display().to_string();
        let mut missing = self.missing(root, loaded, retries, warm)?;
        if write.is_some() {
            missing.sets = loaded
                .sets
                .iter()
                .filter_map(|entry| entry.as_ref().ok())
                .filter(|(set, _)| set.name != NIGHTLY)
                .map(|(set, hash)| (set.name.clone(), hash.clone()))
                .collect();
        }
        let want_checks = filter
            .as_ref()
            .is_none_or(|wanted| wanted.contains(CHECKS_PART));
        let include_checks = want_checks && (write.is_some() || !missing.is_empty());

        let mut parts = Vec::new();
        let mut facts = Vec::new();
        let mut apply_args = json!({"path": project});
        let mut change = json!({"action": "setup_parts", "project": project});
        let mut request =
            json!({"op": ops::CHECKS_SETUP_REQUEST, "project": project, "withParts": true});

        if include_checks {
            let super::setup::SetupFacts {
                facts: check_facts,
                shown_sets,
                sets,
            } = super::setup::setup_facts(root, &project, loaded, &missing, write.as_ref())?;
            facts.extend(check_facts);
            let hash = checks_part_hash(write.as_ref(), &sets, &missing);
            let mut part = json!({
                "id": CHECKS_PART,
                "kind": CHECKS_PART,
                "title": t::consent::checks_setup_part_checks(),
                "why": checks_why(loaded, &missing, write.as_ref()),
                "size": Value::Null,
                "ticked": true,
                "hash": hash,
                "sets": sets,
                "gate": missing.gate,
                "hook": missing.hook,
            });
            if let Some(spec) = &write {
                part["fileSha256"] = json!(spec.sha256);
            }
            parts.push(part);

            apply_args["sets"] = json!(sets);
            apply_args["gate"] = missing.gate.clone().unwrap_or(Value::Null);
            apply_args["hook"] = json!(missing.hook);
            request["sets"] = json!(sets);
            request["gate"] = missing.gate.clone().unwrap_or(Value::Null);
            request["hook"] = json!(missing.hook);
            change["sets"] = json!(shown_sets);
            change["gate"] = missing.gate.clone().unwrap_or(Value::Null);
            change["hook"] = json!(missing.hook);
            if let Some(spec) = &write {
                let meta = json!({
                    "path": CONFIG_PATH,
                    "sha256": spec.sha256,
                    "source": spec.source,
                    "stackHash": spec.stack_hash,
                    "dirStamp": spec.dir_stamp,
                });
                apply_args["file"] = json!({
                    "content": spec.content,
                    "sha256": spec.sha256,
                    "source": spec.source,
                    "stackHash": spec.stack_hash,
                    "dirStamp": spec.dir_stamp,
                });
                apply_args["run"] = json!(true);
                request["writeFile"] = json!({"path": CONFIG_PATH, "sha256": spec.sha256});
                change["writeFile"] = meta;
                change["run"] = json!(true);
            }
        }

        let mut job_meta = Vec::new();
        if !no_jobs {
            let now = (self.checks.clock)();
            let existing: BTreeMap<String, _> = self
                .checks
                .upgrades
                .jobs
                .as_ref()
                .map(|store| {
                    store
                        .rows(Some(&project))
                        .into_iter()
                        .map(|row| (row.job.clone(), row))
                        .collect()
                })
                .unwrap_or_default();
            let queued = self
                .checks
                .upgrades
                .setup_queue
                .as_ref()
                .map(|q| q.queued_jobs(&project))
                .unwrap_or_default();
            let card = self.checks.base_card(root);
            let map = crate::checks_mistakes::map_of(&project);
            let mut ticked_small = 0usize;
            for spec in fitting(&card) {
                let id = job_part_id(&spec.id);
                if filter.as_ref().is_some_and(|wanted| !wanted.contains(&id)) {
                    continue;
                }
                if queued.contains(&spec.id) {
                    continue;
                }
                if existing
                    .get(&spec.id)
                    .is_some_and(|row| job_taken(row, now))
                {
                    continue;
                }
                if job_meta.len() >= MAX_JOBS {
                    break;
                }
                let packages = packages_for(spec, &card);
                let text = brief(spec, &project, &packages, map.as_deref());
                let hash = config::sha256_hex(text.as_bytes());
                let ticked = if spec.size == "S" && ticked_small < MAX_TICKED_SMALL {
                    ticked_small += 1;
                    true
                } else {
                    false
                };
                parts.push(json!({
                    "id": id,
                    "kind": "job",
                    "job": spec.id,
                    "item": spec.item,
                    "title": job_title(spec),
                    "why": job_why(spec),
                    "size": spec.size,
                    "ticked": ticked,
                    "rev": VERSION,
                    "hash": hash,
                    "packages": packages,
                    "itemState": item_state(spec, &card),
                }));
                job_meta.push(json!({
                    "id": id,
                    "job": spec.id,
                    "rev": VERSION,
                    "hash": hash,
                    "size": spec.size,
                    "ticked": ticked,
                }));
            }
        }

        if parts.is_empty() {
            if worktree_missing {
                return Err(bad(WORKTREE_NO_FILE).with_reason("worktree_missing_file"));
            }
            return Err(bad(SET_UP).with_reason("already_set_up"));
        }
        if !job_meta.is_empty() {
            facts.push(fact("consent-checks-setup-jobs-note", json!({})));
            change["jobs"] = json!(job_meta);
            let apply_jobs: Vec<Value> = job_meta
                .iter()
                .map(
                    |j| json!({"id": j["id"], "job": j["job"], "rev": j["rev"], "hash": j["hash"]}),
                )
                .collect();
            apply_args["jobs"] = json!(apply_jobs);
            request["jobs"] = json!(apply_jobs);
        }
        change["apply"] = json!({"op": ops::CHECKS_SETUP_APPLY, "args": apply_args});
        let (reason, expires_in_ms, key) = options(args);
        if !dry_run(args) {
            if let Some(key) = key.as_deref().filter(|k| !k.is_empty()) {
                match self.consent.earlier(caller, CHECKS_SETUP, key)? {
                    Some(first) if first.request == request => {
                        return Ok(shown(&self.consent, &first))
                    }
                    Some(_) => return Err(bad(KEY_REUSED).with_reason("key_reused")),
                    None => {}
                }
            }
        }
        let opening = Opening {
            parts: Some(json!(parts)),
            kind: CHECKS_SETUP,
            target: format!("{project}#setup"),
            request,
            change,
            facts: Value::Array(facts),
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if dry_run(args) {
            let would = self.consent.would(&opening)?;
            return Ok(json!({
                "dryRun": true,
                "op": ops::CHECKS_SETUP_REQUEST,
                "would": "ask",
                "change": opening.change,
                "parts": opening.parts,
                "request": would,
                "error": null,
            }));
        }
        let opened = self.consent.open(caller, opening)?;
        Ok(shown(&self.consent, opened.row()))
    }

    pub(super) fn setup_parts_apply(
        &self,
        caller: &Caller,
        stored: &Consent,
        args: &Value,
    ) -> Result<Value, ApiError> {
        ConsentOps::app_only(caller)?;
        let mut given = args.as_object().cloned().unwrap_or_default();
        given.remove("consentId");
        let named = given.remove("parts");
        if stored.change["action"] != "setup_parts"
            || stored.change["apply"]
                != json!({"op": ops::CHECKS_SETUP_APPLY, "args": Value::Object(given.clone())})
        {
            return Err(forbidden(
                "That request is for something else.",
                "needs_consent",
            ));
        }
        let row = self.consent.take_for_app_keeping(
            caller,
            &stored.id,
            CHECKS_SETUP,
            Some(&stored.target),
            named.as_ref(),
        )?;
        let names: Vec<String> = named
            .as_ref()
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let kept = match ConsentOps::kept_parts(&row, &names) {
            Ok(kept) => kept,
            Err(err) => {
                self.consent.withdraw_use(&row);
                return Err(err);
            }
        };
        let project = row.change["project"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let root = Path::new(&project);
        let offered: BTreeMap<String, Value> = row
            .parts
            .as_ref()
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|part| Some((part["id"].as_str()?.to_string(), part.clone())))
            .collect();

        let mut results = Vec::new();
        let mut extra = serde_json::Map::new();
        let mut to_queue = Vec::new();
        let mut job_part_ids: BTreeMap<String, String> = BTreeMap::new();
        let card = self.checks.base_card(root);
        let map = crate::checks_mistakes::map_of(&project);
        let now = (self.checks.clock)();

        for id in kept {
            if id == CHECKS_PART {
                if let Err(why) = self.setup_fits(&row) {
                    results.push(json!({
                        "id": CHECKS_PART,
                        "state": "skipped",
                        "reason": "stale",
                        "error": why,
                    }));
                    continue;
                }
                match self.setup_apply(caller, &Value::Object(given.clone())) {
                    Ok(reply) if reply["done"] == json!(true) => {
                        for key in ["gateOn", "pendingGate", "failedStep", "firstLines", "steps"] {
                            if let Some(v) = reply.get(key) {
                                extra.insert(key.to_string(), v.clone());
                            }
                        }
                        results.push(json!({
                            "id": CHECKS_PART,
                            "state": "done",
                        }));
                    }
                    Ok(reply) => {
                        let err = setup_failed(&reply);
                        let reason = err
                            .data
                            .as_ref()
                            .and_then(|d| d.get("reason"))
                            .and_then(Value::as_str);
                        results.push(json!({
                            "id": CHECKS_PART,
                            "state": "failed",
                            "reason": reason,
                            "error": err.message,
                            "steps": reply["steps"],
                        }));
                    }
                    Err(err) => {
                        results.push(json!({
                            "id": CHECKS_PART,
                            "state": "failed",
                            "error": err.message,
                        }));
                    }
                }
                continue;
            }
            let Some(part) = offered.get(&id) else {
                continue;
            };
            let Some(job_id) = part["job"].as_str() else {
                continue;
            };
            let rev = part["rev"].as_u64().unwrap_or(0) as u32;
            let expected_hash = part["hash"].as_str().unwrap_or_default();
            let Some(spec) = job(job_id) else {
                results.push(json!({
                    "id": id,
                    "job": job_id,
                    "state": "skipped",
                    "reason": "stale",
                    "error": "that job is no longer in the catalogue",
                }));
                continue;
            };
            if rev != VERSION {
                results.push(json!({
                    "id": id,
                    "job": job_id,
                    "state": "skipped",
                    "reason": "stale",
                    "error": "that job changed since the card was shown",
                }));
                continue;
            }
            if !notchling_work::checks::upgrades::fits(spec, &card) {
                results.push(json!({
                    "id": id,
                    "job": job_id,
                    "state": "skipped",
                    "reason": "stale",
                    "error": "that job no longer fits the project",
                }));
                continue;
            }
            let already_taken = self
                .checks
                .upgrades
                .jobs
                .as_ref()
                .and_then(|store| store.get(&project, &spec.id))
                .is_some_and(|r| job_taken(&r, now));
            let already_queued = self
                .checks
                .upgrades
                .setup_queue
                .as_ref()
                .is_some_and(|q| q.queued_jobs(&project).contains(&spec.id));
            if already_taken || already_queued {
                results.push(json!({
                    "id": id,
                    "job": job_id,
                    "state": "skipped",
                    "reason": "stale",
                    "error": "that job is already running, asked, queued or done",
                }));
                continue;
            }
            let packages = packages_for(spec, &card);
            let text = brief(spec, &project, &packages, map.as_deref());
            let fresh_hash = config::sha256_hex(text.as_bytes());
            if fresh_hash != expected_hash {
                results.push(json!({
                    "id": id,
                    "job": job_id,
                    "state": "skipped",
                    "reason": "stale",
                    "error": "the job brief changed since the card was shown",
                }));
                continue;
            }
            job_part_ids.insert(spec.id.clone(), id);
            to_queue.push((spec.id.clone(), rev, fresh_hash));
        }

        if !to_queue.is_empty() {
            if let Some(queue) = self.checks.upgrades.setup_queue.as_ref() {
                match queue.enqueue(&project, to_queue.clone(), now) {
                    Ok(added) => {
                        let outcomes = self.checks.pump_setup_queue(&project);
                        let mut settled = BTreeSet::new();
                        for outcome in outcomes {
                            settled.insert(outcome.job.clone());
                            let part_id = job_part_ids
                                .get(&outcome.job)
                                .cloned()
                                .unwrap_or_else(|| job_part_id(&outcome.job));
                            let mut entry = json!({
                                "id": part_id,
                                "job": outcome.job,
                                "state": outcome.state,
                            });
                            if let Some(reason) = outcome.reason {
                                entry["reason"] = json!(reason);
                            }
                            if let Some(err) = outcome.error {
                                entry["error"] = json!(err);
                            }
                            results.push(entry);
                        }
                        for job_id in added {
                            if settled.contains(&job_id) {
                                continue;
                            }
                            let part_id = job_part_ids
                                .get(&job_id)
                                .cloned()
                                .unwrap_or_else(|| job_part_id(&job_id));
                            results.push(json!({
                                "id": part_id,
                                "job": job_id,
                                "state": "queued",
                            }));
                        }
                    }
                    Err(err) => {
                        for (job_id, _, _) in to_queue {
                            let part_id = job_part_ids
                                .get(&job_id)
                                .cloned()
                                .unwrap_or_else(|| job_part_id(&job_id));
                            results.push(json!({
                                "id": part_id,
                                "job": job_id,
                                "state": "failed",
                                "error": err,
                            }));
                        }
                    }
                }
            } else {
                for (job_id, _, _) in to_queue {
                    let part_id = job_part_ids
                        .get(&job_id)
                        .cloned()
                        .unwrap_or_else(|| job_part_id(&job_id));
                    results.push(json!({
                        "id": part_id,
                        "job": job_id,
                        "state": "failed",
                        "error": t::settings::checks_upgrades_no_data(),
                    }));
                }
            }
        }

        let mut out = json!({
            "project": project,
            "done": true,
            "parts": results,
        });
        if let Some(map) = out.as_object_mut() {
            for (k, v) in extra {
                map.insert(k, v);
            }
        }
        let note = json!({
            "action": "setup_parts",
            "project": project,
            "done": true,
            "parts": out["parts"],
        });
        self.consent.finish_use(&row, Ok(note));
        Ok(out)
    }
}
