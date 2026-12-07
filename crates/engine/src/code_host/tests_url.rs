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

fn refused(raw: &str) -> UrlProblem {
    RemoteUrl::parse(raw).unwrap_err()
}

#[test]
fn a_user_that_looks_like_an_option_is_refused() {
    assert!(RemoteUrl::parse("git@host:me/app").is_ok());
    assert_eq!(refused("ssh://-oProxyCommand=x@host/a"), UrlProblem::User);
    assert_eq!(refused("git://-x@host/a"), UrlProblem::User);
    assert_eq!(refused("ssh://@host/a"), UrlProblem::User);
    assert_eq!(refused("@host:me/app"), UrlProblem::User);
    assert_eq!(
        refused("-oProxyCommand=x@host:me/app"),
        UrlProblem::StartsWithDash
    );
    assert_eq!(refused("git@-x@host:me/app"), UrlProblem::User);
    let mixed = parse("ssh://-x:pw@host/a");
    assert!(mixed.had_secret());
    assert_eq!(mixed.user, None);
}

#[test]
fn a_query_or_fragment_is_dropped_and_remembered() {
    let url = parse("https://github.com/me/app.git?access_token=XYZ");
    assert!(url.had_secret());
    assert_eq!(url.clean(), "https://github.com/me/app.git");
    assert_eq!(url.display(), "github.com/me/app");
    assert_eq!(url.key(), "github.com/me/app");
    assert!(!format!("{url:?}").contains("XYZ"));
    let url = parse("ssh://git@example.org:2222/me/app.git?token=XYZ#frag");
    assert!(url.had_secret());
    assert_eq!(url.clean(), "ssh://git@example.org:2222/me/app.git");
    assert!(!format!("{url:?}").contains("XYZ"));
    let url = parse("git@example.org:me/app.git?token=XYZ");
    assert!(url.had_secret());
    assert_eq!(url.clean(), "git@example.org:me/app.git");
    assert!(!format!("{url:?}").contains("XYZ"));
    let url = parse("file:///srv/app.git?x=XYZ");
    assert!(url.had_secret());
    assert_eq!(url.clean(), "file:///srv/app.git");
    let url = parse("https://github.com/me/app#readme");
    assert!(!url.had_secret());
    assert_eq!(url.clean(), "https://github.com/me/app");
    assert_eq!(
        refused("https://github.com?token=XYZ"),
        UrlProblem::EmptyPath
    );
    assert_eq!(refused("https://github.com#x"), UrlProblem::EmptyPath);
}

#[test]
fn userinfo_that_was_split_wrong_is_refused() {
    for raw in [
        "user:pa/ss@github.com:me/app",
        "user:pa/ss@github.com/me/app",
        "user:pw@example.org/me/app",
        "github.com:me/app@github.com:x",
    ] {
        assert_eq!(refused(raw), UrlProblem::NotAnAddress, "{raw}");
    }
    assert!(RemoteUrl::parse("git@github.com:me/app").is_ok());
}

#[test]
fn a_windows_path_is_a_local_path() {
    for raw in ["C:/x", "c:\\x\\y", "Z:/a/b.git"] {
        let url = parse(raw);
        assert_eq!(url.scheme, Scheme::Path, "{raw}");
        assert!(!url.reaches_over_network(), "{raw}");
        assert_eq!(url.host, "", "{raw}");
        assert_eq!(url.clean(), raw, "{raw}");
        assert_eq!(kind_of_text(raw, &HostRules::default()), HostKind::None);
    }
    let url = parse("gh:me/app");
    assert_eq!(url.scheme, Scheme::Scp);
    assert_eq!(url.host, "gh");
    assert_eq!(parse("ab:/x").scheme, Scheme::Scp);
}

#[test]
fn an_absolute_path_is_a_local_path_whatever_it_contains() {
    let url = parse("/a://b");
    assert_eq!(url.scheme, Scheme::Path);
    assert_eq!(url.path, "/a://b");
    assert!(!url.reaches_over_network());
    assert_eq!(parse("/srv/git@x:y").scheme, Scheme::Path);
}

