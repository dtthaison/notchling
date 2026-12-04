#![cfg(unix)]
use super::approvals::Approvals;
use super::approve;
use super::config::{self, Origin, Server, Wire};
use super::launch;
use super::names::{glob, tool_name, valid_server};
use super::schema;
use super::vault_refs::{self, Field, Part};
use crate::permission::{Answer, Prompter};
use crate::rules::{Decision, Lists, Rules};
use crate::secrets::Masker;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

struct Scripted(Mutex<Vec<Answer>>, Mutex<Vec<String>>);

impl Scripted {
    fn new(answers: &[Answer]) -> Scripted {
        Scripted(Mutex::new(answers.to_vec()), Mutex::new(Vec::new()))
    }
}

impl Prompter for Scripted {
    fn confirm(&self, _tool: &str, detail: &str) -> Answer {
        self.1.lock().unwrap().push(detail.to_string());
        self.0.lock().unwrap().remove(0)
    }

    fn ask(&self, _question: &str, _options: &[String]) -> Option<String> {
        None
    }
}

fn rules(home: &Path, allow: &[&str], deny: &[&str]) -> Rules {
    let folder = home.join("work");
    std::fs::create_dir_all(&folder).unwrap();
    let mut lists = Lists::default();
    lists.allow = allow.iter().map(|s| s.to_string()).collect();
    lists.deny = deny.iter().map(|s| s.to_string()).collect();
    Rules::load(home, &folder, None, &lists).unwrap()
}

fn echo(name: &str) -> Server {
    Server::stdio(name, "/bin/echo", &["a".to_string()])
}

#[test]
fn the_server_hash_covers_the_whole_server() {
    let base = echo("one");
    assert_eq!(base.hash(), echo("one").hash());
    assert_ne!(base.hash(), echo("renamed").hash());
    let mut more = echo("one");
    if let Wire::Stdio { args, .. } = &mut more.wire {
        args.push("b".into());
    }
    assert_ne!(base.hash(), more.hash());
    let mut folder = echo("one");
    folder.origin = Origin::Folder;
    assert_ne!(base.hash(), folder.hash());
    let mut http = echo("one");
    http.allow_http = true;
    assert_ne!(base.hash(), http.hash());
    let mut with_env = echo("one");
    if let Wire::Stdio { env, .. } = &mut with_env.wire {
        env.insert("K".into(), "${vault:gh}".into());
    }
    let mut other_vault = with_env.clone();
    if let Wire::Stdio { env, .. } = &mut other_vault.wire {
        env.insert("K".into(), "${vault:other}".into());
    }
    assert_ne!(with_env.hash(), other_vault.hash());
    let mut plain_value = with_env.clone();
    if let Wire::Stdio { env, .. } = &mut plain_value.wire {
        env.insert("K".into(), "other".into());
        env.insert("MODE".into(), "x".into());
    }
    assert_ne!(with_env.hash(), plain_value.hash());
    let mut one_arg = echo("one");
    let mut two_args = echo("one");
    if let Wire::Stdio { args, .. } = &mut one_arg.wire {
        *args = vec!["a b".into()];
    }
    if let Wire::Stdio { args, .. } = &mut two_args.wire {
        *args = vec!["a".into(), "b".into()];
    }
    assert_ne!(one_arg.hash(), two_args.hash());
    assert_ne!(
        Server::http("w", "https://a.test/x").hash(),
        Server::http("w", "https://b.test/x").hash()
    );
    let mut headed = Server::http("w", "https://a.test/x");
    if let Wire::Http { headers, .. } = &mut headed.wire {
        headers.insert("X".into(), "1".into());
    }
    assert_ne!(headed.hash(), Server::http("w", "https://a.test/x").hash());
}

#[test]
fn a_rule_in_settings_or_for_another_origin_never_starts_a_server() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(
        home.path().join("settings.json"),
        json!({"permissions": {"allow": ["mcp__a"]}}).to_string(),
    )
    .unwrap();
    let approvals = Approvals::at(home.path());
    let from_settings = rules(home.path(), &[], &[]);
    let out = approve::run(vec![echo("a")], &approvals, &from_settings, None, 1);
    assert!(out.servers.is_empty(), "{:?}", out.notes);
    let flagged = rules(home.path(), &["mcp__a"], &[]);
    let mut folder = echo("a");
    folder.origin = Origin::Folder;
    let out = approve::run(vec![folder], &approvals, &flagged, None, 1);
    assert!(out.servers.is_empty());
    assert!(!out.notes[0].contains("--allow"), "{:?}", out.notes);
    let out = approve::run(vec![echo("a")], &approvals, &flagged, None, 1);
    assert_eq!(out.servers.len(), 1);
}

