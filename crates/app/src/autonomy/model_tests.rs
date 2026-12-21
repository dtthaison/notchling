use super::model::{
    description, effective_line, parse_read, projects_of, sources_line, AutonomyModel, Load, Read,
};
use super::wire;
use notchling_engine::delivery::autonomy_level::Level;
use notchling_local_api::ops;
use serde_json::json;

fn reply(level: &str, local: &str, repo: Option<&str>) -> serde_json::Value {
    json!({"project": "octo/hello", "level": level, "local": local, "repo": repo})
}

fn ready() -> AutonomyModel {
    let mut model = AutonomyModel::default();
    model.set_projects(&json!({"projects": [{"name": "hello", "repo": "octo/hello"}]}));
    let project = model.begin().expect("project");
    model.finish(&project, Ok(reply("ask", "ask", Some("tiered"))));
    model
}

#[test]
fn a_reply_reads_into_the_three_levels() {
    let read = parse_read(&reply("ask", "full", Some("tiered"))).expect("read");
    assert_eq!(
        read,
        Read {
            project: "octo/hello".into(),
            level: Level::Ask,
            local: Level::Full,
            repo: Some(Level::Tiered),
        }
    );
    let unread = parse_read(&reply("ask", "full", None)).expect("read");
    assert_eq!(unread.repo, None);
    assert!(parse_read(&json!({"project": "octo/hello"})).is_none());
}

#[test]
fn the_lines_say_the_level_in_effect_and_where_it_comes_from() {
    let read = parse_read(&reply("tiered", "full", Some("tiered"))).unwrap();
    assert_eq!(effective_line(&read), "In effect: Tiered");
    assert_eq!(
        sources_line(&read),
        "This Mac: Full. The project's .notchling/delivery.json: Tiered. The lower one counts."
    );
    let unread = parse_read(&reply("ask", "full", None)).unwrap();
    assert!(sources_line(&unread).contains("delivery.json: not read."));
}

#[test]
fn each_level_has_its_own_description() {
    let texts: Vec<&str> = Level::ALL.iter().map(|l| description(*l)).collect();
    assert!(texts[0].contains("waits for you"));
    assert!(texts[1].contains("T2 changes and D2 records wait"));
    assert!(texts[2].contains("always wait"));
}

#[test]
fn projects_without_a_repository_are_left_out_and_the_first_is_chosen() {
    let list = json!({"projects": [
        {"name": "b", "repo": "octo/b"},
        {"name": "none", "repo": ""},
        {"name": "a", "repo": "octo/a"},
        {"name": "c", "repo": "octo/a"}
    ]});
    assert_eq!(
        projects_of(&list),
        vec![
            ("a".to_string(), "octo/a".to_string()),
            ("b".to_string(), "octo/b".to_string())
        ]
    );
    let mut model = AutonomyModel::default();
    model.set_projects(&list);
    assert_eq!(model.project.as_deref(), Some("octo/a"));
    assert!(model.choose("octo/b"));
    assert!(!model.choose("octo/b"));
    assert_eq!(model.load, Load::Idle);
}

#[test]
fn picking_a_new_level_sends_one_change_at_a_time() {
    let mut model = ready();
    assert_eq!(model.pick(Level::Ask), None);
    assert_eq!(
        model.pick(Level::Full),
        Some(("octo/hello".to_string(), Level::Full, Level::Ask))
    );
    assert_eq!(model.pick(Level::Tiered), None);
    model.picked("octo/hello", Err("stale".into()));
    assert_eq!(model.error.as_deref(), Some("stale"));
    assert!(!model.busy);
    model.pick(Level::Full).expect("again");
    model.picked("octo/hello", Ok(reply("tiered", "full", Some("tiered"))));
    assert_eq!(model.read().unwrap().local, Level::Full);
}

#[test]
fn a_reply_for_another_project_is_dropped() {
    let mut model = ready();
    model.choose("octo/other");
    model.finish("octo/hello", Ok(reply("full", "full", Some("tiered"))));
    assert_eq!(model.load, Load::Idle);
}

#[test]
fn the_requests_carry_the_project_the_level_and_the_level_before() {
    assert_eq!(wire::read("octo/hello").op, ops::PROJECTS_AUTONOMY);
    let set = wire::set("octo/hello", Level::Tiered, Level::Ask);
    assert_eq!(set.op, ops::PROJECTS_AUTONOMY_SET);
    assert_eq!(
        set.args,
        json!({"project": "octo/hello", "level": "tiered", "was": "ask"})
    );
}

#[test]
fn choosing_another_project_clears_the_old_projects_switches() {
    let mut model = AutonomyModel::default();
    model.permissions.loaded(Ok(json!({"permissions": [
        {"name": "issues", "on": true, "title": "Open Issues", "detail": "d"}
    ]})));
    assert!(!model.permissions.switches.is_empty());
    assert!(model.choose("octo/b"));
    assert!(model.permissions.switches.is_empty());
}
