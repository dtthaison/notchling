use super::alerts::alert_actions;
use super::kinds::{
    spec, ACCOUNT, AGENT_MCP, APP_UPDATE, AUTONOMY, BOT_CHANGE, CHECKS_APPROVE, CHECKS_SETUP,
    CLAUDE_MCP, CLUSTER, COST_PROFILE, DELIVERY_TRAIN, DISK_CLEAN, DISPATCH, ENDPOINT, FILE_EDIT,
    GITHUB_APP, INSTALL, JOB, JOB_STOP, MACHINE, MODEL, OUTBOX, OUTPUT_CHANGE, PLAN,
    SECRET_REQUEST, SESSION, SESSION_STOP, SETTING, SWITCH, UPDATE, WORK_APPROVE, WORK_PRIORITY,
    WORK_REJECT, WORK_RETRY, WORK_STEER,
};
use super::model::{AnswerOn, Consent};
use crate::inbox::{Action, ActionId, Item, Kind, Place, Source, State};
use serde_json::{json, Value};

pub const TITLE_CHARS: usize = 80;
pub const DETAIL_CHARS: usize = 400;

pub fn item_id(row: &Consent, raised_ms: i64) -> String {
    format!("consent:{}:{raised_ms}", row.id)
}

pub fn consent_of(item_id: &str) -> Option<&str> {
    let rest = item_id.strip_prefix("consent:")?;
    rest.split(':').next().filter(|id| !id.is_empty())
}

fn cut(text: &str, chars: usize) -> String {
    if text.chars().count() <= chars {
        return text.to_string();
    }
    let mut out: String = text.chars().take(chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn tool_label(tool: &str) -> &'static str {
    match tool {
        "claude" => "Claude Code",
        "codex" => "Codex",
        "antigravity" => "Antigravity",
        "shell" => "A program",
        _ => "An agent",
    }
}

fn shown(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => "unset".to_string(),
        other => other.to_string(),
    }
}

fn change_title(row: &Consent) -> String {
    row.change
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or(&row.target)
        .to_string()
}

fn session_name(row: &Consent) -> String {
    let name = row.change.get("name").and_then(Value::as_str).unwrap_or("");
    let base = name.rsplit('/').find(|p| !p.is_empty()).unwrap_or(name);
    if base.is_empty() {
        "a session".to_string()
    } else {
        base.to_string()
    }
}

fn session_title(row: &Consent, who: &str) -> String {
    let name = session_name(row);
    match row.change.get("action").and_then(Value::as_str) {
        Some("start") => format!("{who} asks to start a session in {name}"),
        Some("say") => format!("{who} asks to send a message to {name}"),
        Some("stop") => format!("{who} asks to stop {name}"),
        Some("interrupt") => format!("{who} asks to interrupt {name}"),
        Some("remove") => format!("{who} asks to remove {name}"),
        Some("resume") => format!("{who} asks to resume {name}"),
        Some("choose") => format!("{who} asks to answer a question of {name}"),
        Some("run") => format!("{who} asks to run a command in {name}"),
        Some("pick") if row.change.get("dismiss") == Some(&Value::Bool(true)) => {
            format!("{who} asks to dismiss a dialog in {name}")
        }
        Some("pick") => format!("{who} asks to pick an option in a dialog of {name}"),
        Some("browse") if row.change.get("on") == Some(&Value::Bool(true)) => {
            format!("{who} asks to turn Chrome on for {name}")
        }
        Some("browse") => format!("{who} asks to turn Chrome off for {name}"),
        Some("tune") => format!("{who} asks to change an option of {name}"),
        _ => format!("{who} asks for your yes"),
    }
}

fn session_detail(row: &Consent) -> String {
    match row.change.get("action").and_then(Value::as_str) {
        Some("stop" | "interrupt") => {
            "It only stops the session. Open the card on your Mac to see more.".to_string()
        }
        _ => "Open the card on your Mac to read what it would do.".to_string(),
    }
}

fn machine_name(row: &Consent) -> String {
    let name = row
        .change
        .get("machine")
        .and_then(Value::as_str)
        .unwrap_or("");
    if name.is_empty() {
        "another machine".to_string()
    } else {
        name.to_string()
    }
}

fn job_title(row: &Consent, who: &str) -> String {
    let machine = machine_name(row);
    match row.change.get("action").and_then(Value::as_str) {
        Some("dispatch") => format!("{who} asks to run a job on {machine}"),
        Some("tail") => format!("{who} asks to read a job on {machine}"),
        Some("return") => format!("{who} asks to bring back the files of a job on {machine}"),
        Some("stop") => format!("{who} asks to stop a job on {machine}"),
        _ => format!("{who} asks for your yes"),
    }
}

