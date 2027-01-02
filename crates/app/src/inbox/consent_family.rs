use std::collections::HashSet;

use notchling_engine::accounts::Secret;
use notchling_engine::bots::templates;
use notchling_engine::checks::card;
use notchling_locale as t;
use serde_json::{json, Value};

pub const MACHINES_APPLY: &str = "machines.apply";
pub const SECRET_SHARE: &str = "bots.secret.share";
pub const OWNER_ONLY: &str = "owner-only";
const OWNER_ONLY_ARG: &str = "ownerTurnsOnly";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Machine,
    Update,
    Install,
    Cost,
    ChecksSetup,
    Model,
    Bots,
    Work,
    Endpoint,
}

impl Family {
    pub fn of(view: &Value) -> Option<Family> {
        match view.get("kind").and_then(Value::as_str)? {
            "machine" => Some(Family::Machine),
            "update" => Some(Family::Update),
            "install" => Some(Family::Install),
            "cost_profile" => Some(Family::Cost),
            "checks_setup" => Some(Family::ChecksSetup),
            "model" => Some(Family::Model),
            "bot_change" => Some(Family::Bots),
            "endpoint" | "agent_mcp" | "claude_mcp" | "delivery_train" | "checks_approve"
            | "github_app" | "autonomy" => Some(Family::Endpoint),
            other if super::consent_work::is_work(other) => Some(Family::Work),
            _ => None,
        }
    }

    pub fn has_parts(self) -> bool {
        matches!(self, Family::Install | Family::Cost | Family::ChecksSetup)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub before: String,
    pub after: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub id: String,
    pub path: String,
    pub tool: String,
    pub change: String,
    pub added: i64,
    pub removed: i64,
    pub before: Option<String>,
    pub after: Option<String>,
    pub notes: Vec<String>,
    pub fields: Vec<Field>,
    pub also: Vec<String>,
    pub title: Option<String>,
    pub why: Option<String>,
    pub size: Option<String>,
    pub default_ticked: bool,
    pub kept: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FamilyApply {
    pub op: String,
    pub args: Value,
    pub family: Family,
    pub admin: bool,
    pub admin_entry: Option<String>,
    pub refused: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Admin {
    Password(Secret),
    Vault(String),
}

impl std::fmt::Debug for Admin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Admin::Password(_) => f.write_str("admin_password(..)"),
            Admin::Vault(name) => write!(f, "admin_vault({name})"),
        }
    }
}

fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn shown(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        None | Some(Value::Null) => t::consent::card_unset().to_owned(),
        Some(other) => other.to_string(),
    }
}

fn field_of(value: &Value) -> Option<Field> {
    Some(Field {
        name: text(value, "field")?,
        before: shown(value.get("before")),
        after: shown(value.get("after")),
    })
}

pub fn parts_of(view: &Value, unticked: &HashSet<String>) -> Vec<Part> {
    view.get("parts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|part| {
            let id = text(part, "id")?;
            let default_ticked = part.get("ticked").and_then(Value::as_bool).unwrap_or(true);
            let kept = if default_ticked {
                !unticked.contains(&id)
            } else {
                unticked.contains(&id)
            };
            Some(Part {
                kept,
                default_ticked,
                title: text(part, "title"),
                why: text(part, "why"),
                size: text(part, "size"),
                path: text(part, "path").unwrap_or_default(),
                tool: text(part, "tool").unwrap_or_default(),
                change: text(part, "change").unwrap_or_default(),
                added: part.get("added").and_then(Value::as_i64).unwrap_or(0),
                removed: part.get("removed").and_then(Value::as_i64).unwrap_or(0),
                before: text(part, "before"),
                after: text(part, "after"),
                notes: part
                    .get("notes")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|n| n.as_str().map(str::to_owned))
                    .collect(),
                fields: part
                    .get("fields")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(field_of)
                    .collect(),
                also: part
                    .get("also")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|other| text(other, "path"))
                    .collect(),
                id,
            })
        })
        .collect()
}

pub fn family_apply(view: &Value) -> Option<FamilyApply> {
    let family = Family::of(view)?;
    let change = view.get("change")?;
    let apply = change.get("apply")?;
    let args = apply.get("args").filter(|a| a.is_object())?.clone();
    let need = change.get("admin").and_then(Value::as_str);
    Some(FamilyApply {
        op: text(apply, "op")?,
        args,
        family,
        admin: need == Some("password") && family == Family::Machine,
        admin_entry: text(change, "adminEntry").filter(|_| family == Family::Machine),
        refused: need == Some("refused"),
    })
}

