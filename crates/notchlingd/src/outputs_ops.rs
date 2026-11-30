use crate::bots_bind::run_holding;
use crate::bots_ops::{bad, need, refuse, store_error, text_of, BotsOps};
use crate::op_group::OpGroup;
use crate::outputs_path::{write_new, PathError};
use crate::vault_caller::{Processes, SystemProcesses};
use notchling_engine::bots::outputs::{
    parse_id, OutputError, OutputQuery, OutputRow, OutputStore, LIST_MAX,
};
use notchling_engine::bots::outputs_media::{Sips, Thumbnailer};
use notchling_local_api::{ops, ApiError, Caller, OpSpec, Tier};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

pub const INLINE_MAX: usize = 256 * 1024;
pub const DEFAULT_LIMIT: u32 = 50;
pub const RUN_CAP: u32 = 40;
pub const PIN_CAP_BYTES: u64 = 512 * 1024 * 1024;
pub const REMOVALS_PER_DAY: u32 = 10;
const PAGES: usize = 20;
const MAX_KINDS: usize = 8;
const KIND_CHARS: usize = 32;

const USAGE_ID: &str = "name the output with {\"id\": \"o-<number>\"}";
const OUTSIDE: &str =
    "That output came from outside. Only the app and a run of its own item may read it.";

pub struct OutputsOps {
    pub(crate) bots: Arc<BotsOps>,
    pub(crate) outputs: Arc<OutputStore>,
    pub(crate) thumbs: Arc<dyn Thumbnailer>,
}

pub(crate) fn output_error(e: OutputError) -> ApiError {
    match e {
        OutputError::Store(e) => store_error(e),
        OutputError::TooBig => bad("That output is too big.").with_reason("too_big"),
        OutputError::Kind => bad("That kind of output is not kept.").with_reason("bad_kind"),
        OutputError::NotText => bad("An output must be text.").with_reason("not_text"),
        OutputError::Shape => {
            bad("That output does not have the shape of its kind.").with_reason("bad_shape")
        }
        OutputError::Missing => bad("There is no such output.").with_reason("no_output"),
        OutputError::Io(_) => ApiError::internal("the output could not be stored"),
    }
}

pub(crate) fn path_error(e: PathError) -> ApiError {
    match e {
        PathError::Outside => {
            bad("That path is outside the folder of the run.").with_reason("bad_path")
        }
        PathError::Link => bad("That path goes through a link.").with_reason("bad_path"),
        PathError::NotFile => bad("That path is not a file.").with_reason("bad_path"),
        PathError::Missing => bad("There is no file at that path.").with_reason("no_file"),
        PathError::TooBig => bad("That file is too big.").with_reason("too_big"),
        PathError::Exists => refuse("A file is already there.", "exists"),
        PathError::Io => ApiError::internal("the file could not be read or written"),
    }
}

pub(crate) fn output_json(row: &OutputRow) -> Value {
    json!({
        "id": row.id(),
        "kind": row.kind,
        "name": row.name,
        "step": row.step,
        "mime": row.mime,
        "size": row.size,
        "run": row.run,
        "item": row.item,
        "bot": row.bot,
        "project": row.project,
        "trust": row.trust,
        "pinned": row.pinned,
        "masked": row.masked,
        "createdMs": row.created_ms,
        "removed": row.removed(),
        "removedMs": row.removed_ms,
        "durationMs": row.duration_ms,
        "width": row.width,
        "height": row.height,
        "preview": row.preview,
        "generated": row.generated,
        "checkId": row.check_id,
    })
}

impl BotsOps {
    pub(crate) fn lease_run(&self, caller: &Caller, item: &str) -> Option<String> {
        if caller.tier == Tier::App {
            return None;
        }
        let live = self.live.get()?;
        let identity = self.consent.who(caller);
        let system = SystemProcesses;
        let processes: &dyn Processes = match self.processes.get() {
            Some(p) => p.as_ref(),
            None => &system,
        };
        run_holding(
            live.as_ref(),
            processes,
            &self.store,
            &identity,
            caller.pid,
            item,
            self.now(),
        )
    }
}

fn id_of_cursor(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => n.as_i64().filter(|n| *n > 0),
        Value::String(text) => parse_id(text.trim()),
        _ => None,
    }
}

fn kinds_of(args: &Value) -> Result<Vec<String>, ApiError> {
    let Some(list) = args.get("kinds").filter(|k| !k.is_null()) else {
        return Ok(Vec::new());
    };
    let bad_kinds = || bad("kinds is a short list of kind names").with_reason("bad_value");
    let list = list.as_array().ok_or_else(bad_kinds)?;
    if list.len() > MAX_KINDS {
        return Err(bad_kinds());
    }
    list.iter()
        .map(|k| {
            k.as_str()
                .map(str::trim)
                .filter(|t| !t.is_empty() && t.chars().count() <= KIND_CHARS)
                .map(str::to_string)
                .ok_or_else(bad_kinds)
        })
        .collect()
}

