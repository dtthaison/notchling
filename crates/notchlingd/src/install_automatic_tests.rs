use super::*;
use crate::acting_ops_tests::FakeRoom;
use crate::install_ops_tests::{ops_for, rig, settings_text, Dir};
use crate::op_group::OpGroup;
use notchling_engine::delegate::skill::SkillTool;
use notchling_engine::install::{SkillSpec, PAGE_HOOKS, PROMPT_HOOKS};
use notchling_local_api::{ops, ClientKind, ErrorCode, Tier};
use serde_json::Value;
use std::fs;

const BUILD: &str = "abcdef1";
const NEXT: &str = "abcdef2";

fn setup(
    dir: &Dir,
    binary: &str,
    version: &'static str,
    on: bool,
) -> (InstallOps, Arc<crate::switches::SwitchFlag>) {
    let mut setup = rig(dir, None);
    setup.binary = Some(PathBuf::from(binary));
    setup.skills = vec![
        SkillSpec {
            name: "notchling-delegate".to_owned(),
            tools: vec![SkillTool::Claude, SkillTool::Codex, SkillTool::Antigravity],
            text: Box::new(move |_| version.to_owned()),
        },
        SkillSpec {
            name: "notchling-vault".to_owned(),
            tools: vec![SkillTool::Antigravity],
            text: Box::new(move |_| version.to_owned()),
        },
        SkillSpec {
            name: "notchling-new".to_owned(),
            tools: vec![SkillTool::Claude],
            text: Box::new(move |_| version.to_owned()),
        },
    ];
    let (ops, switch) = ops_for(setup, on);
    (ops.with_history(dir.path("install-history.json")), switch)
}

fn skill(tool: &str, name: &str) -> String {
    format!("home/{tool}/skills/notchling-{name}/SKILL.md")
}

fn install(ops: &InstallOps, what: &[&str]) {
    let reply = ops.run(ops::INSTALL_APPLY, &json!({"what": what})).unwrap();
    assert_eq!(reply["applied"], true);
}

fn report(ops: &InstallOps) -> Value {
    ops.run(ops::INSTALL_PLAN, &json!({})).unwrap()["autoUpdated"].clone()
}

fn inbox(dir: &Dir) -> Arc<InboxOps> {
    InboxOps::new(dir.path("inbox"), Arc::new(FakeRoom::default()))
}

#[test]
fn a_new_start_rewrites_unedited_skills_but_leaves_edited_and_new_parts() {
    let dir = Dir::new("auto-skills");
    let (old, _) = setup(&dir, "/old/notchling", "old skill", true);
    install(&old, &["notchling-delegate"]);
    let claude = dir.path(&skill(".claude", "delegate"));
    let codex = dir.path(&skill(".codex", "delegate"));
    let antigravity = dir.path(&skill(".gemini/config", "delegate"));
    fs::write(&codex, "edited skill\n").unwrap();
    let inbox = inbox(&dir);
    let (next, switch) = setup(&dir, "/new/notchling", "new skill", false);
    let next = Arc::new(next);
    next.update_on_start(dir.path("settings.json"), inbox.clone());
    let (done, observed) = std::sync::mpsc::channel();
    switch.subscribe(move |on| {
        let _ = done.send(on);
    });
    assert!(report(&next).is_null());
    switch.set(true);
    assert!(observed
        .recv_timeout(std::time::Duration::from_secs(4))
        .unwrap());
    for path in [claude, antigravity] {
        assert!(fs::read_to_string(path).unwrap().starts_with("new skill\n"));
    }
    assert_eq!(fs::read_to_string(&codex).unwrap(), "edited skill\n");
    assert!(!dir.path(&skill(".claude", "new")).exists());
    assert!(!dir.path("home/.claude/settings.json").exists());
    assert_eq!(
        report(&next),
        json!([
            {"kind":"skill","tool":"claude","name":"notchling-delegate"},
            {"kind":"skill","tool":"antigravity","name":"notchling-delegate"},
        ])
    );
    let items = inbox.items();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].title, t::settings::skills_auto_update_notice());
    assert!(items[0].detail.contains("Claude Code · notchling-delegate"));
    assert!(items[0].detail.contains("Antigravity · notchling-delegate"));
    assert!(!items[0].detail.contains("Codex"));

    let plan = next.run(ops::INSTALL_PLAN, &json!({})).unwrap();
    assert!(plan["plan"]["skills"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["tool"] == "codex"
            && row["name"] == "notchling-delegate"
            && row["action"] == "update"));
    let request =
        json!({"what": ["notchling-delegate"], "skillDiff":"skill:codex:notchling-delegate"});
    let preview = next
        .call(&crate::inbox_ops_tests::app(), ops::INSTALL_PLAN, &request)
        .unwrap();
    let diff = preview["skillDiff"]["text"].as_str().unwrap();
    assert!(diff.contains("-edited skill") && diff.contains("+new skill"));
    let agent = crate::inbox_ops_tests::caller(Tier::Agent, ClientKind::Cli);
    assert_eq!(
        next.call(&agent, ops::INSTALL_PLAN, &request)
            .unwrap_err()
            .code,
        ErrorCode::Forbidden
    );
}

