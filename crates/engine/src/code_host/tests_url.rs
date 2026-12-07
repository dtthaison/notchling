use super::{kind_of, kind_of_text, HostKind, HostRules, RemoteUrl, Scheme, UrlProblem};

fn parse(raw: &str) -> RemoteUrl {
    RemoteUrl::parse(raw).unwrap_or_else(|e| panic!("{raw}: {e}"))
}

struct Row {
    raw: &'static str,
    scheme: Scheme,
    user: Option<&'static str>,
    host: &'static str,
    port: Option<u16>,
    path: &'static str,
    clean: &'static str,
    display: &'static str,
    key: &'static str,
}

const ROWS: [Row; 17] = [
    Row {
        raw: "git@github.com:Me/App.git",
        scheme: Scheme::Scp,
        user: Some("git"),
        host: "github.com",
        port: None,
        path: "Me/App.git",
        clean: "git@github.com:Me/App.git",
        display: "github.com/Me/App",
        key: "github.com/me/app",
    },
    Row {
        raw: "github.com:me/app",
        scheme: Scheme::Scp,
        user: None,
        host: "github.com",
        port: None,
        path: "me/app",
        clean: "github.com:me/app",
        display: "github.com/me/app",
        key: "github.com/me/app",
    },
    Row {
        raw: "Git@GitLab.Example.org:group/sub/app.git/",
        scheme: Scheme::Scp,
        user: Some("Git"),
        host: "gitlab.example.org",
        port: None,
        path: "group/sub/app.git/",
        clean: "Git@gitlab.example.org:group/sub/app.git/",
        display: "gitlab.example.org/group/sub/app",
        key: "gitlab.example.org/group/sub/app",
    },
    Row {
        raw: "git@host.test:~me/app.git",
        scheme: Scheme::Scp,
        user: Some("git"),
        host: "host.test",
        port: None,
        path: "~me/app.git",
        clean: "git@host.test:~me/app.git",
        display: "host.test/~me/app",
        key: "host.test/~me/app",
    },
    Row {
        raw: "git@[::1]:me/app.git",
        scheme: Scheme::Scp,
        user: Some("git"),
        host: "[::1]",
        port: None,
        path: "me/app.git",
        clean: "git@[::1]:me/app.git",
        display: "[::1]/me/app",
        key: "[::1]/me/app",
    },
    Row {
        raw: "ssh://git@example.org/me/app.git",
        scheme: Scheme::Ssh,
        user: Some("git"),
        host: "example.org",
        port: None,
        path: "/me/app.git",
        clean: "ssh://git@example.org/me/app.git",
        display: "example.org/me/app",
        key: "example.org/me/app",
    },
    Row {
        raw: "ssh://git@example.org:2222/me/app.git",
        scheme: Scheme::Ssh,
        user: Some("git"),
        host: "example.org",
        port: Some(2222),
        path: "/me/app.git",
        clean: "ssh://git@example.org:2222/me/app.git",
        display: "example.org:2222/me/app",
        key: "example.org:2222/me/app",
    },
    Row {
        raw: "ssh://[2001:DB8::1]:22/me/app",
        scheme: Scheme::Ssh,
        user: None,
        host: "[2001:db8::1]",
        port: Some(22),
        path: "/me/app",
        clean: "ssh://[2001:db8::1]:22/me/app",
        display: "[2001:db8::1]:22/me/app",
        key: "[2001:db8::1]:22/me/app",
    },
    Row {
        raw: "git+ssh://git@example.org/~me/app.git",
        scheme: Scheme::Ssh,
        user: Some("git"),
        host: "example.org",
        port: None,
        path: "/~me/app.git",
        clean: "ssh://git@example.org/~me/app.git",
        display: "example.org/~me/app",
        key: "example.org/~me/app",
    },
    Row {
        raw: "ssh+git://example.org/me/app.git",
        scheme: Scheme::Ssh,
        user: None,
        host: "example.org",
        port: None,
        path: "/me/app.git",
        clean: "ssh://example.org/me/app.git",
        display: "example.org/me/app",
        key: "example.org/me/app",
    },
    Row {
        raw: "https://github.com/me/app.git",
        scheme: Scheme::Https,
        user: None,
        host: "github.com",
        port: None,
        path: "/me/app.git",
        clean: "https://github.com/me/app.git",
        display: "github.com/me/app",
        key: "github.com/me/app",
    },
    Row {
        raw: "HTTPS://Example.org:8443/me/app/",
        scheme: Scheme::Https,
        user: None,
        host: "example.org",
        port: Some(8443),
        path: "/me/app/",
        clean: "https://example.org:8443/me/app/",
        display: "example.org:8443/me/app",
        key: "example.org:8443/me/app",
    },
    Row {
        raw: "http://example.org/me/app.git",
        scheme: Scheme::Http,
        user: None,
        host: "example.org",
        port: None,
        path: "/me/app.git",
        clean: "http://example.org/me/app.git",
        display: "example.org/me/app",
        key: "example.org/me/app",
    },
    Row {
        raw: "git://example.org/me/app.git",
        scheme: Scheme::Git,
        user: None,
        host: "example.org",
        port: None,
        path: "/me/app.git",
        clean: "git://example.org/me/app.git",
        display: "example.org/me/app",
        key: "example.org/me/app",
    },
    Row {
        raw: "file:///srv/git/App.git",
        scheme: Scheme::File,
        user: None,
        host: "",
        port: None,
        path: "/srv/git/App.git",
        clean: "file:///srv/git/App.git",
        display: "/srv/git/App.git",
        key: "srv/git/app",
    },
    Row {
        raw: "file://localhost/srv/git/app.git",
        scheme: Scheme::File,
        user: None,
        host: "",
        port: None,
        path: "/srv/git/app.git",
        clean: "file:///srv/git/app.git",
        display: "/srv/git/app.git",
        key: "srv/git/app",
    },
    Row {
        raw: "/srv/git/app.git",
        scheme: Scheme::Path,
        user: None,
        host: "",
        port: None,
        path: "/srv/git/app.git",
        clean: "/srv/git/app.git",
        display: "/srv/git/app.git",
        key: "srv/git/app",
    },
];

