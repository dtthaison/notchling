use super::gate::classify;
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

#[test]
fn each_write_maps_to_its_switch_and_reads_map_to_none() {
    let seen = |method, path| classify(method, path).map(|(_, p)| p.key());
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
    assert_eq!(seen("POST", "/repos/o/n/statuses/abc"), None);
    assert_eq!(seen("POST", "/graphql"), None);
    assert_eq!(classify("POST", "/repos/o/n/issues").unwrap().0, "o/n");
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
