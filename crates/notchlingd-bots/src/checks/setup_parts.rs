use super::setup::{retries_of, warm_of, Missing, WriteSpec, NIGHTLY, SET_UP, WORKTREE_NO_FILE};
use super::setup_noted::Busy;
use super::{bad, setup_failed, ChecksAsks, KEY_REUSED};
use crate::checks_gate::GATE_SET;
use crate::checks_lessons::{off_error, with_was};
use crate::checks_sets::find;
use crate::checks_upgrades::job_taken;
use crate::consent_ops::{options, retry_of, ConsentOps, Failure, Opening};
use crate::setup_cards::{dry_run, fact, forbidden, shown};
use notchling_engine::consent::{Consent, CHECKS_SETUP};
use notchling_local_api::{ops, ApiError, Caller, ErrorCode, Tier};
use notchling_locale as t;
use notchling_work::bots::verify::plain;
use notchling_work::checks::card;
use notchling_work::checks::config::{self, CONFIG_PATH};
use notchling_work::checks::item_title;
use notchling_work::checks::model::Stack;
use notchling_work::checks::upgrades::{
    brief, fitting, item_state, job, packages_for, stack_of, startable, Job, JobState, Row,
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

fn not_added(id: &str, row: Option<&Row>, queued: bool) -> ApiError {
    let why = match row {
        _ if queued => Some(t::settings::checks_upgrades_busy().to_string()),
        Some(row) if row.busy() => Some(t::settings::checks_upgrades_busy().to_string()),
        Some(row) if row.state == JobState::Asked => {
            Some(t::settings::checks_upgrades_open().to_string())
        }
        Some(row) => startable(row).err(),
        None => None,
    };
    bad(&why.unwrap_or_else(|| t::settings::checks_upgrades_no_fit(id))).with_reason("not_added")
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

fn stack_label(stack: Stack) -> &'static str {
    match stack {
        Stack::Rust => t::consent::checks_stack_rust(),
        Stack::TypeScript => t::consent::checks_stack_typescript(),
        Stack::Python => t::consent::checks_stack_python(),
        Stack::Go => t::consent::checks_stack_go(),
        Stack::Dart => t::consent::checks_stack_dart(),
        Stack::Swift => t::consent::checks_stack_swift(),
        Stack::C => t::consent::checks_stack_c(),
    }
}

pub(crate) fn job_title(spec: &Job) -> String {
    let key = format!("consent-checks-setup-job-title-{}", spec.item);
    let base = t::lookup(&key)
        .map(|text| text.get().to_string())
        .or_else(|| item_title(&spec.item).map(str::to_string))
        .unwrap_or_else(|| spec.id.clone());
    match stack_of(spec) {
        Some(Some(stack)) => t::consent::checks_setup_job_title_stack(&base, stack_label(stack)),
        _ => base,
    }
}

pub(crate) fn job_why(spec: &Job) -> String {
    let key = format!("consent-checks-setup-job-why-{}", spec.item);
    t::lookup(&key)
        .map(|text| text.get().to_string())
        .unwrap_or_else(|| t::consent::checks_setup_job_why_default(&job_title(spec)))
}

fn clean_set_name(name: &str) -> String {
    plain(name, card::SET)
}

fn checks_network_word(loaded: &config::Loaded, sets: &[&str]) -> &'static str {
    let mut any_net = false;
    let mut any_loopback = false;
    for name in sets {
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
    let mut out = if missing.gate.is_some() {
        let network = checks_network_word(loaded, &[GATE_SET]);
        let mut line = t::consent::checks_setup_part_checks_why(&clean_set_name(GATE_SET), network);
        let others: Vec<String> = missing
            .sets
            .iter()
            .map(|(name, _)| name.as_str())
            .filter(|name| *name != GATE_SET)
            .map(|name| {
                t::consent::checks_setup_part_checks_also_set(
                    &clean_set_name(name),
                    checks_network_word(loaded, &[name]),
                )
            })
            .collect();
        if !others.is_empty() {
            line.push(' ');
            line.push_str(&t::consent::checks_setup_part_checks_also(
                &others.join(", "),
            ));
        }
        line
    } else if !missing.sets.is_empty() {
        let names: Vec<&str> = missing.sets.iter().map(|(name, _)| name.as_str()).collect();
        let cleaned: Vec<String> = names.iter().map(|name| clean_set_name(name)).collect();
        let network = checks_network_word(loaded, &names);
        t::consent::checks_setup_part_checks_approve(&cleaned.join(", "), network)
    } else {
        t::consent::checks_setup_part_checks_hook().to_string()
    };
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
        let first = args["lesson"].as_str().filter(|_| caller.tier == Tier::App);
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
        if filter.is_some() || no_jobs {
            change["narrowed"] = json!(true);
        }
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
        let mut unread = None;
        let wants_jobs = !no_jobs
            && filter
                .as_ref()
                .is_none_or(|wanted| wanted.iter().any(|id| id != CHECKS_PART));
        if wants_jobs {
            let now = (self.checks.clock)();
            let existing: BTreeMap<String, _> = match &self.checks.upgrades.jobs {
                Some(store) => store.read(Some(&project)).map_err(ApiError::internal)?,
                None => Vec::new(),
            }
            .into_iter()
            .map(|row| (row.job.clone(), row))
            .collect();
            let queued = match self.checks.upgrades.setup_queue.as_ref() {
                Some(q) => q.queued_jobs(&project).map_err(ApiError::internal)?,
                None => BTreeSet::new(),
            };
            let offs = self.checks.lesson_offs(&project);
            let offs = offs.map_err(ApiError::internal)?;
            let off = |spec: &Job| offs.iter().find(|o| o.lesson == spec.id && o.holds(spec));
            let named = filter.iter().flatten();
            let named = named.filter_map(|id| job(id.strip_prefix(JOB_PART_PREFIX)?));
            let named = named.chain(first.and_then(job));
            if let Some(refused) = named.into_iter().find_map(|s| Some(off_error(s, off(s)?))) {
                return Err(refused);
            }
            let card = self.checks.base_card(root);
            unread = card.as_ref().err().cloned();
            let map = crate::checks_mistakes::map_of(&project);
            let mut ticked_small = 0usize;
            let is_first = |spec: &Job| first == Some(spec.id.as_str());
            let mut offers: Vec<_> = card
                .iter()
                .flat_map(|card| fitting(card).into_iter().map(move |spec| (card, spec)))
                .collect();
            offers.sort_by_key(|(_, spec)| !is_first(spec));
            for (card, spec) in offers {
                let id = job_part_id(&spec.id);
                if filter.as_ref().is_some_and(|wanted| !wanted.contains(&id)) {
                    continue;
                }
                if queued.contains(&spec.id) || off(spec).is_some() {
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
                let packages = packages_for(spec, card);
                let text = brief(spec, &project, &packages, map.as_deref());
                let hash = config::sha256_hex(text.as_bytes());
                let was = offs.iter().find(|off| off.lesson == spec.id);
                let small = spec.size == "S";
                let ticked =
                    is_first(spec) || (small && was.is_none() && ticked_small < MAX_TICKED_SMALL);
                ticked_small += usize::from(ticked && small);
                let at = match is_first(spec) {
                    true => 0,
                    false => parts.len(),
                };
                let part = json!({
                    "id": id,
                    "kind": "job",
                    "job": spec.id,
                    "item": spec.item,
                    "title": job_title(spec),
                    "why": with_was(job_why(spec), was),
                    "size": spec.size,
                    "ticked": ticked,
                    "rev": spec.rev,
                    "hash": hash,
                    "packages": packages,
                    "itemState": item_state(spec, card),
                });
                parts.insert(at, part);
                job_meta.push(json!({
                    "id": id,
                    "job": spec.id,
                    "rev": spec.rev,
                    "hash": hash,
                    "size": spec.size,
                    "ticked": ticked,
                }));
            }
            if let Some(id) = first.filter(|id| job_meta.iter().all(|meta| meta["job"] != *id)) {
                if let Some(why) = unread {
                    return Err(ApiError::internal(why));
                }
                return Err(not_added(id, existing.get(id), queued.contains(id)));
            }
        }

        if parts.is_empty() {
            if worktree_missing {
                return Err(bad(WORKTREE_NO_FILE).with_reason("worktree_missing_file"));
            }
            if let Some(why) = unread {
                return Err(ApiError::internal(why));
            }
            return Err(bad(SET_UP).with_reason("already_set_up"));
        }
        if unread.is_some() {
            facts.push(fact("consent-checks-setup-jobs-unread", json!({})));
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
        let of_project = stored.change["project"].as_str().unwrap_or_default();
        let _held = self.checks.hold_setup(of_project, Busy::Setup)?;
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
        self.checks.begin_noted(&row.id, &project);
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
                match self.setup_apply(caller, &Value::Object(given.clone()), &row.id) {
                    Ok(reply) if reply["done"] == json!(true) => {
                        for key in ["gateOn", "pendingGate", "failedStep", "firstLines", "steps"] {
                            if let Some(v) = reply.get(key) {
                                extra.insert(key.to_string(), v.clone());
                            }
                        }
                        if reply["pendingGate"] == json!(true) {
                            let failed = reply["failedStep"].as_str().unwrap_or("check");
                            let mut entry = json!({
                                "id": CHECKS_PART,
                                "state": "pending",
                                "reason": "pending_gate",
                                "pendingGate": true,
                                "error": format!("{failed} failed; the gate stays off until those sets pass"),
                            });
                            if let Some(step) = reply.get("failedStep") {
                                entry["failedStep"] = step.clone();
                            }
                            if let Some(lines) = reply.get("firstLines") {
                                entry["firstLines"] = lines.clone();
                            }
                            results.push(entry);
                        } else {
                            results.push(json!({
                                "id": CHECKS_PART,
                                "state": "done",
                            }));
                        }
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
            if rev != spec.rev {
                results.push(json!({
                    "id": id,
                    "job": job_id,
                    "state": "skipped",
                    "reason": "stale",
                    "error": "that job changed since the card was shown",
                }));
                continue;
            }
            match self.checks.lesson_off(&project, spec) {
                Ok(None) => {}
                Ok(Some(off)) => {
                    results.push(json!({
                        "id": id,
                        "job": job_id,
                        "state": "skipped",
                        "reason": "off",
                        "error": off_error(spec, &off).message,
                    }));
                    continue;
                }
                Err(why) => {
                    results.push(json!({
                        "id": id,
                        "job": job_id,
                        "state": "failed",
                        "error": why,
                    }));
                    continue;
                }
            }
            let card = match &card {
                Ok(card) => card,
                Err(why) => {
                    results.push(json!({
                        "id": id,
                        "job": job_id,
                        "state": "failed",
                        "error": why,
                    }));
                    continue;
                }
            };
            if !notchling_work::checks::upgrades::fits(spec, card) {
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
            let already_queued = match self.checks.upgrades.setup_queue.as_ref() {
                Some(q) => match q.queued_jobs(&project) {
                    Ok(set) => set.contains(&spec.id),
                    Err(err) => {
                        results.push(json!({
                            "id": id,
                            "job": job_id,
                            "state": "failed",
                            "error": err,
                        }));
                        continue;
                    }
                },
                None => false,
            };
            if already_taken || already_queued {
                results.push(json!({
                    "id": id,
                    "job": job_id,
                    "state": "skipped",
                    "reason": "already_taken",
                    "error": "that job is already running, asked, queued or done",
                }));
                continue;
            }
            let packages = packages_for(spec, card);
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
                match queue.enqueue(&project, &row.id, to_queue.clone(), now) {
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
                            let mut entry = json!({
                                "id": part_id,
                                "job": job_id,
                                "state": "queued",
                            });
                            if !self.checks.acting_on() {
                                entry["waitsFor"] = json!("sessions");
                            }
                            results.push(entry);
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

        let any_succeeded = results.iter().any(|p| {
            matches!(
                p["state"].as_str(),
                Some("done" | "started" | "queued" | "pending")
            )
        });
        let any_not_done = results
            .iter()
            .any(|p| matches!(p["state"].as_str(), Some("pending" | "skipped" | "failed")));
        if !any_succeeded {
            let summary = parts_summary(&results, &offered);
            self.consent
                .finish_use_failing(&row, Err(Failure::new("failed", summary.clone())));
            self.checks.note_setup_end(&row.id);
            let mut err = ApiError::new(ErrorCode::Failed, summary)
                .with_reason("setup_failed")
                .with_field("parts", json!(results));
            for (k, v) in extra {
                err = err.with_field(&k, v);
            }
            return Err(err);
        }
        let mut out = json!({
            "project": project,
            "done": true,
            "partlyDone": any_not_done,
            "parts": results,
        });
        let mut note = json!({
            "action": "setup_parts",
            "project": project,
            "done": true,
            "partlyDone": any_not_done,
            "parts": out["parts"],
        });
        if let (Some(out_map), Some(note_map)) = (out.as_object_mut(), note.as_object_mut()) {
            for (k, v) in extra {
                note_map.insert(k.clone(), v.clone());
                out_map.insert(k, v);
            }
        }
        self.consent.finish_use(&row, Ok(note));
        self.checks.note_setup_end(&row.id);
        Ok(out)
    }
}

fn parts_summary(results: &[Value], offered: &BTreeMap<String, Value>) -> String {
    results
        .iter()
        .map(|p| {
            let id = p["id"].as_str().unwrap_or("?");
            let title = offered
                .get(id)
                .and_then(|part| part["title"].as_str())
                .filter(|t| !t.is_empty())
                .unwrap_or(id);
            let title = plain(title, 64);
            let state = p["state"].as_str().unwrap_or("?");
            let detail = p["error"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or_else(|| p["reason"].as_str().filter(|s| !s.is_empty()));
            match detail {
                Some(detail) => format!("{title}: {state} ({})", plain(detail, 120)),
                None => format!("{title}: {state}"),
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
}