#[test]
fn the_approval_prompt_shows_env_keys_and_vault_names_with_secrets_masked() {
    let home = tempfile::tempdir().unwrap();
    let approvals = Approvals::at(home.path());
    let none = rules(home.path(), &[], &[]);
    let mut s = Server::stdio(
        "a",
        "/bin/srv",
        &[
            "--api-key".into(),
            "SECRET-ARG".into(),
            "https://user:pw@h.test/x?token=SECRET-Q&ok=1".into(),
        ],
    );
    if let Wire::Stdio { env, .. } = &mut s.wire {
        env.insert("GH_TOKEN".into(), "${vault:gh-entry}".into());
    }
    let prompter = Scripted::new(&[Answer::No]);
    approve::run(vec![s], &approvals, &none, Some(&prompter), 1);
    let shown = prompter.1.lock().unwrap()[0].clone();
    assert!(shown.contains("GH_TOKEN"), "{shown}");
    assert!(shown.contains("gh-entry"), "{shown}");
    assert!(!shown.contains("SECRET-ARG"), "{shown}");
    assert!(!shown.contains("SECRET-Q"), "{shown}");
    assert!(!shown.contains("user:pw"), "{shown}");
    assert!(shown.contains("ok=1"), "{shown}");
}

#[test]
fn urls_and_arguments_that_look_like_credentials_are_masked_in_summaries() {
    let s = Server::http("w", "https://me:pw@h.test/x?api_key=ABC&q=1#f");
    assert_eq!(s.summary(), "https://***@h.test/x?api_key=***&q=1#f");
    assert!(s.credential_warning().is_some());
    let t = Server::stdio(
        "t",
        "srv",
        &[
            "--password=PW".into(),
            "--token".into(),
            "TK".into(),
            "--ok".into(),
            "v".into(),
        ],
    );
    assert_eq!(t.summary(), "srv --password=*** --token *** --ok v");
    assert!(Server::stdio("t", "srv", &["x".into()])
        .credential_warning()
        .is_none());
    let shown = t.masked_json().to_string();
    assert!(!shown.contains("PW") && !shown.contains("TK"), "{shown}");
    assert!(t.to_json().to_string().contains("TK"));
}

#[test]
fn approval_asks_once_remembers_always_and_refuses_headless() {
    let home = tempfile::tempdir().unwrap();
    let approvals = Approvals::at(home.path());
    let allow_nothing = rules(home.path(), &[], &[]);

    let headless = approve::run(vec![echo("a")], &approvals, &allow_nothing, None, 1);
    assert!(headless.servers.is_empty());
    assert!(headless.notes[0].contains("--allow 'mcp__a'"));

    let by_rule = rules(home.path(), &["mcp__a"], &[]);
    let ruled = approve::run(vec![echo("a")], &approvals, &by_rule, None, 1);
    assert_eq!(ruled.servers.len(), 1);

    let wildcard = rules(home.path(), &["mcp__a__*"], &[]);
    assert_eq!(
        approve::run(vec![echo("a")], &approvals, &wildcard, None, 1)
            .servers
            .len(),
        1
    );

    let prompter = Scripted::new(&[Answer::Yes, Answer::No, Answer::Always, Answer::Session]);
    let yes = approve::run(
        vec![echo("a")],
        &approvals,
        &allow_nothing,
        Some(&prompter),
        1,
    );
    assert_eq!(yes.servers.len(), 1);
    assert!(!approvals.contains(&echo("a").hash()));
    let no = approve::run(
        vec![echo("a")],
        &approvals,
        &allow_nothing,
        Some(&prompter),
        1,
    );
    assert!(no.servers.is_empty());
    assert!(no.notes[0].contains("was not approved"));
    let always = approve::run(
        vec![echo("a")],
        &approvals,
        &allow_nothing,
        Some(&prompter),
        5,
    );
    assert_eq!(always.servers.len(), 1);
    assert!(approvals.contains(&echo("a").hash()));
    let again = approve::run(
        vec![echo("a")],
        &approvals,
        &allow_nothing,
        Some(&prompter),
        6,
    );
    assert_eq!(again.servers.len(), 1);
    assert_eq!(prompter.1.lock().unwrap().len(), 3);
    assert!(prompter.1.lock().unwrap()[0].contains("/bin/echo a"));

    let mut changed = echo("a");
    if let Wire::Stdio { args, .. } = &mut changed.wire {
        args.push("--new".into());
    }
    let more = Scripted::new(&[Answer::No]);
    let out = approve::run(vec![changed], &approvals, &allow_nothing, Some(&more), 7);
    assert!(out.servers.is_empty());
    assert_eq!(more.1.lock().unwrap().len(), 1);
}