fn limit_of(args: &Value) -> usize {
    args.get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(u64::from(DEFAULT_LIMIT))
        .clamp(1, u64::from(LIST_MAX)) as usize
}

impl OutputsOps {
    pub fn new(bots: Arc<BotsOps>, outputs: Arc<OutputStore>) -> Arc<OutputsOps> {
        OutputsOps::with_thumbnailer(bots, outputs, Arc::new(Sips))
    }

    pub fn with_thumbnailer(
        bots: Arc<BotsOps>,
        outputs: Arc<OutputStore>,
        thumbs: Arc<dyn Thumbnailer>,
    ) -> Arc<OutputsOps> {
        let group = Arc::new(OutputsOps {
            bots,
            outputs,
            thumbs,
        });
        group.register_cards();
        group
    }

    fn row_visible(
        &self,
        org: &Option<String>,
        cache: &mut HashMap<String, Option<bool>>,
        row: &OutputRow,
    ) -> bool {
        let Some(org) = org else {
            return true;
        };
        let known = cache.entry(row.project.clone()).or_insert_with(|| {
            let seen = self
                .bots
                .store
                .list_instances(Some(&row.project), None)
                .ok()?;
            (!seen.is_empty()).then(|| seen.iter().all(|i| i.organization == *org))
        });
        match known {
            Some(answer) => *answer,
            None => row
                .item
                .as_deref()
                .and_then(|item| self.bots.store.output_item_facts(item).ok().flatten())
                .is_some_and(|facts| facts.organization == *org),
        }
    }

    fn visible(&self, caller: &Caller, row: &OutputRow) -> bool {
        let org = self.bots.organization(caller);
        self.row_visible(&org, &mut HashMap::new(), row)
    }

    pub(crate) fn row_of(&self, caller: &Caller, args: &Value) -> Result<OutputRow, ApiError> {
        let id = need(args, "id", USAGE_ID)?;
        let n = parse_id(id).ok_or_else(|| bad(USAGE_ID))?;
        let none = || bad("There is no such output.").with_reason("no_output");
        let row = self
            .bots
            .store
            .output(n)
            .map_err(store_error)?
            .ok_or_else(none)?;
        if self.visible(caller, &row) {
            Ok(row)
        } else {
            Err(none())
        }
    }

