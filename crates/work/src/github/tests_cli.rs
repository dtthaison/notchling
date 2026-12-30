use super::*;
use notchling_engine::machines::runner::{
    argv, CommandResult, Recorded, ScriptedRunner, NOT_FOUND, TIMED_OUT,
};
use std::sync::Arc;
use std::time::Duration;

const PULLS: &str = include_str!("../../tests/fixtures/github/pulls.json");

fn repo() -> Repo {
    Repo::parse("octo/hello").unwrap()
}

fn cli(runner: &Arc<ScriptedRunner>) -> GhCli {
    Api::new(
        GhTransport::with_folders(runner.clone(), &["/nl-fixture/no-such-tools"])
            .timeout(Duration::from_secs(5)),
    )
}

fn output(status_line: &str, headers: &str, body: &str) -> String {
    let mut head = status_line.to_string();
    for line in headers.lines() {
        head.push_str("\r\n");
        head.push_str(line);
    }
    format!("{head}\r\n\r\n{body}")
}

fn first(runner: &ScriptedRunner) -> Recorded {
    runner.calls().remove(0)
}

#[test]
fn the_command_is_a_read_only_get_of_the_gh_in_a_tool_folder() {
    let runner = Arc::new(ScriptedRunner::new());
    let body = output(
        "HTTP/2.0 200 OK",
        "Etag: W/\"e1\"\nX-Ratelimit-Remaining: 4000",
        PULLS,
    );
    runner.on(|_| true, CommandResult::ok(&body));
    let page = cli(&runner).open_pulls(&repo(), None).unwrap();
    assert_eq!(page.etag().map(Etag::as_str), Some("W/\"e1\""));
    assert_eq!(page.fresh().unwrap().len(), 3);
    let call = first(&runner);
    assert_eq!(call.argv[..3], argv(&["/usr/bin/gh", "api", "-i"])[..]);
    let text = call.text();
    assert!(text.contains("--method GET"));
    assert!(text.contains("-f state=open"));
    assert!(text.ends_with("repos/octo/hello/pulls"));
    assert!(!text.contains("POST") && !text.contains("PATCH") && !text.contains("DELETE"));
    assert!(!text.contains("If-None-Match"));
    assert!(call
        .env
        .iter()
        .any(|(k, v)| k == "GH_PROMPT_DISABLED" && v == "1"));
}

#[test]
fn an_etag_is_sent_as_if_none_match() {
    let runner = Arc::new(ScriptedRunner::new());
    runner.on(
        |_| true,
        CommandResult::new(
            1,
            &output("HTTP/2.0 304 Not Modified", "Etag: W/\"e1\"", ""),
            "gh: HTTP 304",
        ),
    );
    let etag = Etag::new("W/\"e1\"").unwrap();
    let page = cli(&runner).open_pulls(&repo(), Some(&etag)).unwrap();
    assert!(page.is_not_modified());
    assert!(first(&runner).text().contains("-H If-None-Match: W/\"e1\""));
}

#[test]
fn a_diff_asks_for_the_diff_media_type() {
    let runner = Arc::new(ScriptedRunner::new());
    runner.on(
        |_| true,
        CommandResult::ok(&output("HTTP/2.0 200 OK", "", "diff --git a/x b/x\n+y\n")),
    );
    let diff = cli(&runner)
        .pull_diff(&repo(), 12, None)
        .unwrap()
        .fresh()
        .unwrap();
    assert!(diff.text.expose().starts_with("diff --git"));
    assert!(first(&runner)
        .text()
        .contains("Accept: application/vnd.github.diff"));
}

#[test]
fn a_failing_status_still_reads_the_headers() {
    let runner = Arc::new(ScriptedRunner::new());
    runner.on(
        |_| true,
        CommandResult::new(
            1,
            &output(
                "HTTP/2.0 403 Forbidden",
                "Retry-After: 30",
                "{\"message\":\"slow down\"}",
            ),
            "gh: slow down (HTTP 403)",
        ),
    );
    match cli(&runner).issue(&repo(), 1, None) {
        Err(Error::RateLimited(backoff)) => assert!(backoff.not_before >= 30),
        other => panic!("expected a rate limit, got {other:?}"),
    }
}

