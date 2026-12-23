use super::*;

#[test]
fn reinstall_cannot_transfer_a_shared_repository() {
    let r = rig("repo-reinstall", true);
    let root = repo_root("/work/p");
    for project in ["a", "b"] {
        r.app(
            ops::BOTS_INSTALL,
            json!({"template":"review-only","project":project,"organization":"org-a"}),
        )
        .unwrap();
        r.app(
            ops::PROJECTS_SET,
            json!({"project":project,"repo":"octo/hello","root":root}),
        )
        .unwrap();
    }
    assert!(r
        .app(
            ops::BOTS_INSTALL,
            json!({"template":"review-only","project":"a","organization":"org-b"})
        )
        .is_err());
    assert!(r
        .store
        .list_instances(Some("a"), None)
        .unwrap()
        .iter()
        .all(|i| i.organization == "org-a"));
}

#[test]
fn a_scoped_agent_stops_only_its_own_organizations_projects() {
    let r = rig("stop-scope", true);
    for (project, org) in [("mine", "org-a"), ("theirs", "org-b")] {
        r.app(
            ops::BOTS_INSTALL,
            json!({"template": "review-only", "project": project, "organization": org}),
        )
        .unwrap();
    }
    r.c.who.lock().unwrap().organization = Some("org-a".to_string());
    let refused = r
        .agent(ops::BOTS_STOP, json!({"project": "theirs"}))
        .unwrap_err();
    assert_eq!(reason(refused), "no_project");
    let paused = |project: &str| {
        r.store
            .list_instances(Some(project), None)
            .unwrap()
            .iter()
            .all(|i| r.store.paused(&i.bot, project).unwrap())
    };
    assert!(!paused("theirs"));
    let out = r.agent(ops::BOTS_STOP, json!({"all": true})).unwrap();
    assert_eq!(out["organization"], "org-a");
    assert!(r.switch.is_on());
    assert!(paused("mine"));
    assert!(!paused("theirs"));
}
