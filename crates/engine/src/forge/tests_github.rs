use super::{default_over_runner, over_runner, Forge, ForgeError, ForgeErrorKind, RepoId};
use crate::machines::runner::{CommandResult, ScriptedRunner, TIMED_OUT};
use crate::machines::shell;

const CLI: &str = "/usr/bin/gh";

fn repo() -> RepoId {
    RepoId::from_slug("acme/app").expect("slug")
}

fn argvs(runner: &ScriptedRunner) -> Vec<Vec<String>> {
    runner.calls().into_iter().map(|c| c.argv).collect()
}

fn has(word: &'static str) -> impl Fn(&[String]) -> bool + Send + Sync + 'static {
    move |argv: &[String]| argv.iter().any(|a| a == word)
}

#[test]
fn issue_writes_keep_the_argv_the_merge_used() {
    let runner = ScriptedRunner::new();
    let forge = over_runner(&runner, CLI, 60);
    forge
        .comment_issue(&repo(), 7, "a; touch x, --help")
        .expect("comment");
    forge
        .relabel_issue(&repo(), 7, &["sd:needs-you"], &["sd:ready"])
        .expect("relabel");
    forge
        .close_issue(&repo(), 7, "notchling: merged in abc")
        .expect("close");
    forge
        .relabel_issue(&repo(), 7, &[], &["sd:ready"])
        .expect("unlabel");
    assert_eq!(
        argvs(&runner),
        [
            vec![
                CLI,
                "issue",
                "comment",
                "7",
                "-R",
                "acme/app",
                "--body",
                "a; touch x, --help"
            ],
            vec![
                CLI,
                "issue",
                "edit",
                "7",
                "-R",
                "acme/app",
                "--remove-label",
                "sd:ready",
                "--add-label",
                "sd:needs-you",
            ],
            vec![
                CLI,
                "issue",
                "close",
                "7",
                "-R",
                "acme/app",
                "--comment",
                "notchling: merged in abc"
            ],
            vec![
                CLI,
                "issue",
                "edit",
                "7",
                "-R",
                "acme/app",
                "--remove-label",
                "sd:ready"
            ],
        ]
    );
}

#[test]
fn issue_lists_ask_for_one_label_and_decode_the_reply() {
    let runner = ScriptedRunner::new();
    runner.on(
        has("list"),
        CommandResult::ok(
            r#"[{"number":3,"title":"Three","labels":[{"name":"sd:stuck"}],"comments":[]}]"#,
        ),
    );
    let forge = over_runner(&runner, CLI, 30);
    let issues = forge.issues_with_label(&repo(), "sd:stuck").expect("list");
    assert_eq!(issues.len(), 1);
    assert_eq!((issues[0].number, issues[0].title.as_str()), (3, "Three"));
    assert_eq!(issues[0].labels, ["sd:stuck"]);
    assert_eq!(
        argvs(&runner)[0],
        [
            CLI,
            "issue",
            "list",
            "-R",
            "acme/app",
            "--label",
            "sd:stuck",
            "--json",
            "number,title,labels,comments",
            "--limit",
            "100"
        ]
    );
}

#[test]
fn a_failed_call_comes_back_as_a_forge_error() {
    let runner = ScriptedRunner::new();
    runner.on(
        has("comment"),
        CommandResult::new(1, "", "HTTP 404: Not Found"),
    );
    runner.on(has("close"), CommandResult::new(TIMED_OUT, "", ""));
    runner.on(has("edit"), CommandResult::new(4, "", "gh auth login"));
    let forge = over_runner(&runner, CLI, 60);
    assert_eq!(
        forge.comment_issue(&repo(), 7, "hi"),
        Err(ForgeError::not_found("HTTP 404: Not Found"))
    );
    assert_eq!(
        forge.close_issue(&repo(), 7, "done"),
        Err(ForgeError::unavailable("timed out"))
    );
    let denied = forge
        .relabel_issue(&repo(), 7, &[], &["sd:ready"])
        .expect_err("denied");
    assert_eq!(denied.kind, ForgeErrorKind::Denied);
}

#[test]
fn the_repo_api_url_is_the_one_the_nightly_check_read() {
    assert_eq!(
        super::github::repo_api_url("acme/app", ""),
        "https://api.github.com/repos/acme/app"
    );
    assert_eq!(
        super::github::repo_api_url("acme/app", "/git/ref/heads/main"),
        "https://api.github.com/repos/acme/app/git/ref/heads/main"
    );
}

#[test]
fn the_default_forge_finds_its_cli_like_every_other_tool() {
    let runner = ScriptedRunner::new();
    let forge = default_over_runner(&runner, 30);
    forge.comment_issue(&repo(), 1, "x").expect("comment");
    assert_eq!(argvs(&runner)[0][0], shell::tool_path("gh"));
}
