use super::*;
use crate::accounts::agent::parse_endpoints;
use crate::sheets::settings::change;
use serde_json::json;

fn names() -> Vec<Endpoint> {
    parse_endpoints(&json!({"endpoints": [
        {"name": "gpu", "url": "http://127.0.0.1:8000/v1", "models": ["qwen-small", "shared"]},
        {"name": "alt", "url": "http://127.0.0.1:8001/v1", "models": ["shared", "llama-big"]},
    ]}))
}

fn row<'a>(section: &'a Section, key: &str) -> &'a Row {
    section
        .rows
        .iter()
        .find(|r| r.key == key)
        .unwrap_or_else(|| panic!("no row {key}"))
}

#[test]
fn the_section_has_the_four_rows_and_the_accounts_button() {
    let section = section(&|_| None, &names());
    assert_eq!(section.title, "Notchling Agent");
    let keys: Vec<&str> = section.rows.iter().map(|r| r.key).collect();
    assert_eq!(
        keys,
        [
            "agentDefaultEndpoint",
            "",
            "agentDefaultMode",
            "agentAutoReviewer",
            "agentIdleMinutes",
            "agentShareClaudeSkills"
        ]
    );
    assert_eq!(section.rows[1].field, Field::Press(Press::ManageEndpoints));
    for r in section.rows.iter().filter(|r| !r.key.is_empty()) {
        assert!(spec(r.key).is_some(), "{}", r.key);
    }
}

#[test]
fn the_endpoint_list_shows_the_saved_endpoints_after_none() {
    let section = section(&|_| None, &names());
    let Field::List { options, selected } = &row(&section, ENDPOINT_KEY).field else {
        panic!("a list");
    };
    let shown: Vec<&str> = options.iter().map(|(_, title)| *title).collect();
    assert_eq!(shown, ["None", "alt", "gpu"]);
    assert_eq!(selected, "");
}

#[test]
fn choosing_an_endpoint_saves_its_name_and_none_clears_it() {
    let section = section(&|_| None, &names());
    let endpoint = row(&section, ENDPOINT_KEY);
    assert_eq!(change(endpoint, "gpu"), Some((ENDPOINT_KEY, json!("gpu"))));
    assert_eq!(change(endpoint, ""), Some((ENDPOINT_KEY, json!(""))));
    assert_eq!(change(endpoint, "other"), None);
}

#[test]
fn a_default_that_is_no_longer_saved_still_shows_as_the_choice() {
    let read = |key: &str| (key == ENDPOINT_KEY).then(|| json!("gone"));
    let section = section(&read, &names());
    let Field::List { options, selected } = &row(&section, ENDPOINT_KEY).field else {
        panic!("a list");
    };
    assert_eq!(selected, "gone");
    assert!(options.iter().any(|(value, _)| *value == "gone"));
}

#[test]
fn the_mode_has_plan_ask_edits_and_auto_never_full_and_starts_on_ask() {
    let section = section(&|_| None, &[]);
    let mode = row(&section, MODE_KEY);
    let Field::Choice { options, selected } = &mode.field else {
        panic!("a choice");
    };
    let values: Vec<&str> = options.iter().map(|(v, _)| *v).collect();
    assert_eq!(values, ["plan", "ask", "edits", "auto"]);
    assert_eq!(selected, "ask");
    assert_eq!(change(mode, "edits"), Some((MODE_KEY, json!("edits"))));
    assert_eq!(change(mode, "auto"), Some((MODE_KEY, json!("auto"))));
    assert_eq!(change(mode, "full"), None);
}

#[test]
fn the_reviewer_starts_on_the_read_role_and_lists_only_models_an_endpoint_serves() {
    let section = section(&|_| None, &names());
    let reviewer = row(&section, REVIEWER_KEY);
    let Field::List { options, selected } = &reviewer.field else {
        panic!("a list");
    };
    assert_eq!(selected, READ_ROLE);
    assert_eq!(options[0], (READ_ROLE, "Read Role"));
    let listed: Vec<&str> = options.iter().skip(1).map(|(value, _)| *value).collect();
    assert_eq!(listed, ["shared", "llama-big", "qwen-small"]);
    let model = options[1].0;
    assert_eq!(change(reviewer, model), Some((REVIEWER_KEY, json!(model))));
    assert_eq!(
        change(reviewer, READ_ROLE),
        Some((REVIEWER_KEY, json!(READ_ROLE)))
    );
    assert_eq!(change(reviewer, "nonsense-model"), None);
}

#[test]
fn with_no_endpoint_the_reviewer_lists_only_the_read_role() {
    let section = section(&|_| None, &[]);
    let Field::List { options, .. } = &row(&section, REVIEWER_KEY).field else {
        panic!("a list");
    };
    assert_eq!(options.len(), 1);
}

#[test]
fn a_saved_reviewer_model_missing_from_the_catalog_still_shows() {
    let read = |key: &str| (key == REVIEWER_KEY).then(|| json!("my-model"));
    let section = section(&read, &[]);
    let Field::List { options, selected } = &row(&section, REVIEWER_KEY).field else {
        panic!("a list");
    };
    assert_eq!(selected, "my-model");
    assert!(options.iter().any(|(value, _)| *value == "my-model"));
}

#[test]
fn idle_minutes_step_by_five_inside_one_to_120_and_start_at_ten() {
    let section = section(&|_| None, &[]);
    let idle = row(&section, IDLE_KEY);
    assert_eq!(
        idle.field,
        Field::Stepper {
            value: 10,
            min: 1,
            max: 120,
            step: 5,
            unit: Unit::Minutes
        }
    );
    assert_eq!(change(idle, "+1"), Some((IDLE_KEY, json!(15))));
    assert_eq!(change(idle, "-1"), Some((IDLE_KEY, json!(5))));
    let low = |_: &str| Some(json!(3));
    let low = section_with(&low);
    assert_eq!(
        change(row(&low, IDLE_KEY), "-1"),
        Some((IDLE_KEY, json!(1)))
    );
    let high = |_: &str| Some(json!(118));
    let high = section_with(&high);
    assert_eq!(
        change(row(&high, IDLE_KEY), "+1"),
        Some((IDLE_KEY, json!(120)))
    );
}

fn section_with(read: &dyn Fn(&str) -> Option<Value>) -> Section {
    section(read, &[])
}

#[test]
fn the_shared_skills_toggle_moved_here_and_defaults_on() {
    let section = section(&|_| None, &[]);
    let skills = row(&section, "agentShareClaudeSkills");
    assert!(matches!(skills.field, Field::Toggle { on: true, .. }));
    assert_eq!(
        change(skills, ""),
        Some(("agentShareClaudeSkills", json!(false)))
    );
}

#[test]
fn the_stepper_words_come_from_the_locale() {
    assert_eq!(t::settings::stepper_minutes(45), "45 min");
    assert_eq!(t::settings::stepper_percent(95), "95%");
}
