use super::permission::{check, Gate, GatedForge, Open, Permission};
use super::{FakeForge, Forge, ForgeErrorKind, RepoId};
use std::sync::Arc;

struct Only(Vec<Permission>);

impl Gate for Only {
    fn allows(&self, _project: &str, permission: Permission) -> bool {
        self.0.contains(&permission)
    }
}

fn repo() -> RepoId {
    RepoId::from_slug("acme/app").expect("slug")
}

fn forge(allowed: Vec<Permission>) -> (Arc<FakeForge>, GatedForge) {
    let fake = Arc::new(FakeForge::new());
    let gated = GatedForge::new(fake.clone(), Arc::new(Only(allowed)));
    (fake, gated)
}

#[test]
fn every_gated_call_refuses_when_its_switch_is_off_and_names_it() {
    let (fake, gated) = forge(vec![]);
    let denied = [
        ("comment", gated.comment_issue(&repo(), 1, "hi")),
        ("issues", gated.relabel_issue(&repo(), 1, &["a"], &[])),
        ("issues", gated.close_issue(&repo(), 1, "done")),
        ("comment", gated.approve_pull(&repo(), 2)),
        ("merge", gated.merge_pull(&repo(), 2, "abc", false)),
    ];
    for (name, result) in denied {
        let error = result.expect_err("refused");
        assert_eq!(error.kind, ForgeErrorKind::Denied);
        assert!(error.message.contains(&format!("The {name} switch is off")));
        assert!(error.message.contains("acme/app"));
    }
    assert!(fake.calls().is_empty());
}

#[test]
fn a_call_goes_through_when_its_switch_is_on() {
    let (fake, gated) = forge(vec![Permission::Comment, Permission::Merge]);
    gated.comment_issue(&repo(), 1, "hi").expect("comment");
    gated.merge_pull(&repo(), 2, "abc", true).expect("merge");
    assert_eq!(fake.calls().len(), 2);
    assert!(gated.close_issue(&repo(), 1, "x").is_err());
}

struct UserOnly;

impl Gate for UserOnly {
    fn allows(&self, _project: &str, permission: Permission) -> bool {
        permission != Permission::Merge
    }

    fn allows_user(&self, _project: &str, _permission: Permission) -> bool {
        true
    }
}

#[test]
fn an_automated_merge_needs_the_full_switch_and_only_a_user_merge_the_project_permission() {
    let fake = Arc::new(FakeForge::new());
    let gated = GatedForge::new(fake.clone(), Arc::new(UserOnly));
    let refused = gated
        .merge_pull(&repo(), 2, "abc", true)
        .expect_err("automated");
    assert_eq!(refused.kind, ForgeErrorKind::Denied);
    assert!(fake.calls().is_empty());
    gated
        .merge_pull_by_user(&repo(), 2, "abc", true)
        .expect("pressed by the user");
    assert_eq!(fake.calls().len(), 1);
}

#[test]
fn names_parse_and_the_open_gate_allows_all() {
    for p in Permission::ALL {
        assert_eq!(Permission::parse(p.key()), Some(p));
        assert!(!p.title().is_empty() && !p.detail().is_empty());
        assert!(check(&Open, "a/b", p).is_ok());
    }
    assert_eq!(Permission::parse("nope"), None);
}
