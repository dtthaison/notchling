use super::edit::{apply, Change};
use super::pull::*;
use crate::github::{Error, Repo};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use std::sync::Mutex;

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
const COMMITTED: &str = include_str!("../../../../.notchling/delivery.json");

struct Fake {
    file: Option<String>,
    ref_taken: bool,
    open_pr: bool,
    ref_error: Option<Error>,
    pulls_body: Option<Value>,
    branch_exists: bool,
    fail_pull: bool,
    fail_put: bool,
    pull_taken: bool,
    first: Option<Error>,
    contents_error: Option<Error>,
    calls: Mutex<Vec<(String, String, Option<Value>)>>,
}

impl Fake {
    fn new(file: Option<&str>) -> Fake {
        Fake {
            file: file.map(str::to_string),
            ref_taken: false,
            open_pr: false,
            ref_error: None,
            pulls_body: None,
            branch_exists: true,
            fail_pull: false,
            fail_put: false,
            pull_taken: false,
            first: None,
            contents_error: None,
            calls: Mutex::new(Vec::new()),
        }
    }

    fn made(&self) -> Vec<(String, String)> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .map(|(m, p, _)| (m.clone(), p.clone()))
            .collect()
    }

    fn body_of(&self, method: &str, tail: &str) -> Value {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .find(|(m, p, _)| m == method && p.ends_with(tail))
            .and_then(|(_, _, b)| b.clone())
            .unwrap()
    }
}

impl Rest for Fake {
    fn request(
        &self,
        method: &'static str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, Error> {
        self.calls
            .lock()
            .unwrap()
            .push((method.to_string(), path.to_string(), body.cloned()));
        if let (Some(error), "GET", "/repos/acme/app") = (&self.first, method, path) {
            return Err(error.clone());
        }
        match (method, path) {
            ("GET", "/repos/acme/app") => Ok(json!({"default_branch": "main"})),
            ("GET", p) if p.starts_with("/repos/acme/app/pulls?") => {
                assert!(p.contains("head=acme%3Aagent%2Fdelivery-config-"));
                assert!(p.contains("state=open"));
                if let Some(body) = &self.pulls_body {
                    Ok(body.clone())
                } else if self.open_pr {
                    Ok(json!([{"number": 3}]))
                } else {
                    Ok(json!([]))
                }
            }
            ("GET", p) if p.starts_with("/repos/acme/app/git/ref/heads/agent/") => {
                if let Some(error) = &self.ref_error {
                    Err(error.clone())
                } else if self.branch_exists {
                    Ok(json!({"object": {"sha": SHA}}))
                } else {
                    Err(Error::NotFound)
                }
            }
            ("DELETE", p) if p.starts_with("/repos/acme/app/git/refs/heads/agent/") => {
                Ok(Value::Null)
            }
            ("PATCH", p) if p.starts_with("/repos/acme/app/git/refs/heads/agent/") => Ok(json!({})),
            ("GET", p)
                if p.starts_with("/repos/acme/app/contents/") && self.contents_error.is_some() =>
            {
                Err(self.contents_error.clone().unwrap())
            }
            ("GET", "/repos/acme/app/git/ref/heads/main") => Ok(json!({"object": {"sha": SHA}})),
            ("GET", p) if p.starts_with("/repos/acme/app/contents/") => match &self.file {
                Some(text) => Ok(json!({
                    "sha": "blobsha",
                    "content": format!("{}\n", STANDARD.encode(text)),
                })),
                None => Err(Error::NotFound),
            },
            ("POST", "/repos/acme/app/git/refs") if self.ref_taken => Err(Error::Status(422)),
            ("POST", "/repos/acme/app/git/refs") => Ok(json!({})),
            ("PUT", p) if p.starts_with("/repos/acme/app/contents/") && self.fail_put => {
                Err(Error::Status(500))
            }
            ("PUT", p) if p.starts_with("/repos/acme/app/contents/") => Ok(json!({})),
            ("POST", "/repos/acme/app/pulls") if self.pull_taken => Err(Error::Status(422)),
            ("POST", "/repos/acme/app/pulls") if self.fail_pull => Err(Error::Status(500)),
            ("POST", "/repos/acme/app/pulls") => Ok(json!({"number": 12})),
            _ => Err(Error::Status(418)),
        }
    }
}

fn repo() -> Repo {
    Repo::parse("acme/app").unwrap()
}

fn edit(current: Option<&str>) -> (String, Vec<Change>) {
    let edit = apply(current, &[("train.batch", "1"), ("size.t0Lines", "250")]).unwrap();
    (edit.content, edit.changes)
}

