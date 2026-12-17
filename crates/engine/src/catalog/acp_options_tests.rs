use super::acp_options::live_models;
use super::{Catalog, LiveModel, Tier, Tool};
use crate::tools::acp::{ConfigOption, ConfigValue};

fn option(id: &str, current: &str, values: &[&str]) -> ConfigOption {
    ConfigOption {
        id: id.into(),
        name: id.into(),
        current: current.into(),
        values: values
            .iter()
            .map(|v| ConfigValue {
                value: (*v).into(),
                name: v.to_uppercase(),
            })
            .collect(),
    }
}

#[test]
fn agent_effort_option_gives_each_model_its_efforts() {
    let options = [
        option("model", "m-one", &["m-one", "m-two"]),
        option("effort", "medium", &["low", "medium", "high"]),
    ];
    let models = live_models(&options, &[]).expect("a model list");
    assert_eq!(models.len(), 2);
    assert_eq!(models[0].id, "m-one");
    assert_eq!(models[0].name.as_deref(), Some("M-ONE"));
    assert_eq!(models[1].efforts, ["low", "medium", "high"]);
    assert_eq!(models[1].default_effort.as_deref(), Some("medium"));
}

#[test]
fn thought_level_counts_as_the_effort_option() {
    let options = [
        option("thought_level", "high", &["low", "high"]),
        option("model", "g", &["g"]),
    ];
    let models = live_models(&options, &[]).expect("a model list");
    assert_eq!(models[0].efforts, ["low", "high"]);
    assert_eq!(models[0].default_effort.as_deref(), Some("high"));
}

#[test]
fn no_model_option_or_no_values_gives_nothing() {
    assert!(live_models(&[option("effort", "low", &["low"])], &[]).is_none());
    assert!(live_models(&[option("model", "", &[])], &[]).is_none());
    assert!(live_models(&[], &[]).is_none());
}

#[test]
fn a_wider_effort_list_seen_before_is_kept() {
    let before = [LiveModel {
        id: "m".into(),
        efforts: vec!["low".into(), "medium".into(), "high".into()],
        ..LiveModel::default()
    }];
    let options = [
        option("model", "m", &["m", "n"]),
        option("effort", "low", &["low"]),
    ];
    let models = live_models(&options, &before).expect("a model list");
    assert_eq!(models[0].efforts, ["low", "medium", "high"]);
    assert_eq!(models[1].efforts, ["low"]);
}

#[test]
fn every_tool_reads_its_own_live_list_through_the_catalog() {
    let catalog = Catalog::built_in();
    let live = [LiveModel {
        id: "local-model".into(),
        name: Some("Local Model".into()),
        context_window: Some(32_000),
        efforts: vec!["low".into()],
        default_effort: Some("low".into()),
    }];
    for tool in Tool::PROVIDERS.into_iter().filter(|t| *t != Tool::Claude) {
        let models = catalog.models(tool, &live);
        assert_eq!(models.len(), 1, "{}", tool.name());
        assert_eq!(models[0].id, "local-model");
        assert_eq!(models[0].tier, Tier::Current);
        assert_eq!(models[0].context_window, Some(32_000));
        assert_eq!(models[0].efforts, ["low"]);
        assert!(catalog.is_allowed(tool, &live, "local-model"));
        assert!(!catalog.is_allowed(tool, &live, "other"));
    }
}
