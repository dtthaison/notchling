use crate::bots_ops::BotsOps;
use crate::op_group::OpGroup;
use crate::outputs_ops::OutputsOps;
use crate::work_ops::title_for;
use notchling_engine::bots::{State, WorkItem};
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::bridge::wire::BridgeFailure;
use notchling_local_api::{ops, ApiError, ErrorCode};
use serde_json::{json, Value};
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const TEXT_CAP: usize = 2000;
const SHORT_CAP: usize = 300;
const OUTPUT_CAP: usize = 60_000;
const STOP_MAX: usize = 200;
const FINISHED: [&str; 2] = ["done", "closed"];
const NO_BOTS: &str = "This Mac has no bots.";
const NO_POSTER: &str = "Posting is not set up on this Mac.";
const EDIT_USAGE: &str = "bots.verdictEdit takes {\"itemId\": text, \"text\": text}";
const PR_HOST: &str = "https://github.com/";
const WEEK_ROWS: [&str; 3] = ["building", "review", "parked"];

pub struct WorkBridge {
    bots: OnceLock<Arc<BotsOps>>,
    outputs: OnceLock<Arc<OutputsOps>>,
    personal: OnceLock<Arc<crate::bots_personal_ops::PersonalOps>>,
    poster: OnceLock<Arc<crate::bots_verify::post::Poster>>,
}

fn fail(e: ApiError) -> BridgeFailure {
    match e.code {
        ErrorCode::Internal => BridgeFailure::internal(e.message),
        _ => BridgeFailure::invalid(e.message),
    }
}

fn invisible(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}'
        | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}' | '\u{E0000}'..='\u{E007F}')
}

pub(crate) fn scrub(text: &str, cap: usize) -> String {
    text.chars()
        .filter(|c| *c == '\n' || !(c.is_control() || invisible(*c)))
        .take(cap)
        .collect()
}

