use super::*;
use crate::github_watch::read::READS_OF_CI;
use crate::limits_ops_tests::TempDir;
use notchling_engine::organizations::PERSONAL_ID;
use notchling_work::bots::review_state::ProjectRepo;
use notchling_work::github::manifest::Installation;

fn setup(tag: &str) -> (TempDir, Organizations, String) {
    let dir = TempDir::new(tag);
    let data = dir.path("notchling");
    std::fs::create_dir_all(&data).unwrap();
    dir.write(
        "repo/.notchling/gh-bot.json",
        r#"{"repo": "octo/notchling", "appId": 4242, "login": "notchling-agents[bot]"}"#,
    );
    let root = dir.path("repo").to_string_lossy().to_string();
    let orgs = Organizations::new(&data).with_home(dir.root());
    (dir, orgs, root)
}

fn app(orgs: &Organizations) -> Option<GithubApp> {
    orgs.view()
        .document()
        .find(PERSONAL_ID)
        .unwrap()
        .github_app
        .clone()
}

#[test]
fn the_file_and_the_vault_key_make_the_organization_app_once() {
    let (dir, orgs, root) = setup("gh-migrate");
    let projects = vec![(root.clone(), "octo/notchling".to_string())];
    let done = migrate(&orgs, dir.root(), &projects, &|_| true, 5);
    assert_eq!(done, vec![PERSONAL_ID.to_string()]);
    let made = app(&orgs).unwrap();
    assert_eq!(made.app_id, "4242");
    assert_eq!(made.key_entry, KEY_NAME);
    assert_eq!(made.made_by, "existing");
    assert_eq!(made.login.as_deref(), Some("notchling-agents[bot]"));
    assert_eq!(made.slug.as_deref(), Some("notchling-agents"));
    let again = migrate(&orgs, dir.root(), &projects, &|_| true, 9);
    assert!(again.is_empty());
    assert_eq!(app(&orgs).unwrap().created_ms, 5);
}

#[test]
fn without_the_vault_key_nothing_changes() {
    let (dir, orgs, root) = setup("gh-migrate-nokey");
    let projects = vec![(root, "octo/notchling".to_string())];
    assert!(migrate(&orgs, dir.root(), &projects, &|_| false, 5).is_empty());
    assert!(app(&orgs).is_none());
}

#[test]
fn the_organization_app_wins_and_the_file_is_the_fallback() {
    let (dir, orgs, root) = setup("gh-app-for");
    let fallback = app_for(&orgs, dir.root(), Path::new(&root), "octo/notchling").unwrap();
    assert_eq!(
        fallback,
        AppRef {
            id: "4242".into(),
            key: KEY_NAME.into()
        }
    );
    orgs.set_github_app(
        PERSONAL_ID,
        Some(GithubApp::existing("77", "github-personal-app-key", 1)),
    )
    .unwrap();
    let chosen = app_for(&orgs, dir.root(), Path::new(&root), "octo/notchling").unwrap();
    assert_eq!(chosen.id, "77");
    assert_eq!(chosen.key, "github-personal-app-key");
    assert!(app_for(&orgs, dir.root(), Path::new(&root), "other/repo").is_some());
}

#[test]
fn a_forgotten_app_is_not_migrated_again_nor_used_from_the_file() {
    let (dir, orgs, root) = setup("gh-migrate-forgot");
    let projects = vec![(root.clone(), "octo/notchling".to_string())];
    migrate(&orgs, dir.root(), &projects, &|_| true, 5);
    orgs.set_github_app(PERSONAL_ID, None).unwrap();
    assert!(migrate(&orgs, dir.root(), &projects, &|_| true, 9).is_empty());
    assert!(app(&orgs).is_none());
    assert!(app_for(&orgs, dir.root(), Path::new(&root), "octo/notchling").is_none());
}

#[test]
fn the_saved_grant_of_the_installation_says_what_a_project_may_read() {
    let (dir, _, root) = setup("gh-grants");
    let data = dir.path("notchling");
    let store = Arc::new(BotStore::in_memory_for_tests());
    store
        .set_project_repo(&ProjectRepo {
            project: "p".into(),
            repo: "octo/notchling".into(),
            root,
            trusted: vec![],
        })
        .unwrap();
    let grants = saved_grants(store, &data, dir.root().to_path_buf(), &READS_OF_CI);
    assert!(grants("p").is_empty());
    let found = Installation {
        id: 7,
        account: "Octo".into(),
        account_kind: None,
        all_repos: true,
        permissions: serde_json::json!({
            "checks": "read",
            "statuses": "read",
            "contents": "write"
        }),
        suspended: false,
    };
    installs::refresh(&data, PERSONAL_ID, &[found], &[], 1).unwrap();
    assert_eq!(grants("p"), ["checks", "statuses"]);
    assert!(grants("other").is_empty());
}

#[test]
fn the_slug_comes_from_the_bot_login() {
    assert_eq!(
        slug_of("notchling-agents[bot]").as_deref(),
        Some("notchling-agents")
    );
    assert_eq!(slug_of("plain").as_deref(), Some("plain"));
    assert_eq!(slug_of("bad slug[bot]"), None);
}
