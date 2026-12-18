use super::{ForgeErrorKind, RepoId};
use crate::code_host::{Github, HostRules};

fn parts(id: &RepoId) -> (&str, &str, &str) {
    (id.host(), id.owner(), id.name())
}

#[test]
fn every_remote_form_names_the_same_repo() {
    for remote in [
        "https://github.com/acme/app",
        "https://github.com/acme/app.git",
        "https://github.com/acme/app/",
        "https://GitHub.com/acme/app.git",
        "ssh://git@github.com/acme/app.git",
        "ssh://git@ssh.github.com:443/acme/app.git",
        "git@github.com:acme/app.git",
        "git@github.com:acme/app",
    ] {
        let id = RepoId::parse(remote).unwrap_or_else(|e| panic!("{remote}: {e}"));
        assert_eq!(parts(&id), ("github.com", "acme", "app"), "{remote}");
        assert_eq!(id.slug(), "acme/app");
        assert_eq!(id.to_string(), "acme/app");
    }
}

#[test]
fn a_name_keeps_its_dots_and_case() {
    let id = RepoId::parse("git@github.com:Acme-Co/my.app.git").expect("parses");
    assert_eq!(parts(&id), ("github.com", "Acme-Co", "my.app"));
}

#[test]
fn the_deploy_key_alias_notchling_writes_is_the_default_host() {
    let remote = Github::clone_remote("acme/app");
    assert!(remote.starts_with("git@github-agents-"), "{remote}");
    let id = RepoId::parse(&remote).expect("alias parses");
    assert_eq!(parts(&id), ("github.com", "acme", "app"));
    let id = RepoId::parse(&Github::clone_remote("Acme-Co/my.app")).expect("alias parses");
    assert_eq!(parts(&id), ("github.com", "Acme-Co", "my.app"));
}

#[test]
fn an_alias_for_another_repo_is_not_github() {
    let error = RepoId::parse("git@github-agents-acme-other:acme/app.git").expect_err("refused");
    assert_eq!(error.kind, ForgeErrorKind::Invalid);
}

#[test]
fn a_configured_github_host_keeps_its_own_host() {
    let rules = HostRules {
        github: vec!["git.corp.example".into(), "code.corp.example:8443".into()],
    };
    let id = RepoId::parse_with("git@git.corp.example:acme/app.git", &rules).expect("configured");
    assert_eq!(parts(&id), ("git.corp.example", "acme", "app"));
    let id = RepoId::parse_with("https://code.corp.example:8443/acme/app.git", &rules)
        .expect("configured with a port");
    assert_eq!(parts(&id), ("code.corp.example", "acme", "app"));
    let error = RepoId::parse("git@git.corp.example:acme/app.git").expect_err("not configured");
    assert_eq!(error.kind, ForgeErrorKind::Invalid);
}

#[test]
fn an_enterprise_host_parses_with_its_own_host() {
    let id = RepoId::parse("https://acme.ghe.com/team/app.git").expect("enterprise parses");
    assert_eq!(parts(&id), ("acme.ghe.com", "team", "app"));
}

#[test]
fn another_forge_host_is_refused_for_now() {
    for remote in [
        "https://gitlab.com/acme/app.git",
        "git@codeberg.org:acme/app.git",
    ] {
        let error = RepoId::parse(remote).expect_err(remote);
        assert_eq!(error.kind, ForgeErrorKind::Invalid, "{remote}");
        assert!(error.message.contains("not a forge"), "{remote}");
    }
}

#[test]
fn a_path_that_is_not_owner_and_name_is_refused() {
    for remote in [
        "https://github.com/acme",
        "https://github.com/acme/app/tree/main",
        "https://github.com/-acme/app",
        "https://github.com/acme/..",
        "/Users/me/src/app",
        "file:///Users/me/src/app",
        "",
        "--upload-pack=x",
    ] {
        let error = RepoId::parse(remote).expect_err(remote);
        assert_eq!(error.kind, ForgeErrorKind::Invalid, "{remote:?}");
    }
}

#[test]
fn a_slug_is_a_repo_on_the_default_host() {
    let id = RepoId::from_slug("acme/app").expect("slug");
    assert_eq!(parts(&id), ("github.com", "acme", "app"));
    assert_eq!(
        id,
        RepoId::parse("git@github.com:acme/app.git").expect("url")
    );
    for bad in [
        "",
        "app",
        "acme/",
        "/app",
        "a/b/c",
        "acme/app extra",
        "acme/app;id",
        "-x/app",
    ] {
        let error = RepoId::from_slug(bad).expect_err(bad);
        assert_eq!(error.kind, ForgeErrorKind::Invalid, "{bad:?}");
    }
}