fn job_detail(row: &Consent) -> String {
    match row.change.get("action").and_then(Value::as_str) {
        Some("stop") => "It only stops the job. Open the card on your Mac to see more.".to_string(),
        _ => "Open the card on your Mac to read what it would do.".to_string(),
    }
}

fn cluster_title(row: &Consent, who: &str) -> String {
    let machine = machine_name(row);
    match row.change.get("action").and_then(Value::as_str) {
        Some("create") => format!("{who} asks to create a cluster"),
        Some("token") => format!("{who} asks for a join token"),
        Some("invite") => format!("{who} asks to invite a machine to the cluster"),
        Some("member") => format!("{who} asks to change {machine} in the cluster"),
        Some("remove") => format!("{who} asks to remove {machine} from the cluster"),
        Some("allow") => format!("{who} asks to change the secrets {machine} may use"),
        Some("main") => format!("{who} asks to change a main session of the cluster"),
        Some("failover") => format!("{who} asks to change the cluster's failover"),
        Some("move_home") => format!("{who} asks to make {machine} the cluster's primary"),
        Some("move_now") => format!("{who} asks to finish moving the cluster's primary"),
        _ => format!("{who} asks for your yes"),
    }
}

fn tool_word(row: &Consent) -> &'static str {
    match row.change.get("tool").and_then(Value::as_str) {
        Some("codex") => "Codex",
        Some("antigravity") => "Antigravity",
        _ => "Claude Code",
    }
}

fn bot_title(row: &Consent, who: &str) -> String {
    match row.change.get("action").and_then(Value::as_str) {
        Some("say") => format!("{who} asks to message your bot"),
        Some("remember") => format!("{who} asks your bot to remember a note"),
        Some("remove") => format!("{who} asks to remove a broken bot record"),
        Some("skill") => format!("{who} asks to give your bot a skill"),
        Some("soul") => format!("{who} asks to change how your bot talks"),
        Some("personal") => format!("{who} asks to set up your Assistant"),
        Some("skill_remove") => format!("{who} asks to remove a skill from your bot"),
        Some("routine_on") => format!("{who} asks to turn on a routine of your bot"),
        Some("forget_episode") => format!("{who} asks your bot to forget a conversation"),
        Some("forget_about") => crate::words::consent::bots_title_forget_about(who),
        Some("forget_all") => crate::words::consent::bots_title_forget_all(who),
        Some("notes") => crate::words::consent::bots_title_notes(who),
        Some("media_remove") => crate::words::consent::bots_title_media_remove(who),
        Some("media_pin") => crate::words::consent::bots_title_media_pin(who),
        Some("machine_pin") => crate::words::consent::bots_title_machine_pin(who),
        Some("bot_settings") => crate::words::consent::bots_title_bot_settings(who),
        _ => format!("{who} asks to set up a bot"),
    }
}

