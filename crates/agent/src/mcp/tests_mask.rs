use super::config::{Server, Wire};
use super::mask;

fn command(args: &[&str], env: &[(&str, &str)]) -> Server {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let mut s = Server::stdio("s", "tool", &args);
    if let Wire::Stdio { env: map, .. } = &mut s.wire {
        for (k, v) in env {
            map.insert(k.to_string(), v.to_string());
        }
    }
    s
}

fn warns(s: &Server) -> bool {
    s.credential_warning().is_some()
}

#[test]
fn a_credential_word_counts_only_as_a_whole_word_in_env_keys() {
    for key in [
        "GH_TOKEN",
        "API_KEY",
        "apiKey",
        "db.password",
        "X-Auth-Token",
        "DB_PASS",
    ] {
        assert!(warns(&command(&[], &[(key, "v")])), "{key}");
    }
    for key in [
        "MONKEY",
        "KEYBOARD",
        "AUTHOR",
        "TOKENIZER_PATH",
        "PASSAGE",
        "MODE",
    ] {
        assert!(!warns(&command(&[], &[(key, "v")])), "{key}");
    }
    assert!(!warns(&command(&[], &[("GH_TOKEN", "${vault:gh}")])));
    assert!(!warns(&command(&[], &[("GH_TOKEN", "")])));
}

#[test]
fn a_flag_counts_only_as_a_whole_word() {
    assert!(warns(&command(&["--api-key", "abc"], &[])));
    assert!(warns(&command(&["--token=abc"], &[])));
    assert!(warns(&command(&["GH_TOKEN=abc"], &[])));
    assert!(!warns(&command(&["--keyboard", "us"], &[])));
    assert!(!warns(&command(&["--author", "ann"], &[])));
    assert!(!warns(&command(&["-t", "5", "-k", "3"], &[])));
    assert!(!warns(&command(&["MONKEY=1"], &[])));
}

#[test]
fn url_userinfo_token_prefixes_and_credential_query_keys_warn() {
    let http = |url: &str| Server::http("h", url);
    assert!(warns(&http("https://ann:pw@m.test/x")));
    assert!(warns(&http("https://m.test/x?access_token=abc")));
    for key in ["sig", "signature", "X-Amz-Signature", "code", "apikey"] {
        assert!(
            warns(&http(&format!("https://m.test/x?{key}=abc"))),
            "{key}"
        );
    }
    assert!(!warns(&http("https://m.test/x?page=2&monkey=1")));
    assert!(warns(&command(&["ghp_0123456789abcdefghijkl"], &[])));
    assert!(warns(&command(
        &["--url", "x?k=sk-proj-0123456789abcdefgh"],
        &[]
    )));
}

#[test]
fn ids_hashes_and_slugs_in_url_paths_stay_visible() {
    for path in [
        "123e4567-e89b-12d3-a456-426614174000",
        "0123456789abcdef0123456789abcdef01234567",
        "my-very-long-project-slug-2024-release",
        "supercalifragilisticexpialidocious",
        "v1",
    ] {
        let url = format!("https://m.test/repos/{path}/x");
        assert_eq!(mask::url(&url), url, "{path}");
    }
    assert_eq!(
        mask::url("https://m.test/hook/Ab3dEf6hIj9kLm2nOp5qRs8tUv"),
        "https://m.test/hook/***"
    );
}

fn made_up_token(kind: &str) -> String {
    let body = "QWJDZEVmR2hJaktsTW5PcFFyU3RVdld4WXpf".repeat(8);
    format!("{kind}1234567_eyJGYWtlIjoiMSJ9.eyJNYWRlVXAi_{body}.U2lnbmF0dXJl-RmFrZQ_c2hvcnQ")
}

fn nothing_left(kind: &str, token: &str, out: &str) {
    for at in kind.len()..token.len() - 5 {
        let piece = &token[at..at + 6];
        assert!(!out.contains(piece), "{piece} survived in {out}");
    }
}

#[test]
fn a_github_token_of_the_new_shape_leaves_nothing() {
    for kind in ["ghs_", "ghp_", "gho_", "ghu_", "ghr_", "github_pat_"] {
        let token = made_up_token(kind);
        assert!(warns(&command(&[&token], &[])), "{kind}");
        assert!(mask::has_token(&token), "{kind}");
        for url in [
            format!("https://x:{token}@m.test/x"),
            format!("https://m.test/{token}/x"),
            format!("https://m.test/x?a={token}&b=1"),
        ] {
            nothing_left(kind, &token, &mask::url(&url));
        }
        for text in [
            format!("used {token}, then"),
            format!("(\u{22}{token}\u{22})"),
        ] {
            nothing_left(kind, &token, &mask::args(&[text]).join(" "));
        }
    }
}

