use super::{FakeForge, Forge, ForgeCall, ForgeError, RepoId};
use crate::machines::morning::{fetch_issues_from, merged, GhIssue, LABELS};
use std::collections::{BTreeMap, BTreeSet};

const REPO: &str = "acme/app";

fn repo() -> RepoId {
    RepoId::from_slug(REPO).expect("slug")
}

#[test]
fn the_morning_fetch_asks_every_label_once_per_repo() {
    let forge = FakeForge::new();
    forge
        .issues(REPO, "sd:ready", vec![GhIssue::new(1, "One")])
        .issues(REPO, "sd:needs-you", vec![GhIssue::new(2, "Two")])
        .issues(REPO, "sd:stuck", vec![GhIssue::new(3, "Three")]);
    let (got, failed) = fetch_issues_from(&[REPO.to_string(), REPO.to_string()], &forge);
    assert!(failed.is_empty());
    assert_eq!(
        got[REPO].iter().map(|i| i.number).collect::<Vec<_>>(),
        [1, 2, 3]
    );
    let asked: Vec<ForgeCall> = LABELS
        .iter()
        .map(|label| ForgeCall::IssuesWithLabel {
            repo: REPO.into(),
            label: label.to_string(),
        })
        .collect();
    assert_eq!(forge.calls(), asked);
}

#[test]
fn one_failed_label_marks_the_repo_failed_while_the_others_still_answer() {
    let forge = FakeForge::new();
    forge
        .issues(REPO, "sd:ready", vec![GhIssue::new(1, "Ready")])
        .issues(REPO, "sd:needs-you", vec![GhIssue::new(2, "Needs you")])
        .issues(REPO, "sd:stuck", vec![GhIssue::new(3, "Stuck")])
        .fail(
            "issues_with_label",
            "sd:needs-you",
            ForgeError::unavailable("network"),
        );
    let (fetched, failed) = fetch_issues_from(&[REPO.to_string()], &forge);
    assert_eq!(failed, BTreeSet::from([REPO.to_string()]));
    assert_eq!(
        fetched[REPO].iter().map(|i| i.number).collect::<Vec<_>>(),
        [1, 3]
    );
    assert_eq!(forge.calls().len(), LABELS.len());
    let old = BTreeMap::from([(REPO.to_string(), vec![GhIssue::new(9, "Old")])]);
    assert_eq!(merged(&old, &fetched, &failed)[REPO][0].title, "Old");
}

#[test]
fn a_repo_that_is_not_owner_slash_name_never_reaches_the_forge() {
    let forge = FakeForge::new();
    let bad = ["", "app", "-x/app", "acme/app extra", "a/b/c"].map(String::from);
    let (fetched, failed) = fetch_issues_from(&bad, &forge);
    assert!(forge.calls().is_empty(), "{:?}", forge.calls());
    assert!(fetched.is_empty());
    assert_eq!(failed.len(), bad.len());
}

#[test]
fn the_fake_records_writes_and_fails_only_the_target_it_was_told_to() {
    let forge = FakeForge::new();
    forge.fail("close_issue", "7", ForgeError::denied("no"));
    assert_eq!(forge.close_issue(&repo(), 8, "other"), Ok(()));
    assert_eq!(forge.comment_issue(&repo(), 7, "hi"), Ok(()));
    assert_eq!(
        forge.relabel_issue(&repo(), 7, &["sd:needs-you"], &["sd:ready"]),
        Ok(())
    );
    assert_eq!(
        forge.close_issue(&repo(), 7, "done"),
        Err(ForgeError::denied("no"))
    );
    assert_eq!(
        forge.calls(),
        [
            ForgeCall::Close {
                repo: REPO.into(),
                number: 8,
                comment: "other".into(),
            },
            ForgeCall::Comment {
                repo: REPO.into(),
                number: 7,
                body: "hi".into(),
            },
            ForgeCall::Relabel {
                repo: REPO.into(),
                number: 7,
                add: vec!["sd:needs-you".into()],
                remove: vec!["sd:ready".into()],
            },
            ForgeCall::Close {
                repo: REPO.into(),
                number: 7,
                comment: "done".into(),
            },
        ]
    );
}
