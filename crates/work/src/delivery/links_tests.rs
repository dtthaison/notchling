use super::{linked_issues, part_of, Links, MAX_LINKS};
use crate::github::{FakeGitHub, Repo};

const REPO: &str = "octo/hello";

#[test]
fn part_of_names_an_issue_of_this_repository() {
    assert_eq!(part_of("Part of #12", REPO), [12]);
    assert_eq!(part_of("part of issue #12", REPO), [12]);
    assert_eq!(part_of("Work (PART OF ISSUE #12).", REPO), [12]);
    assert_eq!(part_of("Part of octo/Hello#12", REPO), [12]);
    assert_eq!(
        part_of("Part of #12, part of #13, Part of #12", REPO),
        [12, 13]
    );
}

#[test]
fn a_number_that_is_not_a_link_is_left_out() {
    for body in [
        "```\nPart of #12\n```",
        "~~~~\nPart of #12\n~~~\nPart of #13\n~~~~",
        "    Part of #12",
        "> Part of #12",
        "Write `Part of #12` in the body",
        "<!-- Part of #12 -->",
        "<!--\nPart of #12\n-->",
        "Part of other/repo#12",
        "Counterpart of #12",
        "Part of #12abc",
        "Part of the #12 work",
        "Part of #0",
        "See #12",
    ] {
        assert!(part_of(body, REPO).is_empty(), "{body}");
    }
    assert_eq!(part_of("```\ncode\n```\nPart of #14", REPO), [14]);
}

fn closing(numbers: &[u64]) -> String {
    let nodes: Vec<String> = numbers
        .iter()
        .map(|n| format!("{{\"number\":{n},\"repository\":{{\"nameWithOwner\":\"octo/hello\"}}}}"))
        .collect();
    format!(
        "{{\"data\":{{\"repository\":{{\"pullRequest\":{{\"closingIssuesReferences\":{{\"nodes\":[{}]}}}}}}}}}}",
        nodes.join(",")
    )
}

fn links_of(closed: &[u64], body: &str) -> Links {
    let github = FakeGitHub::fake();
    github.transport().ok("graphql", &closing(closed), None);
    let repo = Repo::parse(REPO).unwrap();
    linked_issues(&github, &repo, 7, Some(body)).unwrap()
}

#[test]
fn the_closing_references_and_the_body_are_one_list() {
    let links = links_of(&[12], "Fixes #12\nPart of #13");
    assert_eq!(links.issues, [12, 13]);
    assert!(!links.more);
}

#[test]
fn at_most_ten_links_are_kept_and_more_are_told() {
    let many: Vec<u64> = (1..=MAX_LINKS as u64).collect();
    let links = links_of(&many, "Part of #99");
    assert_eq!(links.issues, many);
    assert!(links.more);
}
