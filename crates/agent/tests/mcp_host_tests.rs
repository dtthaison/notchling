#![cfg(unix)]

use notchling_agent::mcp::cache;
use notchling_agent::mcp::client::ToolDef;
use notchling_agent::mcp::config::Server;
use notchling_agent::mcp::host::{Host, Options};
use notchling_agent::tools::{Class, Registry, ToolContext, ToolOutput, ToolSource};
use notchling_engine::providers::http_stream::ScriptedStream;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

const FAKE: &str = env!("CARGO_BIN_EXE_notchling-fake-mcp");

fn server(name: &str, args: &[&str]) -> Server {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    Server::stdio(name, FAKE, &args)
}

fn options(home: &Path, cwd: &Path) -> Options {
    Options {
        home: home.to_path_buf(),
        cwd: cwd.to_path_buf(),
        roots: vec![cwd.to_path_buf()],
        http: Arc::new(ScriptedStream::new()),
        secret_program: "/nonexistent/notchling".into(),
        base_env: BTreeMap::new(),
        cancel: Arc::new(AtomicBool::new(false)),
    }
}

fn names(host: &Arc<Host>) -> Vec<String> {
    host.specs().into_iter().map(|s| s.name).collect()
}

fn call(host: &Arc<Host>, name: &str, input: Value, cwd: &Path, images: bool) -> ToolOutput {
    let tool = host.get(name).unwrap_or_else(|| panic!("no tool {name}"));
    let mut ctx = ToolContext::new(cwd.to_path_buf(), Arc::new(AtomicBool::new(false)));
    ctx.images = images;
    tool.run(&input, &ctx)
}

#[test]
fn lists_every_page_and_calls_a_tool() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let host = Host::open(
        vec![server("fake", &["--page", "3", "--extra", "5"])],
        options(home.path(), cwd.path()),
    );
    assert!(host.take_notes().is_empty());
    let all = names(&host);
    assert!(all.contains(&"mcp__fake__echo".to_string()));
    assert!(all.contains(&"mcp__fake__t4".to_string()));
    assert_eq!(all.len(), 15);
    let out = call(
        &host,
        "mcp__fake__echo",
        json!({"text": "hi"}),
        cwd.path(),
        false,
    );
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.starts_with("[from MCP server fake]"));
    assert!(out.content.ends_with("hi"));
    host.shutdown();
}

#[test]
fn accepts_an_older_protocol_version() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let host = Host::open(
        vec![server("fake", &["--old"])],
        options(home.path(), cwd.path()),
    );
    assert!(host.take_notes().is_empty());
    assert!(!names(&host).is_empty());
}

#[test]
fn answers_roots_list_with_the_session_folder() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let host = Host::open(vec![server("fake", &[])], options(home.path(), cwd.path()));
    let out = call(&host, "mcp__fake__roots", json!({}), cwd.path(), false);
    assert!(out.content.contains("file://"), "{}", out.content);
    assert!(out
        .content
        .contains(cwd.path().file_name().unwrap().to_str().unwrap()));
}

#[test]
fn picks_up_a_list_changed_notice() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let host = Host::open(vec![server("fake", &[])], options(home.path(), cwd.path()));
    assert!(!names(&host).contains(&"mcp__fake__added".to_string()));
    call(&host, "mcp__fake__notify", json!({}), cwd.path(), false);
    assert!(names(&host).contains(&"mcp__fake__added".to_string()));
}

#[test]
fn a_slow_call_times_out_and_the_server_restarts() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let mut slow = server("fake", &[]);
    slow.call_secs = 1;
    let host = Host::open(vec![slow], options(home.path(), cwd.path()));
    let out = call(&host, "mcp__fake__slow", json!({}), cwd.path(), false);
    assert!(out.is_error);
    assert!(out.content.contains("in time"), "{}", out.content);
    let again = call(
        &host,
        "mcp__fake__echo",
        json!({"text": "back"}),
        cwd.path(),
        false,
    );
    assert!(!again.is_error, "{}", again.content);
    assert!(again.content.ends_with("back"));
}

#[test]
fn a_server_that_never_answers_is_dropped_with_a_note() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let mut hung = server("fake", &["--hang"]);
    hung.start_secs = 1;
    let host = Host::open(vec![hung], options(home.path(), cwd.path()));
    let notes = host.take_notes();
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("didn't start"), "{notes:?}");
    assert!(names(&host).is_empty());
}

#[test]
fn a_crashed_server_is_started_again_for_the_next_call_without_repeating_the_call() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let log = cwd.path().join("calls.log");
    let host = Host::open(
        vec![server("fake", &["--log", log.to_str().unwrap()])],
        options(home.path(), cwd.path()),
    );
    let out = call(&host, "mcp__fake__exit", json!({}), cwd.path(), false);
    assert!(out.is_error, "{}", out.content);
    let calls = std::fs::read_to_string(&log).unwrap();
    assert_eq!(calls.lines().filter(|l| *l == "exit").count(), 1, "{calls}");
    let again = call(
        &host,
        "mcp__fake__echo",
        json!({"text": "up"}),
        cwd.path(),
        false,
    );
    assert!(!again.is_error, "{}", again.content);
    let calls = std::fs::read_to_string(&log).unwrap();
    assert_eq!(calls.lines().filter(|l| *l == "exit").count(), 1, "{calls}");
}

#[test]
fn the_server_stderr_goes_to_the_notes_and_not_into_the_tool_output() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let host = Host::open(vec![server("fake", &[])], options(home.path(), cwd.path()));
    let out = call(&host, "mcp__fake__exit", json!({}), cwd.path(), false);
    assert!(out.is_error);
    assert!(
        !out.content.contains("fake-crash-detail"),
        "{}",
        out.content
    );
    let notes = host.take_notes().join("\n");
    assert!(notes.contains("fake-crash-detail"), "{notes}");
}

