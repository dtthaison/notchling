use std::sync::{Arc, Mutex};

use notchling_local_api::ClientError;
use serde_json::{json, Value};

use super::skills_models::{load, preview, reinstall, update};
use super::skills_rows::{SkillTool, SkillsShown};
use crate::actions::{Actions, Transport};

#[derive(Default)]
struct Fake {
    seen: Mutex<Vec<(String, Value)>>,
}

impl Transport for Arc<Fake> {
    fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
        let preview = args["skillDiff"].is_string();
        self.seen.lock().unwrap().push((op.to_owned(), args));
        Ok(match op {
            "install.plan" if preview => json!({"skillDiff": {"text": "-my edit\n+current build"}}),
            "install.plan" => json!({"on": true, "applied": false, "plan": {"skills": [
                {"name": "notchling-pages", "tool": "claude", "action": "unchanged", "reason": null}]}}),
            "catalog.roles" => json!({"roles": [], "override": {"path": null, "state": "missing"}}),
            _ => json!({"on": true, "applied": true, "plan": {"skills": []}}),
        })
    }
}

fn rig() -> (Actions, Arc<Fake>) {
    let fake = Arc::new(Fake::default());
    (Actions::over(Box::new(fake.clone())), fake)
}

#[test]
fn the_page_asks_for_the_plan_of_everything_and_the_roles() {
    let (actions, fake) = rig();
    let (skills, models) = load(&actions, "/Users/me");
    assert!(matches!(
        skills,
        SkillsShown::Found {
            install_on: true,
            ..
        }
    ));
    assert!(models.status().is_none());
    let seen = fake.seen.lock().unwrap();
    assert_eq!(seen[0], ("install.plan".to_owned(), json!({})));
    assert_eq!(seen[1], ("catalog.roles".to_owned(), json!({})));
}

#[test]
fn reinstall_names_only_skills_so_the_hook_entries_are_left_alone() {
    let (actions, fake) = rig();
    let names = vec![
        "notchling-pages".to_owned(),
        "notchling-delegate".to_owned(),
    ];
    assert!(reinstall(&actions, &names).is_ok());
    let seen = fake.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].0, "install.apply");
    assert_eq!(
        seen[0].1,
        json!({"what": ["notchling-pages", "notchling-delegate"]})
    );
}

#[test]
fn with_no_daemon_both_parts_say_so() {
    let actions = Actions::fixed(crate::acting::Acting::Detached);
    let (skills, models) = load(&actions, "/Users/me");
    assert_eq!(skills, SkillsShown::Detached);
    assert_eq!(models, super::models_rows::ModelsShown::Detached);
}

#[test]
fn a_real_plan_reply_with_hooks_gives_skill_names_only_and_the_apply_leaves_the_hooks() {
    let plan = json!({"on": true, "applied": false, "plan": {
        "action": "install", "changed": true, "blocked": null,
        "hooks": {"file": "/h/settings.json", "state": "present", "read_only": false,
            "refused": null, "changed": true,
            "changes": ["add PreToolUse (AskUserQuestion): hook"], "notes": [],
            "present": [{"event": "PreToolUse", "matcher": "Artifact", "origin": "notchling",
                "command": "x", "managed": true}]},
        "skills": [
            {"name": "notchling-pages", "tool": "claude", "action": "update", "reason": null,
             "tool_missing": false, "error": null},
            {"name": "notchling-delegate", "tool": "codex", "action": "write", "reason": null,
             "tool_missing": false, "error": null}]}});
    let shown = SkillsShown::from_reply(Ok(plan));
    let names = shown.names();
    assert_eq!(names, ["notchling-pages", "notchling-delegate"]);
    for hook_part in ["prompt_hooks", "page_hooks"] {
        assert!(!names.iter().any(|n| n == hook_part));
    }
    let (actions, fake) = rig();
    reinstall(&actions, &names).unwrap();
    let seen = fake.seen.lock().unwrap();
    assert_eq!(
        seen[0].1["what"],
        json!(["notchling-pages", "notchling-delegate"])
    );
}

#[test]
fn preview_and_update_target_the_one_tool_and_keep_the_planned_hashes() {
    let id = "skill:codex:notchling-delegate";
    let shown = SkillsShown::from_reply(Ok(json!({"on": true, "plan": {
        "skills": [{"tool": "codex", "name": "notchling-delegate", "action": "update"}],
        "parts": [{"id": id, "before": "old", "after": "new"}]
    }})));
    let SkillsShown::Found { tools, .. } = shown else {
        panic!("skills missing");
    };
    let (actions, fake) = rig();
    let line = &tools[0].lines[0];
    assert_eq!(
        preview(&actions, SkillTool::Codex, line).unwrap(),
        "-my edit\n+current build"
    );
    assert!(update(&actions, SkillTool::Codex, line).is_ok());
    let seen = fake.seen.lock().unwrap();
    assert_eq!(
        seen[0],
        (
            "install.plan".to_owned(),
            json!({
                "what": ["notchling-delegate"], "skillDiff": id
            })
        )
    );
    assert_eq!(
        seen[1],
        (
            "install.apply".to_owned(),
            json!({
                "what": ["notchling-delegate"],
                "parts": {(id): "old"},
                "expectAfter": {(id): "new"},
            })
        )
    );
}
