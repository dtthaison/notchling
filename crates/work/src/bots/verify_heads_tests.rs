use super::verdict_state::VerdictRow;
use super::verify_heads::{issue_link, no_bug_check, repro_check, reproduced, too_many_check};
use super::verify_post::Posting;
use notchling_engine::forge::Conclusion;

fn row(number: u64, outcome: &str, comment_url: Option<&str>) -> VerdictRow {
    VerdictRow {
        project: "p1".to_string(),
        repo: "octo/hello".to_string(),
        number,
        class: "bug".to_string(),
        outcome: outcome.to_string(),
        detail: String::new(),
        duplicate_of: None,
        missing: Vec::new(),
        test: None,
        issue_hash: String::new(),
        trust: None,
        confidence: None,
        posting: Posting {
            comment_url: comment_url.map(str::to_string),
            ..Posting::default()
        },
        ran_on: None,
        created_ms: 0,
    }
}

#[test]
fn a_reproduced_bug_passes_the_check_and_links_the_verdict_comment() {
    let url = "https://github.com/octo/hello/issues/7#issuecomment-1";
    let check = repro_check("repro", "abc", &[row(7, "reproduced", Some(url))], "r-1");
    assert_eq!(check.name, "repro");
    assert_eq!(check.head_sha, "abc");
    assert_eq!(check.conclusion, Conclusion::Success);
    assert_eq!(check.title, "Bug reproduced");
    assert_eq!(
        check.summary,
        "Issue #7: reproduced\nChecked by the Verifier in run r-1."
    );
    assert_eq!(check.details_url, url);
}

#[test]
fn one_bug_not_reproduced_fails_the_check_and_links_the_issue() {
    let rows = [row(7, "reproduced", None), row(8, "not_reproduced", None)];
    let check = repro_check("repro", "abc", &rows, "r-2");
    assert_eq!(check.conclusion, Conclusion::Failure);
    assert_eq!(check.title, "Bug not reproduced");
    assert!(check.summary.contains("Issue #8: not reproduced"));
    assert_eq!(check.details_url, issue_link("octo/hello", 8));
}

#[test]
fn a_pull_with_no_bug_to_reproduce_passes_with_a_plain_reason() {
    let none = no_bug_check("repro", "abc", false, "r-4");
    assert_eq!(none.conclusion, Conclusion::Success);
    assert_eq!(none.title, "No linked issue");
    assert_eq!(
        none.summary,
        "No linked issue\nChecked by the Verifier in run r-4."
    );
    let other = no_bug_check("repro", "abc", true, "r-4");
    assert_eq!(other.title, "No linked bug issue");
    assert_eq!(other.head_sha, "abc");
}

#[test]
fn no_verdicts_never_pass() {
    assert!(!reproduced(&[]));
    assert_eq!(
        repro_check("repro", "abc", &[], "r-3").conclusion,
        Conclusion::Failure
    );
}

#[test]
fn too_many_linked_issues_is_neutral_not_a_pass() {
    let check = too_many_check("repro", "abc", "r-5");
    assert_eq!(check.conclusion, Conclusion::Neutral);
    assert_eq!(check.title, "Too many linked issues to check");
    assert_eq!(check.head_sha, "abc");
}
