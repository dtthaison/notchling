use serde_json::{json, Value};

pub fn github_switches_model() -> crate::autonomy::model::AutonomyModel {
    use crate::autonomy::model::{AutonomyModel, Load, Read};
    use notchling_engine::delivery::autonomy_level::Level;
    let rows: Vec<Value> = [
        ("issues", "Open Issues", true),
        ("comment", "Comment", true),
        ("push", "Push Branches", true),
        ("pr", "Open Pull Requests", true),
        ("merge", "Merge", false),
        ("release", "Release", false),
    ]
    .iter()
    .map(|(name, title, on)| {
        json!({
            "name": name,
            "on": on,
            "title": title,
            "detail": format!("What the {name} switch allows."),
        })
    })
    .collect();
    let mut model = AutonomyModel {
        projects: vec![("hello".into(), "octo/hello".into())],
        project: Some("octo/hello".into()),
        load: Load::Ready(Read {
            project: "octo/hello".into(),
            level: Level::Ask,
            local: Level::Ask,
            repo: Some(Level::Ask),
        }),
        ..AutonomyModel::default()
    };
    model
        .permissions
        .loaded(Ok(json!({"project": "octo/hello", "permissions": rows})));
    model
}
