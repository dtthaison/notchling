use super::*;
use notchling_engine::delivery::from_checks::{Place, Why};

fn approval(project: &str, set: &str) -> Approval {
    Approval {
        project: project.to_string(),
        set: set.to_string(),
        hash: "h".to_string(),
        by: "maintainer".to_string(),
        at: "2026-12-17".to_string(),
    }
}

fn slugs(path: &Path) -> Option<String> {
    let text = path.display().to_string();
    if text.contains("app") {
        Some("Owner/App".to_string())
    } else if text.contains("lib") {
        Some("owner/lib".to_string())
    } else {
        None
    }
}

fn mains(path: &Path) -> Option<String> {
    let text = path.display().to_string();
    match text.split_once("/.claude/worktrees/") {
        Some((main, _)) => Some(main.to_string()),
        None => Some(text),
    }
}

#[test]
fn picks_the_main_checkout_of_the_repo() {
    let approvals = vec![
        approval("/work/app/.claude/worktrees/x", "fast"),
        approval("/work/app", "fast"),
        approval("/work/lib", "fast"),
    ];
    let folder = folder_for(&approvals, "owner/app", &slugs, &mains);
    assert_eq!(folder.as_deref(), Some("/work/app"));
    let folder = folder_for(&approvals, "owner/lib", &slugs, &mains);
    assert_eq!(folder.as_deref(), Some("/work/lib"));
    assert_eq!(folder_for(&approvals, "owner/none", &slugs, &mains), None);
}

#[test]
fn a_worktree_alone_still_counts() {
    let approvals = vec![approval("/work/app/.claude/worktrees/x", "fast")];
    let folder = folder_for(&approvals, "owner/app", &slugs, &mains);
    assert_eq!(folder.as_deref(), Some("/work/app/.claude/worktrees/x"));
}

#[test]
fn relative_and_climbing_folders_are_skipped() {
    let approvals = vec![
        approval("app", "fast"),
        approval("/work/../app", "fast"),
        approval("owner/app", "fast"),
    ];
    assert_eq!(folder_for(&approvals, "owner/app", &slugs, &mains), None);
}

#[test]
fn windows_folders_count_as_absolute() {
    assert!(absolute(r"C:\Work\App"));
    assert!(absolute(r"\\?\C:\Work\App\"));
    assert!(absolute(r"\\server\share\app"));
    assert!(absolute("/work/app"));
    assert!(!absolute("work/app"));
    assert!(!absolute(r"C:work"));
    assert!(!absolute(r"C:\Work\..\App"));
}

#[test]
fn an_empty_data_folder_falls_back_everywhere() {
    let dir = std::env::temp_dir().join(format!("nl-delivery-checks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let repo = Repo::parse("owner/app").unwrap();
    let resolved = resolve(&dir, &repo);
    assert_eq!(resolved.sources.checks_pr.from, Place::Delivery);
    assert_eq!(resolved.sources.checks_pr.why, Some(Why::NoFolder));
    assert_eq!(resolved.sources.flaky.why, Some(Why::NoFlaky));
    let mut config = Config::defaults();
    config.checks.pr = vec!["guard".to_string()];
    let config = applied(&dir, &repo, config);
    assert_eq!(config.checks.pr, vec!["guard"]);
    let _ = std::fs::remove_dir_all(&dir);
}
