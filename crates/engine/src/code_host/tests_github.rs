use super::{host, CodeHost, Github, HostKind, KeySetup, ReadOnlyProof, RemoteUrl};
use crate::machines::repo_common;

const REPO: &str = "dtthaison/lingeva-mono";

fn url() -> RemoteUrl {
    RemoteUrl::parse(&Github::source_remote(REPO)).unwrap()
}

#[test]
fn the_trait_and_the_helpers_say_the_same() {
    let github = host(HostKind::Github).expect("a GitHub host");
    assert_eq!(github.kind(), HostKind::Github);
    let u = url();
    assert_eq!(github.repo_id(&u).as_deref(), Some(REPO));
    let alias = github.alias(&u).unwrap();
    assert_eq!(alias.alias, repo_common::alias(REPO));
    assert_eq!(alias.key_file, repo_common::key_file(REPO));
    assert_eq!(alias.host_name, "github.com");
    assert_eq!(alias.user, "git");
    assert_eq!(alias.port, None);
    assert_eq!(
        github.clone_url(&u, Some(&alias)),
        repo_common::remote_url(REPO)
    );
    assert_eq!(github.clone_url(&u, None), u.clean());
    assert_eq!(github.key_setup(&u), KeySetup::Api);
    assert_eq!(
        github.read_only_proof(),
        ReadOnlyProof::HostSays("marked as read only")
    );
}

#[test]
fn the_other_kinds_have_no_host_yet() {
    assert!(host(HostKind::Git).is_none());
    assert!(host(HostKind::None).is_none());
}

#[test]
fn repo_id_accepts_the_forms_of_one_repository() {
    let github = Github;
    for raw in [
        "git@github.com:me/app.git",
        "https://github.com/me/app",
        "ssh://git@github.com/me/app.git/",
        "https://tok@github.com/me/app.git",
    ] {
        let u = RemoteUrl::parse(raw).unwrap();
        assert_eq!(github.repo_id(&u).as_deref(), Some("me/app"), "{raw}");
    }
    for raw in [
        "git@github.com:me/app/extra.git",
        "git@github.com:app.git",
        "git@github.com:-me/app.git",
    ] {
        let u = RemoteUrl::parse(raw).unwrap();
        assert_eq!(github.repo_id(&u), None, "{raw}");
    }
}

#[test]
fn the_change_link_points_at_the_compare_page() {
    let u = RemoteUrl::parse("git@github.com:me/app.git").unwrap();
    assert_eq!(
        Github
            .change_link(&u, "main", "notchling/m1/j-1")
            .as_deref(),
        Some("https://github.com/me/app/compare/main...notchling/m1/j-1?expand=1")
    );
    let bad = RemoteUrl::parse("git@github.com:app.git").unwrap();
    assert_eq!(Github.change_link(&bad, "main", "x"), None);
}

#[test]
fn the_ssh_alias_takes_a_port_and_user_from_the_address() {
    let u = RemoteUrl::parse("ssh://deploy@ssh.github.com:443/me/app.git").unwrap();
    let alias = Github.alias(&u).unwrap();
    assert_eq!(alias.host_name, "ssh.github.com");
    assert_eq!(alias.port, Some(443));
    assert_eq!(alias.user, "deploy");
}

#[test]
fn the_slug_is_the_one_the_machines_have_always_used() {
    for (repo, slug) in [
        ("dtthaison/lingeva-mono", "dtthaison-lingeva-mono"),
        ("Some-Org/App.v2", "some-org-app-v2"),
        ("a_b/c_d", "a-b-c-d"),
    ] {
        assert_eq!(Github::slug(repo), slug);
        assert_eq!(repo_common::slug(repo), slug);
    }
}

#[test]
fn the_scripts_keep_their_text() {
    assert_eq!(
        Github::ssh_config_block(REPO),
        "\nHost github-agents-dtthaison-lingeva-mono\n  HostName github.com\n  User git\n  IdentityFile ~/.ssh/agents-dtthaison-lingeva-mono\n  IdentitiesOnly yes\n"
    );
    assert_eq!(
        Github::keyscan_script(),
        "ssh-keyscan -t ed25519 github.com 2>/dev/null"
    );
    assert_eq!(
        Github::known_hosts_entry("ssh-ed25519 AAAA"),
        "github.com ssh-ed25519 AAAA"
    );
    assert_eq!(
        Github::source_remote(REPO),
        "git@github.com:dtthaison/lingeva-mono.git"
    );
    assert_eq!(
        Github::list_keys_words(REPO),
        ["api", "--paginate", "repos/dtthaison/lingeva-mono/keys"]
    );
    assert_eq!(
        Github::add_key_words("/k.pub", REPO, "t"),
        [
            "repo",
            "deploy-key",
            "add",
            "/k.pub",
            "-R",
            REPO,
            "--title",
            "t"
        ]
    );
    assert_eq!(
        Github::delete_key_words("7", REPO),
        ["repo", "deploy-key", "delete", "7", "-R", REPO]
    );
    assert_eq!(Github::meta_words(), ["api", "meta", "--jq", ".ssh_keys[]"]);
}