#[test]
fn every_form_parses_to_its_parts() {
    for row in &ROWS {
        let url = parse(row.raw);
        assert_eq!(url.scheme, row.scheme, "{}", row.raw);
        assert_eq!(url.user.as_deref(), row.user, "{}", row.raw);
        assert_eq!(url.host, row.host, "{}", row.raw);
        assert_eq!(url.port, row.port, "{}", row.raw);
        assert_eq!(url.path, row.path, "{}", row.raw);
        assert_eq!(url.clean(), row.clean, "{}", row.raw);
        assert_eq!(url.display(), row.display, "{}", row.raw);
        assert_eq!(url.key(), row.key, "{}", row.raw);
        assert!(!url.had_secret(), "{}", row.raw);
    }
}

#[test]
fn a_cleaned_address_parses_to_itself() {
    for row in &ROWS {
        let url = parse(row.raw);
        let again = parse(&url.clean());
        assert_eq!(again, url, "{}", row.raw);
        assert_eq!(again.key(), url.key(), "{}", row.raw);
    }
}

#[test]
fn credentials_are_dropped_and_remembered() {
    let cases = [
        (
            "https://user:s3cret@github.com/me/app.git",
            "https://github.com/me/app.git",
        ),
        (
            "https://ghp_abcdef@github.com/me/app.git",
            "https://github.com/me/app.git",
        ),
        (
            "https://x-access-token:tok@github.com/me/app.git",
            "https://github.com/me/app.git",
        ),
        (
            "https://oauth2:tok@gitlab.com/me/app.git",
            "https://gitlab.com/me/app.git",
        ),
        (
            "http://user:pw@example.org:8080/a/b",
            "http://example.org:8080/a/b",
        ),
        (
            "ssh://git:pw@example.org/me/app.git",
            "ssh://example.org/me/app.git",
        ),
        ("user:pw@example.org:me/app.git", "example.org:me/app.git"),
    ];
    for (raw, clean) in cases {
        let url = parse(raw);
        assert!(url.had_secret(), "{raw}");
        assert_eq!(url.clean(), clean, "{raw}");
        for secret in ["s3cret", "ghp_abcdef", "tok", "pw"] {
            assert!(!url.clean().contains(secret), "{raw}");
            assert!(!url.display().contains(secret), "{raw}");
            assert!(!url.key().contains(secret), "{raw}");
            assert!(!format!("{url:?}").contains(secret), "{raw}");
        }
    }
}

#[test]
fn a_plain_ssh_user_is_not_a_secret() {
    let url = parse("ssh://deploy@example.org/me/app.git");
    assert!(!url.had_secret());
    assert_eq!(url.user.as_deref(), Some("deploy"));
}

