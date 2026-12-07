use super::*;
use serde_json::json;

fn success() -> Value {
    json!({
        "status": "SUCCESS",
        "num_turns": 0,
        "conversation_id": "",
        "usage": {"total_tokens": 0},
        "command": {"name": "usage", "data": {"groups": [
            {"display_name": "Gemini", "buckets": [
                {"window": "5h", "remaining_fraction": 0.75, "reset_time": "1970-01-01T00:03:20Z"},
                {"window": "weekly", "remaining_fraction": 0.5, "reset_time": "2099-01-01T00:00:00Z"},
                {"window": "weekly", "disabled": true, "remaining_fraction": 0.1}
            ]},
            {"name": "Claude", "buckets": [
                {"window": "weekly", "reset_time": "2099-01-01T00:00:00Z"}
            ]}
        ]}}
    })
}

#[test]
fn versions_pick_the_command_form() {
    assert_eq!(parse_version("1.5.13\n"), Some((1, 5, 13)));
    assert_eq!(parse_version("agy version v1.5.22-beta"), Some((1, 5, 22)));
    assert_eq!(parse_version("nothing here"), None);
    assert_eq!(form_for((1, 5, 13)), Ok(Form::Print));
    assert_eq!(form_for((1, 1, 11)), Ok(Form::Print));
    assert_eq!(form_for((1, 5, 22)), Ok(Form::Subcommand));
    assert_eq!(form_for((2, 0, 0)), Ok(Form::Subcommand));
    assert_eq!(form_for((1, 1, 10)), Err(RefreshError::AgyTooOld));
}

#[test]
fn the_print_form_sandboxes_and_logs_into_the_private_folder() {
    let args = Form::Print.args("/p/agy.log");
    assert_eq!(args[..2], ["-p", "/usage"]);
    assert!(args.contains(&"--sandbox".to_string()));
    assert!(args.windows(2).any(|w| w == ["--log-file", "/p/agy.log"]));
    assert_eq!(
        Form::Subcommand.args("x"),
        ["usage", "--output-format", "json"]
    );
}

#[test]
fn error_codes_round_trip_and_are_unique() {
    for error in ALL {
        assert_eq!(RefreshError::from_code(error.code()), Some(error));
    }
    let mut codes: Vec<_> = ALL.iter().map(|e| e.code()).collect();
    codes.sort();
    codes.dedup();
    assert_eq!(codes.len(), ALL.len());
    assert_eq!(RefreshError::from_code("nope"), None);
}

#[test]
fn buckets_become_bars_and_disabled_ones_are_skipped() {
    let usage = parse_cli_usage(&success(), 500.0).unwrap();
    assert_eq!(usage.source.as_deref(), Some("cli"));
    assert_eq!(usage.fetched, 500.0);
    assert_eq!(usage.groups.len(), 2);
    let gemini = &usage.groups[0];
    assert_eq!(gemini.name, "Gemini");
    assert_eq!(gemini.bars.len(), 3 - 1);
    assert_eq!(gemini.bars[0].0, "5h");
    assert_eq!(gemini.bars[0].1.percent, 25.0);
    assert_eq!(gemini.bars[0].1.resets_at, Some(200.0));
    assert_eq!(gemini.bars[1].0, "Week");
    assert_eq!(gemini.bars[1].1.percent, 50.0);
    assert!(!gemini.bars[0].1.projected);
}

#[test]
fn a_bucket_with_a_reset_and_no_fraction_is_used_up() {
    let usage = parse_cli_usage(&success(), 1.0).unwrap();
    assert_eq!(usage.groups[1].name, "Claude");
    assert_eq!(usage.groups[1].bars[0].1.percent, 100.0);
}

#[test]
fn output_that_is_not_usage_is_bad_output() {
    let mut other = success();
    other["command"]["name"] = json!("models");
    assert_eq!(parse_cli_usage(&other, 1.0), Err(RefreshError::BadOutput));
    let mut empty = success();
    empty["command"]["data"]["groups"] = json!([]);
    assert_eq!(parse_cli_usage(&empty, 1.0), Err(RefreshError::BadOutput));
    let mut failed = success();
    failed["status"] = json!("ERROR");
    assert_eq!(parse_cli_usage(&failed, 1.0), Err(RefreshError::BadOutput));
}

#[test]
fn a_started_turn_trips_the_wire() {
    assert!(!tripwire(&success()));
    let mut turns = success();
    turns["num_turns"] = json!(1);
    assert!(tripwire(&turns));
    let mut tokens = success();
    tokens["usage"]["total_tokens"] = json!(12);
    assert!(tripwire(&tokens));
    let mut conversation = success();
    conversation["conversation_id"] = json!("abc");
    assert!(tripwire(&conversation));
    let parts = json!({"usage": {"input_tokens": 3}});
    assert!(tripwire(&parts));
    assert!(!tripwire(&json!({})));
}