pub fn kept_ids(parts: &[Part]) -> Value {
    Value::Array(
        parts
            .iter()
            .filter(|p| p.kept)
            .map(|p| Value::String(p.id.clone()))
            .collect(),
    )
}

pub fn kept_count(parts: &[Part]) -> usize {
    parts.iter().filter(|p| p.kept).count()
}

impl FamilyApply {
    pub fn request(&self, id: &str, parts: &[Part], admin: Option<&Admin>) -> Value {
        let mut out = self.args.clone();
        let Some(map) = out.as_object_mut() else {
            return out;
        };
        map.insert("consentId".into(), Value::String(id.to_owned()));
        if self.family.has_parts() {
            map.insert("parts".into(), kept_ids(parts));
        }
        if self.op == MACHINES_APPLY {
            match admin {
                Some(Admin::Password(secret)) => {
                    map.insert("admin".into(), json!({"password": secret.expose()}));
                }
                Some(Admin::Vault(name)) => {
                    map.insert("admin".into(), json!({"vault": name}));
                }
                None => {}
            }
        }
        out
    }
}

pub fn owner_only_choice(apply: &mut FamilyApply, toggled: &HashSet<String>) -> Option<bool> {
    if apply.op != SECRET_SHARE || apply.args.get(OWNER_ONLY_ARG) != Some(&json!(false)) {
        return None;
    }
    let on = toggled.contains(OWNER_ONLY);
    if on {
        apply.args[OWNER_ONLY_ARG] = json!(true);
    }
    Some(on)
}

pub fn toggled(unticked: &mut HashSet<String>, id: &str) {
    if !unticked.remove(id) {
        unticked.insert(id.to_owned());
    }
}

fn names(args: &Value, key: &str) -> Option<String> {
    match args.get(key)? {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Array(list) => {
            let joined: Vec<&str> = list.iter().filter_map(Value::as_str).collect();
            (!joined.is_empty()).then(|| joined.join(", "))
        }
        _ => None,
    }
}

fn github_line(head: String, args: &Value) -> String {
    match clean(args, "features", 120) {
        Some(list) => [head, t::consent::github_features(&list)].join(" "),
        None => head,
    }
}

fn github_forget_line(args: &Value) -> Option<String> {
    let head = t::consent::github_forget(&clean(args, "org", 64)?);
    Some(match args.get("keepKey").and_then(Value::as_bool) {
        Some(false) => [head.as_str(), t::consent::github_forget_key()].join(" "),
        _ => head,
    })
}

fn arg(args: &Value, key: &str) -> Option<String> {
    text(args, key)
}

fn semantic_word(args: &Value, key: &str) -> Option<&'static str> {
    Some(match args.get(key)?.as_str()? {
        "on" => t::consent::model_on(),
        "off" => t::consent::model_off(),
        "running" => t::consent::model_running(),
        "paused" => t::consent::model_paused(),
        "14d" => t::consent::model_range_two_weeks(),
        "30d" => t::consent::model_range_month(),
        "all" => t::consent::model_range_all(),
        _ => return None,
    })
}

fn clean(args: &Value, key: &str, max: usize) -> Option<String> {
    let out = crate::bots::reviews::plain(&arg(args, key)?, max);
    (!out.is_empty()).then_some(out)
}

fn whole(args: &Value, key: &str, max: usize) -> Option<String> {
    let text = arg(args, key)?;
    let out = crate::bots::reviews::plain(&text, max);
    (!out.is_empty() && out == text.trim()).then_some(out)
}

fn listed(args: &Value, key: &str) -> Option<String> {
    let text = arg(args, key).unwrap_or_default();
    if text.trim().is_empty() {
        return Some(t::consent::checks_none().to_owned());
    }
    whole(args, key, card::LIST)
}

fn checks_line(args: &Value) -> Option<String> {
    let loopback = args.get("loopback").and_then(Value::as_bool) == Some(true);
    let network = match args.get("network").and_then(Value::as_bool)? {
        true => t::consent::checks_network_on(),
        false if loopback => t::consent::checks_network_loopback(),
        false => t::consent::checks_network_off(),
    };
    let what = t::consent::checks_approve(
        &whole(args, "set", card::SET)?,
        &whole(args, "project", card::PROJECT)?,
        &whole(args, "steps", card::STEPS)?,
        &whole(args, "hash", card::HASH)?,
    );
    let scope = t::consent::checks_scope(
        network,
        &listed(args, "writes")?,
        &listed(args, "env")?,
        &whole(args, "files", card::FILES)?,
    );
    let ci = arg(args, "ci").unwrap_or_default();
    if ci.trim().is_empty() {
        return Some([what, scope].join(" "));
    }
    let ci = t::consent::checks_ci(&whole(args, "ci", card::LIST)?);
    Some([what, scope, ci].join(" "))
}

