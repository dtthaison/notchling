use super::*;
use crate::github::manifest::OwnerKind;
use crate::github::needs::{Access, ISSUES};
use notchling_engine::sessions::testutil::TempDir;
use serde_json::json;

fn install(permissions: Value) -> Installation {
    Installation {
        id: 7,
        account: "octo".into(),
        account_kind: Some(OwnerKind::User),
        all_repos: true,
        permissions,
        suspended: false,
    }
}

#[test]
fn a_missing_permission_is_new_once_not_every_poll() {
    let dir = TempDir::new("gh-installs");
    let found = [install(
        json!({"metadata": "read", "issues": "read", "contents": "read"}),
    )];
    let first = refresh(dir.root(), "personal", &found, &[Feature::Verifier], 1).unwrap();
    assert_eq!(first.new_missing.len(), 1);
    let (id, account, gap) = &first.new_missing[0];
    assert_eq!((*id, account.as_str()), (7, "octo"));
    assert_eq!((gap.permission, gap.access), (ISSUES, Access::Write));
    let second = refresh(dir.root(), "personal", &found, &[Feature::Verifier], 2).unwrap();
    assert!(second.new_missing.is_empty());
    assert_eq!(rows(dir.root(), "personal")[0].checked_ms, 2);
    let granted = [install(
        json!({"metadata": "read", "issues": "write", "contents": "read"}),
    )];
    let third = refresh(dir.root(), "personal", &granted, &[Feature::Verifier], 3).unwrap();
    assert!(third.new_missing.is_empty());
    assert!(third.rows[0].noticed.is_empty());
    let again = refresh(dir.root(), "personal", &found, &[Feature::Verifier], 4).unwrap();
    assert_eq!(again.new_missing.len(), 1);
}

#[test]
fn organizations_keep_their_own_rows() {
    let dir = TempDir::new("gh-installs");
    let found = [install(json!({"metadata": "read"}))];
    refresh(dir.root(), "personal", &found, &[], 1).unwrap();
    refresh(dir.root(), "work", &found, &[], 1).unwrap();
    forget(dir.root(), "work").unwrap();
    assert_eq!(rows(dir.root(), "personal").len(), 1);
    assert!(rows(dir.root(), "work").is_empty());
}

#[test]
fn a_suspended_installation_reports_nothing_missing() {
    let dir = TempDir::new("gh-installs");
    let mut item = install(json!({}));
    item.suspended = true;
    let out = refresh(dir.root(), "personal", &[item], &[Feature::Reviewer], 1).unwrap();
    assert!(out.new_missing.is_empty());
    assert!(out.rows[0].suspended);
}