fn tidy(value: &Value, text_cap: usize) -> Value {
    match value {
        Value::String(text) => Value::String(scrub(text, text_cap)),
        Value::Array(list) => Value::Array(list.iter().map(|v| tidy(v, text_cap)).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, v)| {
                    let cap = if k == "text" { text_cap } else { SHORT_CAP };
                    (k.clone(), tidy(v, cap))
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

fn hidden(item: &WorkItem) -> bool {
    item.state == State::Proposed && item.origin == "agent" && item.issue.is_none()
}

fn text<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
}

fn copy(from: &Value, to: &mut Value, pairs: &[(&str, &str)]) {
    for (source, target) in pairs {
        if let Some(value) = from.get(*source).filter(|v| !v.is_null()) {
            to[*target] = value.clone();
        }
    }
}

fn parked_until(rows: &[Value]) -> Option<i64> {
    rows.iter()
        .filter(|row| row["shown"] == "parked")
        .filter_map(|row| row["untilMs"].as_i64())
        .filter(|until| *until > 0)
        .min()
}

impl WorkBridge {
    pub fn new() -> Arc<WorkBridge> {
        Arc::new(WorkBridge {
            bots: OnceLock::new(),
            outputs: OnceLock::new(),
            personal: OnceLock::new(),
            poster: OnceLock::new(),
        })
    }

    pub fn bind_bots(&self, bots: Arc<BotsOps>) {
        let _ = self.bots.set(bots);
    }

    pub fn bind_outputs(&self, outputs: Arc<OutputsOps>) {
        let _ = self.outputs.set(outputs);
    }

    pub fn bind_personal(&self, personal: Arc<crate::bots_personal_ops::PersonalOps>) {
        let _ = self.personal.set(personal);
    }

    pub fn bind_poster(&self, poster: Arc<crate::bots_verify::post::Poster>) {
        let _ = self.poster.set(poster);
    }

    fn verdict_edit(&self, args: &Value) -> Result<Value, BridgeFailure> {
        let poster = self
            .poster
            .get()
            .ok_or_else(|| BridgeFailure::invalid(NO_POSTER))?;
        let item = text(args, "itemId").ok_or_else(|| BridgeFailure::invalid(EDIT_USAGE))?;
        let words = args
            .get("text")
            .and_then(Value::as_str)
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| BridgeFailure::invalid(EDIT_USAGE))?;
        poster
            .edit_item(item, words)
            .map_err(|why| fail(crate::bots_verify_ops::posts::post_refusal(why)))?;
        Ok(json!({"ok": true}))
    }

    pub fn bot_badges(&self) -> Vec<(std::path::PathBuf, Value)> {
        self.personal.get().map(|p| p.badges()).unwrap_or_default()
    }

    pub fn call(&self, op: &str, args: Value) -> Result<Value, BridgeFailure> {
        if op == "bots.verdictEdit" {
            return self.verdict_edit(&args);
        }
        if op.starts_with("bots.") || op.starts_with("media.") {
            return crate::bridge_bots::call(self.personal.get().map(|p| p.as_ref()), op, &args);
        }
        let bots = self
            .bots
            .get()
            .ok_or_else(|| BridgeFailure::invalid(NO_BOTS))?;
        match op {
            "work.list" => self.list(bots, &args),
            "work.get" => self.get(bots, &args),
            "work.proof" => self.proof(bots, &args),
            "work.steer" => self.steer(bots, &args),
            "work.decide" => self.decide(bots, &args),
            "work.stop" => self.stop(bots, &args),
            "work.outputs" => self.outputs_of(&args),
            "output.get" => self.output_text(&args),
            other => Err(BridgeFailure::invalid(format!("No such op \"{other}\"."))),
        }
    }

    fn run(&self, group: &dyn OpGroup, op: &str, args: Value) -> Result<Value, BridgeFailure> {
        group
            .call(&crate::bridge_backend::bridge_caller(), op, &args)
            .map_err(fail)
    }

    fn lookup(&self, bots: &BotsOps, id: &str) -> Option<WorkItem> {
        bots.store.get_item(id).ok().flatten()
    }

    fn safe_item(&self, bots: &BotsOps, raw: &Value) -> Value {
        let mut item = raw.clone();
        let found = raw["id"].as_str().and_then(|id| self.lookup(bots, id));
        let hide = match &found {
            Some(row) => hidden(row),
            None => {
                raw["state"] == "proposed"
                    && raw["origin"] == "agent"
                    && raw["links"].get("issue").is_none()
            }
        };
        if hide {
            item["title"] = json!(found
                .as_ref()
                .map(|row| title_for(row, false))
                .unwrap_or_else(|| "A proposed change".to_string()));
            if let Some(map) = item.as_object_mut() {
                map.remove("detail");
            }
        }
        tidy(&item, TEXT_CAP)
    }

    fn list(&self, bots: &Arc<BotsOps>, args: &Value) -> Result<Value, BridgeFailure> {
        let states: Vec<&str> = args
            .get("states")
            .and_then(Value::as_array)
            .map(|list| list.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let mut ask = json!({});
        copy(
            args,
            &mut ask,
            &[
                ("project", "project"),
                ("before", "before"),
                ("limit", "limit"),
            ],
        );
        if let [only] = states.as_slice() {
            ask["state"] = json!(only);
        }
        let reply = self.run(bots.as_ref(), ops::WORK_LIST, ask)?;
        let raw = reply["items"].as_array().cloned().unwrap_or_default();
        let waiting = raw
            .iter()
            .filter(|i| i["shown"] == "waiting_for_you")
            .count();
        let items: Vec<Value> = raw
            .iter()
            .filter(|i| {
                states.len() < 2
                    || states
                        .iter()
                        .any(|s| i["shown"].as_str() == Some(s) || i["state"].as_str() == Some(s))
            })
            .map(|i| self.safe_item(bots, i))
            .collect();
        let mut bots_state = json!({"enabled": bots.switch.is_on(), "waiting": waiting});
        if let Some(until) = parked_until(&raw) {
            bots_state["parkedUntil"] = json!(until);
        }
        if let Some(share) = self.week_share(bots, &raw) {
            bots_state["weekShare"] = json!(share);
        }
        let mut out = json!({"items": items, "bots": bots_state});
        copy(&reply, &mut out, &[("next", "next")]);
        Ok(tidy(&out, TEXT_CAP))
    }

    fn get(&self, bots: &Arc<BotsOps>, args: &Value) -> Result<Value, BridgeFailure> {
        let id =
            text(args, "itemId").ok_or_else(|| BridgeFailure::invalid("Missing \"itemId\"."))?;
        let mut ask = json!({"id": id});
        copy(args, &mut ask, &[("after", "after"), ("limit", "limit")]);
        let reply = self.run(bots.as_ref(), ops::WORK_GET, ask)?;
        let found = self.lookup(bots, id);
        let hide = found.as_ref().is_none_or(hidden);
        let mut item = reply.clone();
        if let Some(map) = item.as_object_mut() {
            for key in [
                "taskList", "notes", "events", "hasMore", "lease", "session", "question", "choices",
            ] {
                map.remove(key);
            }
        }
        let notes: Vec<Value> = reply["notes"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|note| {
                let kind = note["kind"].as_str().unwrap_or_default();
                let mut note = note.clone();
                if kind == "steer" || (hide && (kind == "why" || kind == "where")) {
                    note["text"] = Value::Null;
                }
                if let Some(map) = note.as_object_mut() {
                    if let Some(bot) = map.remove("for") {
                        map.insert("forBot".into(), bot);
                    }
                }
                note
            })
            .collect();
        let mut shown = self.safe_item(bots, &item);
        self.build_facts(bots, id, &mut shown);
        let out = json!({
            "item": shown,
            "tasks": reply["taskList"],
            "events": reply["events"],
            "notes": notes,
            "hasMore": reply["hasMore"].as_bool().unwrap_or(false),
        });
        Ok(tidy(&out, TEXT_CAP))
    }

    fn week_share(&self, bots: &BotsOps, rows: &[Value]) -> Option<f64> {
        rows.iter()
            .filter(|row| {
                row["shown"]
                    .as_str()
                    .is_some_and(|shown| WEEK_ROWS.contains(&shown))
            })
            .filter_map(|row| row["id"].as_str())
            .filter_map(|id| bots.store.build_state(id).ok()?.week_share)
            .filter(|share| share.is_finite())
            .map(|share| share.clamp(0.0, 1.0))
            .reduce(f64::max)
    }

    fn build_facts(&self, bots: &BotsOps, id: &str, item: &mut Value) {
        let Some(progress) = item.get_mut("progress") else {
            return;
        };
        if !progress.is_object() {
            if let Some(map) = item.as_object_mut() {
                map.remove("progress");
            }
            return;
        }
        let pr_ok = progress["pr"]["url"]
            .as_str()
            .is_some_and(|url| url.starts_with(PR_HOST));
        if !pr_ok {
            if let Some(map) = progress.as_object_mut() {
                map.remove("pr");
            }
        }
        let pr = progress.get("pr").cloned();
        let checks = progress.get("checks").cloned();
        if let Some(pr) = pr {
            item["pr"] = pr;
        }
        if let Some(checks) = checks {
            item["checks"] = checks;
        }
        item["proofReady"] = json!(matches!(bots.saved_proof(id), Ok(Some(_))));
    }

    fn proof(&self, bots: &Arc<BotsOps>, args: &Value) -> Result<Value, BridgeFailure> {
        let id =
            text(args, "itemId").ok_or_else(|| BridgeFailure::invalid("Missing \"itemId\"."))?;
        let reply = self.run(bots.as_ref(), ops::WORK_PROOF, json!({"id": id}))?;
        Ok(tidy(&json!({"proof": reply}), SHORT_CAP))
    }

    fn steer(&self, bots: &Arc<BotsOps>, args: &Value) -> Result<Value, BridgeFailure> {
        let id =
            text(args, "itemId").ok_or_else(|| BridgeFailure::invalid("Missing \"itemId\"."))?;
        let said = text(args, "text").ok_or_else(|| BridgeFailure::invalid("Missing \"text\"."))?;
        let key = text(args, "key").map(str::to_string).unwrap_or_else(|| {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let seed = sha256_hex(format!("{id}|{said}|{nanos}").as_bytes());
            format!("phone:{}", &seed[..16])
        });
        let mut ask = json!({"id": id, "text": said, "key": key});
        copy(args, &mut ask, &[("forBot", "for")]);
        let reply = self.run(bots.as_ref(), ops::WORK_STEER, ask)?;
        let mut out = json!({"noted": true});
        if let Some(n) = reply["note"].get("n") {
            out["n"] = n.clone();
        }
        Ok(out)
    }

    fn decide(&self, bots: &Arc<BotsOps>, args: &Value) -> Result<Value, BridgeFailure> {
        let id =
            text(args, "itemId").ok_or_else(|| BridgeFailure::invalid("Missing \"itemId\"."))?;
        let op = match text(args, "action") {
            Some("approve") => ops::WORK_APPROVE,
            Some("reject") => ops::WORK_REJECT,
            Some("park") => ops::WORK_PARK,
            Some("retry") => ops::WORK_RETRY,
            _ => return Err(BridgeFailure::invalid("The action is not valid.")),
        };
        let mut ask = json!({"id": id});
        copy(args, &mut ask, &[("key", "key")]);
        let reply = bots
            .work(
                &crate::bridge_backend::bridge_caller(),
                op,
                &ask,
                text(args, "device"),
            )
            .map_err(fail)?;
        let mut out =
            json!({"state": reply["shown"].as_str().or(reply["state"].as_str()).unwrap_or("")});
        copy(&reply, &mut out, &[("form", "formUrl")]);
        Ok(tidy(&out, SHORT_CAP))
    }

    fn stop(&self, bots: &Arc<BotsOps>, args: &Value) -> Result<Value, BridgeFailure> {
        if let Some(id) = text(args, "itemId") {
            self.run(bots.as_ref(), ops::WORK_STOP, json!({"id": id}))?;
            return Ok(json!({"stopped": 1}));
        }
        let mut ask = json!({"limit": STOP_MAX});
        copy(args, &mut ask, &[("project", "project")]);
        if ask.get("project").is_none() && args["all"] != true {
            return Err(BridgeFailure::invalid("Name an item, a project or all."));
        }
        let listed = self.run(bots.as_ref(), ops::WORK_LIST, ask)?;
        let mut stopped = 0;
        for item in listed["items"].as_array().into_iter().flatten() {
            let open = !FINISHED.contains(&item["shown"].as_str().unwrap_or_default());
            if let (true, Some(id)) = (open, item["id"].as_str()) {
                if self
                    .run(bots.as_ref(), ops::WORK_STOP, json!({"id": id}))
                    .is_ok()
                {
                    stopped += 1;
                }
            }
        }
        Ok(json!({"stopped": stopped}))
    }

    fn outputs_of(&self, args: &Value) -> Result<Value, BridgeFailure> {
        let keep = self
            .outputs
            .get()
            .ok_or_else(|| BridgeFailure::invalid(NO_BOTS))?;
        let reply = if let Some(id) = text(args, "itemId") {
            let mut ask = json!({"id": id});
            copy(args, &mut ask, &[("before", "before")]);
            self.run(keep.as_ref(), ops::WORK_OUTPUTS, ask)?
        } else {
            let mut ask = json!({});
            copy(
                args,
                &mut ask,
                &[("project", "project"), ("bot", "bot"), ("before", "before")],
            );
            self.run(keep.as_ref(), ops::OUTPUTS_LIST, ask)?
        };
        let outputs: Vec<Value> = reply["outputs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|o| o["removed"] != true)
            .cloned()
            .collect();
        let out =
            json!({"outputs": outputs, "hasMore": reply["hasMore"].as_bool().unwrap_or(false)});
        Ok(tidy(&out, SHORT_CAP))
    }

    fn output_text(&self, args: &Value) -> Result<Value, BridgeFailure> {
        let keep = self
            .outputs
            .get()
            .ok_or_else(|| BridgeFailure::invalid(NO_BOTS))?;
        let id = text(args, "outputId")
            .ok_or_else(|| BridgeFailure::invalid("Missing \"outputId\"."))?;
        let reply = self.run(
            keep.as_ref(),
            ops::OUTPUTS_GET,
            json!({"id": id, "maxBytes": OUTPUT_CAP}),
        )?;
        if reply["output"]["trust"] == "outside" {
            return Err(BridgeFailure::invalid(
                "That output holds outside data. Open it on the Mac.",
            ));
        }
        let mut out = json!({
            "text": reply["text"],
            "truncated": reply["truncated"].as_bool().unwrap_or(false),
            "output": reply["output"],
        });
        if let Some(map) = out["output"].as_object_mut() {
            map.remove("removed");
            map.remove("removedMs");
            map.remove("masked");
        }
        Ok(tidy(&out, OUTPUT_CAP))
    }
}

#[cfg(test)]
#[path = "bridge_work_tests.rs"]
mod tests;