fn endpoint_key(args: &Value) -> Option<String> {
    match arg(args, "key")?.as_str() {
        "vault" => Some(t::consent::endpoint_key_vault(&clean(args, "entry", 64)?)),
        "none" => Some(t::consent::endpoint_key_none().to_owned()),
        _ => None,
    }
}

fn count(args: &Value) -> Option<u64> {
    args.get("count").and_then(Value::as_u64)
}

fn cost_tool(key: &str) -> &'static str {
    super::consent_card::tool_name(if key == "agy" { "antigravity" } else { key })
}

fn need_word(need: &str) -> &'static str {
    match need {
        "password" => t::consent::machine_need_password(),
        "root" => t::consent::machine_need_root(),
        "refused" => t::consent::machine_need_refused(),
        _ => t::consent::machine_need_none(),
    }
}

fn drops_line(args: &Value) -> Option<String> {
    let mut out = t::consent::network_drops(args.get("count").and_then(Value::as_u64)?);
    for group in args
        .get("groups")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let (Some(organization), Some(machines)) =
            (arg(group, "organization"), names(group, "machines"))
        {
            out = sentence(
                &out,
                &t::consent::network_drops_in(&organization, &machines),
            );
        }
    }
    Some(out)
}

fn machine_line(args: &Value) -> Option<String> {
    let mut out = t::consent::machine_named(
        &arg(args, "machine")?,
        &arg(args, "user")?,
        &arg(args, "host")?,
        &arg(args, "organization")?,
    );
    if let Some(addresses) = names(args, "addresses") {
        out = sentence(&out, &t::consent::machine_address_list(&addresses));
    }
    if let Some(key) = arg(args, "key") {
        out = sentence(&out, &t::consent::machine_key_file(&key));
    }
    Some(out)
}