#[test]
fn a_port_is_digits_and_not_zero() {
    for raw in [
        "ssh://host:+22/a",
        "ssh://host:0/a",
        "ssh://host:00/a",
        "ssh://host:-1/a",
        "ssh://host:/a",
        "ssh://[::1]:+22/a",
        "ssh://[::1]:0/a",
    ] {
        assert_eq!(refused(raw), UrlProblem::Port, "{raw}");
    }
    assert_eq!(parse("ssh://host:22/a").port, Some(22));
    assert_eq!(parse("ssh://[::1]:65535/a").port, Some(65535));
}

#[test]
fn brackets_belong_only_around_an_address() {
    for raw in [
        "ssh://ho[st/a",
        "ssh://host]/a",
        "ssh://a[b]c/a",
        "ssh://[]/a",
        "ssh://[]:22/a",
        "git@[]:me/app",
        "git@ho]st:me/app",
        "git@[host]:me/app",
        "ssh://[zz]/a",
    ] {
        assert_eq!(refused(raw), UrlProblem::Host, "{raw}");
    }
    assert_eq!(parse("ssh://[::1]/a").host, "[::1]");
    assert_eq!(
        parse("ssh://[::ffff:1.2.3.4]:22/a").host,
        "[::ffff:1.2.3.4]"
    );
    assert_eq!(parse("git@[2001:db8::1]:me/app").host, "[2001:db8::1]");
}

#[test]
fn format_characters_are_refused_like_control_characters() {
    for c in [
        '\u{202A}', '\u{202B}', '\u{202C}', '\u{202D}', '\u{202E}', '\u{2066}', '\u{2067}',
        '\u{2068}', '\u{2069}', '\u{200B}', '\u{200C}', '\u{200D}', '\u{200E}', '\u{200F}',
        '\u{2060}', '\u{FEFF}', '\u{061C}',
    ] {
        for raw in [
            format!("ssh://git{c}@example.org/me/app"),
            format!("ssh://exa{c}mple.org/me/app"),
            format!("ssh://example.org/me/ap{c}p"),
            format!("git@exa{c}mple.org:me/app"),
            format!("git@example.org:me/ap{c}p"),
            format!("/srv/ap{c}p"),
        ] {
            assert_eq!(refused(&raw), UrlProblem::BadCharacter, "{c:?}");
        }
    }
}

#[test]
fn shell_characters_are_kept_verbatim() {
    let url = parse("ssh://we$ird`user@example.org/me/a$(b);c|d&e'f\"g");
    assert_eq!(url.user.as_deref(), Some("we$ird`user"));
    assert_eq!(url.path, "/me/a$(b);c|d&e'f\"g");
    assert_eq!(
        url.clean(),
        "ssh://we$ird`user@example.org/me/a$(b);c|d&e'f\"g"
    );
    let scp = parse("git@example.org:me/a$(b);c");
    assert_eq!(scp.path, "me/a$(b);c");
}

#[test]
fn a_rule_may_name_a_port() {
    let rules = HostRules {
        github: vec!["git.corp.example:2222".into()],
    };
    assert_eq!(
        kind_of_text("ssh://git@git.corp.example:2222/me/app.git", &rules),
        HostKind::Github
    );
    assert_eq!(
        kind_of_text("ssh://git@GIT.corp.example:2222/me/app.git", &rules),
        HostKind::Github
    );
    assert_eq!(
        kind_of_text("ssh://git@git.corp.example:22/me/app.git", &rules),
        HostKind::Git
    );
    assert_eq!(
        kind_of_text("https://git.corp.example/me/app.git", &rules),
        HostKind::Git
    );
    let plain = HostRules {
        github: vec!["git.corp.example".into()],
    };
    assert_eq!(
        kind_of_text("ssh://git@git.corp.example:2222/me/app.git", &plain),
        HostKind::Github
    );
    assert_eq!(
        kind_of_text("https://git.corp.example/me/app.git", &plain),
        HostKind::Github
    );
}

#[test]
fn a_github_alias_never_takes_an_option_like_user() {
    assert!(RemoteUrl::parse("ssh://-oProxyCommand=x@github.com/me/app.git").is_err());
}
