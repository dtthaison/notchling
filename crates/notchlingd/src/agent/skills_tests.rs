use crate::agent_skills::{agent_specs, install};
use std::fs;
use std::path::Path;

const BINARY: &str = "/opt/notchling/bin/notchling";

fn skill(home: &Path, name: &str) -> String {
    fs::read_to_string(home.join("skills").join(name).join("SKILL.md")).unwrap()
}

fn names(home: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(home.join("skills"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    found.sort();
    found
}

#[test]
fn the_notchling_skills_land_in_the_agent_home_without_the_codex_sandbox_section() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("agent");
    let codex = dir.path().join("codex");
    let wrote = install(&home, Path::new(BINARY), &codex);
    let wanted: Vec<String> = agent_specs(Path::new(BINARY), &codex)
        .iter()
        .map(|spec| spec.name.clone())
        .collect();
    for name in [
        "notchling",
        "notchling-accounts",
        "notchling-ask",
        "notchling-cluster",
        "notchling-delegate",
        "notchling-jobs",
        "notchling-machines",
        "notchling-models",
        "notchling-pages",
        "notchling-sessions",
        "notchling-settings",
        "notchling-vault",
    ] {
        assert!(wanted.iter().any(|w| w == name), "{name} in {wanted:?}");
    }
    assert_eq!(wrote, wanted.len());
    for name in &wanted {
        assert!(
            name == "notchling" || name.starts_with("notchling-"),
            "{name}"
        );
        let text = skill(&home, name);
        assert!(text.contains(&format!("name: {name}")), "{name}");
        assert!(!text.contains("In Codex's sandbox"), "{name}");
        assert!(text.contains("## In Notchling Agent"), "{name}");
        assert!(
            text.contains("has no network, run it again with `network: true`"),
            "{name}"
        );
        assert!(text.contains("## Exit codes and `--json`"), "{name}");
        assert!(text.contains(BINARY), "{name}");
        assert!(home
            .join("skills")
            .join(name)
            .join(".notchling-skill")
            .is_file());
    }
    assert_eq!(names(&home).len(), wanted.len());
}

#[test]
fn installing_again_writes_nothing_and_keeps_an_edited_copy() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("agent");
    let codex = dir.path().join("codex");
    install(&home, Path::new(BINARY), &codex);
    assert_eq!(install(&home, Path::new(BINARY), &codex), 0);
    let edited = home.join("skills/notchling-ask/SKILL.md");
    let mut text = fs::read_to_string(&edited).unwrap();
    text.push_str("\nMy own line.\n");
    fs::write(&edited, &text).unwrap();
    let others = names(&home).len() - 1;
    assert_eq!(
        install(&home, Path::new("/elsewhere/notchling"), &codex),
        others
    );
    assert_eq!(fs::read_to_string(&edited).unwrap(), text);
}

#[test]
fn an_unedited_copy_follows_a_new_binary_path() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("agent");
    let codex = dir.path().join("codex");
    install(&home, Path::new(BINARY), &codex);
    let wrote = install(&home, Path::new("/new/place/notchling"), &codex);
    assert!(wrote > 0);
    let text = skill(&home, "notchling-ask");
    assert!(text.contains("/new/place/notchling"));
    assert!(!text.contains(BINARY));
}

#[test]
fn a_folder_the_user_made_with_the_same_name_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("agent");
    let codex = dir.path().join("codex");
    let own = home.join("skills/notchling-ask");
    fs::create_dir_all(&own).unwrap();
    fs::write(
        own.join("SKILL.md"),
        "---\nname: notchling-ask\n---\nmine\n",
    )
    .unwrap();
    install(&home, Path::new(BINARY), &codex);
    assert!(fs::read_to_string(own.join("SKILL.md"))
        .unwrap()
        .contains("mine"));
}

#[test]
fn every_skill_the_app_installs_for_claude_code_is_in_the_agent_home() {
    let dir = tempfile::tempdir().unwrap();
    let codex = dir.path().join("codex");
    let agent: Vec<String> = agent_specs(Path::new(BINARY), &codex)
        .iter()
        .map(|spec| spec.name.clone())
        .collect();
    for spec in crate::install_ops::default_skills(Path::new(BINARY), &codex) {
        assert!(agent.contains(&spec.name), "{}", spec.name);
    }
    let home = dir.path().join("agent");
    install(&home, Path::new(BINARY), &codex);
    let pages = skill(&home, "notchling-pages");
    assert!(pages.contains("## In Notchling Agent"));
    let vault = skill(&home, "notchling-vault");
    assert!(!vault.contains("In Codex's sandbox"));
    assert!(vault.contains("## In Notchling Agent"));
    assert!(vault.contains("saved now: run `secrets` to list them"));
}