#[test]
fn a_change_goes_on_a_branch_and_opens_a_pull_request() {
    let fake = Fake::new(Some(COMMITTED));
    let (content, changes) = edit(Some(COMMITTED));
    let opened = open(&fake, &repo(), &content, &changes).unwrap();
    assert_eq!(opened.number, 12);
    assert_eq!(opened.url, "https://github.com/acme/app/pull/12");
    assert_eq!(opened.base, "main");
    assert!(opened.branch.starts_with(BRANCH_PREFIX));
    assert_eq!(opened.branch, branch_for(&content));
    let put = fake.body_of("PUT", "delivery.json");
    assert_eq!(put["branch"], opened.branch);
    assert_eq!(put["sha"], "blobsha");
    assert_eq!(put["message"], TITLE);
    let sent = STANDARD.decode(put["content"].as_str().unwrap()).unwrap();
    assert_eq!(String::from_utf8(sent).unwrap(), content);
    let pull = fake.body_of("POST", "/pulls");
    assert_eq!(pull["base"], "main");
    assert!(pull["body"].as_str().unwrap().contains("`size.t0Lines`"));
    assert!(fake
        .made()
        .iter()
        .all(|(m, p)| { !(m == "PUT" || m == "POST") || p.starts_with("/repos/acme/app/") }));
}

#[test]
fn a_project_without_the_file_gets_an_adopt_pull_request_with_no_blob_sha() {
    let fake = Fake::new(None);
    let (content, changes) = edit(Some(COMMITTED));
    open(&fake, &repo(), &content, &changes).unwrap();
    let put = fake.body_of("PUT", "delivery.json");
    assert!(put.get("sha").is_none());
    assert_eq!(put["message"], ADOPT_TITLE);
    assert!(fake
        .made()
        .contains(&("POST".to_string(), "/repos/acme/app/git/refs".to_string())));
}

#[test]
fn the_same_text_is_not_proposed_and_a_taken_branch_is_named() {
    let (content, changes) = edit(Some(COMMITTED));
    let same = Fake::new(Some(&content));
    assert_eq!(
        open(&same, &repo(), &content, &changes),
        Err(Failure::Unchanged)
    );
    assert!(!same.made().iter().any(|(m, _)| m == "PUT"));
    let mut taken = Fake::new(Some(COMMITTED));
    taken.ref_taken = true;
    taken.open_pr = true;
    assert_eq!(
        open(&taken, &repo(), &content, &changes),
        Err(Failure::Exists(branch_for(&content)))
    );
    assert!(!taken.made().iter().any(|(m, _)| m == "PUT"));
}

#[test]
fn a_github_failure_names_its_reason() {
    let mut fake = Fake::new(Some(COMMITTED));
    fake.fail_pull = true;
    let (content, changes) = edit(Some(COMMITTED));
    let failure = open(&fake, &repo(), &content, &changes).unwrap_err();
    assert_eq!(failure, Failure::Github("github_write"));
    assert_eq!(failure.reason(), "github_write");
}

fn deleted(fake: &Fake) -> Vec<String> {
    fake.made()
        .into_iter()
        .filter(|(m, _)| m == "DELETE")
        .map(|(_, p)| p)
        .collect()
}

#[test]
fn a_failed_write_after_the_branch_was_made_removes_the_branch() {
    let (content, changes) = edit(Some(COMMITTED));
    let mut put = Fake::new(Some(COMMITTED));
    put.fail_put = true;
    assert_eq!(
        open(&put, &repo(), &content, &changes),
        Err(Failure::Github("github_write"))
    );
    assert_eq!(
        deleted(&put),
        vec![format!(
            "/repos/acme/app/git/refs/heads/{}",
            branch_for(&content)
        )]
    );
    let mut pull = Fake::new(Some(COMMITTED));
    pull.fail_pull = true;
    assert_eq!(
        open(&pull, &repo(), &content, &changes),
        Err(Failure::Github("github_write"))
    );
    assert_eq!(deleted(&pull).len(), 1);
}

#[test]
fn a_branch_left_without_a_pull_request_is_reset_to_the_default_branch_and_reused() {
    let (content, changes) = edit(Some(COMMITTED));
    let mut orphan = Fake::new(Some(COMMITTED));
    orphan.ref_taken = true;
    let opened = open(&orphan, &repo(), &content, &changes).unwrap();
    assert_eq!(opened.number, 12);
    assert_eq!(opened.branch, branch_for(&content));
    let reset = orphan.body_of("PATCH", &opened.branch);
    assert_eq!(reset, json!({"sha": SHA, "force": true}));
    let put = orphan.body_of("PUT", "delivery.json");
    assert_eq!(put["sha"], "blobsha");
    let order: Vec<String> = orphan.made().into_iter().map(|(m, _)| m).collect();
    let at = |method: &str| order.iter().position(|m| m == method).unwrap();
    assert!(at("PATCH") < at("PUT"));
    assert!(deleted(&orphan).is_empty());
    let mut missing = Fake::new(None);
    missing.ref_taken = true;
    open(&missing, &repo(), &content, &changes).unwrap();
    assert!(missing.body_of("PUT", "delivery.json").get("sha").is_none());
}

