use super::*;
use crate::checks_ops::{ChecksOps, SCORECARDS_FILE};
use crate::git_testkit::git;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use notchling_local_api::{ops, Caller, ClientKind, Tier};
use notchling_work::checks::files::DiskFiles;
use notchling_work::checks::{scan, NoSpawn};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

fn agent() -> Caller {
    Caller {
        tier: Tier::Agent,
        client: ClientKind::Cli,
        peer: None,
        pid: None,
    }
}

fn card(project: &str, at: &str) -> Scorecard {
    let mut card = scan(project, &DiskFiles::new(Path::new("")), &NoSpawn);
    card.scanned_at = Some(at.to_string());
    card
}

struct Rig {
    pub t: TempDir,
    main: PathBuf,
    one: PathBuf,
    two: PathBuf,
}

fn rig(tag: &str) -> Rig {
    let t = TempDir::new(tag);
    let main = t.path("repo");
    std::fs::create_dir_all(&main).unwrap();
    git(&main, &["init", "-q", "-b", "main"]);
    t.write("repo/go.mod", "module example.com/m\n\ngo 1.22\n");
    git(&main, &["add", "."]);
    git(&main, &["commit", "-q", "-m", "first"]);
    let one = t.path("lane-one");
    let two = t.path("lane-two");
    for (name, dir) in [("one", &one), ("two", &two)] {
        git(
            &main,
            &["worktree", "add", "-q", "-b", name, dir.to_str().unwrap()],
        );
    }
    let main = std::fs::canonicalize(&main).unwrap();
    let one = std::fs::canonicalize(&one).unwrap();
    let two = std::fs::canonicalize(&two).unwrap();
    Rig { t, main, one, two }
}

fn list(checks: &ChecksOps) -> Vec<String> {
    let all: Value = checks
        .call(&agent(), ops::CHECKS_SCORECARD, &json!({}))
        .expect("all");
    all["scorecards"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["project"].as_str().unwrap().to_string())
        .collect()
}

fn scan_in(checks: &ChecksOps, folder: &Path) {
    checks
        .call(
            &agent(),
            ops::CHECKS_SCAN,
            &json!({"path": folder.display().to_string()}),
        )
        .expect("scan");
}

#[test]
fn cards_group_by_project_and_its_own_card_wins() {
    let root_of = |key: &str| {
        let name = key.split('/').next().unwrap_or(key);
        (name != "gone").then(|| name.to_string())
    };
    let grouped = group_cards(
        vec![
            ("app".to_string(), card("app", "2026-12-01T00:00:00Z")),
            (
                "app/lane-a".to_string(),
                card("app/lane-a", "2026-12-03T00:00:00Z"),
            ),
            (
                "app/lane-b".to_string(),
                card("app/lane-b", "2026-12-02T00:00:00Z"),
            ),
            (
                "gone/lane".to_string(),
                card("gone/lane", "2026-12-04T00:00:00Z"),
            ),
            ("other".to_string(), card("other", "2026-12-01T00:00:00Z")),
        ],
        &root_of,
    );
    assert_eq!(grouped.keys().collect::<Vec<_>>(), ["app", "other"]);
    assert_eq!(grouped["app"].project, "app");
    assert_eq!(
        grouped["app"].scanned_at.as_deref(),
        Some("2026-12-01T00:00:00Z")
    );
}

#[test]
fn a_worktree_belongs_to_its_main_repository() {
    let r = rig("projects-root");
    assert_eq!(project_root(&r.one), r.main);
    assert_eq!(project_root(&r.two), r.main);
    assert_eq!(project_root(&r.main), r.main);
    assert_eq!(project_root(&r.main.join("sub")), r.main.join("sub"));
}

#[test]
fn a_symlinked_path_gives_the_same_project_root_as_the_real_one() {
    let r = rig("projects-symlink");
    let link = r.t.path("link-to-main");
    std::os::unix::fs::symlink(&r.main, &link).unwrap();
    let link_one = r.t.path("link-to-one");
    std::os::unix::fs::symlink(&r.one, &link_one).unwrap();
    assert_eq!(project_root(&link), r.main);
    assert_eq!(project_root(&link_one), r.main);
    assert_ne!(link, r.main);
}

#[test]
fn worktrees_show_as_one_project() {
    let r = rig("projects-one-tab");
    let data = r.t.path("data");
    std::fs::create_dir_all(&data).unwrap();
    let checks = ChecksOps::with_data(Arc::new(|| 0), Some(&data), None);
    scan_in(&checks, &r.main);
    scan_in(&checks, &r.one);
    scan_in(&checks, &r.two);
    assert_eq!(list(&checks), [r.main.display().to_string()]);
}

#[test]
fn a_removed_worktree_leaves_no_tab() {
    let r = rig("projects-removed");
    let data = r.t.path("data");
    std::fs::create_dir_all(&data).unwrap();
    let checks = ChecksOps::with_data(Arc::new(|| 0), Some(&data), None);
    scan_in(&checks, &r.one);
    scan_in(&checks, &r.two);
    git(
        &r.main,
        &["worktree", "remove", "--force", r.two.to_str().unwrap()],
    );
    assert_eq!(list(&checks), [r.main.display().to_string()]);
}

#[test]
fn saved_cards_of_worktrees_and_gone_folders_are_cleaned_on_load() {
    let r = rig("projects-load");
    let data = r.t.path("data");
    std::fs::create_dir_all(data.join("checks")).unwrap();
    let keys = [
        r.one.display().to_string(),
        r.two.display().to_string(),
        r.t.path("deleted-lane").display().to_string(),
    ];
    let saved: serde_json::Map<String, Value> = keys
        .into_iter()
        .map(|key| {
            let value = serde_json::to_value(card(&key, "2026-12-01T00:00:00Z")).unwrap();
            (key, value)
        })
        .collect();
    std::fs::write(
        data.join(SCORECARDS_FILE),
        serde_json::to_vec(&saved).unwrap(),
    )
    .unwrap();
    let checks = ChecksOps::with_data(Arc::new(|| 0), Some(&data), None);
    assert_eq!(list(&checks), [r.main.display().to_string()]);
}
