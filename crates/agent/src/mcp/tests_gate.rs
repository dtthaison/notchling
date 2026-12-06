use super::config::{self, Origin};
use super::gate::{self, Refused, Slot};
use super::vault_refs;
use serde_json::{json, Value};

const SECRET: &str = "sk-live-0123456789abcdef0123";
const PLAIN: &str = "Zq7plainCanaryWord";

fn refused(slot: Slot, text: &str) -> bool {
    !gate::passes(slot, text)
}

#[test]
fn a_reference_parse_error_never_repeats_the_value() {
    for text in [
        format!("${{vault:a {PLAIN}"),
        format!("${{vault:a:{PLAIN}}}"),
        format!("${{vault:Bearer {PLAIN}}}"),
        format!("{PLAIN} ${{vault:"),
    ] {
        let err = vault_refs::parse(&text).unwrap_err();
        assert!(!err.contains(PLAIN), "{err}");
    }
}

#[test]
fn every_parse_failure_is_refused_whatever_the_slot() {
    for text in [
        format!("${{vault:a {PLAIN}"),
        format!("${{vault:a:{PLAIN}}}"),
        format!("${{vault:Bearer {PLAIN}}}"),
        "${vault:}".to_string(),
    ] {
        for slot in [
            Slot::Env("MODE"),
            Slot::Header("Accept"),
            Slot::Arg(None),
            Slot::Url,
            Slot::Name,
            Slot::Key,
        ] {
            assert!(refused(slot, &text), "{slot:?} {text}");
        }
    }
}

#[test]
fn a_plain_part_that_looks_like_a_secret_is_refused_beside_or_around_a_reference() {
    let (head, tail) = SECRET.split_at(12);
    for text in [
        SECRET.to_string(),
        format!("${{vault:a}} {SECRET}"),
        format!("{SECRET} ${{vault:a}}"),
        format!("{head}${{vault:a}}{tail}"),
        format!("${{vault:{SECRET}}}"),
        format!("Bearer {SECRET}"),
    ] {
        assert!(refused(Slot::Env("MODE"), &text), "{text}");
        assert!(refused(Slot::Header("X-Custom"), &text), "{text}");
        assert!(refused(Slot::Arg(None), &text), "{text}");
    }
}

#[test]
fn a_credential_key_needs_a_reference_and_other_keys_take_plain_words() {
    assert!(refused(Slot::Env("DOCS_TOKEN"), PLAIN));
    assert!(refused(Slot::Header("Authorization"), "Bearer plain"));
    assert!(refused(Slot::Header("Cookie"), "sid=1"));
    for (slot, text) in [
        (Slot::Env("DOCS_TOKEN"), "${vault:docs-token}"),
        (Slot::Env("DOCS_TOKEN"), ""),
        (Slot::Header("Authorization"), "Bearer ${vault:web}"),
        (Slot::Header("Cookie"), "session=${vault:web}"),
        (Slot::Env("DOCS_TOKEN"), "token=${vault:a:password}"),
        (Slot::Env("MODE"), PLAIN),
        (Slot::Env("PATH"), "/usr/local/bin:/usr/bin"),
        (Slot::Header("Accept"), "application/json"),
    ] {
        assert!(gate::passes(slot, text), "{slot:?} {text}");
    }
}

#[test]
fn an_argument_is_read_with_the_one_before_it_and_an_address_as_a_url() {
    assert!(refused(Slot::Arg(Some("--token")), PLAIN));
    assert!(refused(Slot::Arg(Some("--api-key")), "abc"));
    assert!(refused(Slot::Arg(None), "--token=abc"));
    assert!(gate::passes(Slot::Arg(Some("-y")), "docs-server"));
    assert!(gate::passes(Slot::Arg(Some("--port")), "8080"));
    assert!(gate::passes(Slot::Arg(Some("--token")), "${vault:a}"));
    assert!(gate::passes(Slot::Arg(None), "Bearer ${vault:a}"));
    assert!(refused(Slot::Arg(Some("--token")), "x${vault:a}y"));
    assert!(refused(Slot::Url, "https://me:pw@m.test/x"));
    assert!(refused(Slot::Url, "https://m.test/x?api_key=abc"));
    assert!(refused(Slot::Url, &format!("https://m.test/{SECRET}")));
    assert!(gate::passes(Slot::Url, "https://m.test/mcp?q=1"));
}

#[test]
fn names_keys_and_entries_that_look_like_secrets_are_refused() {
    assert!(refused(Slot::Name, SECRET));
    assert!(refused(Slot::Key, "ghp_0123456789abcdefghijkl"));
    assert!(refused(Slot::Name, "a${vault:b}"));
    assert!(gate::passes(Slot::Name, "docs"));
    assert!(gate::passes(Slot::Key, "DOCS_TOKEN"));
}

fn body(server: Value) -> Result<config::Server, Refused> {
    gate::checked("docs", &server)
}