fn check<'a>(r: &'a Rules, tool: &str) -> Decision<'a> {
    r.check(tool, &json!({}), true, &Masker::none()).decision
}

#[test]
fn rules_match_the_tool_and_the_whole_server() {
    let home = tempfile::tempdir().unwrap();
    let allow = rules(home.path(), &["mcp__my-srv"], &[]);
    assert_eq!(check(&allow, "mcp__my-srv__read-file"), Decision::Allow);
    assert_eq!(check(&allow, "mcp__other__read"), Decision::Default);
    assert_eq!(check(&allow, "mcp__my-srvx__read"), Decision::Default);
    assert!(allow.flag_allows_server("my-srv"));
    assert!(!allow.flag_allows_server("other"));
    let exact = rules(home.path(), &["mcp__my-srv__read-file"], &[]);
    assert_eq!(check(&exact, "mcp__my-srv__read-file"), Decision::Allow);
    assert_eq!(check(&exact, "mcp__my-srv__write"), Decision::Default);
    assert!(!exact.flag_allows_server("my-srv"));
    let deny = rules(home.path(), &["mcp__my-srv__read-file"], &["mcp__my-srv"]);
    assert_eq!(
        check(&deny, "mcp__my-srv__read-file"),
        Decision::Deny("mcp__my-srv")
    );
}

#[test]
fn vault_references_map_to_the_entry_variables() {
    let parts = vault_refs::parse("Bearer ${vault:gh-token}").unwrap();
    assert_eq!(parts[0], Part::Text("Bearer ".into()));
    assert_eq!(
        parts[1],
        Part::Secret {
            entry: "gh-token".into(),
            field: Field::Token
        }
    );
    assert_eq!(
        vault_refs::entries("${vault:a}${vault:b:password}"),
        ["a", "b"]
    );
    assert!(vault_refs::parse("${vault:").is_err());
    assert!(vault_refs::parse("${vault:bad name}").is_err());
    assert!(vault_refs::parse("${vault:a:weird}").is_err());
    assert!(!vault_refs::has_refs("plain $HOME ${other}"));
    let shell = vault_refs::shell_value(&vault_refs::parse("x-${vault:gh}").unwrap());
    assert_eq!(
        shell,
        format!(
            "\"x-\"\"${{{}}}\"",
            vault_refs::variable("gh", Field::Token)
        )
    );
    let quoted = vault_refs::shell_value(&vault_refs::parse("a\"b$c").unwrap());
    assert_eq!(quoted, "\"a\\\"b\\$c\"");
}

