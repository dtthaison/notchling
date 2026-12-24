#![cfg(unix)]
use crate::common;

use common::{cancel, text_answer, tool_answer};
use notchling_agent::cli::{self, Deps};
use notchling_agent::secrets::MapEnv;
use notchling_engine::providers::http_stream::ScriptedStream;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::sync::Arc;

const FAKE: &str = env!("CARGO_BIN_EXE_notchling-fake-mcp");
const CANARY: &str = "CANARY-not-a-real-value-0451";

fn agent(
    home: &Path,
    user_home: &Path,
    script: Arc<ScriptedStream>,
    args: &[&str],
) -> (i32, String, String) {
    let mut env = MapEnv::default();
    env.0.insert("HOME".into(), user_home.display().to_string());
    let mut deps = Deps {
        env: Box::new(env),
        http: script,
        cancel: cancel(),
        default_home: home.to_path_buf(),
        retry: None,
        terminal: None,
        interactive: false,
        vault: None,
    };
    let all: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = cli::run(&all, &mut deps, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

fn mcp(home: &Path, user_home: &Path, args: &[&str]) -> (i32, String, String) {
    let mut all = vec!["mcp"];
    all.extend_from_slice(args);
    all.extend_from_slice(&["--home", home.to_str().unwrap()]);
    agent(home, user_home, Arc::new(ScriptedStream::new()), &all)
}

fn json_of(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("{e}: {text}"))
}

#[test]
fn add_list_and_remove_round_trip() {
    let home = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    let (code, out, err) = mcp(
        home.path(),
        user.path(),
        &[
            "add",
            "gh",
            "--env",
            "GH_TOKEN=${vault:gh-token}",
            "--",
            "/bin/echo",
            "hi",
        ],
    );
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("Added MCP server gh"));
    let config = fs::read_to_string(home.path().join("config.json")).unwrap();
    let doc = json_of(&config);
    assert_eq!(doc["mcpServers"]["gh"]["command"], "/bin/echo");
    assert_eq!(
        doc["mcpServers"]["gh"]["env"]["GH_TOKEN"],
        "${vault:gh-token}"
    );

    let (code, out, _) = mcp(home.path(), user.path(), &["list", "--json"]);
    assert_eq!(code, 0);
    let listed = json_of(&out);
    assert_eq!(listed["servers"][0]["name"], "gh");
    assert_eq!(listed["servers"][0]["approved"], true);
    assert_eq!(listed["servers"][0]["secrets"], json!(["gh-token"]));
    let (_, text, _) = mcp(home.path(), user.path(), &["list"]);
    assert!(
        text.contains("gh\tstdio\tagent home\tapproved\t/bin/echo hi"),
        "{text}"
    );

    let (code, _, err) = mcp(home.path(), user.path(), &["add", "gh", "--", "/bin/true"]);
    assert_eq!(code, cli::BAD_REQUEST);
    assert!(err.contains("already exists"));

    let (code, _, _) = mcp(home.path(), user.path(), &["remove", "gh"]);
    assert_eq!(code, 0);
    let (_, out, _) = mcp(home.path(), user.path(), &["list", "--json"]);
    assert_eq!(json_of(&out)["servers"], json!([]));
    let (code, _, err) = mcp(home.path(), user.path(), &["remove", "gh"]);
    assert_eq!(code, cli::BAD_REQUEST);
    assert!(err.contains("No MCP server gh"));
}

#[test]
fn add_refuses_plain_secret_values_and_bad_names() {
    let home = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    let (code, _, err) = mcp(
        home.path(),
        user.path(),
        &[
            "add",
            "gh",
            "--env",
            &format!("GH_TOKEN={CANARY}"),
            "--",
            "/bin/echo",
        ],
    );
    assert_eq!(code, cli::BAD_REQUEST);
    assert!(err.contains("Vault reference"));
    assert!(!err.contains(CANARY));
    assert!(!home.path().join("config.json").exists());
    let (code, _, _) = mcp(
        home.path(),
        user.path(),
        &["add", "bad__name", "--", "/bin/echo"],
    );
    assert_eq!(code, cli::BAD_REQUEST);
    let (code, out, _) = mcp(
        home.path(),
        user.path(),
        &[
            "add",
            "web",
            "--url",
            "https://m.test/mcp",
            "--header",
            "Authorization=Bearer ${vault:web}",
        ],
    );
    assert_eq!(code, 0, "{out}");
    let doc = json_of(&fs::read_to_string(home.path().join("config.json")).unwrap());
    assert_eq!(doc["mcpServers"]["web"]["type"], "http");
}

