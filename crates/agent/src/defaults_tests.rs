use super::*;
use crate::endpoints::Saved;
use notchling_engine::settings::keys::spec;
use serde_json::json;

fn data() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn set(data: &Path, key: &str, value: serde_json::Value) {
    let mut settings = Settings::open(&data.join("settings.json")).unwrap();
    settings.set(key, value).unwrap();
}

#[test]
fn the_constants_match_the_settings_keys() {
    for name in [ENDPOINT_KEY, MODE_KEY, IDLE_KEY] {
        assert!(spec(name).is_some(), "{name}");
    }
}

#[test]
fn nothing_saved_means_no_endpoint_and_the_ask_mode() {
    let dir = data();
    let defaults = Defaults::read(dir.path());
    assert_eq!(defaults.endpoint, None);
    assert_eq!(defaults.mode.as_deref(), Some("ask"));
}

#[test]
fn saved_values_are_read_and_an_empty_endpoint_means_none() {
    let dir = data();
    set(dir.path(), ENDPOINT_KEY, json!("GPU"));
    set(dir.path(), MODE_KEY, json!("edits"));
    let defaults = Defaults::read(dir.path());
    assert_eq!(defaults.endpoint.as_deref(), Some("gpu"));
    assert_eq!(defaults.mode.as_deref(), Some("edits"));
    set(dir.path(), ENDPOINT_KEY, json!(""));
    assert_eq!(Defaults::read(dir.path()).endpoint, None);
}

#[test]
fn full_is_not_a_default() {
    assert_eq!(Defaults::of(None, Some("full")).mode, None);
    let dir = data();
    let mut settings = Settings::open(&dir.path().join("settings.json")).unwrap();
    assert!(settings.set(MODE_KEY, json!("full")).is_err());
}

#[test]
fn auto_can_be_the_default() {
    assert_eq!(
        Defaults::of(None, Some("Auto")).mode.as_deref(),
        Some("auto")
    );
    let dir = data();
    set(dir.path(), MODE_KEY, json!("auto"));
    assert_eq!(Defaults::read(dir.path()).mode.as_deref(), Some("auto"));
    assert!(spec(MODE_KEY).unwrap().allowed.contains(&"auto"));
}

#[test]
fn saved_looks_in_the_endpoint_list() {
    let dir = data();
    assert!(!saved(dir.path(), "gpu"));
    let mut registry = Registry::default();
    registry.upsert(Saved::new("gpu", "custom", "http://127.0.0.1:8000/v1"));
    registry.save(&dir.path().join(FILE)).unwrap();
    assert!(saved(dir.path(), "GPU"));
    assert!(!saved(dir.path(), "other"));
}
