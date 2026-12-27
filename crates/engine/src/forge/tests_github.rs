use super::{default_over_runner, over_runner, Forge, ForgeError, ForgeErrorKind, RepoId};
use crate::code_host::HostRules;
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
fn cli_forge_issue_writes_build_these_gh_argvs() {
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
fn every_gh_call_runs_without_gh_host() {
    let runner = ScriptedRunner::new();
    let forge = over_runner(&runner, CLI, 30);
    forge.issues_with_label(&repo(), "sd:ready").expect("list");
    forge.comment_issue(&repo(), 7, "hi").expect("comment");
    forge
        .relabel_issue(&repo(), 7, &["sd:needs-you"], &[])
        .expect("relabel");
    forge.close_issue(&repo(), 7, "done").expect("close");
    let calls = runner.calls();
    assert_eq!(calls.len(), 4);
    for call in calls {
        assert_eq!(call.env_remove, ["GH_HOST"], "{:?}", call.argv);
        assert!(call.env.iter().all(|(k, _)| k != "GH_HOST"));
    }
}

#[test]
fn a_repo_on_another_host_is_refused_before_gh_runs() {
    let runner = ScriptedRunner::new();
    let forge = over_runner(&runner, CLI, 30);
    let rules = HostRules {
        github: vec!["git.corp.example".into()],
    };
    for repo in [
        RepoId::parse("https://acme.ghe.com/team/app.git").expect("enterprise"),
        RepoId::parse_with("git@git.corp.example:acme/app.git", &rules).expect("configured"),
    ] {
        let refused = [
            forge.issues_with_label(&repo, "sd:ready").map(|_| ()),
            forge.comment_issue(&repo, 7, "hi"),
            forge.relabel_issue(&repo, 7, &["sd:needs-you"], &["sd:ready"]),
            forge.close_issue(&repo, 7, "done"),
        ];
        for error in refused {
            let error = error.expect_err("refused");
            assert_eq!(error.kind, ForgeErrorKind::Invalid);
            assert!(error.message.contains(repo.host()), "{}", error.message);
        }
    }
    assert!(runner.calls().is_empty(), "{:?}", runner.calls());
}

#[test]
fn a_deploy_key_alias_repo_is_served() {
    let runner = ScriptedRunner::new();
    let forge = over_runner(&runner, CLI, 30);
    let repo = RepoId::parse("git@github-agents-acme-app:acme/app.git").expect("alias");
    forge.comment_issue(&repo, 7, "hi").expect("comment");
    assert_eq!(argvs(&runner)[0][5], "acme/app");
}

#[test]
fn repo_api_url_builds_the_rest_address_of_a_repo() {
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

#[test]
fn cli_forge_pull_writes_build_these_gh_argvs_quietly_without_gh_host() {
    let runner = std::sync::Arc::new(ScriptedRunner::new());
    let forge = super::github::CliForge::shared(runner.clone(), CLI, 120).quiet();
    forge.approve_pull(&repo(), 7).expect("approve");
    forge
        .merge_pull(&repo(), 7, "abc", true)
        .expect("auto merge");
    forge.merge_pull(&repo(), 7, "abc", false).expect("merge");
    assert_eq!(
        argvs(&runner),
        [
            vec![CLI, "pr", "review", "7", "--approve", "--repo", "acme/app"],
            vec![
                CLI,
                "pr",
                "merge",
                "7",
                "--squash",
                "--delete-branch",
                "--match-head-commit",
                "abc",
                "--auto",
                "--repo",
                "acme/app"
            ],
            vec![
                CLI,
                "pr",
                "merge",
                "7",
                "--squash",
                "--delete-branch",
                "--match-head-commit",
                "abc",
                "--repo",
                "acme/app"
            ],
        ]
    );
    for call in runner.calls() {
        assert_eq!(call.env_remove, ["GH_HOST"]);
        let names: Vec<&str> = call.env.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            names,
            ["GH_PROMPT_DISABLED", "GH_NO_UPDATE_NOTIFIER", "NO_COLOR"]
        );
    }
}

#[test]
fn a_failed_merge_carries_what_gh_said() {
    let runner = std::sync::Arc::new(ScriptedRunner::new());
    runner.on(
        has("--auto"),
        CommandResult::new(1, "", "Auto merge is not allowed for this repository"),
    );
    let forge = super::github::CliForge::shared(runner.clone(), CLI, 120);
    let error = forge
        .merge_pull(&repo(), 7, "abc", true)
        .expect_err("refused");
    assert!(error.message.contains("Auto merge is not allowed"));
    forge
        .merge_pull(&repo(), 7, "abc", false)
        .expect("plain merge");
}

#[test]
fn a_missing_cli_says_gh_not_found() {
    let runner = ScriptedRunner::new();
    runner.on(
        has("review"),
        CommandResult::new(
            crate::machines::runner::NOT_FOUND,
            "",
            "No such file or directory (os error 2)",
        ),
    );
    let forge = over_runner(&runner, CLI, 60);
    let error = forge.approve_pull(&repo(), 7).expect_err("missing");
    assert_eq!(error.kind, ForgeErrorKind::Unavailable);
    assert_eq!(error.message, "gh not found");
}

#[test]
fn pull_url_builds_the_web_address_of_a_pull() {
    assert_eq!(
        super::github::pull_url("acme/app", 7),
        "https://github.com/acme/app/pull/7"
    );
}
