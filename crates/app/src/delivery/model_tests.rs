use serde_json::{json, Value};

use super::model::*;

fn config() -> Value {
    json!({
        "tiers": {"t2": ["**"], "t0": [], "t0NewOnly": ["changes/*.md"]},
        "size": {"t0Lines": 300, "t1Lines": 400, "t1Files": 20, "t1Commits": 3},
        "train": {"batch": 1},
        "reviewerApp": null,
        "runners": {"linux": ["github"], "windows": ["github"], "macos": ["self-hosted", "macos"], "maxJobs": 2},
    })
}

fn ready() -> DeliveryModel {
    let mut m = DeliveryModel::default();
    m.choose("octo/hello");
    m.finish(Ok(json!({"state": "valid", "config": config()})));
    m
}

#[test]
fn projects_are_listed_by_repo_once_and_those_without_one_are_left_out() {
    let mut m = DeliveryModel::default();
    m.set_projects(&json!({"projects": [
        {"name": "b", "repo": "octo/two"},
        {"name": "a", "repo": "octo/one"},
        {"name": "a2", "repo": "octo/one"},
        {"name": "c", "repo": ""},
        {"name": "d"},
    ]}));
    let repos: Vec<&str> = m.projects.iter().map(|p| p.1.as_str()).collect();
    assert_eq!(repos, vec!["octo/one", "octo/two"]);
}

#[test]
fn choosing_a_project_loads_and_a_reply_fills_the_fields() {
    let mut m = DeliveryModel::default();
    m.choose("octo/hello");
    assert_eq!(m.load, Load::Loading);
    assert!(!m.can_save());
    m.finish(Ok(json!({"state": "valid", "config": config()})));
    assert_eq!(m.load, Load::Ready);
    assert_eq!(m.paths(T2), vec!["**".to_string()]);
    assert_eq!(m.value("size.t0Lines"), json!(300));
    assert!(!m.adopting());
    m.finish(Err("no daemon".into()));
    assert_eq!(m.load, Load::Failed("no daemon".into()));
}

#[test]
fn a_project_without_the_file_offers_adopting_and_a_broken_one_says_why() {
    let mut m = DeliveryModel::default();
    m.choose("octo/hello");
    m.finish(Ok(json!({"state": "missing", "config": config()})));
    assert!(m.can_adopt());
    m.finish(Ok(
        json!({"state": "broken", "problem": "bad", "config": config()}),
    ));
    assert_eq!(m.base, Base::Broken("bad".into()));
    assert!(!m.can_adopt());
}

#[test]
fn adding_and_removing_paths_makes_changes_and_undoing_them_makes_none() {
    let mut m = ready();
    assert!(m.add_path(T0, " docs/** "));
    assert!(!m.add_path(T0, "docs/**"));
    assert!(!m.add_path(T0, "  "));
    assert_eq!(m.paths(T0), vec!["docs/**".to_string()]);
    assert_eq!(
        m.changes(),
        vec![Change {
            key: T0.into(),
            value: json!(["docs/**"])
        }]
    );
    assert!(m.can_save());
    m.remove_path(T0, "docs/**");
    assert!(m.changes().is_empty());
    assert!(!m.can_save());
}

#[test]
fn numbers_must_be_whole_and_the_same_number_is_no_change() {
    let mut m = ready();
    assert!(!m.set_number("size.t0Lines", "many"));
    assert!(!m.set_number("size.t0Lines", "-1"));
    assert!(m.set_number("size.t0Lines", "300"));
    assert!(m.changes().is_empty());
    assert!(m.set_number("size.t0Lines", " 250 "));
    assert_eq!(m.value("size.t0Lines"), json!(250));
    assert_eq!(m.changes()[0].key, "size.t0Lines");
}

#[test]
fn the_reviewer_rule_can_be_cleared_with_empty_text() {
    let mut m = ready();
    m.set_reviewer("notchling-delivery[bot]");
    assert_eq!(m.value("reviewerApp"), json!("notchling-delivery[bot]"));
    m.set_reviewer("   ");
    assert!(m.changes().is_empty());
}

#[test]
fn a_lane_is_github_hosted_or_its_own_labels() {
    let mut m = ready();
    assert!(m.hosted("linux"));
    assert!(!m.hosted("macos"));
    m.set_hosted("linux", false, &[]);
    assert_eq!(m.paths("runners.linux"), vec!["self-hosted", "linux"]);
    assert!(!m.hosted("linux"));
    m.set_hosted("linux", false, &["m1".to_string()]);
    assert_eq!(m.paths("runners.linux"), vec!["m1"]);
    m.set_hosted("linux", true, &[]);
    assert!(m.changes().is_empty());
}

#[test]
fn saving_opens_a_pull_request_and_clears_the_draft_but_a_failure_keeps_it() {
    let mut m = ready();
    m.add_path(T0, "docs/**");
    m.landed(Err("not set up".into()));
    assert_eq!(m.saved, Saved::Failed("not set up".into()));
    assert!(m.can_save());
    m.landed(Ok(
        json!({"pull": {"number": 9, "url": "https://github.com/octo/hello/pull/9"}}),
    ));
    assert_eq!(
        m.saved,
        Saved::Opened {
            number: 9,
            url: "https://github.com/octo/hello/pull/9".into()
        }
    );
    assert!(m.changes().is_empty());
    m.add_path(T0, "x/**");
    assert_eq!(m.saved, Saved::No);
    m.discard();
    assert!(m.changes().is_empty());
}

#[test]
fn another_project_starts_clean() {
    let mut m = ready();
    m.add_path(T0, "docs/**");
    m.choose("octo/other");
    assert_eq!(m.load, Load::Loading);
    assert!(m.changes().is_empty());
    assert_eq!(m.paths(T0), Vec::<String>::new());
}