#[test]
fn interpret_reads_a_clean_success() {
    let bytes = serde_json::to_vec(&success()).unwrap();
    let usage = interpret(Some(0), &bytes, "", 9.0).unwrap();
    assert_eq!(usage.groups.len(), 2);
}

#[test]
fn interpret_stops_on_a_turn_even_when_the_command_succeeded() {
    let mut turns = success();
    turns["num_turns"] = json!(2);
    let bytes = serde_json::to_vec(&turns).unwrap();
    assert_eq!(
        interpret(Some(0), &bytes, "", 9.0),
        Err(RefreshError::TurnStarted)
    );
}

#[test]
fn exit_two_is_the_api_key_error() {
    assert_eq!(interpret(Some(2), b"", "", 1.0), Err(RefreshError::ApiKey));
    assert_eq!(
        classify_failure(Some(2), "anything", None),
        RefreshError::ApiKey
    );
}

#[test]
fn the_agy_error_line_decides_sign_in() {
    let stderr =
        "AGY_ERROR: {\"status\":\"ERROR\",\"code\":\"authentication failed or timed out\"}\n";
    let stdout =
        json!({"status": "ERROR", "error": "authentication failed or timed out", "num_turns": 0});
    let bytes = serde_json::to_vec(&stdout).unwrap();
    assert_eq!(
        interpret(Some(1), &bytes, stderr, 1.0),
        Err(RefreshError::SignIn)
    );
    assert_eq!(
        classify_failure(Some(1), "Please sign in", None),
        RefreshError::SignIn
    );
}

#[test]
fn eligibility_and_network_failures_are_told_apart() {
    assert_eq!(
        classify_failure(Some(1), "this account is not eligible for usage", None),
        RefreshError::NotEligible
    );
    assert_eq!(
        classify_failure(Some(1), "dial tcp: i/o timeout", None),
        RefreshError::Network
    );
    assert_eq!(
        classify_failure(Some(1), "the dnsmasq thing", None),
        RefreshError::BadOutput,
        "a marker inside a longer word does not count"
    );
    assert_eq!(
        classify_failure(Some(1), "something odd", None),
        RefreshError::BadOutput
    );
}

#[test]
fn a_failure_never_echoes_its_text() {
    let secret = "ya29.SECRET-TOKEN";
    let error = classify_failure(Some(1), &format!("boom {secret}"), None);
    assert!(!format!("{error:?}{}", error.code()).contains(secret));
}

#[test]
fn zero_exit_with_no_json_is_bad_output() {
    assert_eq!(
        interpret(Some(0), b"not json", "", 1.0),
        Err(RefreshError::BadOutput)
    );
    assert_eq!(
        interpret(Some(1), b"", "network is unreachable", 1.0),
        Err(RefreshError::Network)
    );
}

#[test]
fn the_detail_masks_emails_paths_and_long_tokens() {
    let line = "failed for me.x+1@mail.example.com at /Users/sondoan/.gemini/token.json and C:\\Users\\a\\t ~/x token ya29.a0AfH6SMBabcdefghijklmnop=";
    let out = sanitize_detail(line);
    assert_eq!(
        out,
        "failed for <email> at <path> and <path> <path> token <redacted>"
    );
    assert!(!out.contains('@') && !out.contains("Users") && !out.contains("ya29"));
    assert_eq!(
        sanitize_detail("a/b and 12345678901234567890").as_str(),
        "a/b and <redacted>"
    );
}

#[test]
fn the_detail_is_capped() {
    let line = "word ".repeat(100);
    assert_eq!(sanitize_detail(&line).chars().count(), 160);
}

#[test]
fn the_detail_picks_the_matching_line_then_the_first_line() {
    assert_eq!(
        failure_detail("warming up\nthis account is not eligible\nbye\n", b"").as_deref(),
        Some("this account is not eligible")
    );
    assert_eq!(
        failure_detail("\n  first\nsecond\n", b"").as_deref(),
        Some("first")
    );
    assert_eq!(
        failure_detail("", br#"{"error":"quota for a@b.co"}"#).as_deref(),
        Some("quota for <email>")
    );
    assert_eq!(failure_detail("", b""), None);
}

#[test]
fn no_access_token_is_not_an_eligibility_failure() {
    assert_eq!(
        classify_failure(Some(1), "no access token found", None),
        RefreshError::BadOutput
    );
    assert_eq!(
        classify_failure(Some(1), "no access to this feature", None),
        RefreshError::NotEligible
    );
    assert_eq!(
        classify_failure(Some(1), "The user does not have access", None),
        RefreshError::NotEligible
    );
}
