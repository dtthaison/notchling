use notchling_locale as t;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolLine {
    pub title: String,
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleRow {
    pub id: String,
    pub on: bool,
    pub feature: String,
    pub settable: bool,
    pub broken: bool,
    pub tools: Vec<ToolLine>,
}

impl RuleRow {
    pub fn switchable(&self) -> bool {
        self.settable && !self.broken
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    pub project: String,
    pub rows: Vec<RuleRow>,
}

pub fn title(id: &str) -> Option<&'static str> {
    Some(match id {
        "proven" => t::settings::checks_rules_proven_title(),
        "person" => t::settings::checks_rules_person_title(),
        "grader" => t::settings::checks_rules_grader_title(),
        "doors" => t::settings::checks_rules_doors_title(),
        "corrections" => t::settings::checks_rules_corrections_title(),
        _ => return None,
    })
}

pub fn detail(id: &str) -> Option<&'static str> {
    Some(match id {
        "proven" => t::settings::checks_rules_proven_detail(),
        "person" => t::settings::checks_rules_person_detail(),
        "grader" => t::settings::checks_rules_grader_detail(),
        "doors" => t::settings::checks_rules_doors_detail(),
        "corrections" => t::settings::checks_rules_corrections_detail(),
        _ => return None,
    })
}

pub fn feature_line(feature: &str) -> Option<String> {
    let name = match feature {
        "gate_on_stop" => t::settings::checks_gate_title(),
        "reviewer" => t::settings::checks_rules_feature_reviewer(),
        "verifier" => t::settings::checks_rules_feature_verifier(),
        "delivery_tiers" => t::settings::checks_rules_feature_delivery(),
        "mistake_log" => t::settings::checks_rules_feature_mistakes(),
        _ => return None,
    };
    Some(t::settings::checks_rules_switches(name))
}

pub fn tool_line(tool: &ToolLine) -> String {
    match tool.kind.as_str() {
        "pull_request" => t::settings::checks_rules_tool_pr(&tool.title),
        "gap" | "not_applicable" => t::settings::checks_rules_tool_gap(&tool.title),
        "fallback" => t::settings::checks_gate_tool_after(&tool.title),
        _ => t::settings::checks_gate_tool_holds(&tool.title),
    }
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_string)
}

pub fn parse(reply: &Value) -> Option<Rules> {
    let rows = reply
        .get("rules")?
        .as_array()?
        .iter()
        .filter_map(|row| {
            let id = text(row, "rule")?;
            title(&id)?;
            let tools = row
                .get("coverage")
                .and_then(Value::as_array)
                .map(|tools| {
                    tools
                        .iter()
                        .filter_map(|tool| {
                            Some(ToolLine {
                                title: text(tool, "title")?,
                                kind: text(tool, "kind")?,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(RuleRow {
                id,
                on: row.get("on").and_then(Value::as_bool).unwrap_or(false),
                feature: text(row, "feature").unwrap_or_default(),
                settable: row
                    .get("settable")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                broken: row.get("broken").and_then(Value::as_bool).unwrap_or(false),
                tools,
            })
        })
        .collect();
    Some(Rules {
        project: text(reply, "project").unwrap_or_default(),
        rows,
    })
}