#[test]
fn secrets_run_through_the_notchling_secret_command_and_plain_servers_do_not() {
    let base: BTreeMap<String, String> = [("PATH".to_string(), "/bin".to_string())].into();
    let mut s = Server::stdio("gh", "npx", &["-y".into(), "srv".into()]);
    if let Wire::Stdio { env, .. } = &mut s.wire {
        env.insert("GH_TOKEN".into(), "${vault:gh-token}".into());
        env.insert("MODE".into(), "fast".into());
    }
    let launch = launch::stdio_launch(&s, &base, Path::new("/opt/notchling")).unwrap();
    assert_eq!(launch.program, "/opt/notchling");
    assert_eq!(launch.args[..3], ["secret", "gh-token", "--"]);
    assert_eq!(launch.args[3..5], ["/bin/sh", "-c"]);
    let script = &launch.args[5];
    assert!(script.contains("GH_TOKEN=\"${"), "{script}");
    assert!(script.ends_with("exec \"$@\""));
    assert!(script.contains("/usr/bin/env"), "{script}");
    assert!(script.contains(" MODE "), "{script}");
    assert!(script.contains(" GH_TOKEN "), "{script}");
    assert_eq!(launch.args[6..], ["mcp", "npx", "-y", "srv"]);
    assert_eq!(launch.env.get("MODE").map(String::as_str), Some("fast"));
    assert_eq!(launch.env.get("PATH").map(String::as_str), Some("/bin"));
    assert!(!launch.env.contains_key("GH_TOKEN"));

    let plain = launch::stdio_launch(&echo("p"), &base, Path::new("/opt/notchling")).unwrap();
    assert_eq!(plain.program, "/bin/echo");
    assert_eq!(plain.args, ["a"]);
}

#[cfg(unix)]
fn fake_secret(dir: &Path, entry: &str, value: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("fake-secret");
    let variable = vault_refs::variable(entry, Field::Token);
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\nshift\nwhile [ \"$1\" != \"--\" ]; do shift; done\nshift\nexport {variable}={value}\nexec \"$@\"\n"
        ),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[test]
fn http_headers_with_vault_references_are_read_through_notchling_secret() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Server::http("w", "https://m.test/x");
    if let Wire::Http { headers, .. } = &mut s.wire {
        headers.insert("Authorization".into(), "Bearer ${vault:w}".into());
        headers.insert("X-Plain".into(), "1".into());
    }
    let base: BTreeMap<String, String> = [("PATH".to_string(), "/usr/bin:/bin".to_string())].into();
    let program = fake_secret(dir.path(), "w", "tok123");
    let headers = launch::http_headers(&s, &program, &base).unwrap();
    assert!(headers
        .list
        .contains(&("Authorization".into(), "Bearer tok123".into())));
    assert!(headers.list.contains(&("X-Plain".into(), "1".into())));
    assert_eq!(headers.secrets, ["tok123"]);
    let error = launch::http_headers(&s, Path::new("/nonexistent/notchling"), &base)
        .err()
        .unwrap();
    assert!(error.contains("Authorization"), "{error}");
    assert!(!error.contains("tok123"));
    assert!(launch::loopback("http://127.0.0.1:8/x"));
    assert!(launch::loopback("http://localhost/x"));
    assert!(!launch::loopback("http://example.com/x"));
}

#[test]
fn config_parsing_covers_both_shapes_and_rejects_the_rest() {
    let doc = json!({"mcpServers": {
        "a": {"command": "x", "args": ["1"], "env": {"K": "${vault:e}"}, "allowTools": ["r*"],
            "denyTools": ["rm"], "startTimeoutSecs": 5, "callTimeoutSecs": 7},
        "b": {"type": "http", "url": "https://h.test/m", "headers": {"X": "${vault:h}"}},
        "c": {"type": "sse", "url": "https://h.test/sse"},
        "d": {},
        "e": {"command": "x", "env": {"bad name": "1"}},
        "f": {"command": "x", "startTimeoutSecs": 0},
        "g__h": {"command": "x"},
        "i": {"command": "x", "env": {"K": "${vault:"}}
    }});
    let loaded = config::parse_servers(&doc, Origin::Home, "t");
    let names: Vec<&str> = loaded.servers.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["a", "b"]);
    assert_eq!(loaded.warnings.len(), 6, "{:?}", loaded.warnings);
    let a = &loaded.servers[0];
    assert_eq!((a.start_secs, a.call_secs), (5, 7));
    assert!(a.tool_allowed("read") && !a.tool_allowed("rm") && !a.tool_allowed("write"));
    assert_eq!(
        config::parse_server("a", &a.to_json(), Origin::Home).unwrap(),
        *a
    );
    let defaults = &config::parse_server("z", &json!({"command": "x"}), Origin::Home).unwrap();
    assert_eq!((defaults.start_secs, defaults.call_secs), (30, 120));
}