#[test]
fn checked_puts_a_secret_before_any_shape_error_and_names_no_value() {
    let secret_first = [
        json!({"command": "npx", "env": {"bad key": SECRET}}),
        json!({"type": SECRET, "command": "npx"}),
        json!({"command": "npx", "env": {"K": format!("${{vault:a {PLAIN}")}}),
        json!({"command": "npx", "allowTools": [SECRET]}),
        json!({"command": SECRET}),
    ];
    for server in secret_first {
        assert_eq!(
            body(server.clone()).unwrap_err(),
            Refused::Secret,
            "{server}"
        );
    }
    for server in [
        json!({"command": "npx", "env": {format!("bad {PLAIN}"): "x"}}),
        json!({"type": PLAIN, "command": "npx"}),
        json!({"command": "npx", "env": {PLAIN: 5}}),
        json!({"type": "http", "url": "https://m.test", "headers": {format!("{PLAIN} x"): "y"}}),
    ] {
        match body(server.clone()) {
            Err(Refused::Bad(message)) => assert!(!message.contains(PLAIN), "{message}"),
            other => panic!("{server}: {other:?}"),
        }
    }
    let bad_name = gate::checked(&format!("{PLAIN} x"), &json!({"command": "npx"}));
    assert!(!bad_name.unwrap_err().message().contains(PLAIN));
    assert_eq!(Refused::Secret.message(), gate::SECRET);
}

#[test]
fn a_passing_server_is_the_parsed_one_and_its_warning_names_no_secret() {
    let server = json!({"command": "npx", "args": ["-y", "docs"],
        "env": {"DOCS_TOKEN": "${vault:docs-token}", "MODE": "production"}});
    let checked = body(server.clone()).unwrap();
    assert_eq!(
        checked,
        config::parse_server("docs", &server, Origin::Home).unwrap()
    );
    assert!(checked.credential_warning().is_none());
    let leaky = config::Server::stdio(SECRET, "npx", &["--token".into(), PLAIN.into()]);
    let warning = leaky.credential_warning().unwrap();
    assert!(
        !warning.contains(SECRET) && !warning.contains(PLAIN),
        "{warning}"
    );
    assert!(!leaky.summary().contains(PLAIN));
    let command = config::Server::stdio("s", SECRET, &[]);
    assert!(!command.summary().contains(SECRET));
}

#[test]
fn a_summary_and_a_shown_server_keep_only_what_passes_the_gate() {
    let (head, tail) = SECRET.split_at(12);
    let split = format!("{head}${{vault:a}}{tail}");
    let server = config::Server::stdio("s", "npx", &[split.clone(), "-y".into()]);
    assert_eq!(server.summary(), "npx *** -y");
    let shown = server.masked_json().to_string();
    assert!(!shown.contains(tail) && !shown.contains(head), "{shown}");
    for url in [
        format!("https://me:{PLAIN}@m.test/{split}?q=1"),
        format!("https://m.test/a?q={split}"),
    ] {
        let summary = config::Server::http("u", &url).summary();
        assert!(summary.starts_with("https://"), "{summary}");
        for part in [head, tail, PLAIN] {
            assert!(!summary.contains(part), "{summary}");
        }
        assert!(gate::passes(Slot::Url, &summary), "{summary}");
    }
    assert_eq!(
        config::Server::http("u", "https://m.test/mcp").summary(),
        "https://m.test/mcp"
    );
    let odd = gate::shown_url(&format!("{SECRET}://x"));
    assert!(!odd.contains(head) && !odd.contains(tail), "{odd}");
    assert_eq!(
        config::Server::stdio("t", "srv", &["--password=PW".into(), "--token".into()]).summary(),
        "srv --password=*** --token"
    );
    let mut pairs = std::collections::BTreeMap::new();
    pairs.insert("MODE".to_string(), split);
    pairs.insert("DOCS_TOKEN".to_string(), "${vault:docs}".to_string());
    pairs.insert(SECRET.to_string(), "x".to_string());
    let shown = gate::shown_pairs(&pairs, false);
    assert_eq!(shown["MODE"], "***");
    assert_eq!(shown["DOCS_TOKEN"], "${vault:docs}");
    assert!(!format!("{shown:?}").contains(tail), "{shown:?}");
}

