use super::*;
use notchling_engine::delivery::from_checks::Place;

fn approval(project: &str, set: &str) -> Approval {
    Approval {
        project: project.to_string(),
        set: set.to_string(),
        hash: "h".to_string(),
        by: "maintainer".to_string(),
        at: "2026-12-17".to_string(),
        from: None,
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
    let text = text.replace("/link/", "/work/");
    match text.split_once("/.claude/worktrees/") {
        Some((main, _)) => Some(main.to_string()),
        None => Some(text),
    }
}

fn reals(path: &Path) -> Option<String> {
    Some(path.display().to_string().replace("/link/", "/work/"))
}

fn disk() -> Disk<'static> {
    Disk {
        slug_of: &slugs,
        main_of: &mains,
        real_of: &reals,
    }
}

#[test]
fn only_the_main_checkout_counts() {
    let approvals = vec![
        approval("/work/app/.claude/worktrees/x", "fast"),
        approval("/work/app", "fast"),
        approval("/work/lib", "fast"),
    ];
    assert_eq!(
        folder_for(&approvals, "owner/app", &disk()).as_deref(),
        Ok("/work/app")
    );
    assert_eq!(
        folder_for(&approvals, "OWNER/LIB", &disk()).as_deref(),
        Ok("/work/lib")
    );
    assert_eq!(
        folder_for(&approvals, "owner/none", &disk()),
        Err(Why::NoFolder)
    );
}

#[test]
fn a_worktree_alone_does_not_count() {
    let approvals = vec![approval("/work/app/.claude/worktrees/x", "fast")];
    assert_eq!(
        folder_for(&approvals, "owner/app", &disk()),
        Err(Why::NoMainCheckout)
    );
}

#[test]
fn a_symlinked_path_to_the_main_checkout_does_not_count() {
    let approvals = vec![approval("/link/app", "fast")];
    assert_eq!(
        folder_for(&approvals, "owner/app", &disk()),
        Err(Why::OtherPath)
    );
    let approvals = vec![
        approval("/link/app", "fast"),
        approval("/work/app/.claude/worktrees/x", "fast"),
    ];
    assert_eq!(
        folder_for(&approvals, "owner/app", &disk()),
        Err(Why::OtherPath)
    );
}

#[test]
fn a_trailing_separator_on_the_main_checkout_counts() {
    let approvals = vec![approval("/work/app/", "fast")];
    assert_eq!(
        folder_for(&approvals, "owner/app", &disk()).as_deref(),
        Ok("/work/app/")
    );
}

#[test]
fn relative_and_climbing_folders_are_skipped() {
    let approvals = vec![
        approval("app", "fast"),
        approval("/work/../app", "fast"),
        approval("owner/app", "fast"),
    ];
    assert_eq!(
        folder_for(&approvals, "owner/app", &disk()),
        Err(Why::NoFolder)
    );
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
fn an_empty_data_folder_leaves_the_delivery_file() {
    let dir = std::env::temp_dir().join(format!("nl-delivery-checks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let repo = Repo::parse("owner/app").unwrap();
    let mut config = Config::defaults();
    config.checks.pr = vec!["guard".to_string()];
    let (config, resolved) = applied(&dir, &repo, config);
    assert_eq!(config.checks.pr, vec!["guard"]);
    assert_eq!(resolved.sources.checks_pr.from, Place::Delivery);
    assert_eq!(resolved.sources.checks_pr.why, Some(Why::NoFolder));
    let _ = std::fs::remove_dir_all(&dir);
}
