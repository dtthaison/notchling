use super::api::Api;
use super::app_read::*;
use super::http::{GraphQl, Request, Transport};
use super::types::{Error, Repo};
use super::GitHub;
use std::sync::Arc;
use zeroize::Zeroizing;

struct Tokens;

impl ReadTokens for Tokens {
    fn token(&self, repo: &Repo) -> Option<Result<Zeroizing<String>, Error>> {
        match repo.owner() {
            "app" => Some(Ok(Zeroizing::new("fake_installation_token".into()))),
            "broken" => Some(Err(Error::Forbidden)),
            _ => None,
        }
    }
}

fn api() -> Api<AppReadTransport<FakeTokenTransport>> {
    Api::new(AppReadTransport::new(
        FakeTokenTransport::default(),
        Arc::new(Tokens),
    ))
}

#[test]
fn a_repository_with_the_app_reads_with_its_installation_token() {
    let gh = api();
    let repo = Repo::parse("app/r").unwrap();
    gh.issues_since(&repo, None, None).unwrap();
    let seen = gh.transport().inner().seen();
    assert_eq!(seen.len(), 1);
    assert!(seen[0].0.starts_with("repos/app/r/issues"));
    assert_eq!(seen[0].1.as_deref(), Some("fake_installation_token"));
}

#[test]
fn a_repository_without_the_app_falls_back_to_the_users_gh() {
    let gh = api();
    gh.issues_since(&Repo::parse("user/r").unwrap(), None, None)
        .unwrap();
    assert_eq!(gh.transport().inner().seen()[0].1, None);
}

#[test]
fn a_token_that_cannot_be_made_stops_the_read_and_never_falls_back() {
    let gh = api();
    let got = gh.issues_since(&Repo::parse("broken/r").unwrap(), None, None);
    assert_eq!(got, Err(Error::Forbidden));
    assert!(gh.transport().inner().seen().is_empty());
}

#[test]
fn graphql_reads_use_the_token_of_their_repository() {
    let t = AppReadTransport::new(FakeTokenTransport::default(), Arc::new(Tokens));
    t.graphql(&GraphQl::issue_edits("app", "r", 3)).unwrap();
    t.graphql(&GraphQl::issue_edits("user", "r", 3)).unwrap();
    let seen = t.inner().seen();
    assert_eq!(seen[0].1.as_deref(), Some("fake_installation_token"));
    assert_eq!(seen[1].1, None);
}

#[test]
fn only_repository_paths_name_a_repository() {
    assert_eq!(repo_of("repos/o/n/issues"), Repo::parse("o/n").ok());
    assert_eq!(repo_of("repos/o"), None);
    assert_eq!(repo_of("app/installations"), None);
    assert_eq!(repo_of("repos/o/bad name/x"), None);
}

#[test]
fn no_tokens_reads_as_the_user() {
    assert!(NoTokens.token(&Repo::parse("o/n").unwrap()).is_none());
}

#[test]
fn gh_gets_the_installation_token_only_in_its_environment() {
    use notchling_engine::machines::runner::{CommandResult, ScriptedRunner};
    use std::time::Duration;
    let runner = Arc::new(ScriptedRunner::new());
    runner.on(
        |_| true,
        CommandResult::ok("HTTP/2.0 200 OK\r\nEtag: \"e\"\r\n\r\n[]"),
    );
    let gh = super::cli::GhTransport::with_folders(runner.clone(), &["/nl-fixture/no-such-tools"])
        .timeout(Duration::from_secs(5));
    let api = Api::new(AppReadTransport::new(gh, Arc::new(Tokens)));
    api.issues_since(&Repo::parse("app/r").unwrap(), None, None)
        .unwrap();
    api.issues_since(&Repo::parse("user/r").unwrap(), None, None)
        .unwrap();
    let calls = runner.calls();
    assert!(!calls[0].text().contains("fake_installation_token"));
    assert!(calls[0]
        .env
        .iter()
        .any(|(k, v)| k == "GH_TOKEN" && v == "fake_installation_token"));
    assert!(calls[1].env.iter().all(|(k, _)| k != "GH_TOKEN"));
}

#[test]
fn a_repository_path_that_does_not_parse_is_refused_not_read_as_the_user() {
    let api = api();
    let request = Request::new("repos/o".into(), "application/vnd.github+json");
    assert!(matches!(
        api.transport().get(&request),
        Err(Error::Invalid(_))
    ));
    assert!(api.transport().inner().seen().is_empty());
}
