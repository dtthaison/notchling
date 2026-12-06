use notchling_engine::tools::agy::{ConfigOption, ConfigValue};
use serde_json::Value;

use super::agy_options::parse_host_options;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HostState {
    pub open: bool,
    pub working: bool,
    pub terminal: bool,
    pub options: Vec<ConfigOption>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    pub model: Option<String>,
    pub mode: Option<String>,
    pub effort: Option<String>,
}

pub const MODES: [(&str, &str); 3] = [("plan", "Plan"), ("ask", "Ask"), ("edits", "Edits")];
pub const EFFORTS: [&str; 4] = ["low", "medium", "high", "off"];

pub fn parse(state: &Value, terminal: bool) -> HostState {
    let flag = |key: &str| state.get(key).and_then(Value::as_bool).unwrap_or(false);
    let open = flag("open");
    HostState {
        open,
        working: open && flag("working"),
        terminal: terminal && !open,
        options: parse_host_options(state),
    }
}

fn option(id: &str, name: &str, current: &str, values: &[(&str, &str)]) -> ConfigOption {
    ConfigOption {
        id: id.to_owned(),
        name: name.to_owned(),
        current: current.to_owned(),
        values: values
            .iter()
            .map(|(value, name)| ConfigValue {
                value: (*value).to_owned(),
                name: (*name).to_owned(),
            })
            .collect(),
    }
}

pub fn closed_options(kept: &Kept) -> Vec<ConfigOption> {
    let mode = kept.mode.as_deref().unwrap_or("ask");
    let mut modes = MODES.to_vec();
    if mode == "full" {
        modes.push(("full", "Full"));
    }
    let efforts: Vec<(&str, &str)> = EFFORTS.iter().map(|e| (*e, *e)).collect();
    vec![
        option("mode", "Mode", mode, &modes),
        option(
            "effort",
            "Effort",
            kept.effort.as_deref().unwrap_or(""),
            &efforts,
        ),
    ]
}

pub fn asks_full_again(config: &str, value: &str, asked: bool) -> bool {
    config == "mode" && value == "full" && !asked
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn hosted() -> Value {
        json!({"id": "notchling:a1", "open": true, "working": true, "options": [
            {"id": "model", "name": "Model", "current": "m1", "values": [
                {"value": "m1", "name": "m1"}, {"value": "m2", "name": "m2"}]},
            {"id": "mode", "name": "Mode", "current": "ask", "values": [
                {"value": "plan", "name": "Plan"}, {"value": "ask", "name": "Ask"}]},
            {"id": "effort", "name": "Effort", "current": "default", "values": [
                {"value": "default", "name": "The model's own"}, {"value": "low", "name": "low"}]}
        ]})
    }

    #[test]
    fn a_hosted_state_carries_the_host_options_and_whether_a_turn_runs() {
        let state = parse(&hosted(), false);
        assert!(state.open && state.working && !state.terminal);
        assert_eq!(
            state
                .options
                .iter()
                .map(|o| o.id.as_str())
                .collect::<Vec<_>>(),
            ["model", "mode", "effort"]
        );
    }

    #[test]
    fn a_closed_host_has_no_options_and_a_held_lease_means_a_terminal() {
        let closed = json!({"id": "notchling:a1", "open": false, "working": false, "options": []});
        assert_eq!(parse(&closed, false), HostState::default());
        assert!(parse(&closed, true).terminal);
        assert!(!parse(&hosted(), true).terminal);
    }

    #[test]
    fn a_closed_session_offers_the_modes_and_efforts_it_can_save() {
        let options = closed_options(&Kept {
            mode: Some("plan".into()),
            effort: Some("high".into()),
            ..Kept::default()
        });
        assert_eq!(options[0].current, "plan");
        assert_eq!(options[0].values.len(), 3);
        assert_eq!(options[1].current, "high");
        let full = closed_options(&Kept {
            mode: Some("full".into()),
            ..Kept::default()
        });
        assert!(full[0].values.iter().any(|v| v.value == "full"));
    }

    #[test]
    fn full_needs_one_more_pick_and_nothing_else_does() {
        assert!(asks_full_again("mode", "full", false));
        assert!(!asks_full_again("mode", "full", true));
        assert!(!asks_full_again("mode", "plan", false));
        assert!(!asks_full_again("model", "full", false));
    }
}
