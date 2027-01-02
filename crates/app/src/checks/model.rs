use notchling_engine::checks::model::{ItemCard, ItemState, Layer, LayerState, Scorecard};
use notchling_locale as t;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dot {
    Good,
    Partial,
    Missing,
    Muted,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Load {
    #[default]
    Idle,
    Loading,
    Ready,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemRow {
    pub id: String,
    pub title: String,
    pub dot: Dot,
    pub note: Option<String>,
    pub evidence: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerRow {
    pub id: &'static str,
    pub title: &'static str,
    pub dot: Dot,
    pub items: Vec<ItemRow>,
}

#[derive(Clone, Debug, Default)]
pub struct ChecksModel {
    pub cards: Vec<Scorecard>,
    pub chosen: Option<String>,
    pub load: Load,
    pub scanning: bool,
    pub gate_on: std::collections::BTreeSet<String>,
    pub gate_retries: std::collections::BTreeMap<String, u32>,
    pub gate_warm: std::collections::BTreeSet<String>,
    pub gate_tools: std::collections::BTreeMap<String, Value>,
    pub gate_modes: Option<Value>,
    pub gate_notes: std::collections::BTreeMap<String, String>,
    pub warm_rate: std::collections::BTreeMap<String, u32>,
    pub slot: Option<bool>,
    pub gate_busy: bool,
    pub mistakes: Vec<MistakeRow>,
    pub evals: Vec<EvalRow>,
    pub evals_project: Option<String>,
    pub eval_busy: bool,
    pub eval_error: Option<String>,
    pub upgrades: Vec<UpgradeRow>,
    pub upgrades_for: Option<String>,
    pub upgrade_busy: bool,
    pub upgrades_loading: Option<String>,
    pub upgrade_error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpgradeRow {
    pub job: String,
    pub line: String,
    pub state: Option<&'static str>,
    pub dot: Dot,
    pub startable: bool,
    pub waiting: bool,
    pub error: Option<String>,
    pub pull: Option<String>,
    pub pullable: bool,
    pub declinable: bool,
}

pub fn upgrade_state(state: &str) -> &'static str {
    match state {
        "asked" => t::settings::checks_upgrades_asked(),
        "running" => t::settings::checks_upgrades_running(),
        "failed" => t::settings::checks_upgrades_failed(),
        "unfilled" => t::settings::checks_upgrades_unfilled(),
        "filled" => t::settings::checks_upgrades_filled(),
        "landed" => t::settings::checks_upgrades_landed(),
        "waiting" => t::settings::checks_upgrades_waiting(),
        _ => t::settings::checks_upgrades_declined(),
    }
}

pub fn upgrade_rows(reply: &Value) -> Vec<UpgradeRow> {
    let list = |key: &str| {
        reply
            .get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let mut runs = list("waiting");
    let queued = runs.len();
    for run in list("runs") {
        if !runs[..queued].iter().any(|r| r["job"] == run["job"]) {
            runs.push(run);
        }
    }
    let run_of = |job: &str| {
        runs.iter()
            .find(|r| r.get("job").and_then(Value::as_str) == Some(job))
            .and_then(|r| r.get("state").and_then(Value::as_str))
            .map(str::to_owned)
    };
    let carded = |job: &str| {
        runs.iter()
            .find(|r| r.get("job").and_then(Value::as_str) == Some(job))
            .is_some_and(|r| r.get("card").and_then(Value::as_str).is_some())
    };
    let waiting = |state: Option<&str>, card: bool| match state {
        Some("running" | "waiting") => true,
        Some("asked") => card,
        _ => false,
    };
    let error_of = |job: &str| {
        runs.iter()
            .find(|r| r.get("job").and_then(Value::as_str) == Some(job))
            .and_then(|r| {
                if r["waitsFor"] == "sessions" {
                    return Some(t::chat::acting_off());
                }
                r.get("error")
                    .or_else(|| r.get("builder").and_then(|b| b.get("error")))
                    .and_then(Value::as_str)
            })
            .map(str::to_owned)
    };
    let pull_of = |job: &str| {
        runs.iter()
            .find(|r| r.get("job").and_then(Value::as_str) == Some(job))
            .and_then(|r| r.get("builder").and_then(|b| b.get("pull")))
            .and_then(Value::as_u64)
    };
    let pull_text = |state: Option<&str>, job: &str| {
        let number = pull_of(job)?.to_string();
        Some(match state {
            Some("declined") => t::settings::checks_upgrades_pull_stays(&number),
            _ => t::settings::checks_upgrades_pull(&number),
        })
    };
    let pullable =
        |state: Option<&str>, job: &str| state == Some("filled") && pull_of(job).is_none();
    let declinable =
        |state: Option<&str>, job: &str| state == Some("filled") && pull_of(job).is_some();
    let title = |item: &str| {
        item_title(item)
            .map(str::to_owned)
            .unwrap_or_else(|| item.to_owned())
    };
    let startable = |state: Option<&str>, card: bool| match state {
        None | Some("failed" | "unfilled" | "declined") => true,
        Some("asked") => !card,
        _ => false,
    };
    let dot_of = |state: Option<&str>| match state {
        Some("running" | "asked" | "filled") => Dot::Partial,
        Some("landed") => Dot::Good,
        Some("failed" | "unfilled") => Dot::Missing,
        _ => Dot::Muted,
    };
    let mut rows: Vec<UpgradeRow> = Vec::new();
    for job in list("jobs") {
        let Some(id) = job.get("id").and_then(Value::as_str) else {
            continue;
        };
        let text = |key: &str| job.get(key).and_then(Value::as_str).unwrap_or("");
        let state = run_of(id);
        rows.push(UpgradeRow {
            job: id.to_owned(),
            line: t::settings::checks_upgrades_line(&title(text("item")), text("size")),
            state: state.as_deref().map(upgrade_state),
            dot: dot_of(state.as_deref()),
            startable: startable(state.as_deref(), carded(id)),
            waiting: waiting(state.as_deref(), carded(id)),
            error: error_of(id),
            pull: pull_text(state.as_deref(), id),
            pullable: pullable(state.as_deref(), id),
            declinable: declinable(state.as_deref(), id),
        });
    }
    for run in &runs {
        let Some(id) = run.get("job").and_then(Value::as_str) else {
            continue;
        };
        if rows.iter().any(|r| r.job == id) {
            continue;
        }
        let state = run.get("state").and_then(Value::as_str);
        let item = run.get("item").and_then(Value::as_str).unwrap_or("");
        rows.push(UpgradeRow {
            job: id.to_owned(),
            line: title(item),
            state: state.map(upgrade_state),
            dot: dot_of(state),
            startable: false,
            waiting: waiting(state, carded(id)),
            error: error_of(id),
            pull: pull_text(state, id),
            pullable: pullable(state, id),
            declinable: declinable(state, id),
        });
    }
    rows
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MistakeRow {
    pub project: String,
    pub fingerprint: String,
    pub line: String,
    pub dot: Dot,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvalRow {
    pub id: String,
    pub subject: String,
    pub line: String,
    pub dot: Dot,
    pub runnable: bool,
}

pub fn eval_verdict(verdict: &str) -> &'static str {
    match verdict {
        "keep" => t::settings::checks_evals_keep(),
        "drop" => t::settings::checks_evals_drop(),
        "toolable" => t::settings::checks_evals_toolable(),
        "harmful" => t::settings::checks_evals_harmful(),
        _ => t::settings::checks_evals_unclear(),
    }
}

pub fn eval_state(state: &str) -> &'static str {
    match state {
        "asked" => t::settings::checks_evals_asked(),
        "running" => t::settings::checks_evals_running(),
        "declined" => t::settings::checks_evals_declined(),
        "stopped" => t::settings::checks_evals_stopped(),
        _ => t::settings::checks_evals_failed(),
    }
}

fn arm_pass(run: &Value, arm: &str) -> String {
    let r = &run["results"][arm];
    format!(
        "{}/{}",
        r["pass"].as_u64().unwrap_or(0),
        r["trials"].as_u64().unwrap_or(0)
    )
}

pub fn eval_line(run: &Value) -> (String, Dot) {
    let state = run["state"].as_str().unwrap_or("failed");
    let Some(verdict) = run["verdict"].as_str().filter(|_| state == "done") else {
        let dot = if state == "failed" {
            Dot::Missing
        } else {
            Dot::Muted
        };
        return (eval_state(state).to_string(), dot);
    };
    let mut parts = vec![
        eval_verdict(verdict).to_string(),
        t::settings::checks_evals_arms(&arm_pass(run, "with"), &arm_pass(run, "without")),
    ];
    if let Some(tokens) = run["cost"]["tokens"].as_u64().filter(|n| *n > 0) {
        parts.push(t::settings::checks_evals_tokens(tokens));
    }
    if run["checked"] == Value::Bool(false) && run["judged"] == Value::Bool(true) {
        parts.push(t::settings::checks_evals_judged().to_string());
    }
    let dot = match verdict {
        "keep" => Dot::Good,
        "toolable" => Dot::Partial,
        "drop" => Dot::Muted,
        "harmful" => Dot::Missing,
        _ => Dot::Muted,
    };
    (parts.join(" · "), dot)
}

pub fn eval_failure(eval: &str, data: Option<&Value>) -> String {
    let data = data.cloned().unwrap_or(Value::Null);
    match data["reason"].as_str() {
        Some("busy") => t::settings::checks_evals_busy().to_owned(),
        Some("not_approved") => {
            t::settings::checks_evals_not_approved(data["set"].as_str().unwrap_or(""))
        }
        _ => t::settings::checks_evals_not_started(eval),
    }
}

pub fn eval_rows(reply: &Value) -> Vec<EvalRow> {
    let runs: Vec<&Value> = reply["runs"].as_array().into_iter().flatten().collect();
    reply["evals"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|found| {
            let id = found["id"].as_str()?.to_owned();
            if found["error"].is_string() {
                return Some(EvalRow {
                    id,
                    subject: String::new(),
                    line: t::settings::checks_evals_bad().to_owned(),
                    dot: Dot::Missing,
                    runnable: false,
                });
            }
            let last = runs
                .iter()
                .find(|r| r["eval"].as_str() == Some(id.as_str()));
            let (line, dot) = match last {
                Some(run) => eval_line(run),
                None => (String::new(), Dot::Muted),
            };
            let running = last.is_some_and(|r| r["state"] == "running");
            Some(EvalRow {
                subject: found["eval"]["subject"].as_str().unwrap_or("").to_owned(),
                id,
                line,
                dot,
                runnable: !running,
            })
        })
        .collect()
}

pub fn mistake_state(state: &str) -> &'static str {
    match state {
        "proposed" => t::settings::checks_mistakes_proposed(),
        "accepted" => t::settings::checks_mistakes_accepted(),
        "ruled" => t::settings::checks_mistakes_ruled(),
        "declined" => t::settings::checks_mistakes_declined(),
        "never" => t::settings::checks_mistakes_never(),
        _ => t::settings::checks_mistakes_seen(),
    }
}

pub fn mistake_row(row: &Value) -> Option<MistakeRow> {
    let num = |key: &str| row.get(key).and_then(Value::as_i64).unwrap_or(0);
    let state = row.get("state").and_then(Value::as_str).unwrap_or("seen");
    let count = t::settings::checks_mistakes_count(num("count"), num("threshold"), num("sessions"));
    let dot = match state {
        "proposed" | "accepted" => Dot::Partial,
        "ruled" => Dot::Good,
        "seen" if num("count") >= num("threshold") => Dot::Missing,
        _ => Dot::Muted,
    };
    Some(MistakeRow {
        project: row.get("project")?.as_str()?.to_owned(),
        fingerprint: row.get("fingerprint")?.as_str()?.to_owned(),
        line: t::settings::checks_mistakes_line(&count, mistake_state(state)),
        dot,
    })
}

pub fn layer_title(layer: Layer) -> &'static str {
    match layer {
        Layer::Shape => t::settings::checks_layer_l1(),
        Layer::Static => t::settings::checks_layer_l2(),
        Layer::Tests => t::settings::checks_layer_l3(),
        Layer::Formal => t::settings::checks_layer_l4(),
        Layer::Runtime => t::settings::checks_layer_l5(),
        Layer::Loop => t::settings::checks_layer_l6(),
        Layer::Judgment => t::settings::checks_layer_l7(),
    }
}

pub fn item_title(id: &str) -> Option<&'static str> {
    notchling_engine::checks::catalogue::item_def(id)?;
    t::lookup(&format!("settings-checks-item-{id}")).map(|text| text.get())
}

pub fn layer_dot(state: LayerState) -> Dot {
    match state {
        LayerState::Good => Dot::Good,
        LayerState::Partial => Dot::Partial,
        LayerState::None => Dot::Missing,
        LayerState::Optional => Dot::Muted,
    }
}

pub fn item_dot(item: &ItemCard) -> Dot {
    match item.state {
        ItemState::Present => Dot::Good,
        ItemState::Partial => Dot::Partial,
        ItemState::Missing if item.core => Dot::Missing,
        ItemState::Missing | ItemState::NotApplicable => Dot::Muted,
    }
}

fn note(item: &ItemCard) -> Option<String> {
    match item.state {
        ItemState::NotApplicable => Some(t::settings::checks_not_applicable().to_owned()),
        ItemState::Missing if !item.core => Some(t::settings::checks_could_add().to_owned()),
        _ => match (item.packages_with, item.packages_of) {
            (Some(with), Some(of)) if of > 1 => Some(t::settings::checks_packages(
                &with.to_string(),
                &of.to_string(),
            )),
            _ => None,
        },
    }
}

pub fn evidence_line(e: &notchling_engine::checks::model::Evidence) -> String {
    let mut line = e.file.clone();
    if let Some(n) = e.line {
        line.push_str(&format!(":{n}"));
    }
    if let Some(text) = &e.text {
        line.push_str("  ");
        line.push_str(text);
    }
    line
}

pub fn rows(card: &Scorecard) -> Vec<LayerRow> {
    card.layers
        .iter()
        .map(|layer| LayerRow {
            id: layer.id.id(),
            title: layer_title(layer.id),
            dot: layer_dot(layer.state),
            items: layer
                .items
                .iter()
                .map(|item| ItemRow {
                    id: item.item.clone(),
                    title: item_title(&item.item)
                        .map(str::to_owned)
                        .unwrap_or_else(|| item.item.clone()),
                    dot: item_dot(item),
                    note: note(item),
                    evidence: item.evidence.iter().map(evidence_line).collect(),
                })
                .collect(),
        })
        .collect()
}

pub fn summary(card: &Scorecard) -> String {
    t::settings::checks_summary(
        &card.summary.good.to_string(),
        &card.summary.of.to_string(),
        &card.summary.partial.to_string(),
    )
}

pub fn stacks(card: &Scorecard) -> String {
    if card.stacks.is_empty() {
        if card.seen.is_empty() {
            return t::settings::checks_no_stack().to_owned();
        }
        let kinds: Vec<String> = card
            .seen
            .iter()
            .map(|k| format!("{} {}", k.kind, k.files))
            .collect();
        return t::settings::checks_no_stack_seen(&kinds.join(", "));
    }
    let ids: Vec<&str> = card.stacks.iter().map(|s| s.id()).collect();
    t::settings::checks_stacks(&ids.join(", "))
}

impl ChecksModel {
    pub fn set_cards(&mut self, reply: &Value) {
        let cards: Vec<Scorecard> = reply
            .get("scorecards")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        self.cards = cards;
        self.load = Load::Ready;
        let known = self
            .chosen
            .as_ref()
            .is_some_and(|c| self.cards.iter().any(|card| &card.project == c));
        if !known {
            self.chosen = self.cards.first().map(|c| c.project.clone());
        }
    }

    pub fn failed(&mut self, why: &str) {
        self.load = Load::Failed(why.to_owned());
        self.scanning = false;
    }

    pub fn choose(&mut self, project: &str) {
        if self.cards.iter().any(|c| c.project == project) {
            self.chosen = Some(project.to_owned());
        }
    }

    pub fn card(&self) -> Option<&Scorecard> {
        let chosen = self.chosen.as_ref()?;
        self.cards.iter().find(|c| &c.project == chosen)
    }

    pub fn begin_scan(&mut self) -> Option<String> {
        if self.scanning {
            return None;
        }
        let project = self.chosen.clone()?;
        self.scanning = true;
        Some(project)
    }

    pub fn scanned(&mut self, reply: Result<Value, String>) {
        self.scanning = false;
        let reply = match reply {
            Ok(reply) => reply,
            Err(why) => {
                self.load = Load::Failed(why);
                return;
            }
        };
        let Some(card) = reply
            .get("scorecard")
            .cloned()
            .and_then(|v| serde_json::from_value::<Scorecard>(v).ok())
        else {
            return;
        };
        self.load = Load::Ready;
        match self.cards.iter_mut().find(|c| c.project == card.project) {
            Some(kept) => *kept = card,
            None => self.cards.push(card),
        }
    }

    pub fn projects(&self) -> Vec<String> {
        self.cards.iter().map(|c| c.project.clone()).collect()
    }

    fn gate_row(&mut self, row: &Value) {
        let Some(project) = row.get("project").and_then(Value::as_str) else {
            return;
        };
        if let Some(retries) = row
            .get("maxRetries")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
        {
            self.gate_retries.insert(project.to_owned(), retries);
        }
        if row.get("on").and_then(Value::as_bool) == Some(true) {
            self.gate_on.insert(project.to_owned());
        } else {
            self.gate_on.remove(project);
        }
        if row.get("warmStart").and_then(Value::as_bool) == Some(true) {
            self.gate_warm.insert(project.to_owned());
        } else {
            self.gate_warm.remove(project);
        }
        match row.get("note").and_then(Value::as_str) {
            Some(note) => self.gate_notes.insert(project.to_owned(), note.to_owned()),
            None => self.gate_notes.remove(project),
        };
        match row.get("tools").filter(|tools| tools.is_object()) {
            Some(tools) => {
                self.gate_tools.insert(project.to_owned(), tools.clone());
            }
            None => {
                self.gate_tools.remove(project);
            }
        }
        match row
            .get("warm")
            .and_then(|w| w.get("hitRate"))
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
        {
            Some(rate) => self.warm_rate.insert(project.to_owned(), rate),
            None => self.warm_rate.remove(project),
        };
    }

    pub fn set_gate(&mut self, reply: &Value) {
        self.gate_on.clear();
        self.gate_warm.clear();
        self.gate_tools.clear();
        self.gate_notes.clear();
        self.warm_rate.clear();
        self.gate_modes = reply
            .get("tools")
            .filter(|tools| tools.is_object())
            .cloned();
        for row in reply
            .get("projects")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            self.gate_row(row);
        }
        self.slot = reply.get("slot").and_then(Value::as_bool);
    }

    pub fn gated(&mut self, reply: Result<Value, String>) {
        self.gate_busy = false;
        match reply {
            Ok(reply) => {
                if let Some(row) = reply.get("project") {
                    self.gate_row(row);
                }
                if let Some(slot) = reply.get("slot").and_then(Value::as_bool) {
                    self.slot = Some(slot);
                }
            }
            Err(why) => self.load = Load::Failed(why),
        }
    }

    pub fn gate_platform_note(unix: bool) -> Option<&'static str> {
        (!unix).then(t::settings::checks_gate_unix_only)
    }

    pub fn gate_intro(&self) -> String {
        let retries = self
            .chosen
            .as_deref()
            .and_then(|project| self.gate_retries.get(project).copied())
            .unwrap_or(notchling_engine::checks::gate_limits::MAX_RETRIES);
        t::settings::checks_gate_intro(retries)
    }

    pub fn gate_tool_lines(tools: &Value) -> Vec<String> {
        use notchling_engine::contract::Tool;
        [
            Tool::Claude,
            Tool::Notchling,
            Tool::Codex,
            Tool::Antigravity,
        ]
        .into_iter()
        .filter_map(|tool| {
            let mode = tools.get(tool.name())?.as_str()?;
            Some(match mode {
                "blocking" => t::settings::checks_gate_tool_holds(tool.title()),
                "after_turn" => t::settings::checks_gate_tool_after(tool.title()),
                _ => t::settings::checks_gate_tool_off(tool.title()),
            })
        })
        .collect()
    }

    pub fn gate_tools(&self, project: &str) -> Vec<String> {
        self.gate_tools
            .get(project)
            .or(self.gate_modes.as_ref())
            .map(Self::gate_tool_lines)
            .unwrap_or_default()
    }

    pub fn gate_is_on(&self, project: &str) -> bool {
        self.gate_on.contains(project)
    }

    pub fn begin_gate(&mut self) -> Option<(String, bool)> {
        if self.gate_busy {
            return None;
        }
        let project = self.chosen.clone()?;
        self.gate_busy = true;
        let on = !self.gate_is_on(&project);
        Some((project, on))
    }

    pub fn warm_is_on(&self, project: &str) -> bool {
        self.gate_warm.contains(project)
    }

    pub fn warm_rate_note(&self, project: &str) -> Option<String> {
        self.warm_rate
            .get(project)
            .map(|rate| t::settings::checks_gate_warm_rate(*rate))
    }

    pub fn begin_warm(&mut self) -> Option<(String, bool)> {
        if self.gate_busy {
            return None;
        }
        let project = self.chosen.clone()?;
        self.gate_busy = true;
        let on = !self.warm_is_on(&project);
        Some((project, on))
    }

    pub fn needs_slot(&self) -> bool {
        self.slot == Some(false) && !self.gate_on.is_empty()
    }

    pub fn gate_hook_note(&self, project: &str) -> Option<&str> {
        match self.gate_is_on(project) {
            true => self.needs_slot().then(t::settings::checks_gate_needs_hook),
            false => self.gate_notes.get(project).map(String::as_str),
        }
    }

    pub fn set_mistakes(&mut self, reply: &Value) {
        self.mistakes = reply
            .get("mistakes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(mistake_row)
            .collect();
    }

    pub fn set_evals(&mut self, project: &str, reply: Result<Value, String>) {
        match reply {
            Ok(reply) => {
                self.evals = eval_rows(&reply);
                self.evals_project = Some(project.to_owned());
            }
            Err(_) if self.evals_project.as_deref() != Some(project) => {
                self.evals.clear();
                self.evals_project = Some(project.to_owned());
            }
            Err(_) => {}
        }
    }

    pub fn evals_of(&self, project: &str) -> &[EvalRow] {
        if self.evals_project.as_deref() == Some(project) {
            &self.evals
        } else {
            &[]
        }
    }

    pub fn begin_eval(&mut self) -> bool {
        if self.eval_busy {
            return false;
        }
        self.eval_busy = true;
        self.eval_error = None;
        true
    }

    pub fn eval_started(&mut self, reply: Result<Value, String>) {
        self.eval_busy = false;
        self.eval_error = reply.err();
    }

    pub fn begin_upgrades(&mut self, project: &str) -> bool {
        if self.upgrades_loading.as_deref() == Some(project) {
            return false;
        }
        if self.upgrades_for.as_deref() != Some(project) {
            self.upgrades.clear();
            self.upgrades_for = None;
            self.upgrade_error = None;
        }
        self.upgrades_loading = Some(project.to_owned());
        true
    }

    pub fn wants_upgrades(&self, project: &str) -> bool {
        self.upgrades_for.as_deref() != Some(project)
            && self.upgrades_loading.as_deref() != Some(project)
    }

    pub fn set_upgrades(&mut self, project: &str, reply: &Value) {
        if self.upgrades_loading.as_deref() == Some(project) {
            self.upgrades_loading = None;
        }
        self.upgrades_for = Some(project.to_owned());
        self.upgrades = upgrade_rows(reply);
        self.upgrade_busy = false;
    }

    pub fn upgrades_failed(&mut self, project: &str, error: &str) {
        if self.upgrades_loading.as_deref() == Some(project) {
            self.upgrades_loading = None;
        }
        self.upgrade_busy = false;
        self.upgrade_error = Some(error.to_owned());
    }

    pub fn upgrades_moving(&self) -> bool {
        self.upgrades.iter().any(|r| r.waiting)
    }

    pub fn mistakes_of(&self, project: &str) -> Vec<&MistakeRow> {
        self.mistakes
            .iter()
            .filter(|m| m.project == project)
            .collect()
    }
}
