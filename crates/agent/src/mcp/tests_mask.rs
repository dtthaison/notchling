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
