use notchling_engine::forge::links;
use notchling_engine::inbox::{ActionId, Item, State};
use notchling_protocol::generated as wire;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboxOutcome {
    pub answered: bool,
    pub state: State,
    pub answer: Option<ActionId>,
}

pub fn name_of<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_default()
}

pub fn action_from(text: &str) -> Option<ActionId> {
    serde_json::from_value(serde_json::Value::from(text)).ok()
}

fn open_text(item: &Item, key: &str) -> Option<String> {
    item.open
        .as_ref()
        .and_then(|open| open.get(key))
        .and_then(serde_json::Value::as_str)
        .map(String::from)
}

const GRANT_NAME_CHARS: usize = 60;
const GRANT_LIST: usize = 24;

fn grant_text(value: &serde_json::Value) -> Option<String> {
    let text: String = value
        .as_str()?
        .chars()
        .filter(|c| !c.is_control() && !invisible(*c))
        .take(GRANT_NAME_CHARS)
        .collect();
    let text = text.trim().to_string();
    (!text.is_empty()).then_some(text)
}

fn invisible(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}'
        | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}' | '\u{E0000}'..='\u{E007F}')
}

fn grant_list(value: Option<&serde_json::Value>) -> Option<Vec<String>> {
    let list = value?.as_array()?;
    Some(
        list.iter()
            .filter_map(grant_text)
            .take(GRANT_LIST)
            .collect(),
    )
}

fn grant_model(value: Option<&serde_json::Value>) -> Option<(String, String, String)> {
    let value = value.filter(|v| v.is_object())?;
    Some((
        grant_text(value.get("tool")?)?,
        grant_text(value.get("model")?)?,
        grant_text(value.get("effort")?)?,
    ))
}

fn grant_of(item: &Item) -> Option<wire::InboxGrant> {
    let raw = item.open.as_ref()?.get("grant")?;
    if !raw.is_object() {
        return None;
    }
    let writer =
        grant_model(raw.get("writer")).map(|(tool, model, effort)| wire::InboxGrantWriter {
            tool: Some(tool),
            model: Some(model),
            effort: Some(effort),
        });
    let step_up =
        grant_model(raw.get("stepUp")).map(|(tool, model, effort)| wire::InboxGrantStepUp {
            tool: Some(tool),
            model: Some(model),
            effort: Some(effort),
        });
    Some(wire::InboxGrant {
        bot: raw.get("bot").and_then(grant_text),
        project: raw.get("project").and_then(grant_text),
        tools: grant_list(raw.get("tools")),
        paths: grant_list(raw.get("paths")),
        commands: grant_list(raw.get("commands")),
        network: raw.get("network").and_then(serde_json::Value::as_bool),
        publish: grant_list(raw.get("publish")),
        checks: raw.get("checks").and_then(serde_json::Value::as_bool),
        writer,
        step_up,
        expires_at: raw
            .get("expiresAt")
            .and_then(serde_json::Value::as_i64)
            .filter(|at| *at > 0),
    })
}

const VERDICT_WORD_CHARS: usize = 40;
const VERDICT_TEXT_CHARS: usize = 4_000;
const VERDICT_SLOT_CHARS: usize = 400;

fn verdict_text(value: Option<&serde_json::Value>, max: usize) -> Option<String> {
    let text: String = value?
        .as_str()?
        .chars()
        .filter(|c| !invisible(*c))
        .take(max)
        .collect();
    (!text.trim().is_empty()).then_some(text)
}

fn verdict_of(item: &Item) -> Option<wire::InboxVerdict> {
    let raw = item.open.as_ref()?.get("verdict")?;
    let word = |key: &str| verdict_text(raw.get(key), VERDICT_WORD_CHARS);
    Some(wire::InboxVerdict {
        repo: verdict_text(raw.get("repo"), GRANT_NAME_CHARS * 2),
        number: raw.get("number").and_then(serde_json::Value::as_i64),
        url: verdict_text(raw.get("url"), 300).filter(|u| links::is_page(u)),
        outcome: word("outcome"),
        trust: word("trust"),
        confidence: word("confidence"),
        comment: verdict_text(raw.get("comment"), VERDICT_TEXT_CHARS),
        slot: verdict_text(raw.get("slot"), VERDICT_SLOT_CHARS),
        status: word("status"),
        label: word("label"),
        closes: raw.get("closes").and_then(serde_json::Value::as_bool),
        editable: raw.get("editable").and_then(serde_json::Value::as_bool),
    })
}

pub fn wire_item(item: &Item) -> wire::InboxItem {
    let source = &item.source;
    let has_source = source.node.is_some() || source.session.is_some() || source.job.is_some();
    wire::InboxItem {
        id: item.id.clone(),
        kind: name_of(&item.kind),
        title: item.title.clone(),
        detail: item.detail.clone(),
        source: has_source.then(|| wire::InboxItemSource {
            node: source.node.clone(),
            session: source.session.clone(),
            job: source.job.clone(),
        }),
        created_ms: item.created_ms,
        expires_ms: item.expires_ms,
        closed_ms: item.closed_ms,
        actions: item
            .actions
            .iter()
            .map(|action| wire::InboxAction {
                id: name_of(&action.id),
                label: action.label.clone(),
                primary: action.primary,
            })
            .collect(),
        state: name_of(&item.state),
        answer: item.answer.map(|a| name_of(&a)),
        answered_by: item.answered_by.clone(),
        seen: item.seen,
        needs_you: (item.state == State::Open).then(|| item.needs_user()),
        blocking: item.blocking,
        waiting_since: item.waiting_since,
        waiter: item.waiter.map(|w| name_of(&w)),
        alert_actions: (!item.alert_actions.is_empty())
            .then(|| item.alert_actions.iter().map(name_of).collect()),
        note: item.note.clone(),
        outcome: item.outcome.as_ref().map(|outcome| wire::InboxItemOutcome {
            state: name_of(&outcome.state),
            reason: outcome.reason.clone(),
            at_ms: outcome.at_ms,
        }),
        work_item: open_text(item, "workItem"),
        project: open_text(item, "project"),
        grant: grant_of(item),
        verdict: verdict_of(item),
        place: item.place.as_ref().map(|place| wire::InboxItemPlace {
            machine: place.machine.clone(),
            machine_name: place.machine_name.clone(),
            session: place.session.clone(),
            session_name: place.session_name.clone(),
            branch: place.branch.clone(),
        }),
    }
}

pub fn answer_json(outcome: &InboxOutcome) -> serde_json::Value {
    let mut data = serde_json::json!({
        "answered": outcome.answered,
        "state": name_of(&outcome.state),
    });
    if let Some(answer) = outcome.answer {
        data["answer"] = serde_json::Value::from(name_of(&answer));
    }
    data
}