fn check_no_values(text: &str) {
    assert!(!text.contains(CANARY), "a value leaked: {text}");
}

#[test]
fn import_from_claude_copies_commands_but_never_values() {
    let home = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    fs::write(
        user.path().join(".claude.json"),
        json!({
            "oauthAccount": {"emailAddress": CANARY},
            "mcpServers": {
                "gh": {"command": "npx", "args": ["-y", "gh-mcp"], "env": {"GH_TOKEN": CANARY}},
                "web": {"type": "http", "url": "https://m.test/mcp",
                    "headers": {"Authorization": format!("Bearer {CANARY}")}},
                "old": {"type": "sse", "url": "https://old.test/sse"}
            }
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        folder.path().join(".mcp.json"),
        json!({"mcpServers": {"local": {"command": "./srv", "args": []}}}).to_string(),
    )
    .unwrap();
    let (code, out, err) = mcp(
        home.path(),
        user.path(),
        &[
            "import",
            "--from",
            "claude",
            folder.path().to_str().unwrap(),
            "--json",
        ],
    );
    assert_eq!(code, 0, "{err}");
    check_no_values(&out);
    check_no_values(&err);
    let report = json_of(&out);
    let names: Vec<&str> = report["servers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["local", "gh", "web"]);
    assert!(report["warnings"][0]
        .as_str()
        .unwrap()
        .contains("legacy SSE"));
    let gh = &report["servers"][1];
    assert_eq!(gh["status"], "added");
    assert_eq!(gh["secrets"][0]["entry"], "mcp-gh-gh-token");
    assert!(gh["secrets"][0]["request"]
        .as_str()
        .unwrap()
        .starts_with("notchling secret-request mcp-gh-gh-token --kind token"));
    let config = fs::read_to_string(home.path().join("config.json")).unwrap();
    check_no_values(&config);
    let doc = json_of(&config);
    assert_eq!(
        doc["mcpServers"]["gh"]["env"]["GH_TOKEN"],
        "${vault:mcp-gh-gh-token}"
    );
    assert_eq!(
        doc["mcpServers"]["web"]["headers"]["Authorization"],
        "Bearer ${vault:mcp-web-authorization}"
    );
    assert_eq!(doc["mcpServers"]["gh"]["args"], json!(["-y", "gh-mcp"]));
    assert!(doc.get("oauthAccount").is_none());

    let (_, again, _) = mcp(
        home.path(),
        user.path(),
        &[
            "import",
            "--from",
            "claude",
            folder.path().to_str().unwrap(),
            "--json",
        ],
    );
    assert_eq!(json_of(&again)["servers"][0]["status"], "exists");
    let (_, text, _) = mcp(home.path(), user.path(), &["import", "--from", "claude"]);
    assert!(text
        .contains("needs a Vault secret for GH_TOKEN: notchling secret-request mcp-gh-gh-token"));
}

#[test]
fn import_from_codex_reads_the_toml_tables() {
    let home = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    fs::create_dir_all(user.path().join(".codex")).unwrap();
    fs::write(
        user.path().join(".codex/config.toml"),
        format!(
            "model = \"x\"\n[mcp_servers.fs]\ncommand = \"npx\"\nargs = [\"-y\", \"fs-mcp\"]\n[mcp_servers.fs.env]\nFS_KEY = \"{CANARY}\"\n[mcp_servers.remote]\nurl = \"https://r.test/mcp\"\nbearer_token_env_var = \"REMOTE_TOKEN\"\n[mcp_servers.remote.http_headers]\nX-Org = \"{CANARY}\"\n"
        ),
    )
    .unwrap();
    let (code, out, err) = mcp(
        home.path(),
        user.path(),
        &["import", "--from", "codex", "--json"],
    );
    assert_eq!(code, 0, "{err}");
    check_no_values(&out);
    let report = json_of(&out);
    assert_eq!(report["servers"].as_array().unwrap().len(), 2);
    let doc = json_of(&fs::read_to_string(home.path().join("config.json")).unwrap());
    check_no_values(&doc.to_string());
    assert_eq!(
        doc["mcpServers"]["fs"]["env"]["FS_KEY"],
        "${vault:mcp-fs-fs-key}"
    );
    assert_eq!(doc["mcpServers"]["remote"]["url"], "https://r.test/mcp");
    assert_eq!(
        doc["mcpServers"]["remote"]["headers"]["Authorization"],
        "Bearer ${vault:mcp-remote-authorization}"
    );
    assert_eq!(
        doc["mcpServers"]["remote"]["headers"]["X-Org"],
        "${vault:mcp-remote-x-org}"
    );
}

#[test]
fn import_from_antigravity_reads_its_mcp_config() {
    let home = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    fs::create_dir_all(user.path().join(".gemini/antigravity")).unwrap();
    fs::write(
        user.path().join(".gemini/antigravity/mcp_config.json"),
        json!({"mcpServers": {
            "docs": {"serverUrl": "https://d.test/mcp", "headers": {"Authorization": CANARY}},
            "tool": {"command": "uvx", "args": ["t"], "env": {"T_KEY": CANARY}}
        }})
        .to_string(),
    )
    .unwrap();
    let (code, out, err) = mcp(
        home.path(),
        user.path(),
        &["import", "--from", "antigravity", "--json"],
    );
    assert_eq!(code, 0, "{err}");
    check_no_values(&out);
    let doc = json_of(&fs::read_to_string(home.path().join("config.json")).unwrap());
    check_no_values(&doc.to_string());
    assert_eq!(doc["mcpServers"]["docs"]["url"], "https://d.test/mcp");
    assert_eq!(
        doc["mcpServers"]["tool"]["env"]["T_KEY"],
        "${vault:mcp-tool-t-key}"
    );
    let (code, _, err) = mcp(home.path(), user.path(), &["import", "--from", "nowhere"]);
    assert_eq!(code, cli::BAD_REQUEST);
    assert!(err.contains("claude, codex or antigravity"));
}

fn model_args<'a>(folder: &'a str, extra: &[&'a str]) -> Vec<&'a str> {
    let mut all = vec![
        folder,
        "-p",
        "go",
        "--model",
        "test",
        "--base-url",
        "http://127.0.0.1:1/v1",
        "--allow-http",
        "--json",
        "--timeout",
        "20",
    ];
    all.extend_from_slice(extra);
    all
}

fn tool_names(request: &notchling_engine::providers::http_stream::StreamRequest) -> Vec<String> {
    let body: Value = serde_json::from_slice(request.body.as_ref().unwrap()).unwrap();
    body["tools"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|t| t["function"]["name"].as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

fn body_text(request: &notchling_engine::providers::http_stream::StreamRequest) -> String {
    String::from_utf8_lossy(request.body.as_ref().unwrap()).into_owned()
}

fn write_config(home: &Path) {
    fs::write(
        home.join("config.json"),
        json!({"mcpServers": {"fake": {"command": FAKE, "args": ["--extra", "1"]}}}).to_string(),
    )
    .unwrap();
}

#[test]
fn an_unapproved_server_is_off_headless_unless_allowed_by_rule() {
    let home = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    write_config(home.path());
    let f = folder.path().to_str().unwrap();

    let script = Arc::new(ScriptedStream::new());
    script.push(Ok(text_answer("ok")));
    let (code, _, err) = agent(
        home.path(),
        user.path(),
        script.clone(),
        &model_args(f, &["--tools", "full"]),
    );
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("MCP server fake"));
    assert!(err.contains("isn't approved"));
    assert!(err.contains("--allow 'mcp__fake'"));
    assert!(!tool_names(&script.requests()[0])
        .iter()
        .any(|n| n.starts_with("mcp__")));

    let script = Arc::new(ScriptedStream::new());
    script.push(Ok(tool_answer(
        "c1",
        "mcp__fake__echo",
        r#"{"text":"hello"}"#,
    )));
    script.push(Ok(text_answer("done")));
    let (code, _, err) = agent(
        home.path(),
        user.path(),
        script.clone(),
        &model_args(f, &["--tools", "full", "--allow", "mcp__fake"]),
    );
    assert_eq!(code, 0, "{err}");
    let requests = script.requests();
    assert!(tool_names(&requests[0]).contains(&"mcp__fake__echo".to_string()));
    let second = body_text(&requests[1]);
    assert!(second.contains("[from MCP server fake]"), "{second}");
    assert!(second.contains("hello"));
}

#[test]
fn an_added_server_is_approved_and_still_asks_for_each_call() {
    let home = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let f = folder.path().to_str().unwrap();
    let (code, _, err) = mcp(home.path(), user.path(), &["add", "fake", "--", FAKE]);
    assert_eq!(code, 0, "{err}");
    let script = Arc::new(ScriptedStream::new());
    script.push(Ok(tool_answer("c1", "mcp__fake__write", r#"{"text":"x"}"#)));
    script.push(Ok(text_answer("done")));
    let (code, out, err) = agent(
        home.path(),
        user.path(),
        script.clone(),
        &model_args(f, &["--tools", "full"]),
    );
    assert_eq!(code, 0, "{err}");
    assert_eq!(json_of(&out)["denied"], 1);
    assert!(!body_text(&script.requests()[1]).contains("called write"));
}

#[test]
fn no_mcp_and_the_small_profile_leave_the_servers_out() {
    let home = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let f = folder.path().to_str().unwrap();
    let (code, _, err) = mcp(home.path(), user.path(), &["add", "fake", "--", FAKE]);
    assert_eq!(code, 0, "{err}");
    let has_mcp = |extra: &[&str]| {
        let script = Arc::new(ScriptedStream::new());
        script.push(Ok(text_answer("ok")));
        let (code, _, err) = agent(
            home.path(),
            user.path(),
            script.clone(),
            &model_args(f, extra),
        );
        assert_eq!(code, 0, "{err}");
        tool_names(&script.requests()[0])
            .iter()
            .any(|n| n.starts_with("mcp__"))
    };
    assert!(has_mcp(&["--tools", "full"]));
    assert!(!has_mcp(&["--tools", "full", "--no-mcp"]));
    assert!(!has_mcp(&["--tools", "full", "--mcp", "off"]));
    assert!(!has_mcp(&["--tools", "small"]));
    assert!(has_mcp(&["--tools", "small", "--mcp", "on"]));
}

#[test]
fn a_flag_config_adds_servers_for_one_run() {
    let home = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let f = folder.path().to_str().unwrap();
    let file = folder.path().join("one.json");
    fs::write(
        &file,
        json!({"mcpServers": {"once": {"command": FAKE}}}).to_string(),
    )
    .unwrap();
    let script = Arc::new(ScriptedStream::new());
    script.push(Ok(text_answer("ok")));
    let (code, _, err) = agent(
        home.path(),
        user.path(),
        script.clone(),
        &model_args(
            f,
            &[
                "--tools",
                "full",
                "--mcp-config",
                file.to_str().unwrap(),
                "--allow",
                "mcp__once",
            ],
        ),
    );
    assert_eq!(code, 0, "{err}");
    assert!(tool_names(&script.requests()[0]).contains(&"mcp__once__echo".to_string()));
    assert!(!home.path().join("config.json").exists());
}

#[test]
fn import_reads_project_servers_and_a_large_claude_json() {
    let home = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let f = folder.path().to_str().unwrap();
    let filler = "x".repeat(2 * 1024 * 1024);
    fs::write(
        user.path().join(".claude.json"),
        json!({
            "history": filler,
            "mcpServers": {"global": {"command": "g"}},
            "projects": {
                f: {"mcpServers": {"proj": {"command": "p", "args": ["--api-key", CANARY]}}},
                "/elsewhere": {"mcpServers": {"other": {"command": "o"}}}
            }
        })
        .to_string(),
    )
    .unwrap();
    let (code, out, err) = mcp(
        home.path(),
        user.path(),
        &["import", "--from", "claude", f, "--json"],
    );
    assert_eq!(code, 0, "{err}");
    let report = json_of(&out);
    let names: Vec<&str> = report["servers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["proj", "global"], "{out}");
    assert_eq!(report["servers"][0]["status"], "skipped", "{out}");
    assert_eq!(report["servers"][1]["status"], "added", "{out}");
    check_no_values(&out);
    let saved = fs::read_to_string(home.path().join("config.json")).unwrap();
    check_no_values(&saved);
    assert!(report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|w| w.as_str().unwrap().contains("credential")));
    let (_, listed, _) = mcp(home.path(), user.path(), &["list", f]);
    check_no_values(&listed);
    let (_, listed, _) = mcp(home.path(), user.path(), &["list", f, "--json"]);
    check_no_values(&listed);
}

#[test]
fn add_refuses_credential_looking_arguments_and_never_prints_them() {
    let home = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    for args in [
        vec!["add", "k", "--json", "--", "/bin/echo", "--token", CANARY],
        vec![
            "add",
            "k",
            "--url",
            "https://m.test/mcp?api_key=CANARY-not-a-real-value-0451",
        ],
        vec![
            "add",
            "k",
            "--env",
            "GH_TOKEN=${vault:a CANARY-not-a-real-value-0451",
            "--",
            "x",
        ],
    ] {
        let (code, out, err) = mcp(home.path(), user.path(), &args);
        assert_eq!(code, cli::BAD_REQUEST, "{args:?} {out} {err}");
        check_no_values(&out);
        check_no_values(&err);
        assert!(err.contains("Vault"), "{err}");
    }
    assert!(!home.path().join("config.json").exists());
}

#[test]
fn removing_a_server_keeps_the_approval_of_another_with_the_same_command() {
    let home = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    for name in ["a", "b"] {
        let (code, _, err) = mcp(
            home.path(),
            user.path(),
            &["add", name, "--", "/bin/echo", "same"],
        );
        assert_eq!(code, 0, "{err}");
    }
    let (code, _, err) = mcp(home.path(), user.path(), &["remove", "a"]);
    assert_eq!(code, 0, "{err}");
    let (_, out, _) = mcp(home.path(), user.path(), &["list", "--json"]);
    let report = json_of(&out);
    assert_eq!(report["servers"][0]["name"], "b");
    assert_eq!(report["servers"][0]["approved"], true);
    let approved = fs::read_to_string(home.path().join("mcp-approved.json")).unwrap();
    assert_eq!(json_of(&approved)["servers"].as_object().unwrap().len(), 1);
}

#[test]
fn the_model_is_told_where_commands_run_and_which_servers_it_has() {
    let home = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let f = folder.path().to_str().unwrap();
    let ask = |extra: &[&str]| {
        let script = Arc::new(ScriptedStream::new());
        script.push(Ok(text_answer("ok")));
        let (code, _, err) = agent(
            home.path(),
            user.path(),
            script.clone(),
            &model_args(f, extra),
        );
        assert_eq!(code, 0, "{err}");
        (body_text(&script.requests()[0]), err)
    };

    let (body, err) = ask(&["--tools", "full"]);
    assert!(body.contains("No MCP servers are set up."), "{body}");
    assert_eq!(
        body.contains("Commands run in a sandbox"),
        !err.contains("without a sandbox"),
        "{err}{body}"
    );
    assert_eq!(
        body.contains("have no network"),
        body.contains("Commands run in a sandbox")
    );
    let (body, _) = ask(&["--tools", "small"]);
    assert!(!body.contains("MCP server"), "{body}");
    let (body, _) = ask(&["--tools", "full", "--no-mcp"]);
    assert!(!body.contains("MCP server"), "{body}");

    fs::write(
        home.path().join("config.json"),
        json!({"mcpServers": {
            "works": {"command": FAKE},
            "broken": {"command": FAKE, "args": ["--die"]},
            "later": {"command": FAKE, "args": ["--extra", "1"]},
        }})
        .to_string(),
    )
    .unwrap();
    let (body, _) = ask(&[
        "--tools",
        "full",
        "--allow",
        "mcp__works",
        "--allow",
        "mcp__broken",
    ]);
    for line in [
        "MCP servers: works.",
        "MCP server broken didn't start (exit 4).",
        "MCP server later waits for the user's approval.",
    ] {
        assert!(body.contains(line), "{line}: {body}");
    }
    assert!(!body.contains("SERVER-OWN-TEXT"), "{body}");
    assert!(!body.contains("No MCP servers"), "{body}");
}

#[test]
fn a_headers_command_is_added_listed_and_only_for_a_url_server() {
    let home = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    let url = "https://mcp.test/mcp";
    let add = |name: &str, rest: &[&str]| {
        let mut args = vec!["add", name];
        args.extend_from_slice(rest);
        mcp(home.path(), user.path(), &args)
    };
    let (code, out, err) = add(
        "web",
        &["--url", url, "--headers-helper", "./token.sh docs"],
    );
    assert_eq!(code, 0, "{out}{err}");
    let config = fs::read_to_string(home.path().join("config.json")).unwrap();
    let doc = json_of(&config);
    assert_eq!(doc["mcpServers"]["web"]["headersHelper"], "./token.sh docs");
    let (code, out, err) = mcp(home.path(), user.path(), &["list", "--json"]);
    assert_eq!(code, 0, "{err}");
    let row = &json_of(&out)["servers"][0];
    assert_eq!(row["headersHelper"], "./token.sh docs");
    assert_eq!(row["approved"], true);
    let (_, out, _) = mcp(home.path(), user.path(), &["list"]);
    assert!(out.contains("\n  headers from: ./token.sh docs\n"), "{out}");
    let (code, out, err) = add("cmd", &["--headers-helper", "x", "--", "/bin/echo"]);
    assert_eq!(code, 2, "{out}");
    assert!(
        err.contains("--headers-helper is for --url servers."),
        "{err}"
    );
    let secret = "give --token hunter2hunter2";
    let (code, out, err) = add("leak", &["--url", url, "--headers-helper", secret]);
    assert_eq!(code, 2, "{out}");
    assert!(!err.contains("hunter2"), "{err}");
}
