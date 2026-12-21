use super::config::*;
use super::edit::{apply, EditError};
use serde_json::json;

fn invalid(config: &Config) -> Option<&'static str> {
    match validate_fields(config) {
        Err(Problem::Invalid { field, .. }) => Some(field),
        _ => None,
    }
}

const COMMITTED: &str = include_str!("../../../../.notchling/delivery.json");

fn base() -> Config {
    parse(COMMITTED).unwrap()
}

#[test]
fn a_file_without_runners_means_github_hosted() {
    let mut root: serde_json::Value = serde_json::from_str(COMMITTED).unwrap();
    root.as_object_mut().unwrap().remove("runners");
    let config = parse(&root.to_string()).unwrap();
    assert_eq!(config.runners, Runners::hosted());
    assert_eq!(config.runners.linux, vec!["github".to_string()]);
    assert_eq!(config.runners.max_jobs, 2);
}

#[test]
fn a_public_project_is_suggested_github_and_a_private_one_its_own_machines() {
    let public = Runners::suggested(false);
    assert_eq!(public.linux, vec!["github".to_string()]);
    assert_eq!(public.windows, vec!["github".to_string()]);
    assert_eq!(
        public.macos,
        vec!["self-hosted".to_string(), "macos".to_string()]
    );
    let private = Runners::suggested(true);
    assert_eq!(
        private.linux,
        vec!["self-hosted".to_string(), "linux".to_string()]
    );
    assert_eq!(
        private.windows,
        vec!["self-hosted".to_string(), "windows".to_string()]
    );
    assert_eq!(private.macos, public.macos);
    let mut config = base();
    config.runners = private;
    assert_eq!(invalid(&config), None);
}

#[test]
fn bad_lanes_are_refused() {
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (vec![], "runners.linux"),
        (vec!["github", "linux"], "runners.linux"),
        (vec!["self-hosted", "self-hosted"], "runners.linux"),
        (vec!["a b"], "runners.linux"),
        (vec![""], "runners.linux"),
        (
            vec!["1", "2", "3", "4", "5", "6", "7", "8", "9"],
            "runners.linux",
        ),
    ];
    for (labels, field) in cases {
        let mut config = base();
        config.runners.linux = labels.iter().map(|s| s.to_string()).collect();
        assert_eq!(invalid(&config), Some(field), "{labels:?}");
    }
    for jobs in [0, 65] {
        let mut config = base();
        config.runners.max_jobs = jobs;
        assert_eq!(invalid(&config), Some("runners.maxJobs"));
    }
}

#[test]
fn a_runner_change_is_one_edit_and_keeps_the_rest() {
    let text = COMMITTED;
    let edit = apply(
        Some(text),
        &[
            ("runners.linux", r#"["self-hosted","linux"]"#),
            ("runners.maxJobs", "4"),
        ],
    )
    .unwrap();
    let keys: Vec<&str> = edit.changes.iter().map(|c| c.key.as_str()).collect();
    assert_eq!(keys, vec!["runners.linux", "runners.maxJobs"]);
    assert_eq!(edit.changes[0].to, json!(["self-hosted", "linux"]));
    let config = parse(&edit.content).unwrap();
    assert_eq!(config.runners.max_jobs, 4);
    assert_eq!(config.approvers, vec!["dtthaison".to_string()]);
    assert!(edit.content.contains("\"runners\": {"));
    let bad = apply(Some(text), &[("runners.windows", r#"["github","x"]"#)]);
    assert!(matches!(bad, Err(EditError::Invalid(_))));
    let unknown = apply(Some(text), &[("runners.android", "[]")]);
    assert!(matches!(unknown, Err(EditError::NoSuchKey(_))));
}
