use super::*;
use notchling_agent::endpoint_keys::KeyAt;
use notchling_local_api::ApiError;
use std::io;

fn needs(entries: &[&str], spare: Option<&str>) -> Needs {
    let key = |entry: &&str| KeyAt {
        entry: entry.to_string(),
        var: format!("{}_TOKEN", entry.to_uppercase()),
        url: None,
    };
    Needs {
        endpoint: "local".into(),
        keys: entries.iter().map(key).collect(),
        spare: spare.map(str::to_string),
        terminal: false,
        unsandboxed: false,
        timeout: None,
    }
}

fn asked(needs: Needs, stop: impl Fn() -> ClientError) -> (Vec<Vec<String>>, bool) {
    let mut seen = Vec::new();
    let answer = with_fallback(needs, |needs| {
        seen.push(needs.keys.iter().map(|key| key.entry.clone()).collect());
        Err(stop_of(stop()))
    });
    (seen, answer.is_none())
}

fn refused(code: ErrorCode, reason: &str) -> ClientError {
    ClientError::Api(ApiError::new(code, "No.".to_string()).with_reason(reason))
}

#[test]
fn a_refused_reviewers_key_is_left_out_the_second_time() {
    let gone = || refused(ErrorCode::BadRequest, "not_found");
    let (seen, runs_here) = asked(needs(&["own", "spare"], Some("spare")), gone);
    assert_eq!(seen, [vec!["own", "spare"], vec!["own"]]);
    assert!(!runs_here);
    let (seen, runs_here) = asked(needs(&["spare"], Some("spare")), gone);
    assert_eq!(seen.len(), 1);
    assert!(runs_here);
    let (seen, runs_here) = asked(needs(&["own"], None), gone);
    assert_eq!((seen.len(), runs_here), (1, false));
}

#[test]
fn a_prompt_that_may_have_run_never_runs_again() {
    let lost: [fn() -> ClientError; 4] = [
        || refused(ErrorCode::Internal, "internal"),
        || ClientError::Closed,
        || ClientError::Timeout,
        || ClientError::Io(io::ErrorKind::ConnectionReset.into()),
    ];
    for stop in lost {
        let (seen, runs_here) = asked(needs(&["spare"], Some("spare")), stop);
        assert_eq!((seen.len(), runs_here), (1, false), "{:?}", stop());
    }
    let denied = || refused(ErrorCode::Forbidden, "denied");
    let (seen, runs_here) = asked(needs(&["own", "spare"], Some("spare")), denied);
    assert_eq!((seen.len(), runs_here), (1, false), "the user said no");
}