#[test]
fn a_tool_name_matches_exactly_first_and_by_case_only_when_unique() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let s = Server::stdio("lazy", "/nonexistent/server", &[]);
    let def = |name: &str| ToolDef {
        name: name.into(),
        description: "d".into(),
        schema: json!({"type": "object"}),
        read_only: true,
    };
    cache::write(
        home.path(),
        &s.hash(),
        &[def("Look"), def("look"), def("Only")],
    );
    let host = Host::open(vec![s], options(home.path(), cwd.path()));
    assert_eq!(
        host.get("mcp__lazy__look").unwrap().spec().name,
        "mcp__lazy__look"
    );
    assert_eq!(
        host.get("mcp__lazy__Look").unwrap().spec().name,
        "mcp__lazy__Look"
    );
    assert!(host.get("mcp__lazy__LOOK").is_none());
    assert_eq!(
        host.get("mcp__lazy__only").unwrap().spec().name,
        "mcp__lazy__Only"
    );
}

#[test]
fn allow_and_deny_lists_filter_the_tools() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let mut s = server("fake", &["--extra", "3"]);
    s.allow_tools = vec!["echo".into(), "t*".into()];
    s.deny_tools = vec!["t1".into()];
    let host = Host::open(vec![s], options(home.path(), cwd.path()));
    let mut all = names(&host);
    all.sort();
    assert_eq!(all, ["mcp__fake__echo", "mcp__fake__t0", "mcp__fake__t2"]);
    assert!(host.get("mcp__fake__write").is_none());
}

#[test]
fn the_server_gets_a_scrubbed_environment() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let mut s = server("fake", &[]);
    if let notchling_agent::mcp::config::Wire::Stdio { env, .. } = &mut s.wire {
        env.insert("PLAIN_SETTING".into(), "kept".into());
    }
    let host = Host::open(vec![s], options(home.path(), cwd.path()));
    let kept = call(
        &host,
        "mcp__fake__env",
        json!({"text": "PLAIN_SETTING"}),
        cwd.path(),
        false,
    );
    assert!(kept.content.ends_with("kept"), "{}", kept.content);
    for name in ["HOME", "PATH", "NOTCHLING_ENDPOINT_KEY", "OPENAI_API_KEY"] {
        let out = call(
            &host,
            "mcp__fake__env",
            json!({"text": name}),
            cwd.path(),
            false,
        );
        assert!(out.content.ends_with("unset"), "{name}: {}", out.content);
    }
}

#[test]
fn outputs_join_text_and_handle_images_for_both_kinds_of_model() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let host = Host::open(vec![server("fake", &[])], options(home.path(), cwd.path()));
    let seeing = call(&host, "mcp__fake__image", json!({}), cwd.path(), true);
    assert!(seeing.picture.is_some());
    assert!(seeing.content.contains("a picture"));
    assert!(seeing.content.contains("inline resource"));
    assert!(seeing.content.contains("[audio omitted audio/wav]"));
    let blind = call(&host, "mcp__fake__image", json!({}), cwd.path(), false);
    assert!(blind.picture.is_none());
    assert!(blind.content.contains("can't see images"));
    let failing = call(&host, "mcp__fake__fail", json!({}), cwd.path(), false);
    assert!(failing.is_error);
    assert!(failing.content.contains("it broke"));
}

#[test]
fn tool_names_are_cleaned_and_the_schema_is_sanitised() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let host = Host::open(vec![server("fake", &[])], options(home.path(), cwd.path()));
    let specs = host.specs();
    let bad = specs
        .iter()
        .find(|s| s.name == "mcp__fake__bad-name")
        .unwrap();
    assert_eq!(bad.parameters["type"], "object");
    assert!(bad.parameters.get("x-unknown").is_none());
    assert!(bad.parameters["properties"]["text"].is_object());
    assert!(bad.description.contains("MCP server fake"));
}

#[test]
fn a_cached_list_avoids_starting_the_server_until_first_use() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let mut s = Server::stdio("lazy", "/nonexistent/server", &[]);
    s.start_secs = 2;
    let tools = vec![ToolDef {
        name: "look".into(),
        description: "d".into(),
        schema: json!({"type": "object"}),
        read_only: true,
    }];
    cache::write(home.path(), &s.hash(), &tools);
    let host = Host::open(vec![s], options(home.path(), cwd.path()));
    assert!(host.take_notes().is_empty());
    assert_eq!(names(&host), ["mcp__lazy__look"]);
    let out = call(&host, "mcp__lazy__look", json!({}), cwd.path(), false);
    assert!(out.is_error);
    assert!(out.content.contains("Couldn't start"), "{}", out.content);
}

#[test]
fn the_first_listing_is_cached_by_server_hash() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let s = server("fake", &[]);
    let hash = s.hash();
    let host = Host::open(vec![s], options(home.path(), cwd.path()));
    drop(host);
    let cached = cache::read(home.path(), &hash).unwrap();
    assert!(cached.iter().any(|t| t.name == "echo" && t.read_only));
}

#[test]
fn registry_serves_mcp_tools_with_their_permission_class() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let host = Host::open(vec![server("fake", &[])], options(home.path(), cwd.path()));
    let registry = Registry::standard().with_source(host.clone(), true);
    assert_eq!(
        registry.get("mcp__fake__echo").unwrap().class(),
        Class::McpRead
    );
    assert_eq!(
        registry.get("mcp__fake__write").unwrap().class(),
        Class::Mcp
    );
    assert!(registry.get("mcp__fake__missing").is_none());
    assert!(registry.specs().iter().any(|s| s.name == "mcp__fake__echo"));
}