#[test]
fn a_reused_branch_that_then_fails_is_removed_too() {
    let (content, changes) = edit(Some(COMMITTED));
    let mut fake = Fake::new(Some(COMMITTED));
    fake.ref_taken = true;
    fake.fail_put = true;
    assert_eq!(
        open(&fake, &repo(), &content, &changes),
        Err(Failure::Github("github_write"))
    );
    assert_eq!(deleted(&fake).len(), 1);
}

#[test]
fn a_refused_ref_that_is_not_a_taken_branch_is_a_write_failure() {
    let (content, changes) = edit(Some(COMMITTED));
    let mut fake = Fake::new(Some(COMMITTED));
    fake.ref_taken = true;
    fake.branch_exists = false;
    assert_eq!(
        open(&fake, &repo(), &content, &changes),
        Err(Failure::Github("github_write"))
    );
    assert!(!fake.made().iter().any(|(m, _)| m == "PUT"));
}

#[test]
fn a_pull_request_that_already_exists_is_named_and_the_branch_stays() {
    let (content, changes) = edit(Some(COMMITTED));
    let mut fake = Fake::new(Some(COMMITTED));
    fake.pull_taken = true;
    fake.open_pr = true;
    assert_eq!(
        open(&fake, &repo(), &content, &changes),
        Err(Failure::Exists(branch_for(&content)))
    );
    assert!(deleted(&fake).is_empty());
}

#[test]
fn a_refused_pull_request_with_none_open_is_a_write_failure_and_removes_the_new_branch() {
    let (content, changes) = edit(Some(COMMITTED));
    let mut fake = Fake::new(Some(COMMITTED));
    fake.pull_taken = true;
    assert_eq!(
        open(&fake, &repo(), &content, &changes),
        Err(Failure::Github("github_write"))
    );
    assert_eq!(deleted(&fake).len(), 1);
}

#[test]
fn a_failed_look_at_the_branch_keeps_its_reason() {
    let (content, changes) = edit(Some(COMMITTED));
    for (error, reason) in [
        (Error::Status(401), "github_auth"),
        (Error::Forbidden, "github_forbidden"),
        (Error::Status(429), "github_rate"),
        (Error::Unreadable("x"), "github_response"),
        (Error::NotFound, "github_write"),
        (Error::Status(404), "github_write"),
    ] {
        let mut fake = Fake::new(Some(COMMITTED));
        fake.ref_taken = true;
        fake.ref_error = Some(error);
        assert_eq!(
            open(&fake, &repo(), &content, &changes),
            Err(Failure::Github(reason)),
            "{reason}"
        );
        assert!(!fake.made().iter().any(|(m, _)| m == "PUT"));
    }
}

#[test]
fn a_pull_list_that_is_not_a_list_is_a_bad_response_not_no_pull_request() {
    let (content, changes) = edit(Some(COMMITTED));
    let mut fake = Fake::new(Some(COMMITTED));
    fake.ref_taken = true;
    fake.pulls_body = Some(json!({"message": "odd"}));
    assert_eq!(
        open(&fake, &repo(), &content, &changes),
        Err(Failure::Github("github_response"))
    );
    assert!(!fake.made().iter().any(|(m, _)| m == "PUT"));
}

#[test]
fn a_missing_token_is_an_auth_failure_and_a_404_status_is_not_found() {
    let (content, changes) = edit(Some(COMMITTED));
    let mut fake = Fake::new(Some(COMMITTED));
    fake.first = Some(Error::Status(401));
    assert_eq!(
        open(&fake, &repo(), &content, &changes),
        Err(Failure::Github("github_auth"))
    );
    let mut gone = Fake::new(Some(COMMITTED));
    gone.first = Some(Error::Status(404));
    assert_eq!(
        open(&gone, &repo(), &content, &changes),
        Err(Failure::Github("github_not_found"))
    );
    let mut missing = Fake::new(Some(COMMITTED));
    missing.contents_error = Some(Error::Status(404));
    let opened = open(&missing, &repo(), &content, &changes).unwrap();
    assert!(opened.adopt);
}