#[test]
fn problems_never_repeat_the_address() {
    let raw = "ext::sh -c echo-s3cret";
    let text = RemoteUrl::parse(raw).unwrap_err().to_string();
    assert!(!text.contains("s3cret"));
}

#[test]
fn refused_addresses() {
    let long = format!("https://example.org/{}", "a".repeat(2100));
    let cases: Vec<(String, UrlProblem)> = vec![
        ("".into(), UrlProblem::Empty),
        (long, UrlProblem::TooLong),
        ("git@host:a b".into(), UrlProblem::BadCharacter),
        ("git@host:a\nb".into(), UrlProblem::BadCharacter),
        ("git@host:a\u{7}b".into(), UrlProblem::BadCharacter),
        ("-oProxyCommand=x".into(), UrlProblem::StartsWithDash),
        ("--upload-pack=x".into(), UrlProblem::StartsWithDash),
        ("ext::sh".into(), UrlProblem::Transport),
        ("fd::3".into(), UrlProblem::Transport),
        ("transport::thing".into(), UrlProblem::Transport),
        ("ftp://host/a".into(), UrlProblem::Scheme),
        ("ext://host/a".into(), UrlProblem::Scheme),
        ("ssh://git@-oProxyCommand=x/a".into(), UrlProblem::Host),
        ("git@-oProxyCommand=x:a".into(), UrlProblem::Host),
        ("ssh://host:99999/a".into(), UrlProblem::Port),
        ("ssh://host:ssh/a".into(), UrlProblem::Port),
        ("ssh://host".into(), UrlProblem::EmptyPath),
        ("https://host/".into(), UrlProblem::EmptyPath),
        ("git@host:".into(), UrlProblem::EmptyPath),
        ("file://example.org/a".into(), UrlProblem::Host),
        ("file://".into(), UrlProblem::EmptyPath),
        ("host".into(), UrlProblem::NotAnAddress),
        ("user@host".into(), UrlProblem::NotAnAddress),
        ("relative/path".into(), UrlProblem::NotAnAddress),
        ("a/b:c".into(), UrlProblem::NotAnAddress),
        ("ssh://[::1/a".into(), UrlProblem::Host),
        ("ssh://[::1]x/a".into(), UrlProblem::Host),
        ("ssh://ho$t/a".into(), UrlProblem::Host),
    ];
    for (raw, problem) in cases {
        let shown: String = raw.chars().take(40).collect();
        assert_eq!(RemoteUrl::parse(&raw).unwrap_err(), problem, "{shown}");
    }
}

#[test]
fn the_kind_comes_from_the_host() {
    let rules = HostRules::default();
    let cases = [
        ("git@github.com:me/app.git", HostKind::Github),
        ("https://github.com/me/app", HostKind::Github),
        ("ssh://git@ssh.github.com:443/me/app.git", HostKind::Github),
        ("git@octo.ghe.com:me/app.git", HostKind::Github),
        ("git@GITHUB.COM:me/app.git", HostKind::Github),
        ("git@gitlab.com:me/app.git", HostKind::Git),
        ("https://git.example.org/me/app.git", HostKind::Git),
        ("http://git.example.org/me/app.git", HostKind::Git),
        ("git@notgithub.com:me/app.git", HostKind::Git),
        ("git@github.com.evil.test:me/app.git", HostKind::Git),
        ("file:///srv/git/app.git", HostKind::None),
        ("/srv/git/app.git", HostKind::None),
        ("not an address", HostKind::None),
    ];
    for (raw, kind) in cases {
        assert_eq!(kind_of_text(raw, &rules), kind, "{raw}");
    }
    assert_eq!(kind_of(None, &rules), HostKind::None);
}

#[test]
fn a_host_the_user_marked_counts_as_github() {
    let rules = HostRules {
        github: vec!["Git.Corp.example".into()],
    };
    assert_eq!(
        kind_of_text("git@git.corp.example:me/app.git", &rules),
        HostKind::Github
    );
    assert_eq!(
        kind_of_text("git@other.example:me/app.git", &rules),
        HostKind::Git
    );
}

#[test]
fn the_kind_is_written_in_lowercase() {
    assert_eq!(
        serde_json::to_string(&HostKind::Github).unwrap(),
        "\"github\""
    );
    assert_eq!(serde_json::to_string(&HostKind::Git).unwrap(), "\"git\"");
    assert_eq!(serde_json::to_string(&HostKind::None).unwrap(), "\"none\"");
}