#[test]
fn process_failures_become_errors() {
    let runner = Arc::new(ScriptedRunner::new());
    runner.on(|_| true, CommandResult::new(TIMED_OUT, "", ""));
    assert_eq!(cli(&runner).issue(&repo(), 1, None), Err(Error::Timeout));
    let runner = Arc::new(ScriptedRunner::new());
    runner.on(|_| true, CommandResult::new(NOT_FOUND, "", "no gh"));
    assert_eq!(
        cli(&runner).issue(&repo(), 1, None),
        Err(Error::Unavailable(GH_NOT_FOUND))
    );
    let runner = Arc::new(ScriptedRunner::new());
    runner.on(
        |_| true,
        CommandResult::new(
            4,
            "",
            "gh: To get started with GitHub CLI, please run: gh auth login",
        ),
    );
    assert_eq!(
        cli(&runner).issue(&repo(), 1, None),
        Err(Error::Unavailable(GH_SIGNED_OUT))
    );
    let runner = Arc::new(ScriptedRunner::new());
    runner.on(|_| true, CommandResult::new(1, "", "gh: something else"));
    assert_eq!(
        cli(&runner).issue(&repo(), 1, None),
        Err(Error::Unavailable("no reply from gh"))
    );
}

#[test]
fn a_repository_name_cannot_inject_a_flag_or_a_path() {
    for bad in [
        "", "owner", "-x/y", "a/b/c", "a/..", "a/b c", "a/b;ls", "a b/c", "../x", "a/b\n",
    ] {
        assert!(Repo::parse(bad).is_err(), "{bad:?}");
    }
    let runner = Arc::new(ScriptedRunner::new());
    assert!(Repo::parse("octo/hello.git-x_y").is_ok());
    assert!(runner.calls().is_empty());
}

#[test]
fn a_hostile_path_is_refused_by_the_transport() {
    let runner = Arc::new(ScriptedRunner::new());
    let transport = GhTransport::with_runner(runner.clone());
    let request = Request::new("--hostname".into(), http::JSON);
    assert_eq!(transport.get(&request), Err(Error::Invalid("path")));
    let request = Request::new("/user".into(), http::JSON);
    assert_eq!(transport.get(&request), Err(Error::Invalid("path")));
    assert!(runner.calls().is_empty());
}

