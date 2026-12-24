use super::*;

const APP: &str = "helper[bot]";
const HERE: &str = "octo/hello";
const FILE_ROUTE: &str = "repos/octo/hello/contents/.notchling/delivery.json";
const CONFIG: &str = r#"{"version":1,"approvers":["boss"],"authorApps":["helper[bot]"]}"#;

fn listed(rig: &Rig, specs: &[Spec], from: &str) {
    let body = pulls_json(specs).replace(
        "\"ref\":\"f\"",
        &format!("\"ref\":\"f\",\"repo\":{{\"full_name\":\"{from}\"}}"),
    );
    rig.github.transport().ok(PULLS, &body, Some("W/\"e1\""));
}

fn by(number: u64, sha: &'static str, author: &'static str) -> Spec {
    Spec {
        author,
        ..spec(number, sha)
    }
}

fn reviews_after(specs: &[Spec], from: &str, config: &str) -> Vec<u64> {
    let rig = Rig::new();
    listed(&rig, specs, from);
    for s in specs {
        rig.diff(s.number, DIFF);
    }
    rig.github.transport().ok(FILE_ROUTE, config, None);
    let reviewer = Arc::new(FakeReviewer::new(vec![reviewed(&[])]));
    let recipe = rig.recipe(reviewer);
    rig.tick(&recipe, "r1");
    let mut pulls: Vec<u64> = rig
        .store
        .undigested_reviews("p1")
        .unwrap()
        .iter()
        .map(|r| r.pull)
        .collect();
    pulls.sort();
    pulls
}

#[test]
fn a_saved_review_names_the_model_that_reviewed() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.diff(7, DIFF);
    let recipe = rig.recipe(Arc::new(FakeReviewer::new(vec![reviewed(&[])])));
    rig.tick(&recipe, "r1");
    let rows = rig.store.undigested_reviews("p1").unwrap();
    assert_eq!(rows[0].model.as_deref(), Some("m1"));
}

#[test]
fn a_review_that_failed_names_no_model() {
    let rig = Rig::new();
    rig.list(&[spec(7, SHA_A)], Some("W/\"e1\""));
    rig.diff(7, DIFF);
    let recipe = rig.recipe(Arc::new(FakeReviewer::new(vec![Err(
        ReviewError::Unparsable,
    )])));
    rig.tick(&recipe, "r1");
    let rows = rig.store.undigested_reviews("p1").unwrap();
    assert_eq!(rows[0].model, None);
}

#[test]
fn the_app_and_an_approver_are_reviewed_from_this_repository_and_the_file_is_read_once() {
    let rig = Rig::new();
    let specs = [by(7, SHA_A, APP), by(8, SHA_B, "Boss")];
    listed(&rig, &specs, "Octo/Hello");
    rig.diff(7, DIFF);
    rig.diff(8, DIFF);
    rig.github.transport().ok(FILE_ROUTE, CONFIG, None);
    let recipe = rig.recipe(Arc::new(FakeReviewer::new(vec![reviewed(&[])])));
    rig.tick(&recipe, "r1");
    assert_eq!(rig.store.undigested_reviews("p1").unwrap().len(), 2);
    let reads: Vec<_> = rig
        .github
        .transport()
        .requests()
        .into_iter()
        .filter(|r| format!("{r:?}").contains("delivery.json"))
        .collect();
    assert_eq!(reads.len(), 1);
    assert!(format!("{:?}", reads[0]).contains("main"));
}

#[test]
fn the_app_from_a_fork_or_an_unknown_head_is_not_reviewed() {
    let app = [by(7, SHA_A, APP)];
    assert!(reviews_after(&app, "stranger/hello", CONFIG).is_empty());
    let rig = Rig::new();
    rig.list(&app, Some("W/\"e1\""));
    rig.diff(7, DIFF);
    rig.github.transport().ok(FILE_ROUTE, CONFIG, None);
    let recipe = rig.recipe(Arc::new(FakeReviewer::new(vec![reviewed(&[])])));
    rig.tick(&recipe, "r1");
    assert!(rig.store.undigested_reviews("p1").unwrap().is_empty());
}

#[test]
fn a_login_that_only_looks_like_the_app_is_not_reviewed() {
    for author in ["helper", "helper2[bot]", "[bot]"] {
        assert!(reviews_after(&[by(7, SHA_A, author)], HERE, CONFIG).is_empty());
    }
}

#[test]
fn a_broken_file_adds_nobody() {
    let app = [by(7, SHA_A, APP)];
    assert!(reviews_after(&app, HERE, "{").is_empty());
    assert!(reviews_after(&app, HERE, r#"{"version":1,"authorApps":["helper[bot]"]}"#).is_empty());
}

#[test]
fn a_draft_of_the_app_is_left_out() {
    let draft = [Spec {
        draft: true,
        ..by(7, SHA_A, APP)
    }];
    assert!(reviews_after(&draft, HERE, CONFIG).is_empty());
}

#[test]
fn a_file_that_cannot_be_fetched_is_asked_for_again() {
    let rig = Rig::new();
    listed(&rig, &[by(7, SHA_A, APP)], HERE);
    rig.diff(7, DIFF);
    rig.github.transport().status(FILE_ROUTE, 500, &[]);
    let recipe = rig.recipe(Arc::new(FakeReviewer::new(vec![reviewed(&[])])));
    rig.tick(&recipe, "r1");
    let saved = rig.store.poll("reviewer", "p1").unwrap();
    assert_eq!(saved.etag, None);
}