fn account_title(row: &Consent, who: &str) -> String {
    let tool = tool_word(row);
    match row.change.get("action").and_then(Value::as_str) {
        Some("switch") => format!("{who} asks to switch your {tool} account"),
        Some("add") => format!("{who} asks to add a {tool} account"),
        Some("remove") => format!("{who} asks to remove a {tool} account"),
        Some("refresh") => format!("{who} asks to read limits for your {tool} account"),
        Some("move_all") => format!("{who} asks to move sessions to the main login"),
        Some("move") => format!("{who} asks to move a session to another login"),
        Some("lane_create") => format!("{who} asks to open a lane"),
        Some("lane_remove") => format!("{who} asks to close a lane"),
        Some("lane_switch") => format!("{who} asks to change the account of a lane"),
        Some("lane_restart_service") => format!("{who} asks to restart the service of a lane"),
        Some("login") => format!("{who} asks to sign in again to your {tool} account"),
        _ => format!("{who} asks for your yes"),
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit('/')
        .find(|part| !part.is_empty())
        .unwrap_or(path)
}

fn file_edit_detail(row: &Consent) -> String {
    let rest = "Open it on your Mac to edit. The agent learns only whether you saved it.";
    if row.change.get("outside") == Some(&Value::Bool(false)) {
        format!("{} is in the session's folder. {rest}", row.target)
    } else {
        format!("{} is outside the session's folder. {rest}", row.target)
    }
}

pub fn title_of(row: &Consent) -> String {
    let who = tool_label(&row.tool);
    let text = match row.kind.as_str() {
        SETTING => format!("{who} asks to change {}", change_title(row)),
        SECRET_REQUEST => format!("{who} asks you to add the secret {}", row.target),
        SESSION | SESSION_STOP => session_title(row, who),
        DISPATCH | JOB | JOB_STOP => job_title(row, who),
        CLUSTER => cluster_title(row, who),
        ACCOUNT => account_title(row, who),
        MACHINE => format!("{who} asks to change a machine"),
        UPDATE => format!("{who} asks to update a tool"),
        INSTALL => format!("{who} asks to set up Notchling"),
        COST_PROFILE => format!("{who} asks to change the Cost Profile"),
        MODEL => model_title(row, who),
        BOT_CHANGE => bot_title(row, who),
        WORK_APPROVE => format!("{who} asks to start a work item"),
        WORK_REJECT => format!("{who} asks to close a work item"),
        WORK_RETRY => format!("{who} asks to retry a work item"),
        WORK_PRIORITY => format!("{who} asks to raise a work item's priority"),
        WORK_STEER => format!("{who} asks to steer a work item"),
        PLAN => format!("{who} has a plan for you"),
        OUTPUT_CHANGE => format!("{who} asks to change an output"),
        ENDPOINT => format!("{who} asks to change a Notchling Agent endpoint"),
        AGENT_MCP => format!("{who} asks to change a Notchling Agent MCP server"),
        CLAUDE_MCP => format!("{who} asks to change a Claude Code MCP server"),
        DELIVERY_TRAIN if row.change["action"] == "permission" => {
            format!("{who} asks to turn on a GitHub switch")
        }
        DELIVERY_TRAIN if row.change["action"] == "merge" => {
            format!("{who} asks to turn on the merge switch")
        }
        DELIVERY_TRAIN => format!("{who} asks to turn on the delivery train"),
        CHECKS_APPROVE => format!("{who} asks you to approve a check set"),
        CHECKS_SETUP => format!("{who} asks to set up a project"),
        FILE_EDIT => format!("{who} asks you to edit {}", file_name(&row.target)),
        GITHUB_APP => github_title(row, who),
        OUTBOX => outbox_title(row, who),
        APP_UPDATE => app_update_title(row, who),
        AUTONOMY => autonomy_title(row, who),
        DISK_CLEAN => crate::words::disk::clean_title(who),
        _ => format!("{who} asks for your yes"),
    };
    cut(&text, TITLE_CHARS)
}

fn model_title(row: &Consent, who: &str) -> String {
    match row.change.get("action").and_then(Value::as_str) {
        Some("remove") => format!("{who} asks to remove a model"),
        Some("settings") => format!("{who} asks to change Semantic Search"),
        _ => format!("{who} asks to download a model"),
    }
}

fn outbox_title(row: &Consent, who: &str) -> String {
    use crate::words::consent as words;
    let name = session_name(row);
    match row.change.get("action").and_then(Value::as_str) {
        Some("edit") => words::outbox_title_edit(who, &name),
        Some("remove") => words::outbox_title_remove(who, &name),
        Some("hold") if row.change.get("on") == Some(&Value::Bool(false)) => {
            words::outbox_title_release(who, &name)
        }
        Some("hold") => words::outbox_title_hold(who, &name),
        Some("resend") => words::outbox_title_resend(who, &name),
        _ => words::outbox_title_discard(who, &name),
    }
}

fn app_update_title(row: &Consent, who: &str) -> String {
    let from = row.change.get("from").and_then(Value::as_str).unwrap_or("");
    let to = row
        .change
        .get("to")
        .and_then(Value::as_str)
        .unwrap_or(&row.target);
    crate::words::consent::update_app_title(who, from, to)
}

fn autonomy_title(row: &Consent, who: &str) -> String {
    let project = row
        .change
        .get("project")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let level = row
        .change
        .get("to")
        .and_then(Value::as_str)
        .and_then(crate::delivery::autonomy_level::Level::parse)
        .unwrap_or_default();
    let level = match level {
        crate::delivery::autonomy_level::Level::Ask => crate::words::settings::autonomy_ask(),
        crate::delivery::autonomy_level::Level::Tiered => crate::words::settings::autonomy_tiered(),
        crate::delivery::autonomy_level::Level::Full => crate::words::settings::autonomy_full(),
    };
    crate::words::consent::autonomy_title(who, project, level)
}

fn github_title(row: &Consent, who: &str) -> String {
    match row.change.get("action").and_then(Value::as_str) {
        Some("create") => format!("{who} asks to create a GitHub bot"),
        Some("link") => format!("{who} asks to link a GitHub bot"),
        Some("forget") => format!("{who} asks to forget the GitHub bot"),
        _ => format!("{who} asks to change the GitHub bot"),
    }
}

pub fn detail_of(row: &Consent) -> String {
    let text = match row.kind.as_str() {
        SETTING if row.change.get("text") == Some(&Value::Bool(true)) => {
            format!(
                "{} would change. The new value is on the card.",
                change_title(row)
            )
        }
        SETTING => {
            let before = row.change.get("before").map(shown).unwrap_or_default();
            let after = row.change.get("after").map(shown).unwrap_or_default();
            format!(
                "{} is now {before}. It would become {after}.",
                change_title(row)
            )
        }
        SECRET_REQUEST => {
            "Open the form on your Mac to add it. Its value never reaches the agent.".to_string()
        }
        FILE_EDIT => file_edit_detail(row),
        APP_UPDATE => crate::words::consent::update_app_detail().to_string(),
        SESSION | SESSION_STOP => session_detail(row),
        DISPATCH | JOB | JOB_STOP => job_detail(row),
        CLUSTER | ACCOUNT | MACHINE | UPDATE | INSTALL | COST_PROFILE | MODEL | BOT_CHANGE
        | WORK_APPROVE | WORK_REJECT | WORK_RETRY | WORK_PRIORITY | WORK_STEER | PLAN
        | OUTPUT_CHANGE | ENDPOINT | AGENT_MCP | DELIVERY_TRAIN | CLAUDE_MCP | CHECKS_APPROVE
        | CHECKS_SETUP | GITHUB_APP | OUTBOX | AUTONOMY | DISK_CLEAN => {
            "Open the card on your Mac to read what it would do.".to_string()
        }
        _ => String::new(),
    };
    cut(&text, DETAIL_CHARS)
}

fn action(id: ActionId, label: &str, primary: bool) -> Action {
    Action {
        id,
        label: label.to_string(),
        primary,
    }
}

fn is_work_kind(kind: &str) -> bool {
    matches!(
        kind,
        WORK_APPROVE | WORK_REJECT | WORK_RETRY | WORK_PRIORITY | WORK_STEER | PLAN | OUTPUT_CHANGE
    )
}

fn grant_field<'a>(change: &'a Value, key: &str) -> Option<&'a Value> {
    change
        .get(key)
        .or_else(|| change.pointer("/apply/args")?.get(key))
}

