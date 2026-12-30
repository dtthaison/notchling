use super::model::{MAX_DIFF, MAX_REVIEW_DIFF};
use super::*;
use notchling_engine::machines::runner::{Call, Channel, CommandResult, Runner};
use std::sync::Arc;

fn repo() -> Repo {
    Repo::parse("octo/hello").unwrap()
}

struct Streaming {
    body: String,
}

impl Runner for Streaming {
    fn run(&self, call: &Call) -> CommandResult {
        let mut reply = String::from("HTTP/2.0 200 OK\r\nX-Ratelimit-Remaining: 4000\r\n\r\n");
        reply.push_str(&self.body);
        match &call.on_output {
            Some(sink) => {
                sink(Channel::Stderr, "noise");
                for chunk in reply.as_bytes().chunks(65_536) {
                    sink(Channel::Stdout, &String::from_utf8_lossy(chunk));
                }
                CommandResult::ok("[earlier output cut]\nonly the tail")
            }
            None => CommandResult::ok(&reply),
        }
    }
}

fn cli(bytes: usize) -> GhCli {
    Api::new(GhTransport::with_folders(
        Arc::new(Streaming {
            body: "a".repeat(bytes),
        }),
        &["/nl-fixture/no-such-tools"],
    ))
}

#[test]
fn the_reviewers_diff_is_read_past_the_runners_output_limit() {
    let diff = cli(2_500_000)
        .review_diff(&repo(), 7)
        .unwrap()
        .fresh()
        .unwrap();
    assert!(!diff.truncated);
    assert_eq!(diff.text.expose().len(), 2_500_000);
}

#[test]
fn the_reviewers_diff_is_cut_at_its_own_limit() {
    let diff = cli(MAX_REVIEW_DIFF + 500_000)
        .review_diff(&repo(), 7)
        .unwrap()
        .fresh()
        .unwrap();
    assert!(diff.truncated);
    assert_eq!(diff.text.expose().len(), MAX_REVIEW_DIFF);
}

#[test]
fn other_callers_keep_the_smaller_limit() {
    let diff = cli(MAX_DIFF + 1)
        .pull_diff(&repo(), 7, None)
        .unwrap()
        .fresh()
        .unwrap();
    assert!(diff.truncated);
    assert_eq!(diff.text.expose().len(), MAX_DIFF);
}