pub fn fact_line(line: &str, args: &Value) -> Option<String> {
    Some(match line {
        "consent-machine" => machine_line(args)?,
        "consent-machine-add" => t::consent::machine_add(&arg(args, "machine")?),
        "consent-machine-import" => t::consent::machine_import(&names(args, "machines")?),
        "consent-machine-addresses" => {
            t::consent::machine_addresses(&names(args, "before")?, &names(args, "after")?)
        }
        "consent-machine-remove" => t::consent::machine_remove(&arg(args, "machine")?),
        "consent-machine-step" => {
            t::consent::machine_step(&arg(args, "title")?, &arg(args, "display")?)
        }
        "consent-machine-cluster-new" => {
            t::consent::machine_cluster_new(&arg(args, "machine")?, &arg(args, "address")?)
        }
        "consent-machine-cluster-node-on" => {
            t::consent::machine_cluster_node_on(&arg(args, "machine")?)
        }
        "consent-machine-cluster-later" => {
            t::consent::machine_cluster_later(&arg(args, "title")?, &arg(args, "display")?)
        }
        "consent-machine-admin" => t::consent::machine_admin(need_word(&arg(args, "need")?)),
        "consent-network-switch" => {
            t::consent::network_switch(&arg(args, "from")?, &arg(args, "to")?)
        }
        "consent-network-drops" => drops_line(args)?,
        "consent-network-cluster" => t::consent::network_cluster(
            args.get("members").and_then(Value::as_u64)?,
            &arg(args, "failover")?,
        ),
        "consent-network-phone" => t::consent::network_phone().to_owned(),
        "consent-update-tool" => t::consent::update_tool(
            &arg(args, "tool")?,
            &arg(args, "method")?,
            &arg(args, "from")?,
            &arg(args, "to")?,
        ),
        "consent-update-tool-latest" => t::consent::update_tool_latest(
            &arg(args, "tool")?,
            &arg(args, "method")?,
            &arg(args, "from")?,
        ),
        "consent-update-back" => {
            t::consent::update_back(&arg(args, "tool")?, &arg(args, "from")?, &arg(args, "to")?)
        }
        "consent-update-running" => t::consent::update_running().to_owned(),
        "consent-update-machine" => {
            t::consent::update_machine(&arg(args, "machine")?, &arg(args, "organization")?)
        }
        "consent-update-worker-tool" => t::consent::update_worker_tool(
            &arg(args, "tool")?,
            &arg(args, "from")?,
            &arg(args, "to")?,
        ),
        "consent-update-notchling" => t::consent::update_notchling(&arg(args, "sha")?),
        "consent-install-files" => t::consent::install_files(count(args)?),
        "consent-install-sidecar" => t::consent::install_sidecar().to_owned(),
        "consent-model-download" => t::consent::model_download(
            &arg(args, "model")?,
            &arg(args, "download")?,
            &arg(args, "kept")?,
        ),
        "consent-model-remove" => {
            t::consent::model_remove(&arg(args, "model")?, &arg(args, "size")?)
        }
        "consent-model-search" => {
            t::consent::model_search(semantic_word(args, "from")?, semantic_word(args, "to")?)
        }
        "consent-model-indexing" => {
            t::consent::model_indexing(semantic_word(args, "from")?, semantic_word(args, "to")?)
        }
        "consent-model-range" => {
            t::consent::model_range(semantic_word(args, "from")?, semantic_word(args, "to")?)
        }
        "consent-endpoint-add" => t::consent::endpoint_add(
            &clean(args, "name", 56)?,
            &capped(&arg(args, "url")?),
            &endpoint_key(args)?,
        ),
        "consent-endpoint-update" => t::consent::endpoint_update(
            &clean(args, "name", 56)?,
            &capped(&arg(args, "url")?),
            &endpoint_key(args)?,
        ),
        "consent-endpoint-remove" => t::consent::endpoint_remove(&clean(args, "name", 56)?),
        "consent-endpoint-mcp-set" => t::consent::endpoint_mcp_set(
            &clean(args, "name", 56)?,
            &clean(args, "kind", 8)?,
            &capped(&arg(args, "summary")?),
            &clean(args, "secrets", 200)?,
        ),
        "consent-endpoint-mcp-helper" => {
            t::consent::endpoint_mcp_helper(&clean(args, "command", HELPER_CHARS)?)
        }
        "consent-endpoint-mcp-remove" => t::consent::endpoint_mcp_remove(&clean(args, "name", 56)?),
        "consent-endpoint-claude-mcp-add" => t::consent::endpoint_claude_mcp_add(
            &clean(args, "name", 56)?,
            &clean(args, "kind", 8)?,
            &capped(&arg(args, "summary")?),
            &clean(args, "where", 8)?,
            &clean(args, "secrets", 200)?,
        ),
        "consent-endpoint-claude-mcp-remove" => {
            t::consent::endpoint_claude_mcp_remove(&clean(args, "name", 56)?)
        }
        "consent-endpoint-claude-mcp-login" => {
            t::consent::endpoint_claude_mcp_login(&clean(args, "name", 56)?)
        }
        "consent-delivery-train-on" => t::consent::delivery_train_on(&clean(args, "project", 80)?),
        "consent-delivery-train-on-all" => t::consent::delivery_train_on_all().to_owned(),
        "consent-delivery-train-resume" => t::consent::delivery_train_resume(
            &clean(args, "project", 80)?,
            &clean(args, "held", 200)?,
        ),
        "consent-autonomy-raise" => {
            let level = |name: &str| {
                notchling_engine::delivery::autonomy_level::Level::parse(&arg(args, name)?)
                    .map(crate::autonomy::model::title)
            };
            t::consent::autonomy_raise(
                &clean(args, "project", 80)?,
                level("from")?,
                level("level")?,
            )
        }
        "consent-github-create" => {
            github_line(t::consent::github_create(&clean(args, "org", 64)?), args)
        }
        "consent-github-link" => t::consent::github_link(&clean(args, "org", 64)?),
        "consent-github-forget" => github_forget_line(args)?,
        "consent-checks-approve" => {
            checks_line(args).unwrap_or_else(|| t::consent::checks_unshown().to_owned())
        }
        "consent-checks-setup-write" => t::consent::checks_setup_write(
            &whole(args, "project", card::PROJECT)?,
            &whole(args, "file", card::SET)?,
            &whole(args, "hash", card::HASH)?,
        ),
        "consent-checks-setup-script" => {
            let command = clean(args, "command", card::LIST)?;
            let runs = clean(args, "runs", card::STEPS)?;
            let body = match args.get("more").and_then(Value::as_u64).filter(|n| *n > 0) {
                Some(more) => [runs, t::consent::checks_setup_script_more(more)].join(" "),
                None => runs,
            };
            format!(
                "{}\n{}",
                t::consent::checks_setup_script(&command),
                t::consent::checks_setup_script_runs(&body)
            )
        }
        "consent-checks-setup-script-unshown" => {
            t::consent::checks_setup_script_unshown().to_owned()
        }
        "consent-checks-setup-gate" => t::consent::checks_setup_gate(
            &whole(args, "project", card::PROJECT)?,
            &whole(args, "set", card::SET)?,
            &clean(args, "retries", 4)?,
        ),
        "consent-checks-setup-feedback" => t::consent::checks_setup_feedback(
            &whole(args, "project", card::PROJECT)?,
            &clean(args, "tools", card::LIST)?,
        ),
        "consent-checks-setup-hook" => t::consent::checks_setup_hook().to_owned(),
        "consent-checks-setup-worktrees" => t::consent::checks_setup_worktrees().to_owned(),
        "consent-checks-setup-jobs-note" => t::consent::checks_setup_jobs_note().to_owned(),
        "consent-checks-setup-jobs-unread" => t::consent::checks_setup_jobs_unread().to_owned(),
        "consent-checks-undo" => t::consent::checks_undo(&whole(args, "project", card::PROJECT)?),
        "consent-checks-undo-line" => {
            t::consent::checks_undo_line(&whole(args, "line", card::LIST)?)
        }
        "consent-checks-gate-off" => {
            t::consent::checks_gate_off(&whole(args, "project", card::PROJECT)?)
        }
        "consent-checks-gate-set-retries" => t::consent::checks_gate_set_retries(
            &whole(args, "project", card::PROJECT)?,
            &clean(args, "to", 4)?,
            &clean(args, "from", 4)?,
        ),
        "consent-checks-gate-set-timeout-pass" => {
            t::consent::checks_gate_set_timeout_pass(&whole(args, "project", card::PROJECT)?)
        }
        "consent-checks-gate-set-timeout-block" => {
            t::consent::checks_gate_set_timeout_block(&whole(args, "project", card::PROJECT)?)
        }
        "consent-checks-gate-set-feedback-off" => t::consent::checks_gate_set_feedback_off(
            &whole(args, "project", card::PROJECT)?,
            &clean(args, "tool", 16)?,
        ),
        "consent-checks-gate-set-feedback-on" => t::consent::checks_gate_set_feedback_on(
            &whole(args, "project", card::PROJECT)?,
            &clean(args, "tool", 16)?,
        ),
        "consent-checks-gate-set-warm-off" => {
            t::consent::checks_gate_set_warm_off(&whole(args, "project", card::PROJECT)?)
        }
        "consent-checks-gate-set-warm-on" => {
            t::consent::checks_gate_set_warm_on(&whole(args, "project", card::PROJECT)?)
        }
        "consent-checks-features-new" => t::consent::checks_features_new(
            count(args)?,
            &whole(args, "project", card::PROJECT)?,
            &whole(args, "features", card::LIST)?,
            &clean(args, "hash", card::HASH)?,
        ),
        "consent-checks-features-replace" => t::consent::checks_features_replace(
            count(args)?,
            &whole(args, "project", card::PROJECT)?,
            &whole(args, "features", card::LIST)?,
            &clean(args, "hash", card::HASH)?,
        ),
        "consent-checks-features-steps" => t::consent::checks_features_steps(count(args)?),
        "consent-checks-features-no-steps" => t::consent::checks_features_no_steps().to_owned(),
        "consent-checks-features-targets" => t::consent::checks_features_targets(
            count(args)?,
            &whole(args, "targets", card::TARGETS)?,
        ),
        "consent-checks-features-journeys" => {
            let mut shown: Vec<String> = Vec::new();
            for item in args.get("journeys")?.as_array()? {
                shown.push(t::consent::checks_features_journey(
                    count(item)?,
                    &whole(item, "feature", 64)?,
                    &whole(item, "title", 200)?,
                ));
            }
            t::consent::checks_features_journeys(count(args)?, &shown.join("; "))
        }
        "consent-checks-gate-pause" => t::consent::checks_gate_pause(
            &clean(args, "session", 128)?,
            &whole(args, "project", card::PROJECT)?,
        ),
        "consent-checks-corrections-on" => t::consent::checks_corrections_on(
            &whole(args, "project", card::PROJECT)?,
            &clean(args, "cap", 4)?,
        ),
        "consent-checks-corrections-reader" => {
            t::consent::checks_corrections_reader(&clean(args, "reader", 120)?)
        }
        "consent-checks-corrections-no-reader" => {
            t::consent::checks_corrections_no_reader().to_owned()
        }
        "consent-checks-corrections-not-read" => {
            t::consent::checks_corrections_not_read(&clean(args, "tools", 120)?)
        }
        "consent-checks-rule-on" => t::consent::checks_rule_on(
            crate::checks::rules::title(&clean(args, "rule", 16)?)?,
            &whole(args, "project", card::PROJECT)?,
        ),
        "consent-checks-rule-off" => t::consent::checks_rule_off(
            crate::checks::rules::title(&clean(args, "rule", 16)?)?,
            &whole(args, "project", card::PROJECT)?,
        ),
        "consent-checks-rule-adds-bot" => t::consent::checks_rule_adds_bot(
            &clean(args, "bot", 64)?,
            &whole(args, "project", card::PROJECT)?,
        ),
        "consent-checks-lesson-off" => t::consent::checks_lesson_off(
            &whole(args, "lesson", card::LIST)?,
            &whole(args, "project", card::PROJECT)?,
        ),
        "consent-checks-lesson-on" => t::consent::checks_lesson_on(
            &whole(args, "lesson", card::LIST)?,
            &whole(args, "project", card::PROJECT)?,
        ),
        "consent-checks-lesson-ready" => t::consent::checks_lesson_ready().to_owned(),
        "consent-checks-lesson-carried" => t::consent::checks_lesson_carried().to_owned(),
        "consent-checks-lesson-why" => {
            t::consent::checks_lesson_why(&whole(args, "why", card::LIST)?)
        }
        "consent-cost-apply" => t::consent::cost_apply(count(args)?),
        "consent-cost-undo" => t::consent::cost_undo(count(args)?, cost_tool(&arg(args, "tool")?)),
        "consent-cost-restore" => t::consent::cost_restore(&clean(args, "file", 120)?),
        "consent-cost-profile" => t::consent::cost_profile(count(args)?),
        "consent-bots-install" => t::consent::bots_install(count(args)?, &arg(args, "template")?),
        "consent-bots-renew" => t::consent::bots_renew(
            &clean(args, "bot", 64)?,
            &whole(args, "project", card::PROJECT)?,
        ),
        "consent-bots-repository" => t::consent::bots_repository(&capped(&arg(args, "repo")?)),
        "consent-bots-say" => t::consent::bots_say(&clean(args, "bot", 64)?, &arg(args, "text")?),
        "consent-bots-remember" => {
            t::consent::bots_remember(&clean(args, "bot", 64)?, &arg(args, "text")?)
        }
        "consent-bots-remove" => t::consent::bots_remove(&clean(args, "bot", 64)?),
        "consent-bots-skill" => {
            t::consent::bots_skill(&clean(args, "bot", 64)?, &arg(args, "text")?)
        }
        "consent-bots-skill-remove" => {
            t::consent::bots_skill_remove(&clean(args, "bot", 64)?, &arg(args, "text")?)
        }
        "consent-bots-routine-on" => {
            t::consent::bots_routine_on(&clean(args, "bot", 64)?, &arg(args, "text")?)
        }
        "consent-bots-forget-episode" => {
            t::consent::bots_forget_episode(&clean(args, "bot", 64)?, &arg(args, "text")?)
        }
        "consent-bots-forget-about" => {
            t::consent::bots_forget_about(&clean(args, "bot", 64)?, &arg(args, "text")?)
        }
        "consent-bots-forget-all" => t::consent::bots_forget_all(&clean(args, "bot", 64)?),
        "consent-bots-secret-share" => {
            t::consent::bots_secret_share(&clean(args, "bot", 64)?, &clean(args, "text", 200)?)
        }
        "consent-bots-notes" => {
            t::consent::bots_notes(&clean(args, "bot", 64)?, &arg(args, "text")?)
        }
        "consent-bots-media-remove" => {
            t::consent::bots_media_remove(&clean(args, "bot", 64)?, &arg(args, "text")?)
        }
        "consent-bots-page-publish" => {
            t::consent::bots_page_publish(&clean(args, "bot", 64)?, &arg(args, "text")?)
        }
        "consent-bots-media-pin" => {
            t::consent::bots_media_pin(&clean(args, "bot", 64)?, &arg(args, "text")?)
        }
        "consent-bots-machine-pin" => {
            t::consent::bots_machine_pin(&clean(args, "bot", 64)?, &arg(args, "text")?)
        }
        "consent-bots-verify-settings" => {
            t::consent::bots_verify_settings(&clean(args, "project", 64)?, &arg(args, "text")?)
        }
        "consent-bots-review-settings" => {
            t::consent::bots_review_settings(&clean(args, "project", 64)?, &arg(args, "text")?)
        }
        "consent-bots-bot-settings" => {
            t::consent::bots_bot_settings(&clean(args, "project", 64)?, &arg(args, "text")?)
        }
        "consent-bots-publish-probe-live" => t::consent::bots_publish_probe_live(
            &clean(args, "issue", 12)?,
            &clean(args, "project", 64)?,
            &capped(&arg(args, "repo")?),
        ),
        "consent-bots-enable" => t::consent::bots_enable(
            &clean(args, "bot", 24)?,
            &clean(args, "project", 64)?,
            &clean(args, "repo", 140)?,
        ),
        "consent-bots-disable" => t::consent::bots_disable(
            &clean(args, "bot", 24)?,
            &clean(args, "project", 64)?,
            &clean(args, "repo", 140)?,
        ),
        "consent-bots-work-status" => t::consent::bots_work_status(&clean(args, "project", 64)?),
        "consent-bots-soul" => t::consent::bots_soul(&clean(args, "bot", 64)?, &arg(args, "text")?),
        "consent-bots-personal" => {
            t::consent::bots_personal(&clean(args, "bot", 64)?, &arg(args, "text")?)
        }
        "consent-output-remove" => t::consent::output_remove(
            &clean(args, "id", 24)?,
            &clean(args, "kind", 12)?,
            &clean(args, "bot", 24)?,
        ),
        "consent-output-remove-record" => t::consent::output_remove_record(&clean(args, "id", 24)?),
        "consent-install-backup" => t::consent::install_backup().to_owned(),
        "consent-update-app-detail" => t::consent::update_app_detail().to_owned(),
        "consent-update-app-pauses" => t::consent::update_app_pauses(count(args)?),
        "consent-update-app-jobs" => t::consent::update_app_jobs(count(args)?),
        "consent-update-app-shells" => t::consent::update_app_shells(count(args)?),
        "consent-cost-backup" => t::consent::install_backup().to_owned(),
        _ => return None,
    })
}