#[test]
fn startup_updates_only_recorded_hook_entries_and_keeps_a_backup() {
    let dir = Dir::new("auto-hooks");
    let (old, _) = setup(&dir, "/old/notchling", "old", true);
    let base = r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"user-hook"}]}]},"theme":"night"}"#;
    let file = dir.path("home/.claude/settings.json");
    fs::write(&file, base).unwrap();
    install(&old, &[PROMPT_HOOKS]);
    let mut edited: Value = serde_json::from_str(&settings_text(&dir)).unwrap();
    edited["hooks"]["PermissionRequest"][0]["hooks"][0]["timeout"] = json!(42);
    let before = serde_json::to_string_pretty(&edited).unwrap();
    fs::write(&file, &before).unwrap();
    let inbox = inbox(&dir);
    let (next, _) = setup(&dir, "/new/notchling", "new", true);
    next.auto_update(&dir.path("settings.json"), Some(BUILD), &inbox);
    let after = settings_text(&dir);
    let updated: Value = serde_json::from_str(&after).unwrap();
    assert_eq!(updated["theme"], "night");
    assert_eq!(
        updated["hooks"]["PreToolUse"][0],
        edited["hooks"]["PreToolUse"][0]
    );
    assert_eq!(
        updated["hooks"]["PermissionRequest"],
        edited["hooks"]["PermissionRequest"]
    );
    assert!(after.contains("/new/notchling"));
    assert!(!after.contains("Artifact"));
    assert!(!after.contains("PostToolUse"));
    assert_eq!(
        report(&next),
        json!([
            {"kind":"hook","slot":"PreToolUse (AskUserQuestion)"},
            {"kind":"hook","slot":"PreToolUse (*)"},
        ])
    );
    let backups: Vec<_> = fs::read_dir(file.parent().unwrap())
        .unwrap()
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .contains(install::file::BACKUP_SUFFIX)
        })
        .map(|entry| fs::read_to_string(entry.path()).unwrap())
        .collect();
    assert!(backups.contains(&before));
    assert!(inbox.items()[0]
        .detail
        .contains("PreToolUse (AskUserQuestion)"));

    let (later, _) = setup(&dir, "/later/notchling", "later", true);
    later.auto_update(&dir.path("settings.json"), Some(NEXT), &inbox);
    let after_later = settings_text(&dir);
    assert!(after_later.contains("/later/notchling"));
    assert!(!after_later.contains("/new/notchling"));
    assert!(after_later.contains("/old/notchling"));
    assert_eq!(report(&later), report(&next));
}

