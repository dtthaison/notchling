use super::gate::{classify, Class};
use super::write::AppClient;
use super::write_fake::{FakeWrite, FAKE_JWT};
use super::{Error, Repo};
use notchling_engine::forge::permission::{Gate, Permission};
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Allow(Mutex<Vec<Permission>>);

impl Gate for Allow {
    fn allows(&self, _project: &str, permission: Permission) -> bool {
        self.0.lock().unwrap().contains(&permission)
    }
}

struct OnlyFor {
    project: String,
    asked: Mutex<Vec<String>>,
}

impl OnlyFor {
    fn new(project: &str) -> OnlyFor {
        OnlyFor {
            project: project.to_string(),
            asked: Mutex::new(Vec::new()),
        }
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl Gate for OnlyFor {
    fn allows(&self, project: &str, permission: Permission) -> bool {
        self.asked.lock().unwrap().push(project.to_string());
        project == self.project && permission == Permission::Pr
    }
}

#[test]
fn each_write_maps_to_its_switch_and_reads_map_to_none() {
    let seen = |method, path| match classify(method, path, None) {
        Class::Needs(_, p) => Some(p.key()),
        _ => None,
    };
    assert_eq!(seen("POST", "/repos/o/n/issues"), Some("issues"));
    assert_eq!(seen("PATCH", "/repos/o/n/issues/3"), Some("issues"));
    assert_eq!(seen("POST", "/repos/o/n/issues/3/labels"), Some("issues"));
    assert_eq!(
        seen("DELETE", "/repos/o/n/issues/3/labels/x"),
        Some("issues")
    );
    assert_eq!(
        seen("POST", "/repos/o/n/issues/3/comments"),
        Some("comment")
    );
    assert_eq!(
        seen("PATCH", "/repos/o/n/issues/comments/9"),
        Some("comment")
    );
    assert_eq!(seen("POST", "/repos/o/n/pulls/3/reviews"), Some("comment"));
    assert_eq!(seen("POST", "/repos/o/n/pulls"), Some("pr"));
    assert_eq!(seen("PATCH", "/repos/o/n/pulls/3"), Some("pr"));
    assert_eq!(seen("PUT", "/repos/o/n/pulls/3/merge"), Some("merge"));
    assert_eq!(seen("POST", "/repos/o/n/git/refs"), Some("push"));
    assert_eq!(
        seen("PATCH", "/repos/o/n/git/refs/heads/agent-x"),
        Some("push")
    );
    assert_eq!(seen("POST", "/repos/o/n/releases"), Some("release"));
    assert_eq!(seen("GET", "/repos/o/n/issues"), None);
    assert_eq!(
        classify("POST", "/repos/o/n/issues", None),
        Class::Needs(Some("o/n".into()), Permission::Issues)
    );
}

#[test]
fn ci_writes_are_free_and_the_other_known_writes_map_to_a_switch() {
    let seen = |method, path| match classify(method, path, None) {
        Class::Needs(_, p) => Some(p.key()),
        _ => None,
    };
    assert_eq!(
        classify("POST", "/repos/o/n/statuses/abc", None),
        Class::Free
    );
    assert_eq!(classify("POST", "/repos/o/n/check-runs", None), Class::Free);
    assert_eq!(
        classify("POST", "/repos/o/n/actions/runs/7/rerun-failed-jobs", None),
        Class::Free
    );
    assert_eq!(
        classify("PATCH", "/repos/o/n/check-runs/5", None),
        Class::Free
    );
    assert_eq!(
        seen("PUT", "/repos/o/n/pulls/3/update-branch"),
        Some("push")
    );
    assert_eq!(seen("POST", "/repos/o/n/merges"), Some("push"));
    assert_eq!(
        seen("POST", "/repos/o/n/pulls/3/requested_reviewers"),
        Some("pr")
    );
    assert_eq!(
        seen("PATCH", "/repos/o/n/pulls/comments/9"),
        Some("comment")
    );
    assert_eq!(
        seen("POST", "/repos/o/n/pulls/3/comments/9/replies"),
        Some("comment")
    );
}

#[test]
fn an_unmapped_write_to_a_repo_is_refused() {
    for (method, path) in [
        ("POST", "/repos/o/n/forks"),
        ("PUT", "/repos/o/n/collaborators/x"),
        ("DELETE", "/repos/o/n"),
        ("POST", "/repos/o/n/actions/workflows/1/dispatches"),
        ("PATCH", "/repos/o/n"),
        ("POST", "/repos/o"),
    ] {
        assert_eq!(classify(method, path, None), Class::Refused, "{path}");
    }
    assert_eq!(classify("GET", "/repos/o/n/forks", None), Class::Free);
}

#[test]
fn a_write_outside_repos_and_graphql_is_refused() {
    for (method, path) in [
        ("POST", "/orgs/o/repos"),
        ("PATCH", "/user"),
        ("DELETE", "/orgs/o/members/x"),
        ("PUT", "/user/starred/o/n"),
    ] {
        assert_eq!(classify(method, path, None), Class::Refused, "{path}");
    }
    assert_eq!(classify("GET", "/orgs/o/repos", None), Class::Free);
}

#[test]
fn a_read_only_graphql_query_with_a_fragment_is_free() {
    let q = |query: &str| classify("POST", "/graphql", Some(&json!({"query": query})));
    assert_eq!(
        q("query { viewer { ...who } } fragment who on User { login }"),
        Class::Free
    );
    assert_eq!(q("subscription { x }"), Class::Refused);
    assert_eq!(
        q("mutation { deleteIssue(input:{}) { y } } fragment f on Issue { id }"),
        Class::Refused
    );
}

#[test]
fn a_graphql_mutation_is_checked_against_the_repo_of_its_own_token() {
    let fake = Arc::new(FakeWrite::new("o/n"));
    let gate = Arc::new(OnlyFor::new("o/n"));
    let client = AppClient::new(fake.clone()).with_gate(gate.clone());
    let jwt = || Ok::<_, Error>(zeroize::Zeroizing::new(FAKE_JWT.to_string()));
    let first = client
        .token(
            &Repo::parse("o/n").unwrap(),
            Duration::from_secs(0),
            jwt,
            || Ok(()),
        )
        .expect("token");
    let _second = client
        .token(
            &Repo::parse("o/other").unwrap(),
            Duration::from_secs(0),
            jwt,
            || Ok(()),
        )
        .ok();
    let result = client.ready(&first, &Repo::parse("o/n").unwrap(), "PR_node");
    assert_ne!(
        result,
        Err(Error::Refused(
            notchling_locale::github::permissions_off_unmapped()
        ))
    );
    assert_eq!(gate.asked(), vec!["o/n".to_string(), "o/n".to_string()]);
}

#[test]
fn a_graphql_mutation_is_refused_when_only_another_repo_is_allowed() {
    let fake = Arc::new(FakeWrite::new("o/n"));
    let gate = Arc::new(OnlyFor::new("o/other"));
    let client = AppClient::new(fake.clone()).with_gate(gate.clone());
    let jwt = || Ok::<_, Error>(zeroize::Zeroizing::new(FAKE_JWT.to_string()));
    let token = client
        .token(
            &Repo::parse("o/n").unwrap(),
            Duration::from_secs(0),
            jwt,
            || Ok(()),
        )
        .expect("token");
    let result = client.ready(&token, &Repo::parse("o/other").unwrap(), "PR_node");
    assert!(matches!(result, Err(Error::Refused(_))), "{result:?}");
    assert_eq!(
        gate.asked(),
        vec!["o/other".to_string(), "o/n".to_string()]
    );
}

#[test]
fn a_graphql_mutation_maps_by_name_and_an_unknown_one_is_refused() {
    let q = |query: &str| classify("POST", "/graphql", Some(&json!({"query": query})));
    assert_eq!(q("query { viewer { login } }"), Class::Free);
    assert_eq!(
        q("mutation($id:ID!){markPullRequestReadyForReview(input:{pullRequestId:$id}){pullRequest{id isDraft}}}"),
        Class::Needs(None, Permission::Pr)
    );
    assert_eq!(
        q("mutation($input:SetIssueStatusInput!){setIssueStatus(input:$input){issue{id}}}"),
        Class::Needs(None, Permission::Issues)
    );
    assert_eq!(
        q("mutation { deleteRepository(input:{}) { clientMutationId } }"),
        Class::Refused
    );
    assert_eq!(
        q("mutation { a: setIssueStatus(input:{}) { x } deleteIssue(input:{}) { y } }"),
        Class::Refused
    );
    assert_eq!(
        q("mutation { setIssueStatus(input:{}) { x } } mutation B { deleteIssue(input:{}) { y } }"),
        Class::Refused
    );
    assert_eq!(
        q("mutation { ... on Mutation { deleteIssue(input:{}) { y } } }"),
        Class::Refused
    );
    assert_eq!(classify("POST", "/graphql", None), Class::Refused);
}

fn client(allowed: Vec<Permission>) -> (Arc<FakeWrite>, AppClient) {
    let fake = Arc::new(FakeWrite::new("o/n"));
    let client = AppClient::new(fake.clone()).with_gate(Arc::new(Allow(Mutex::new(allowed))));
    (fake, client)
}

#[test]
fn a_write_with_its_switch_off_is_refused_before_it_is_sent() {
    let (fake, client) = client(vec![Permission::Comment]);
    let repo = Repo::parse("o/n").unwrap();
    let token = client
        .token(
            &repo,
            Duration::from_secs(0),
            || Ok::<_, Error>(zeroize::Zeroizing::new(FAKE_JWT.to_string())),
            || Ok(()),
        )
        .expect("token");
    let before = fake.acts().len();
    let refused = client
        .request(
            &token,
            "POST",
            "/repos/o/n/issues",
            Some(&json!({"title": "t"})),
        )
        .expect_err("issues off");
    assert_eq!(refused, Error::Refused(Permission::Issues.off_text()));
    assert!(refused.to_string().contains("issues switch is off"));
    let pull = client
        .request(&token, "POST", "/repos/o/n/pulls", Some(&json!({})))
        .expect_err("pr off");
    assert!(pull.to_string().contains("pr switch is off"));
    assert_eq!(fake.acts().len(), before);
    client
        .request(
            &token,
            "POST",
            "/repos/o/n/issues/1/comments",
            Some(&json!({"body": "hi"})),
        )
        .expect("comment on");
}

#[test]
fn marking_a_pull_ready_needs_the_pr_switch() {
    let (fake, client) = client(vec![Permission::Comment]);
    let repo = Repo::parse("o/n").unwrap();
    let token = client
        .token(
            &repo,
            Duration::from_secs(0),
            || Ok::<_, Error>(zeroize::Zeroizing::new(FAKE_JWT.to_string())),
            || Ok(()),
        )
        .expect("token");
    let before = fake.acts().len();
    let refused = client.ready(&token, &repo, "PR_node").expect_err("pr off");
    assert_eq!(refused, Error::Refused(Permission::Pr.off_text()));
    assert_eq!(fake.acts().len(), before);
}

#[test]
fn an_unmapped_write_and_a_graphql_mutation_with_its_switch_off_are_never_sent() {
    let (fake, client) = client(vec![Permission::Comment]);
    let repo = Repo::parse("o/n").unwrap();
    let token = client
        .token(
            &repo,
            Duration::from_secs(0),
            || Ok::<_, Error>(zeroize::Zeroizing::new(FAKE_JWT.to_string())),
            || Ok(()),
        )
        .expect("token");
    let before = fake.acts().len();
    let forks = client
        .request(&token, "POST", "/repos/o/n/forks", Some(&json!({})))
        .expect_err("unmapped");
    assert_eq!(
        forks,
        Error::Refused(notchling_locale::github::permissions_off_unmapped())
    );
    let unknown = client
        .request(
            &token,
            "POST",
            "/graphql",
            Some(&json!({"query": "mutation { deleteRepository(input:{}) { clientMutationId } }"})),
        )
        .expect_err("unknown mutation");
    assert_eq!(unknown, forks);
    let status = client
        .request(
            &token,
            "POST",
            "/graphql",
            Some(&json!({"query": "mutation($input:SetIssueStatusInput!){setIssueStatus(input:$input){issue{id}}}"})),
        )
        .expect_err("issues off");
    assert_eq!(status, Error::Refused(Permission::Issues.off_text()));
    assert_eq!(fake.acts().len(), before);
}
