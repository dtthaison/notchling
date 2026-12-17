use notchling_locale::{self as t, Text};
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::Mutex;

use super::settings::{agent_share_skills_row, choice, value, Field, Press, Row, Section, Unit};
use notchling_engine::settings::spec;

pub const ENDPOINT_KEY: &str = "agentDefaultEndpoint";
pub const MODE_KEY: &str = "agentDefaultMode";
pub const IDLE_KEY: &str = "agentIdleMinutes";

const MODES: [(&str, Text); 4] = [
    ("plan", t::settings::AGENT_DEFAULT_MODE_PLAN),
    ("ask", t::settings::AGENT_DEFAULT_MODE_ASK),
    ("edits", t::settings::AGENT_DEFAULT_MODE_EDITS),
    ("auto", t::settings::AGENT_DEFAULT_MODE_AUTO),
];

static NAMES: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());

fn interned(name: &str) -> &'static str {
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(known) = names.get(name) {
        return known;
    }
    let leaked: &'static str = Box::leak(name.to_owned().into_boxed_str());
    names.insert(leaked);
    leaked
}

fn endpoint_row(read: &dyn Fn(&str) -> Option<Value>, endpoints: &[String]) -> Row {
    let selected = value(read, ENDPOINT_KEY)
        .and_then(|v| v.as_str().map(|s| s.trim().to_lowercase()))
        .unwrap_or_default();
    let mut names: Vec<&str> = endpoints.iter().map(String::as_str).collect();
    if !selected.is_empty() && !names.contains(&selected.as_str()) {
        names.push(&selected);
    }
    let mut options = vec![("", t::settings::agent_endpoint_none())];
    options.extend(names.into_iter().map(|n| {
        let name = interned(n);
        (name, name)
    }));
    Row {
        key: ENDPOINT_KEY,
        title: t::settings::agent_default_endpoint(),
        field: Field::List { options, selected },
    }
}

fn idle_row(read: &dyn Fn(&str) -> Option<Value>) -> Row {
    let (min, max) = spec(IDLE_KEY).and_then(|s| s.range).unwrap_or((1, 120));
    Row {
        key: IDLE_KEY,
        title: t::settings::agent_idle_minutes(),
        field: Field::Stepper {
            value: value(read, IDLE_KEY)
                .and_then(|v| v.as_i64())
                .unwrap_or(10)
                .clamp(min, max),
            min,
            max,
            step: 5,
            unit: Unit::Minutes,
        },
    }
}

pub fn section(read: &dyn Fn(&str) -> Option<Value>, endpoints: &[String]) -> Section {
    Section {
        title: t::settings::section_notchling_agent(),
        rows: vec![
            endpoint_row(read, endpoints),
            Row {
                key: "",
                title: t::settings::agent_endpoints(),
                field: Field::Press(Press::ManageEndpoints),
            },
            choice(read, MODE_KEY, t::settings::agent_default_mode(), &MODES),
            idle_row(read),
            agent_share_skills_row(read),
        ],
        footer: Some(t::settings::footer_notchling_agent()),
    }
}

#[cfg(test)]
#[path = "settings_agent_tests.rs"]
mod tests;
