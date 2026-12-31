use super::quota_tests::{codex, put, room, setup};
use crate::delegate::command::{models_listing, models_listing_json};
use crate::delegate::options::Tool;
use crate::delegate::pool::{Pool, PoolAccount};
use crate::delegate::skill::{content, SkillTool};
use crate::delegate::test_support::{same_as_golden, Rig};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Instant;

const FOLDER: &str = "src/delegate/testdata/choice-off";
const PICKS: &str = "code.codex=gpt-6-sol high; code.agy=gemini-4-hydrogen high; \
                     code.claude=opus high";
const ROLES: [&str; 9] = [
    "code",
    "fix",
    "read",
    "review",
    "review-final",
    "review-secrets",
    "spec-check",
    "image",
    "nothing",
];

struct Rows(Vec<(Tool, PoolAccount)>);

impl Pool for Rows {
    fn accounts(&self, tool: Tool, _: Instant) -> Vec<PoolAccount> {
        self.0
            .iter()
            .filter(|(of, _)| *of == tool)
            .map(|(_, account)| account.clone())
            .collect()
    }
}

fn account(id: &str, week: f64) -> PoolAccount {
    PoolAccount {
        id: id.into(),
        label: format!("{id}@example.com"),
        active: !id.starts_with("other"),
        reachable: true,
        session: Some(week / 2.0),
        week: Some(week),
        ..PoolAccount::default()
    }
}

fn rows(week: f64) -> Vec<(Tool, PoolAccount)> {
    vec![
        (Tool::Claude, account("main", week)),
        (Tool::Claude, account("other-claude", week / 2.0)),
        (Tool::Codex, account("codex", week)),
        (Tool::Agy, account("agy", week)),
        (Tool::Agy, account("other-agy", week / 2.0)),
    ]
}

fn rig(settings: &[(&str, Value)], week: f64) -> Rig {
    let mut rig = setup();
    let file = rig.deps.settings_file().unwrap();
    let mut store = crate::settings::Settings::open(&file).unwrap();
    store.set("costPicks", json!(PICKS)).unwrap();
    let on = json!(["main", "other-claude"]);
    store.set("delegateClaudeAccounts", on).unwrap();
    for (key, value) in settings {
        store.set_unchecked(key, value.clone()).unwrap();
    }
    put(&rig, "antigravity", &room());
    put(&rig, "codex", &codex(None));
    rig.deps.pool = Some(Arc::new(Rows(rows(week))));
    rig
}

fn said(rig: &Rig, args: &[&str]) -> String {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let mut text = format!("$ delegate-models {}\n", args.join(" "));
    for list in [models_listing, models_listing_json] {
        let mut out = Vec::new();
        let code = list(&args, &rig.deps, &mut out);
        text.push_str(&String::from_utf8(out).unwrap());
        text.push_str(&format!("exit {code}\n"));
    }
    text
}

fn all_roles(rig: &Rig) -> String {
    ROLES.map(|role| said(rig, &["--for", role])).concat()
}

#[test]
fn the_skill_is_the_text_from_before_the_choice() {
    for (name, tool, model) in [
        ("skill-claude", SkillTool::Claude, Some("gpt-6-sol")),
        ("skill-codex", SkillTool::Codex, None),
        ("skill-agy", SkillTool::Antigravity, Some("gpt-6-sol")),
    ] {
        same_as_golden(FOLDER, name, &content("/Apps/N", tool, model));
    }
}

#[test]
fn the_list_of_models_is_the_one_from_before_the_choice() {
    let mut text = String::new();
    for rig in [rig(&[], 10.0), rig(&[("delegateAgy", json!(false))], 10.0)] {
        for args in [&[][..], &["codex"], &["agy"], &["claude"]] {
            text.push_str(&said(&rig, args));
        }
    }
    same_as_golden(FOLDER, "models-list", &text);
}

#[test]
fn the_pick_for_each_role_is_the_one_from_before_the_choice() {
    let order = json!({"delegationOrder": ["codex", "agy"]});
    for (name, settings, week) in [
        ("models-for", vec![], 10.0),
        (
            "models-for-codex-first",
            vec![("costProfileApp", order)],
            10.0,
        ),
        ("models-for-busy", vec![], 80.0),
        ("models-for-full", vec![], 95.0),
        (
            "models-for-one-account",
            vec![("delegateClaudeAccounts", json!(["other-claude"]))],
            95.0,
        ),
        (
            "models-for-agy-off",
            vec![("delegateAgy", json!(false))],
            10.0,
        ),
    ] {
        same_as_golden(FOLDER, name, &all_roles(&rig(&settings, week)));
    }
}
