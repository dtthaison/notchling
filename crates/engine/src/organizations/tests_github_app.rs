use super::github_app::{GithubApp, MADE_BY_MANIFEST};
use super::{Document, Problem, PERSONAL_ID};
use serde_json::json;

fn app() -> GithubApp {
    GithubApp {
        slug: Some("personal-notchling".into()),
        login: Some("personal-notchling[bot]".into()),
        owner: Some("octo".into()),
        owner_kind: Some("user".into()),
        made_by: MADE_BY_MANIFEST.into(),
        ..GithubApp::existing("4242", "github-personal-app-key", 1)
    }
}

#[test]
fn the_app_round_trips_and_holds_no_secret_field() {
    let mut doc = Document::personal_only();
    doc.set_github_app(PERSONAL_ID, Some(app())).unwrap();
    let text = doc.text().unwrap();
    let back = Document::parse(&text).unwrap();
    assert_eq!(back.find(PERSONAL_ID).unwrap().github_app, Some(app()));
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    let keys: Vec<String> = value["organizations"][0]["githubApp"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    for key in &keys {
        assert!(!key.to_lowercase().contains("secret"), "{key}");
        assert!(!key.to_lowercase().contains("pem"), "{key}");
    }
    assert!(keys.contains(&"keyEntry".to_string()));
}

#[test]
fn a_bad_app_is_refused() {
    let mut doc = Document::personal_only();
    for bad in [
        GithubApp::existing("12a", "key", 0),
        GithubApp::existing("12", "Key With Spaces", 0),
        GithubApp {
            login: Some("nobot".into()),
            ..GithubApp::existing("12", "key", 0)
        },
        GithubApp {
            made_by: "other".into(),
            ..GithubApp::existing("12", "key", 0)
        },
    ] {
        assert!(matches!(
            doc.set_github_app(PERSONAL_ID, Some(bad)),
            Err(Problem::GithubAppInvalid(_))
        ));
    }
}

#[test]
fn an_older_document_without_the_app_still_reads() {
    let text = json!({
        "version": 1,
        "organizations": [{"id": "personal", "name": "Personal"}],
    })
    .to_string();
    let doc = Document::parse(&text).unwrap();
    assert_eq!(doc.find(PERSONAL_ID).unwrap().github_app, None);
}

#[test]
fn forgetting_the_app_is_remembered_until_one_is_set_again() {
    let mut doc = Document::personal_only();
    doc.set_github_app(PERSONAL_ID, None).unwrap();
    assert!(!doc.find(PERSONAL_ID).unwrap().github_app_forgotten());
    doc.set_github_app(PERSONAL_ID, Some(app())).unwrap();
    doc.set_github_app(PERSONAL_ID, None).unwrap();
    let back = Document::parse(&doc.text().unwrap()).unwrap();
    assert!(back.find(PERSONAL_ID).unwrap().github_app_forgotten());
    doc.set_github_app(PERSONAL_ID, Some(app())).unwrap();
    let again = doc.find(PERSONAL_ID).unwrap();
    assert!(!again.github_app_forgotten());
    assert!(!again.extra.contains_key(super::GITHUB_APP_FORGOTTEN));
}

#[test]
fn setting_an_app_only_when_none_never_replaces_one() {
    let mut doc = Document::personal_only();
    assert!(doc.set_github_app_if_none(PERSONAL_ID, app()).unwrap());
    let mut other = app();
    other.app_id = "777".into();
    assert!(!doc
        .set_github_app_if_none(PERSONAL_ID, other.clone())
        .unwrap());
    assert_eq!(doc.find(PERSONAL_ID).unwrap().github_app, Some(app()));
    assert!(!doc.fill_github_app(PERSONAL_ID, other).unwrap());
    let mut filled = app();
    filled.owner_kind = Some("organization".into());
    assert!(doc.fill_github_app(PERSONAL_ID, filled.clone()).unwrap());
    assert_eq!(doc.find(PERSONAL_ID).unwrap().github_app, Some(filled));
}