#[test]
fn a_reference_fills_a_credential_slot_in_an_address_a_pair_or_after_a_flag() {
    for text in [
        "postgres://app:${vault:db:password}@db.internal:5432/prod",
        "https://hooks.test/run?api_key=${vault:hook}",
        "https://hooks.test/cb#access_token=${vault:hook}",
        "{\"api_key\":\"${vault:k}\"}",
        "{\"api_key\": \"${vault:k}\"}",
        "{\"auth\":\"Bearer ${vault:k}\"}",
        "{\"auth\": \"Bearer ${vault:k}\", \"mode\": \"fast\"}",
        "Bearer ${vault:tok} extra",
        "--token ${vault:tok} --verbose",
        "-token=${vault:tok}",
        "Authorization: Bearer ${vault:tok}",
        "${vault:tok}",
    ] {
        for slot in [
            Slot::Env("MY_VAR"),
            Slot::Env("DOCS_TOKEN"),
            Slot::Header("X-Custom"),
            Slot::Header("Authorization"),
            Slot::Arg(None),
        ] {
            assert!(gate::passes(slot, text), "{slot:?} {text}");
        }
    }
    assert!(gate::passes(
        Slot::Url,
        "https://hooks.test/run?api_key=${vault:hook}"
    ));
    assert!(gate::passes(
        Slot::Url,
        "https://app:${vault:db}@h.test/mcp"
    ));
    assert!(gate::passes(
        Slot::Arg(Some("-H")),
        "Authorization: Bearer ${vault:tok}"
    ));
    assert!(gate::passes(
        Slot::Arg(Some("--header")),
        "X-Custom: Bearer ${vault:tok}"
    ));
    let stdio = json!({"command": "npx", "args": ["--token", "${vault:tok}", "--verbose"],
        "env": {"DATABASE_URL": "postgres://app:${vault:db:password}@db.internal:5432/prod",
        "CFG": "{\"api_key\":\"${vault:k}\"}", "OPTS": "--token ${vault:tok} --verbose",
        "SPACED": "{\"api_key\": \"${vault:k}\"}", "AUTH": "{\"auth\":\"Bearer ${vault:k}\"}"}});
    body(stdio).unwrap();
    let http = json!({"type": "http", "url": "https://hooks.test/run?api_key=${vault:hook}",
        "headers": {"Authorization": "Bearer ${vault:tok} extra"}});
    gate::checked("web", &http).unwrap();
}

#[test]
fn a_json_value_is_read_whole_so_only_a_filled_one_passes() {
    for text in [
        format!("{{\"api_key\": \"{PLAIN}\"}}"),
        format!("{{\"auth\":\"Bearer {PLAIN}\"}}"),
        format!("{{\"auth\": \"Bearer {PLAIN}\"}}"),
        format!("{{\"api_key\": \"${{vault:k}}{PLAIN}\"}}"),
        format!("{{\"api_key\": \"${{vault:k}}\", \"token\": \"{PLAIN}\"}}"),
        format!("{{\"api_key\": {PLAIN}}}"),
        format!("{{\"auth\": \"Bearer ${{vault:k}} {PLAIN}\"}}"),
    ] {
        for slot in [Slot::Env("CFG"), Slot::Header("X-Custom"), Slot::Arg(None)] {
            assert!(refused(slot, &text), "{slot:?} {text}");
        }
        let masked = super::mask::text(&text);
        assert!(!masked.contains(PLAIN), "{masked}");
    }
    assert_eq!(
        super::mask::text("{\"auth\": \"Bearer ***\", \"mode\": \"fast\"}"),
        "{\"auth\": \"Bearer ***\", \"mode\": \"fast\"}"
    );
    let server = json!({"command": "npx", "env": {"CFG": format!("{{\"api_key\": \"{PLAIN}\"}}")}});
    assert_eq!(body(server).unwrap_err(), Refused::Secret);
}

#[test]
fn a_single_dash_pair_a_header_argument_and_a_fragment_are_read_too() {
    assert!(refused(Slot::Arg(None), &format!("-token={PLAIN}")));
    assert!(refused(Slot::Arg(None), &format!("-api_key={PLAIN}")));
    assert!(refused(
        Slot::Arg(Some("--header")),
        &format!("X-Custom: Bearer {PLAIN}")
    ));
    assert!(refused(
        Slot::Arg(None),
        &format!("--header=X-Custom: Bearer {PLAIN}")
    ));
    assert!(refused(
        Slot::Url,
        &format!("https://m.test/mcp#access_token={PLAIN}")
    ));
    for args in [
        json!([format!("-token={PLAIN}")]),
        json!(["--header", format!("X-Custom: Bearer {PLAIN}")]),
    ] {
        let server = json!({"command": "npx", "args": args});
        assert_eq!(
            body(server.clone()).unwrap_err(),
            Refused::Secret,
            "{server}"
        );
    }
    let http = json!({"type": "http", "url": format!("https://m.test/mcp#access_token={PLAIN}")});
    assert_eq!(body(http).unwrap_err(), Refused::Secret);
    let shown = config::Server::stdio(
        "s",
        "npx",
        &["--header".into(), format!("X-Custom: Bearer {PLAIN}")],
    )
    .summary();
    assert!(!shown.contains(PLAIN), "{shown}");
    for list in [
        vec!["--header".to_string(), format!("X-Custom: Bearer {PLAIN}")],
        vec![format!("--header=X-Custom: Bearer {PLAIN}")],
        vec!["-H".to_string(), format!("X-Custom: Bearer {PLAIN}")],
    ] {
        let masked = super::mask::args(&list).join(" ");
        assert!(!masked.contains(PLAIN), "{masked}");
        assert!(masked.contains("X-Custom: Bearer ***"), "{masked}");
    }
}
