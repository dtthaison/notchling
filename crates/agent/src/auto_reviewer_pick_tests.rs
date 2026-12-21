use super::*;
use notchling_engine::settings::keys::spec;
use serde_json::json;

fn flags(endpoint: Option<&str>, model: Option<&str>) -> Choice {
    Choice {
        endpoint: endpoint.map(str::to_string),
        model: model.map(str::to_string),
    }
}

fn role(endpoint: &str, model: &str) -> Option<AgentPick> {
    Some(AgentPick {
        endpoint: endpoint.to_string(),
        model: model.to_string(),
        effort: String::new(),
    })
}

fn saved(data: &Path, value: serde_json::Value) {
    let mut settings = Settings::open(&data.join("settings.json")).unwrap();
    settings.set(KEY, value).unwrap();
}

#[test]
fn the_constant_matches_the_settings_key() {
    assert!(spec(KEY).is_some());
}

fn go(
    flags: &Choice,
    pick: &Pick,
    role: Option<AgentPick>,
    pool: Option<&str>,
) -> Result<Resolved, String> {
    resolve(flags, pick, role, pool, "session-model")
}

#[test]
fn flags_win_over_the_pick_and_the_read_role() {
    let got = go(
        &flags(Some("gpu"), Some("flag-model")),
        &Pick::Model("picked".into()),
        role("lab", "role-model"),
        Some("claude-sonnet-5-5"),
    )
    .unwrap();
    assert_eq!(got.model, "flag-model");
    assert_eq!(got.endpoint.as_deref(), Some("gpu"));
    assert_eq!(got.unreached, None);
}

#[test]
fn a_model_flag_alone_keeps_the_sessions_own_endpoint() {
    let got = go(
        &flags(None, Some("flag-model")),
        &Pick::Read,
        role("lab", "role-model"),
        None,
    )
    .unwrap();
    assert_eq!(got.model, "flag-model");
    assert_eq!(got.endpoint, None);
}

#[test]
fn the_pick_wins_over_the_read_role() {
    let got = go(
        &flags(None, None),
        &Pick::Model("picked".into()),
        role("lab", "role-model"),
        Some("claude-sonnet-5-5"),
    )
    .unwrap();
    assert_eq!(got.model, "picked");
    assert_eq!(got.endpoint.as_deref(), Some("lab"));
    assert_eq!(got.unreached, None);
}

#[test]
fn a_pick_with_no_read_role_runs_on_the_sessions_own_endpoint() {
    let got = go(
        &flags(None, None),
        &Pick::Model("picked".into()),
        None,
        None,
    )
    .unwrap();
    assert_eq!(got.model, "picked");
    assert_eq!(got.endpoint, None);
}

#[test]
fn a_reachable_read_role_is_next() {
    let got = go(
        &flags(None, None),
        &Pick::Read,
        role("lab", "role-model"),
        Some("claude-sonnet-5-5"),
    )
    .unwrap();
    assert_eq!(got.model, "role-model");
    assert_eq!(got.endpoint.as_deref(), Some("lab"));
    assert_eq!(got.unreached, None);
}

#[test]
fn an_endpoint_flag_moves_the_read_role_model_to_that_endpoint() {
    let got = go(
        &flags(Some("gpu"), None),
        &Pick::Read,
        role("lab", "role-model"),
        None,
    )
    .unwrap();
    assert_eq!(got.model, "role-model");
    assert_eq!(got.endpoint.as_deref(), Some("gpu"));
}

#[test]
fn an_unreachable_read_role_falls_back_to_the_session_and_names_what_it_wanted() {
    let got = go(
        &flags(None, None),
        &Pick::Read,
        None,
        Some("claude-sonnet-5-5"),
    )
    .unwrap();
    assert_eq!(got.model, "session-model");
    assert_eq!(got.endpoint, None);
    assert_eq!(got.unreached.as_deref(), Some("claude-sonnet-5-5"));
}

#[test]
fn no_read_role_at_all_falls_back_to_the_session_without_a_note() {
    let got = go(&flags(None, None), &Pick::Read, None, None).unwrap();
    assert_eq!(got.model, "session-model");
    assert_eq!(got.unreached, None);
}

#[test]
fn an_endpoint_flag_keeps_the_session_model_in_the_fallback() {
    let got = go(&flags(Some("gpu"), None), &Pick::Read, None, None).unwrap();
    assert_eq!(got.model, "session-model");
    assert_eq!(got.endpoint.as_deref(), Some("gpu"));
}

#[test]
fn nothing_resolving_fails_closed() {
    let error = resolve(&flags(None, None), &Pick::Read, None, Some("x"), "  ").unwrap_err();
    assert_eq!(error, NOTHING);
    let error = resolve(&flags(Some("gpu"), None), &Pick::Read, None, None, "").unwrap_err();
    assert_eq!(error, NOTHING);
}

#[test]
fn the_pool_names_the_read_model_from_the_profile() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("notchling.sock");
    let named = pool_read_model(&socket);
    assert!(named.is_some_and(|m| !m.is_empty()));
}

#[test]
fn the_setting_round_trips_and_read_is_the_default() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(Pick::saved(dir.path()), Pick::Read);
    saved(dir.path(), json!("qwen-small"));
    assert_eq!(Pick::saved(dir.path()), Pick::Model("qwen-small".into()));
    saved(dir.path(), json!("read"));
    assert_eq!(Pick::saved(dir.path()), Pick::Read);
    saved(dir.path(), json!(""));
    assert_eq!(Pick::saved(dir.path()), Pick::Read);
}

#[test]
fn the_read_role_comes_from_the_catalog_beside_the_socket() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("notchling.sock");
    assert_eq!(role_pick(&socket), None);
    std::fs::write(
        dir.path().join(CATALOG_FILE),
        r#"{"agent":{"roles":{"read":{"endpoint":"lab","model":"small","effort":"low"},"code":{"endpoint":"big","model":"large"}}}}"#,
    )
    .unwrap();
    let got = role_pick(&socket).unwrap();
    assert_eq!(got.endpoint, "lab");
    assert_eq!(got.model, "small");
}