#[test]
fn gh_is_found_in_the_first_tool_folder_that_holds_it_not_on_the_path() {
    let dir = std::env::temp_dir().join(format!("nl-gh-folder-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("gh"), "").unwrap();
    let folder = dir.to_string_lossy().to_string();
    let runner = Arc::new(ScriptedRunner::new());
    runner.on(
        |_| true,
        CommandResult::ok(&output("HTTP/2.0 200 OK", "", PULLS)),
    );
    let api = Api::new(GhTransport::with_folders(
        runner.clone(),
        &[folder.as_str()],
    ));
    api.open_pulls(&repo(), None).unwrap();
    assert_eq!(first(&runner).argv[0], format!("{folder}/gh"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_gh_installed_after_the_start_is_found_on_the_next_call() {
    let dir = std::env::temp_dir().join(format!("nl-gh-late-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let folder = dir.to_string_lossy().into_owned();
    let runner = Arc::new(ScriptedRunner::new());
    let transport = GhTransport::with_folders(runner, &[folder.as_str()]);
    let request = Request::new("repos/o/r/pulls".into(), "application/json");
    assert_eq!(transport.argv(&request)[0], "/usr/bin/gh");
    std::fs::write(dir.join("gh"), "").unwrap();
    assert_eq!(transport.argv(&request)[0], format!("{folder}/gh"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_edit_history_is_the_one_post_and_its_query_is_the_constant() {
    let runner = Arc::new(ScriptedRunner::new());
    let body = output("HTTP/2.0 200 OK", "", r#"{"data":null}"#);
    runner.on(|_| true, CommandResult::ok(&body));
    let request = GraphQl::issue_edits("octo", "hello", 7);
    let reply = cli(&runner).transport().graphql(&request).unwrap();
    assert_eq!(reply.status, 200);
    let call = first(&runner);
    let text = call.text();
    assert!(text.contains("api graphql"));
    assert!(text.contains("--method POST"));
    assert!(text.contains(&format!("query={ISSUE_EDITS_QUERY}")));
    assert!(text.contains("-f owner=octo"));
    assert!(text.contains("-f name=hello"));
    assert!(text.contains("-F number=7"));
    assert!(!text.contains("mutation"));
}

#[test]
fn a_query_that_is_not_the_constant_never_reaches_gh() {
    let runner = Arc::new(ScriptedRunner::new());
    runner.on(|_| true, CommandResult::ok("HTTP/2.0 200 OK\r\n\r\n{}"));
    let mut request = GraphQl::issue_edits("octo", "hello", 7);
    request.query = "mutation{addLabelsToLabelable}";
    assert!(!request.read_only());
    let err = cli(&runner).transport().graphql(&request).unwrap_err();
    assert!(matches!(err, Error::Invalid(_)));
    assert!(runner.calls().is_empty());
}

#[test]
fn the_edit_history_query_has_no_write_in_it() {
    let query = ISSUE_EDITS_QUERY.to_ascii_lowercase();
    assert!(query.starts_with("query"));
    assert!(!query.contains("mutation") && !query.contains("subscription"));
    assert!(GraphQl::issue_edits("o", "r", 1).read_only());
}

#[test]
fn a_rules_lookup_sends_the_base_ref_once_encoded_by_gh() {
    let runner = Arc::new(ScriptedRunner::new());
    runner.on(
        |_| true,
        CommandResult::ok(&output("HTTP/2.0 200 OK", "", "rules")),
    );
    let found = cli(&runner)
        .file_at(&repo(), "docs/AGENTS.md", "release/1.0")
        .unwrap();
    assert_eq!(found.as_deref(), Some("rules"));
    let text = first(&runner).text();
    assert!(text.contains("-f ref=release/1.0"), "{text}");
    assert!(!text.contains("%2F"), "{text}");
    assert!(text.ends_with("repos/octo/hello/contents/docs/AGENTS.md"));
}

#[test]
fn a_diff_that_broke_off_is_an_error_and_never_a_whole_diff() {
    let runner = Arc::new(ScriptedRunner::new());
    let half = output("HTTP/2.0 200 OK", "", "diff --git a/x b/x\n+y\n");
    runner.on(|_| true, CommandResult::new(1, &half, "gh: unexpected EOF"));
    let api = cli(&runner);
    assert!(api.review_diff(&repo(), 12).is_err());
    assert!(api.pull_diff(&repo(), 12, None).is_err());
    let request = Request::new(repo().path("pulls/12"), http::DIFF);
    assert!(api.transport().get_as(&request, Some("token")).is_err());
}

#[test]
fn a_failing_exit_still_reads_a_diffs_status_and_a_querys_answer() {
    let runner = Arc::new(ScriptedRunner::new());
    let refused = output("HTTP/2.0 406 Not Acceptable", "", "{}");
    runner.on(
        |_| true,
        CommandResult::new(1, &refused, "gh: too large (HTTP 406)"),
    );
    assert_eq!(
        cli(&runner).review_diff(&repo(), 12).map(drop),
        Err(Error::Status(406))
    );
    let runner = Arc::new(ScriptedRunner::new());
    let partly = output("HTTP/2.0 200 OK", "", r#"{"data":null,"errors":[{}]}"#);
    runner.on(
        |_| true,
        CommandResult::new(1, &partly, "gh: GraphQL error"),
    );
    let request = GraphQl::issue_edits("octo", "hello", 7);
    let reply = cli(&runner).transport().graphql(&request).unwrap();
    assert_eq!(reply.status, 200);
}
