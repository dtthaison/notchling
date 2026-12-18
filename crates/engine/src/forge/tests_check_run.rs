use super::{over_runner, CheckRun, Conclusion, FakeForge, Forge, ForgeCall, RepoId};
use crate::machines::runner::ScriptedRunner;

const CLI: &str = "/usr/bin/gh";

fn repo() -> RepoId {
    RepoId::from_slug("acme/app").expect("slug")
}

fn run(details_url: &str) -> CheckRun {
    CheckRun {
        name: "repro".to_string(),
        head_sha: "abc123".to_string(),
        conclusion: Conclusion::Failure,
        title: "Not reproduced".to_string(),
        summary: "#7: no failing test".to_string(),
        details_url: details_url.to_string(),
    }
}

#[test]
fn cli_forge_posts_a_completed_check_run_through_the_api() {
    let runner = ScriptedRunner::new();
    let forge = over_runner(&runner, CLI, 60);
    forge
        .post_check_run(&repo(), &run("https://github.com/acme/app/issues/7"))
        .expect("posted");
    let argv: Vec<String> = runner
        .calls()
        .into_iter()
        .map(|c| c.argv)
        .next()
        .unwrap();
    assert_eq!(
        argv,
        [
            CLI,
            "api",
            "-X",
            "POST",
            "repos/acme/app/check-runs",
            "-f",
            "name=repro",
            "-f",
            "head_sha=abc123",
            "-f",
            "status=completed",
            "-f",
            "conclusion=failure",
            "-f",
            "output[title]=Not reproduced",
            "-f",
            "output[summary]=#7: no failing test",
            "-f",
            "details_url=https://github.com/acme/app/issues/7",
        ]
    );
}

#[test]
fn a_details_link_that_is_not_https_is_left_out() {
    let words = run("javascript:alert(1)").api_words("acme/app");
    assert!(!words.iter().any(|w| w.starts_with("details_url=")));
}

#[test]
fn the_fake_forge_records_check_runs() {
    let forge = FakeForge::new();
    forge.post_check_run(&repo(), &run("")).expect("posted");
    assert_eq!(forge.check_runs(), vec![("acme/app".to_string(), run(""))]);
    assert_eq!(forge.calls()[0].op(), "post_check_run");
    assert!(matches!(forge.calls()[0], ForgeCall::CheckRun { .. }));
}