    fn page(
        &self,
        caller: &Caller,
        mut query: OutputQuery,
        limit: usize,
        removed: bool,
    ) -> Result<Value, ApiError> {
        let org = self.bots.organization(caller);
        let mut cache = HashMap::new();
        let mut out: Vec<OutputRow> = Vec::new();
        let mut more = false;
        query.limit = LIST_MAX;
        'pages: for _ in 0..PAGES {
            let rows = self.bots.store.outputs(&query).map_err(store_error)?;
            for row in &rows {
                if (row.removed() && !removed) || !self.row_visible(&org, &mut cache, row) {
                    continue;
                }
                if out.len() == limit {
                    more = true;
                    break 'pages;
                }
                out.push(row.clone());
            }
            match rows.last() {
                Some(last) if rows.len() as u32 >= LIST_MAX => query.before = Some(last.n),
                _ => break,
            }
        }
        let next = if more {
            out.last().map(|r| json!(r.id()))
        } else {
            None
        };
        Ok(json!({
            "outputs": out.iter().map(output_json).collect::<Vec<_>>(),
            "hasMore": more,
            "next": next,
        }))
    }

    fn base_query(&self, args: &Value) -> Result<OutputQuery, ApiError> {
        let before = match args.get("before").filter(|b| !b.is_null()) {
            Some(value) => Some(id_of_cursor(value).ok_or_else(|| {
                bad("before is an output id from a list").with_reason("bad_value")
            })?),
            None => None,
        };
        Ok(OutputQuery {
            project: text_of(args, "project").map(str::to_string),
            bot: text_of(args, "bot").map(str::to_string),
            item: None,
            run: text_of(args, "run").map(str::to_string),
            kinds: kinds_of(args)?,
            pinned: args.get("pinned").and_then(Value::as_bool),
            before,
            limit: LIST_MAX,
        })
    }

    fn list(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        if let Some(project) = text_of(args, "project") {
            self.bots.visible(caller, project)?;
        }
        let query = self.base_query(args)?;
        let removed = args.get("removed").and_then(Value::as_bool) == Some(true);
        self.page(caller, query, limit_of(args), removed)
    }

    fn of_item(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let id = need(args, "id", "name the item with {\"id\": text}")?;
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
        let mut query = self.base_query(args)?;
        query.project = None;
        query.bot = None;
        query.item = Some(item.id);
        let removed = args.get("removed").and_then(Value::as_bool) == Some(true);
        self.page(caller, query, limit_of(args), removed)
    }

    fn holds_item_of(&self, caller: &Caller, row: &OutputRow) -> bool {
        row.item
            .as_deref()
            .is_some_and(|item| self.bots.lease_run(caller, item).is_some())
    }

    fn get(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let row = self.row_of(caller, args)?;
        if row.removed() {
            return Err(bad("That output was removed.").with_reason("removed"));
        }
        if row.trust == "outside" && caller.tier != Tier::App && !self.holds_item_of(caller, &row) {
            return Err(refuse(OUTSIDE, "outside_data"));
        }
        let binary = row.mime.starts_with("image/") || row.mime.starts_with("video/");
        if binary && text_of(args, "save").is_none() {
            return Ok(json!({"output": output_json(&row), "binary": true}));
        }
        let bytes = self
            .outputs
            .read(&row.sha)
            .map_err(|_| bad("That output is gone.").with_reason("gone"))?;
        if let Some(path) = text_of(args, "save") {
            let saved = write_new(path, &bytes).map_err(path_error)?;
            return Ok(json!({
                "output": output_json(&row),
                "saved": {"path": saved.to_string_lossy(), "bytes": bytes.len()},
            }));
        }
        let cap = args
            .get("maxBytes")
            .and_then(Value::as_u64)
            .map_or(INLINE_MAX, |m| (m as usize).clamp(1, INLINE_MAX));
        let text = String::from_utf8_lossy(&bytes);
        let mut end = text.len().min(cap);
        while end > 0 && !text.is_char_boundary(end) {
            end -= 1;
        }
        Ok(json!({
            "output": output_json(&row),
            "text": &text[..end],
            "truncated": end < text.len(),
        }))
    }

    fn pin(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.bots.gate()?;
        let row = self.row_of(caller, args)?;
        let pinned = args.get("pinned").and_then(Value::as_bool).unwrap_or(true);
        if !pinned && caller.tier != Tier::App {
            return Err(refuse("Only the app may unpin an output.", "app_only"));
        }
        if row.removed() {
            return Err(bad("That output was removed.").with_reason("removed"));
        }
        if pinned && !row.pinned {
            let held = self
                .bots
                .store
                .pinned_bytes(&row.project)
                .map_err(store_error)?;
            if held + row.size > PIN_CAP_BYTES {
                return Err(refuse("That is too much pinned for a project.", "cap")
                    .with_field("capBytes", json!(PIN_CAP_BYTES)));
            }
        }
        self.bots
            .store
            .set_output_pinned(row.n, pinned)
            .map_err(store_error)?;
        let now = self
            .bots
            .store
            .output(row.n)
            .map_err(store_error)?
            .unwrap_or(row);
        Ok(json!({"output": output_json(&now)}))
    }
}

impl OpGroup for OutputsOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::WORK_OUTPUTS | ops::OUTPUTS_LIST | ops::OUTPUTS_GET => Some(OpSpec::AGENT_READ),
            ops::WORK_OUTPUT_ADD | ops::OUTPUTS_PIN | ops::OUTPUTS_REMOVE => {
                Some(OpSpec::AGENT_ACTS)
            }
            _ => None,
        }
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::WORK_OUTPUTS => self.of_item(caller, args),
            ops::OUTPUTS_LIST => self.list(caller, args),
            ops::OUTPUTS_GET => self.get(caller, args),
            ops::OUTPUTS_PIN => self.pin(caller, args),
            ops::WORK_OUTPUT_ADD => self.add(caller, args),
            ops::OUTPUTS_REMOVE => self.remove(caller, args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}

pub struct OutputSweep {
    store: Arc<notchling_engine::bots::BotStore>,
    outputs: Arc<OutputStore>,
}

impl OutputSweep {
    pub fn new(
        store: Arc<notchling_engine::bots::BotStore>,
        outputs: Arc<OutputStore>,
    ) -> OutputSweep {
        OutputSweep { store, outputs }
    }
}

impl crate::bots_loop::Sweep for OutputSweep {
    fn sweep(&self, now_ms: i64) {
        let _ = self.outputs.sweep(
            &self.store,
            now_ms,
            &notchling_engine::bots::outputs_keep::Keep::standard(),
        );
    }
}

#[cfg(test)]
#[path = "outputs_ops_tests.rs"]
mod tests;