pub fn grant_of(row: &Consent) -> Option<Value> {
    if row.kind != BOT_CHANGE || row.change.get("action").and_then(Value::as_str) != Some("grant") {
        return None;
    }
    let change = &row.change;
    let mut grant = json!({});
    for key in [
        "bot",
        "project",
        "tools",
        "paths",
        "commands",
        "network",
        "expiresAt",
    ] {
        if let Some(value) = grant_field(change, key) {
            grant[key] = value.clone();
        }
    }
    if let Some(powers) = grant_field(change, "powers").filter(|p| p.is_object()) {
        for (from, to) in [
            ("publish", "publish"),
            ("checks", "checks"),
            ("writer", "writer"),
            ("stepUp", "stepUp"),
        ] {
            if let Some(value) = powers.get(from) {
                grant[to] = value.clone();
            }
        }
    }
    Some(grant)
}

pub fn item(row: &Consent, raised_ms: i64) -> Item {
    let kind = spec(&row.kind).map_or(Kind::Consent, |k| k.item);
    let actions = match row.answer_on {
        AnswerOn::MacOrPhone => vec![
            action(ActionId::Allow, "Allow", true),
            action(ActionId::Deny, "Deny", false),
        ],
        AnswerOn::Mac => vec![
            action(ActionId::Deny, "Deny", false),
            action(ActionId::Open, "Open on Mac", true),
        ],
    };
    let mut open = json!({"consent": row.id, "kind": row.kind});
    if row.kind == SECRET_REQUEST {
        open["vault_request"] = json!(row.id);
    }
    if row.kind == FILE_EDIT {
        open["file_edit"] = json!(row.target);
        open["file_edit_secret"] = json!(row.change.get("secret") == Some(&Value::Bool(true)));
    }
    if is_work_kind(&row.kind) {
        for (from, to) in [("item", "workItem"), ("project", "project")] {
            if let Some(text) = row.change.get(from).and_then(Value::as_str) {
                open[to] = json!(text);
            }
        }
    }
    if let Some(grant) = grant_of(row) {
        open["grant"] = grant;
    }
    Item {
        id: item_id(row, raised_ms),
        kind,
        title: title_of(row),
        detail: detail_of(row),
        source: Source {
            node: None,
            session: row.session.clone(),
            job: None,
        },
        created_ms: row.created_ms,
        expires_ms: Some(row.expires_ms),
        actions,
        state: State::Open,
        answer: None,
        answered_by: None,
        seen: false,
        open: Some(open),
        closed_ms: None,
        switch: (row.kind == SWITCH).then(|| row.target.clone()),
        alert_actions: alert_actions(row),
        place: row.session.clone().map(|session| Place {
            session: Some(session),
            ..Place::default()
        }),
        ..Item::default()
    }
}
