use super::*;
use crate::limits_ops_tests::TempDir;
use notchling_engine::settings::Settings;
use serde_json::json;

#[test]
fn the_defaults_come_from_the_settings_beside_the_endpoints_file() {
    let tmp = TempDir::new("live-defaults");
    let mut settings = Settings::open(&tmp.path("settings.json")).unwrap();
    settings.set("agentDefaultEndpoint", json!("gpu")).unwrap();
    settings.set("agentDefaultMode", json!("edits")).unwrap();
    let got = defaults_beside(Some(&tmp.path("agent-endpoints.json")));
    assert_eq!(got.endpoint.as_deref(), Some("gpu"));
    assert_eq!(got.mode.as_deref(), Some("edits"));
    assert_eq!(defaults_beside(None), Defaults::default());
}
