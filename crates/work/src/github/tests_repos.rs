use super::*;
use crate::github::write_fake::{FAKE_OLD_TOKEN, FAKE_TOKEN};
use std::sync::Mutex;

struct Fake {
    token: String,
    pages: Vec<Value>,
    calls: Mutex<Vec<(String, String, String)>>,
    token_status: u16,
    installation: (u16, Value),
}

impl Fake {
    fn new(pages: Vec<Value>) -> Fake {
        Fake {
            token: FAKE_TOKEN.into(),
            pages,
            calls: Mutex::default(),
            token_status: 201,
            installation: (404, json!({})),
        }
    }
}

impl WriteTransport for Fake {
    fn send(
        &self,
        method: &'static str,
        path: &str,
        _body: Option<&Value>,
        bearer: &str,
    ) -> Result<WriteResponse, Error> {
        self.calls
            .lock()
            .unwrap()
            .push((method.into(), path.into(), bearer.into()));
        let reply = |status: u16, body: Value| {
            Ok(WriteResponse {
                status,
                body: body.to_string().into_bytes(),
            })
        };
        if path.ends_with("/access_tokens") {
            return reply(self.token_status, json!({"token": self.token}));
        }
        if path.starts_with("/repos/") {
            return reply(self.installation.0, self.installation.1.clone());
        }
        let page: usize = path.rsplit("page=").next().unwrap().parse().unwrap();
        match self.pages.get(page - 1) {
            Some(body) => reply(200, body.clone()),
            None => reply(200, json!({"repositories": []})),
        }
    }
}

fn items(from: usize, n: usize) -> Value {
    let list: Vec<Value> = (from..from + n)
        .map(|i| json!({"full_name": format!("octo/r{i:03}"), "private": i % 2 == 0, "default_branch": "main"}))
        .collect();
    json!({"repositories": list})
}

#[test]
fn a_short_page_ends_the_list_sorted_and_the_token_never_leaves() {
    let fake = Fake::new(vec![json!({"repositories": [
        {"full_name": "octo/b", "private": true, "archived": true, "default_branch": "dev"},
        {"full_name": "octo/a"},
        {"full_name": "not a repo"},
        {"nothing": 1},
    ]})]);
    let out = list(&fake, "jwt", 7).unwrap();
    assert!(!out.truncated);
    let names: Vec<String> = out.repos.iter().map(|r| r.repo.full()).collect();
    assert_eq!(names, ["octo/a", "octo/b"]);
    assert!(out.repos[1].private && out.repos[1].archived);
    assert_eq!(out.repos[1].default_branch.as_deref(), Some("dev"));
    let calls = fake.calls.lock().unwrap();
    assert_eq!(calls[0].1, "/app/installations/7/access_tokens");
    assert_eq!(calls[0].2, "jwt");
    assert_eq!(calls[1].2, FAKE_TOKEN);
}

#[test]
fn both_token_shapes_list_and_one_that_breaks_a_header_does_not() {
    for token in [FAKE_TOKEN, FAKE_OLD_TOKEN] {
        let mut fake = Fake::new(vec![json!({"repositories": [{"full_name": "octo/a"}]})]);
        fake.token = token.into();
        assert_eq!(list(&fake, "jwt", 7).unwrap().repos.len(), 1);
        assert_eq!(fake.calls.lock().unwrap()[1].2, token);
    }
    let mut fake = Fake::new(vec![]);
    fake.token = format!("{FAKE_TOKEN}\r\nX-Other: 1");
    assert_eq!(
        list(&fake, "jwt", 7).unwrap_err(),
        Error::Unreadable("installation token")
    );
    assert_eq!(fake.calls.lock().unwrap().len(), 1);
}

#[test]
fn full_pages_continue_and_stop_at_the_page_limit() {
    let pages: Vec<Value> = (0..PAGES + 2).map(|p| items(p * PAGE, PAGE)).collect();
    let fake = Fake::new(pages);
    let out = list(&fake, "jwt", 7).unwrap();
    assert!(out.truncated);
    assert_eq!(out.repos.len(), PAGE * PAGES);
}

#[test]
fn a_token_that_github_refuses_is_an_error() {
    let mut fake = Fake::new(vec![]);
    fake.token_status = 401;
    assert_eq!(list(&fake, "jwt", 7).unwrap_err(), Error::Status(401));
    fake.token_status = 404;
    assert_eq!(list(&fake, "jwt", 7).unwrap_err(), Error::NotFound);
}

#[test]
fn reaching_ignores_case() {
    let fake = Fake::new(vec![json!({"repositories": [{"full_name": "Octo/Thing"}]})]);
    let out = list(&fake, "jwt", 7).unwrap();
    assert!(reaches(&out, &Repo::parse("octo/thing").unwrap()));
    assert!(!reaches(&out, &Repo::parse("octo/other").unwrap()));
}

#[test]
fn exactly_the_page_limit_of_repositories_is_not_truncated() {
    let pages: Vec<Value> = (0..PAGES).map(|p| items(p * PAGE, PAGE)).collect();
    let fake = Fake::new(pages);
    let out = list(&fake, "jwt", 7).unwrap();
    assert!(!out.truncated);
    assert_eq!(out.repos.len(), PAGE * PAGES);
}

#[test]
fn a_repository_lookup_names_its_installation_with_the_jwt() {
    let mut fake = Fake::new(vec![]);
    fake.installation = (
        200,
        json!({"id": 9, "account": {"login": "octo"}, "repository_selection": "selected",
               "suspended_at": null}),
    );
    let found = installation_of(&fake, "jwt", &Repo::parse("octo/thing").unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(found.installation, 9);
    assert_eq!(found.account, "octo");
    assert!(!found.suspended && !found.all_repos);
    let calls = fake.calls.lock().unwrap();
    assert_eq!(calls[0].1, "/repos/octo/thing/installation");
    assert_eq!(calls[0].2, "jwt");
}

#[test]
fn a_repository_the_app_is_not_installed_on_is_none_and_a_suspended_one_says_so() {
    let mut fake = Fake::new(vec![]);
    let repo = Repo::parse("octo/thing").unwrap();
    assert_eq!(installation_of(&fake, "jwt", &repo).unwrap(), None);
    fake.installation = (
        200,
        json!({"id": 9, "account": {"login": "octo"}, "suspended_at": "2026-01-01T00:00:00Z"}),
    );
    assert!(
        installation_of(&fake, "jwt", &repo)
            .unwrap()
            .unwrap()
            .suspended
    );
    fake.installation = (500, json!({}));
    assert_eq!(
        installation_of(&fake, "jwt", &repo).unwrap_err(),
        Error::Status(500)
    );
}