pub fn change_word(change: &str) -> String {
    match change {
        "create" => t::consent::install_part_create(),
        "update" => t::consent::install_part_update(),
        "remove" => t::consent::install_part_remove(),
        "restore" => t::consent::install_part_restore(),
        other => return other.to_owned(),
    }
    .to_owned()
}

pub fn part_title(part: &Part) -> String {
    t::consent::install_part_title(&change_word(&part.change), &part.path)
}

pub fn part_counts(part: &Part) -> String {
    t::consent::install_part_counts(&part.added.to_string(), &part.removed.to_string())
}

pub fn part_hash(part: &Part) -> Option<String> {
    let short = |hash: &str| hash.chars().take(8).collect::<String>();
    part.after
        .as_deref()
        .map(short)
        .map(|after| t::consent::install_part_hash(&after))
}

pub fn part_also(path: &str) -> String {
    t::consent::install_part_also(path)
}

pub fn part_field(field: &Field) -> String {
    t::consent::install_part_field(&field.name, &field.before, &field.after)
}

pub fn stale_note(paths: &[String]) -> String {
    if paths.is_empty() {
        t::consent::install_stale_request().to_owned()
    } else {
        t::consent::install_stale_parts(&paths.join(", "))
    }
}

pub fn applied_note(reply: &Value, parts: &[Part]) -> Option<String> {
    let states = reply.get("parts").and_then(Value::as_array)?;
    let of = |wanted: &str| -> Vec<String> {
        states
            .iter()
            .filter(|s| s.get("state").and_then(Value::as_str) == Some(wanted))
            .filter_map(|s| s.get("id").and_then(Value::as_str))
            .map(|id| {
                parts
                    .iter()
                    .find(|p| p.id == id)
                    .and_then(|p| {
                        p.title
                            .clone()
                            .filter(|t| !t.is_empty())
                            .or_else(|| (!p.path.is_empty()).then(|| p.path.clone()))
                    })
                    .unwrap_or_else(|| id.to_owned())
            })
            .collect()
    };
    let setup_card = parts.iter().any(|p| p.title.is_some());
    if setup_card {
        let needs_note = states.iter().any(|s| {
            matches!(
                s.get("state").and_then(Value::as_str),
                Some("pending" | "skipped" | "failed")
            )
        });
        if !needs_note {
            return None;
        }
        let lines: Vec<String> = states
            .iter()
            .map(|entry| {
                let id = entry.get("id").and_then(Value::as_str).unwrap_or("?");
                let raw_title = parts
                    .iter()
                    .find(|p| p.id == id)
                    .and_then(|p| {
                        p.title
                            .clone()
                            .filter(|t| !t.is_empty())
                            .or_else(|| (!p.path.is_empty()).then(|| p.path.clone()))
                    })
                    .unwrap_or_else(|| id.to_owned());
                let title = crate::bots::reviews::plain(&raw_title, 120);
                let state = entry.get("state").and_then(Value::as_str).unwrap_or("");
                let state_word = match state {
                    "done" => t::consent::checks_setup_part_state_done(),
                    "started" => t::consent::checks_setup_part_state_started(),
                    "queued" => t::consent::checks_setup_part_state_queued(),
                    "pending" => t::consent::checks_setup_part_state_pending(),
                    "skipped" => t::consent::checks_setup_part_state_skipped(),
                    "failed" => t::consent::checks_setup_part_state_failed(),
                    other => other,
                };
                let reason = entry
                    .get("reason")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty());
                let error = entry
                    .get("error")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty());
                let detail = match (state, reason, error) {
                    ("pending", Some("pending_gate"), _) => {
                        let step = entry
                            .get("failedStep")
                            .and_then(Value::as_str)
                            .unwrap_or("check");
                        let step = crate::bots::reviews::plain(step, 64);
                        Some(t::consent::checks_setup_part_reason_pending_gate(&step))
                    }
                    (_, Some("already_taken"), _) => {
                        Some(t::consent::checks_setup_part_reason_already_taken().to_owned())
                    }
                    (_, _, Some(err)) => Some(crate::bots::reviews::plain(err, 160)),
                    (_, Some("stale"), None) => {
                        Some(t::consent::checks_setup_part_reason_stale().to_owned())
                    }
                    (_, Some(other), None) => Some(crate::bots::reviews::plain(other, 64)),
                    (_, None, None) => None,
                };
                match detail {
                    Some(detail) if !detail.is_empty() => {
                        t::consent::checks_setup_part_line_detail(&title, state_word, &detail)
                    }
                    _ => t::consent::checks_setup_part_line(&title, state_word),
                }
            })
            .collect();
        return (!lines.is_empty()).then(|| lines.join("\n"));
    }
    let stale = of("stale");
    if !stale.is_empty() {
        return Some(stale_note(&stale));
    }
    let failed = of("failed");
    (!failed.is_empty()).then(|| t::consent::install_part_failed(&failed.join(", ")))
}

