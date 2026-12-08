use super::{detect, Flow, HostKind, HostRules, Seen};

fn seen(remote: Option<(&str, &str)>) -> Seen {
    Seen {
        root: Some("/work/app".to_string()),
        has_commits: true,
        branch: Some("main".to_string()),
        remote: remote.map(|(n, u)| (n.to_string(), u.to_string())),
    }
}

#[test]
fn github_remotes_pick_the_github_flow() {
    for raw in [
        "git@github.com:me/app.git",
        "https://github.com/me/app",
        "ssh://git@ssh.github.com:443/me/app.git",
        "https://acme.ghe.com/me/app.git",
    ] {
        let d = detect(&seen(Some(("origin", raw))), &HostRules::default());
        assert_eq!(d.kind, HostKind::Github, "{raw}");
        assert_eq!(d.flow, Some(Flow::Github), "{raw}");
        assert!(d.why.is_none());
    }
}

#[test]
fn a_rule_makes_an_enterprise_host_github() {
    let rules = HostRules {
        github: vec!["code.acme.test".to_string()],
    };
    let raw = "git@code.acme.test:me/app.git";
    assert_eq!(
        detect(&seen(Some(("origin", raw))), &rules).flow,
        Some(Flow::Github)
    );
    assert_eq!(
        detect(&seen(Some(("origin", raw))), &HostRules::default()).flow,
        Some(Flow::Git)
    );
}

#[test]
fn other_hosts_pick_plain_git() {
    for (raw, host) in [
        ("git@gitlab.com:me/app.git", "gitlab.com"),
        ("https://bitbucket.org/me/app.git", "bitbucket.org"),
        (
            "ssh://git@git.example.org:2222/srv/app.git",
            "git.example.org",
        ),
        ("https://gitea.example.org/me/app", "gitea.example.org"),
    ] {
        let d = detect(&seen(Some(("origin", raw))), &HostRules::default());
        assert_eq!(d.kind, HostKind::Git, "{raw}");
        assert_eq!(d.flow, Some(Flow::Git), "{raw}");
        assert_eq!(d.host.as_deref(), Some(host), "{raw}");
        assert_eq!(d.remote_name.as_deref(), Some("origin"));
    }
}

#[test]
fn no_remote_picks_the_bundle_flow() {
    let d = detect(&seen(None), &HostRules::default());
    assert!(d.repo);
    assert_eq!(d.kind, HostKind::None);
    assert_eq!(d.flow, Some(Flow::Bundle));
    assert!(d.remote.is_none() && d.host.is_none() && d.why.is_none());
}

#[test]
fn a_local_path_remote_is_plain_git_without_a_host() {
    let d = detect(
        &seen(Some(("origin", "/srv/repos/app.git"))),
        &HostRules::default(),
    );
    assert_eq!(d.kind, HostKind::None);
    assert_eq!(d.flow, Some(Flow::Git));
    assert!(d.host.is_none());
}

#[test]
fn a_password_in_the_address_never_shows() {
    let d = detect(
        &seen(Some(("origin", "https://me:hunter2@gitlab.com/me/app.git"))),
        &HostRules::default(),
    );
    let text = serde_json::to_string(&d).unwrap();
    assert!(!text.contains("hunter2"), "{text}");
}

#[test]
fn a_helper_address_is_refused() {
    let d = detect(
        &seen(Some(("origin", "ext::sh -c touch /tmp/x"))),
        &HostRules::default(),
    );
    assert_eq!(d.flow, None);
    assert!(d.why.is_some());
}

#[test]
fn what_cannot_be_sent_says_why() {
    let rules = HostRules::default();
    let mut not_repo = seen(None);
    not_repo.root = None;
    let d = detect(&not_repo, &rules);
    assert!(!d.repo && d.flow.is_none() && d.why.is_some());
    let mut empty = seen(None);
    empty.has_commits = false;
    let d = detect(&empty, &rules);
    assert!(d.repo && d.flow.is_none() && d.why.is_some());
    let mut detached = seen(None);
    detached.branch = None;
    assert!(detect(&detached, &rules).why.is_some());
}

#[test]
fn the_reply_names_its_fields_in_camel_case() {
    let d = detect(
        &seen(Some(("origin", "git@gitlab.com:me/app.git"))),
        &HostRules::default(),
    );
    let v = serde_json::to_value(&d).unwrap();
    assert_eq!(v["flow"], "git");
    assert_eq!(v["kind"], "git");
    assert_eq!(v["remoteName"], "origin");
    assert_eq!(v["repo"], true);
}
