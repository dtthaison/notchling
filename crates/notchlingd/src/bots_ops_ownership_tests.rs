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