#[test]
fn swift_antigravity_skills_are_adopted_only_when_their_whole_text_matches() {
    const APP: &str = "/Applications/Notchling.app/Contents/MacOS/Notchling";
    let dir = Dir::new("auto-swift");
    let (ops, _) = setup(&dir, "/new/notchling", "Rust skill", true);
    let model_path = dir.path("home/.codex/models_cache.json");
    fs::write(&model_path, r#"{"models":[{"slug":"fixture-model"}]}"#).unwrap();
    fs::write(
        dir.path("vault.json"),
        r#"[{"kind":"token","name":"fixture","url":"https://example.com/path"}]"#,
    )
    .unwrap();
    let delegate = include_str!("install_legacy/delegate.txt")
        .replace("{binary}", APP)
        .replace("{model}", "fixture-model");
    let vault = include_str!("install_legacy/vault.txt")
        .replace("{binary}", APP)
        .replace("{saved}", "fixture (example.com)");
    let agy = dir.path(&skill(".gemini/config", "delegate"));
    let agy_vault = dir.path(&skill(".gemini/config", "vault"));
    let codex = dir.path(&skill(".codex", "delegate"));
    for (path, text) in [(&agy, &delegate), (&agy_vault, &vault), (&codex, &delegate)] {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let inbox = inbox(&dir);
    ops.auto_update(&dir.path("settings.json"), Some(BUILD), &inbox);
    for path in [&agy, &agy_vault] {
        assert!(fs::read_to_string(path)
            .unwrap()
            .starts_with("Rust skill\n"));
        assert!(path.with_file_name(install::skills::MARK).is_file());
    }
    assert_eq!(fs::read_to_string(&codex).unwrap(), delegate);
    let edited = format!("{vault}\nMy note");
    fs::remove_file(agy_vault.with_file_name(install::skills::MARK)).unwrap();
    fs::write(&agy_vault, &edited).unwrap();
    let (next, _) = setup(&dir, "/new/notchling", "Rust skill", true);
    next.auto_update(&dir.path("settings.json"), Some(NEXT), &inbox);
    assert_eq!(fs::read_to_string(agy_vault).unwrap(), edited);
    assert_eq!(report(&next), json!([]));
    assert_eq!(inbox.items().len(), 1);
}

#[test]
fn both_switches_gate_startup_writes_and_an_unchanged_start_has_no_notice() {
    let dir = Dir::new("auto-off");
    let (old, _) = setup(&dir, "/old/notchling", "old", true);
    install(&old, &["notchling-delegate", PAGE_HOOKS]);
    let path = dir.path(&skill(".claude", "delegate"));
    let initial = fs::read_to_string(&path).unwrap();
    let settings = dir.path("settings.json");
    let mut store = Settings::open(&settings).unwrap();
    assert_eq!(store.get_bool(SKILLS_AUTO_UPDATE), Some(true));
    store.set(SKILLS_AUTO_UPDATE, json!(false)).unwrap();
    let inbox = inbox(&dir);
    let (disabled, _) = setup(&dir, "/new/notchling", "new", true);
    disabled.auto_update(&settings, Some(BUILD), &inbox);
    assert_eq!(report(&disabled), json!([]));
    assert_eq!(fs::read_to_string(&path).unwrap(), initial);
    assert!(settings_text(&dir).contains("/old/notchling"));
    assert!(inbox.items().is_empty());

    store.set(SKILLS_AUTO_UPDATE, json!(true)).unwrap();
    let (no_install, _) = setup(&dir, "/new/notchling", "new", false);
    no_install.auto_update(&settings, Some(BUILD), &inbox);
    assert!(report(&no_install).is_null());
    assert_eq!(fs::read_to_string(&path).unwrap(), initial);
    assert!(inbox.items().is_empty());

    let (same, _) = setup(&dir, "/old/notchling", "old", true);
    same.auto_update(&settings, Some(BUILD), &inbox);
    assert_eq!(report(&same), json!([]));
    assert!(inbox.items().is_empty());
    let (same_build, _) = setup(&dir, "/new/notchling", "new", true);
    same_build.auto_update(&settings, Some(BUILD), &inbox);
    assert_eq!(report(&same_build), json!([]));
    assert_eq!(fs::read_to_string(&path).unwrap(), initial);
    assert!(inbox.items().is_empty());
}