#[test]
fn a_github_token_of_the_new_shape_is_masked_wherever_it_starts() {
    for before in [r"\n", r"\t", r"\u0022", "x", "7", "_"] {
        for kind in ["ghs_", "ghp_", "gho_", "ghu_", "ghr_"] {
            let token = made_up_token(kind);
            let text = format!(r"saw{before}{token}\n end");
            assert!(mask::has_token(&text), "{text}");
            nothing_left(kind, &token, &mask::text(&text));
            nothing_left(kind, &token, &mask::args(&[text]).join(" "));
        }
    }
}

#[test]
fn file_names_that_start_like_a_github_token_stay() {
    for plain in [
        "ghr_v0.16.2_darwin_amd64.zip",
        "docs/ghp_migration/2026-notes.md",
        "ghs_installation_token_format",
        "docs/github_pat_notes.V2-2026-12-27.md",
        "laughs_monkeyJungle-and-more-ordinary-words",
    ] {
        assert!(!mask::has_token(plain), "{plain}");
        assert_eq!(mask::args(&[plain.to_string()]), [plain]);
        assert!(!warns(&command(&[plain], &[])), "{plain}");
    }
}

#[test]
fn compact_json_and_curl_users_are_masked() {
    let shown = mask::args(&[
        "--data".to_string(),
        r#"{"api_key":"abc123","name":"x"}"#.to_string(),
        "-u".to_string(),
        "ann:hunter2".to_string(),
        "--user=bob:pw9".to_string(),
        "-ucat:pw8".to_string(),
    ]);
    let joined = shown.join(" ");
    for leaked in ["abc123", "hunter2", "pw9", "pw8"] {
        assert!(!joined.contains(leaked), "{joined}");
    }
    assert!(joined.contains(r#""name":"x""#), "{joined}");
    assert!(
        joined.contains("ann:***") && joined.contains("--user=bob:***"),
        "{joined}"
    );
    let text = mask::text(r#"sent {"token":"t-1","id":"7"} ok"#);
    assert!(
        !text.contains("t-1") && text.contains(r#""id":"7""#),
        "{text}"
    );
}

#[test]
fn camel_case_acronyms_and_compound_credential_words_count() {
    for key in [
        "APIToken",
        "accesstoken",
        "clientsecret",
        "GITHUBTOKEN",
        "AWSSecretKey",
        "dbpassword",
        "ACCESSKEY",
        "myApiKey",
    ] {
        assert!(warns(&command(&[], &[(key, "v")])), "{key}");
    }
    for key in ["MONKEY", "HOCKEY", "TOKENIZER", "SECRETARY", "PASSWORDLESS"] {
        assert!(!warns(&command(&[], &[(key, "v")])), "{key}");
    }
    assert!(mask::name_is_credential("APIToken"));
    assert!(!mask::name_is_credential("APIVersion"));
}

#[test]
fn long_hex_and_base64url_path_segments_are_masked_but_ids_stay() {
    let hex = "0123456789abcdef".repeat(3);
    assert_eq!(
        mask::url(&format!("https://m.test/h/{hex}/x")),
        "https://m.test/h/***/x"
    );
    let b64 = "Ab3dEf6hIj9kLm2nOp5qRs8tUv-wXyz_0123";
    assert_eq!(
        mask::url(&format!("https://m.test/h/{b64}")),
        "https://m.test/h/***"
    );
    for path in [
        "123E4567-E89B-12D3-A456-426614174000",
        "my-very-long-project-slug-2024-release-notes",
        "ALL-UPPER-CASE-SEGMENT-WITHOUT-DIGITS-X",
    ] {
        let url = format!("https://m.test/r/{path}/x");
        assert_eq!(mask::url(&url), url, "{path}");
    }
}

#[test]
fn compact_json_with_a_url_value_still_masks_the_url() {
    let text = mask::text(r#"{"url":"https://u:pw@m.test/x?sig=abc123","api_key":"k-9"}"#);
    for leaked in ["pw@", "abc123", "k-9"] {
        assert!(!text.contains(leaked), "{text}");
    }
    assert!(text.contains("m.test/x"), "{text}");
}

#[test]
fn a_secret_under_any_env_key_or_beside_a_reference_warns() {
    let secret = "sk-live-0123456789abcdef0123";
    for (key, value) in [
        ("MY_VAR", secret.to_string()),
        ("MY_VAR", format!("{secret} ${{vault:a}}")),
        ("DOCS_TOKEN", format!("${{vault:a}} {secret}")),
        ("MY_VAR", format!("${{vault:a {secret}")),
    ] {
        assert!(warns(&command(&[], &[(key, value.as_str())])), "{value}");
    }
    for (key, value) in [
        ("DOCS_TOKEN", "${vault:a}"),
        ("DOCS_TOKEN", "Bearer ${vault:a}"),
        ("MODE", "production"),
        ("PATH", "/usr/local/bin:/usr/bin"),
    ] {
        assert!(!warns(&command(&[], &[(key, value)])), "{value}");
    }
}
