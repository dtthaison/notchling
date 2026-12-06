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
    fail_pull: bool,
    calls: Mutex<Vec<(String, String, Option<Value>)>>,
}

impl Fake {
    fn new(file: Option<&str>) -> Fake {
        Fake {
            file: file.map(str::to_string),
            ref_taken: false,
            fail_pull: false,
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
        match (method, path) {
            ("GET", "/repos/acme/app") => Ok(json!({"default_branch": "main"})),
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
            ("PUT", p) if p.starts_with("/repos/acme/app/contents/") => Ok(json!({})),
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