pub const PURPOSE_CHARS: usize = 200;
const HELPER_CHARS: usize = 12 * 1024;

pub fn capped(text: &str) -> String {
    let mut out: String = text.chars().take(PURPOSE_CHARS).collect();
    if text.chars().count() > PURPOSE_CHARS {
        out.push('\u{2026}');
    }
    out
}

pub fn bots_lines(view: &Value, now_ms: i64) -> Vec<String> {
    if let Some(change) = view
        .get("change")
        .filter(|c| super::consent_build::is_build(c))
    {
        return super::consent_build::lines(change, now_ms);
    }
    let Some(args) = view
        .get("change")
        .and_then(|c| c.get("apply"))
        .and_then(|a| a.get("args"))
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(project) = arg(args, "project") {
        out.push(t::consent::bots_project(&capped(&project)));
    }
    if let Some(root) = arg(args, "root") {
        out.push(t::consent::bots_root(&capped(&root)));
    }
    let Some(template) = arg(args, "template").and_then(|t| templates::find(&t)) else {
        return out;
    };
    let only: Vec<&str> = args
        .get("only")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let chosen: Vec<_> = template
        .bots
        .iter()
        .filter(|b| only.is_empty() || only.contains(&b.bot))
        .collect();
    let mut tools: Vec<&str> = Vec::new();
    let mut commands: Vec<&str> = Vec::new();
    for bot in &chosen {
        for tool in bot.tools {
            if !tools.contains(tool) {
                tools.push(tool);
            }
        }
        for command in bot.commands {
            if !commands.contains(command) {
                commands.push(command);
            }
        }
    }
    let days = (templates::GRANT_TTL_MS / 86_400_000).to_string();
    out.push(if tools.is_empty() && commands.is_empty() {
        t::consent::bots_grant_none(&days)
    } else if commands.is_empty() {
        t::consent::bots_grant_read(&tools.join(", "), &days)
    } else {
        t::consent::bots_grant(&tools.join(", "), &commands.join(", "), &days)
    });
    if let Some(schedule) = args.get("schedule") {
        let expr = schedule
            .get("expr")
            .and_then(Value::as_str)
            .or_else(|| schedule.as_str());
        let zone = schedule.get("tz").and_then(Value::as_str).unwrap_or("UTC");
        if let Some(expr) = expr {
            out.push(t::consent::bots_schedule(&capped(expr), &capped(zone)));
        }
    }
    out
}

fn sentence(first: &str, next: &str) -> String {
    [first, next].join(". ")
}