#[test]
fn config_load_merges_sources_and_the_flag_file_wins() {
    let home = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(
        home.path().join("config.json"),
        json!({"mcpServers": {"a": {"command": "home-a"}}}).to_string(),
    )
    .unwrap();
    std::fs::write(
        folder.path().join(".mcp.json"),
        json!({"mcpServers": {"a": {"command": "folder-a"}, "b": {"command": "folder-b"}}})
            .to_string(),
    )
    .unwrap();
    let flag = folder.path().join("flag.json");
    std::fs::write(
        &flag,
        json!({"mcpServers": {"b": {"command": "flag-b"}}}).to_string(),
    )
    .unwrap();
    let loaded = config::load(home.path(), Some(folder.path()), Some(&flag));
    let get = |n: &str| {
        loaded
            .servers
            .iter()
            .find(|s| s.name == n)
            .unwrap()
            .summary()
    };
    assert_eq!(get("a"), "home-a");
    assert_eq!(get("b"), "flag-b");
    assert!(loaded.warnings.iter().any(|w| w.contains("already set up")));
    let origin = loaded
        .servers
        .iter()
        .find(|s| s.name == "b")
        .unwrap()
        .origin;
    assert_eq!(origin, Origin::Flag);
}

#[test]
fn names_are_capped_cleaned_and_matched_by_glob() {
    assert_eq!(tool_name("srv", "do.it now"), "mcp__srv__do_it_now");
    let long = tool_name("srv", &"x".repeat(100));
    assert_eq!(long.len(), 64);
    assert_ne!(long, tool_name("srv", &format!("{}y", "x".repeat(100))));
    assert!(valid_server("my-srv_1"));
    assert!(
        !valid_server("a__b") && !valid_server("") && !valid_server("-a") && !valid_server("a b")
    );
    assert!(glob("read*", "read_file") && glob("*file", "read_file") && glob("a*c*e", "abcde"));
    assert!(!glob("read*", "write") && glob("exact", "exact") && !glob("exact", "exactly"));
}

