use super::*;
use crate::github::write::WriteResponse;
use serde_json::json;
use std::sync::Mutex;

pub const FIXTURE_PEM: &str =
    "-----BEGIN RSA PRIVATE KEY-----\nFAKEKEYBYTESnotreal0123456789\n-----END RSA PRIVATE KEY-----\n";
pub const FIXTURE_CLIENT_SECRET: &str = "fakeclientsecret0123456789abcdef";
pub const FIXTURE_WEBHOOK_SECRET: &str = "fakewebhooksecret0123456789abcdef";

pub struct Scripted {
    pub calls: Mutex<Vec<(String, String, String)>>,
    pub status: u16,
    pub body: Value,
}

impl WriteTransport for Scripted {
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
        Ok(WriteResponse {
            status: self.status,
            body: self.body.to_string().into_bytes(),
        })
    }
}

pub fn conversion_reply() -> Value {
    json!({
        "id": 4242,
        "slug": "personal-notchling",
        "name": "personal-notchling",
        "owner": {"login": "octo", "type": "User"},
        "client_id": "Iv1.fake",
        "client_secret": FIXTURE_CLIENT_SECRET,
        "webhook_secret": FIXTURE_WEBHOOK_SECRET,
        "pem": FIXTURE_PEM,
    })
}

#[test]
fn conversion_keeps_the_public_facts_and_the_key_only() {
    let t = Scripted {
        calls: Mutex::default(),
        status: 201,
        body: conversion_reply(),
    };
    let out = convert(&t, "abc_DEF-123").unwrap();
    assert_eq!(out.id, "4242");
    assert_eq!(out.slug, "personal-notchling");
    assert_eq!(out.owner, "octo");
    assert_eq!(out.owner_kind, OwnerKind::User);
    assert_eq!(out.pem.as_str(), FIXTURE_PEM);
    let calls = t.calls.lock().unwrap();
    assert_eq!(
        calls[0],
        (
            "POST".to_string(),
            "/app-manifests/abc_DEF-123/conversions".to_string(),
            String::new()
        )
    );
    let shown = format!("{out:?}");
    assert!(!shown.contains("FAKEKEYBYTES"));
    assert!(!shown.contains(FIXTURE_CLIENT_SECRET));
}

#[test]
fn a_bad_code_never_reaches_the_transport() {
    let t = Scripted {
        calls: Mutex::default(),
        status: 201,
        body: conversion_reply(),
    };
    for code in ["", "a/b", "a?b", "a b", &"x".repeat(201)] {
        assert!(convert(&t, code).is_err());
    }
    assert!(t.calls.lock().unwrap().is_empty());
}

#[test]
fn a_used_code_is_not_found() {
    let t = Scripted {
        calls: Mutex::default(),
        status: 404,
        body: json!({"message": "Not Found"}),
    };
    assert!(matches!(convert(&t, "used"), Err(Error::NotFound)));
}

#[test]
fn a_reply_without_a_key_is_refused() {
    let mut body = conversion_reply();
    body["pem"] = json!("not a key");
    let t = Scripted {
        calls: Mutex::default(),
        status: 201,
        body,
    };
    assert!(convert(&t, "ok").is_err());
}

#[test]
fn installations_read_account_permissions_and_selection() {
    let t = Scripted {
        calls: Mutex::default(),
        status: 200,
        body: json!([
            {"id": 7, "account": {"login": "octo", "type": "User"}, "repository_selection": "all",
             "permissions": {"metadata": "read", "issues": "read"}, "suspended_at": null},
            {"id": 8, "account": {"login": "acme", "type": "Organization"}, "repository_selection": "selected",
             "permissions": {}, "suspended_at": "2026-12-01T00:00:00Z"},
            {"id": 0, "account": {"login": "zero"}},
        ]),
    };
    let list = installations(&t, "fake.jwt").unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].account, "octo");
    assert!(list[0].all_repos);
    assert_eq!(list[0].permissions["issues"], json!("read"));
    assert!(list[1].suspended);
    assert_eq!(list[1].account_kind, Some(OwnerKind::Organization));
    assert_eq!(t.calls.lock().unwrap()[0].2, "fake.jwt");
}

#[test]
fn installations_past_a_hundred_are_read_page_by_page_to_the_limit() {
    let full: Vec<Value> = (1..=100)
        .map(|i| json!({"id": i, "account": {"login": format!("acct{i}")}}))
        .collect();
    let t = Scripted {
        calls: Mutex::default(),
        status: 200,
        body: json!(full),
    };
    let list = installations(&t, "fake.jwt").unwrap();
    assert_eq!(list.len(), 100 * INSTALLATION_PAGES);
    let calls = t.calls.lock().unwrap();
    assert_eq!(calls.len(), INSTALLATION_PAGES);
    assert_eq!(calls[0].1, "/app/installations?per_page=100");
    assert_eq!(calls[1].1, "/app/installations?per_page=100&page=2");
}

#[test]
fn urls_go_to_github_with_the_state() {
    let state = "a".repeat(64);
    assert_eq!(
        new_app_url("octo", OwnerKind::User, &state).unwrap(),
        format!("https://github.com/settings/apps/new?state={state}")
    );
    assert_eq!(
        new_app_url("acme", OwnerKind::Organization, &state).unwrap(),
        format!("https://github.com/organizations/acme/settings/apps/new?state={state}")
    );
    assert!(new_app_url("acme/x", OwnerKind::Organization, &state).is_err());
    assert!(new_app_url("acme", OwnerKind::User, "short").is_err());
    assert_eq!(
        install_url("personal-notchling"),
        "https://github.com/apps/personal-notchling/installations/new"
    );
    assert_eq!(
        permissions_url("bot", "acme", OwnerKind::Organization),
        "https://github.com/organizations/acme/settings/apps/bot/permissions"
    );
}

#[test]
fn a_new_state_is_64_hex() {
    let a = new_state().unwrap();
    assert!(valid_state(&a));
    assert_ne!(a, new_state().unwrap());
}

#[test]
fn the_form_page_escapes_the_manifest() {
    let page = form_page(
        "https://github.com/settings/apps/new?state=s",
        &json!({"name": "a\"<b>"}),
        "Create",
        "Continue",
    );
    assert!(page.contains("method=\"post\""));
    assert!(!page.contains("a\"<b>"));
    assert!(page.contains("&quot;name&quot;"));
}

#[test]
fn app_info_reads_the_slug_and_owner_with_the_jwt() {
    let t = Scripted {
        calls: Mutex::default(),
        status: 200,
        body: json!({"id": 4242, "slug": "acme-notchling",
                     "owner": {"login": "acme", "type": "Organization"}}),
    };
    let info = app_info(&t, "fake.jwt").unwrap();
    assert_eq!(
        info,
        AppInfo {
            slug: "acme-notchling".into(),
            owner: "acme".into(),
            owner_kind: OwnerKind::Organization,
        }
    );
    let call = t.calls.lock().unwrap()[0].clone();
    assert_eq!(
        (call.0.as_str(), call.1.as_str(), call.2.as_str()),
        ("GET", "/app", "fake.jwt")
    );
    let bad = Scripted {
        calls: Mutex::default(),
        status: 200,
        body: json!({"slug": "bad slug", "owner": {"login": "acme", "type": "User"}}),
    };
    assert!(app_info(&bad, "fake.jwt").is_err());
    let denied = Scripted {
        calls: Mutex::default(),
        status: 401,
        body: json!({}),
    };
    assert_eq!(app_info(&denied, "fake.jwt"), Err(Error::Status(401)));
}