#[test]
fn schemas_keep_known_keys_and_always_describe_an_object() {
    let clean = schema::parameters(&json!({
        "type": "object", "$schema": "http://json-schema.org/draft-07/schema#",
        "properties": {"a": {"type": "string", "x-vendor": 1, "enum": ["x"]},
            "b": {"type": "array", "items": {"type": "integer", "weird": true}}},
        "required": ["a"], "additionalProperties": false, "unknownKeyword": 5
    }));
    assert!(clean.get("$schema").is_none() && clean.get("unknownKeyword").is_none());
    assert!(clean["properties"]["a"].get("x-vendor").is_none());
    assert_eq!(clean["properties"]["a"]["enum"], json!(["x"]));
    assert!(clean["properties"]["b"]["items"].get("weird").is_none());
    assert_eq!(clean["required"], json!(["a"]));
    assert_eq!(
        schema::parameters(&json!(null)),
        json!({"type": "object", "properties": {}})
    );
    assert_eq!(
        schema::parameters(&json!({"type": "string"})),
        json!({"type": "object", "properties": {}})
    );
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn headers_flags_and_bare_names_with_credentials_are_masked() {
    use super::mask;
    let shown = mask::args(&strings(&[
        "--header",
        "Authorization: Bearer abc123",
        "-H",
        "X-Api-Key: k1",
        "-H",
        "Accept: text/plain",
        "--header=Cookie: sid=zz",
        "GH_TOKEN=ghx",
        "MODE=fast",
        "-t",
        "tk",
        "-k=kk",
        "--session-id",
        "s1",
    ]));
    assert_eq!(
        shown,
        strings(&[
            "--header",
            "Authorization: ***",
            "-H",
            "X-Api-Key: ***",
            "-H",
            "Accept: text/plain",
            "--header=Cookie: ***",
            "GH_TOKEN=***",
            "MODE=fast",
            "-t",
            "***",
            "-k=***",
            "--session-id",
            "***",
        ])
    );
}

#[test]
fn token_prefixes_and_opaque_url_segments_are_masked_anywhere() {
    use super::mask;
    for secret in [
        "ghp_0123456789abcdefghijkl",
        "github_pat_11ABCDEFG0123456789_xyz",
        "gho_0123456789abcdefghijkl",
        "sk-proj-0123456789abcdefgh",
        "xoxb-1234567890-abcdefghij",
        "AKIAIOSFODNN7EXAMPLE",
    ] {
        let shown = mask::args(&[format!("--url=h?x={secret}"), format!("a:{secret}")]);
        assert!(shown.iter().all(|s| !s.contains(secret)), "{shown:?}");
    }
    let hook =
        mask::url("https://hooks.test/services/T0123456789/B0123456789/abcDEF123456789xyz0123");
    assert_eq!(
        hook,
        "https://hooks.test/services/T0123456789/B0123456789/***"
    );
    assert_eq!(
        mask::url("https://h.test/api/v1/tools"),
        "https://h.test/api/v1/tools"
    );
    let note = mask::text(
        "boom\nrun --password hunter2 now\nAuthorization: Bearer abc.def\nAPI_KEY=zzz ok",
    );
    for leaked in ["hunter2", "abc.def", "zzz"] {
        assert!(!note.contains(leaked), "{note}");
    }
    assert!(note.contains("boom") && note.contains("now"), "{note}");
}

#[test]
fn authorization_and_cookie_headers_in_plain_text_are_flagged_and_masked() {
    let mut s = Server::http("w", "https://m.test/x");
    if let Wire::Http { headers, .. } = &mut s.wire {
        headers.insert("Authorization".into(), "Bearer plain".into());
    }
    let warning = s.credential_warning().unwrap();
    assert!(warning.contains("header value"), "{warning}");
    assert!(!s.masked_json().to_string().contains("plain"));
    let mut c = Server::http("c", "https://m.test/x");
    if let Wire::Http { headers, .. } = &mut c.wire {
        headers.insert("Cookie".into(), "sid=1".into());
    }
    assert!(c.credential_warning().is_some());
    let mut v = Server::http("v", "https://m.test/x");
    if let Wire::Http { headers, .. } = &mut v.wire {
        headers.insert("Authorization".into(), "Bearer ${vault:w}".into());
    }
    assert!(v.credential_warning().is_none());
}

#[cfg(unix)]
#[test]
fn a_vault_read_that_times_out_stops_the_whole_process_group() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("slow-secret");
    let pids = dir.path().join("child.pid");
    std::fs::write(
        &program,
        format!(
            "#!/bin/sh\nsleep 30 &\necho $! > {}\nwait\n",
            pids.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut s = Server::http("w", "https://m.test/x");
    s.start_secs = 1;
    if let Wire::Http { headers, .. } = &mut s.wire {
        headers.insert("X".into(), "${vault:w}".into());
    }
    let base: BTreeMap<String, String> = [("PATH".to_string(), "/usr/bin:/bin".to_string())].into();
    let error = launch::http_headers(&s, &program, &base).err().unwrap();
    assert!(error.contains("took too long"), "{error}");
    let pid = std::fs::read_to_string(&pids).unwrap().trim().to_string();
    let alive = || {
        std::process::Command::new("/bin/kill")
            .args(["-0", &pid])
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    };
    let end = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while alive() && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(!alive(), "the helper outlived the timeout");
}

#[test]
fn a_flag_rule_for_a_server_is_trimmed_and_accepts_the_star_form() {
    let home = tempfile::tempdir().unwrap();
    let padded = rules(home.path(), &[" mcp__a ", "mcp__b__*"], &[]);
    assert!(padded.flag_allows_server("a"));
    assert!(padded.flag_allows_server("B"));
    assert!(!padded.flag_allows_server("c"));
}

#[test]
fn an_import_keeps_the_project_server_over_a_global_one_of_the_same_name() {
    use super::import::{read, Source};
    let user = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(
        user.path().join(".claude.json"),
        json!({"mcpServers": {"dup": {"command": "global-cmd"}, "only": {"command": "g"}}})
            .to_string(),
    )
    .unwrap();
    std::fs::write(
        folder.path().join(".mcp.json"),
        json!({"mcpServers": {"dup": {"command": "project-cmd"}}}).to_string(),
    )
    .unwrap();
    let found = read(Source::Claude, user.path(), Some(folder.path()));
    let get = |name: &str| {
        found
            .found
            .iter()
            .filter(|f| f.server.name == name)
            .map(|f| f.server.summary())
            .collect::<Vec<_>>()
    };
    assert_eq!(get("dup"), ["project-cmd"]);
    assert_eq!(get("only"), ["g"]);
}
