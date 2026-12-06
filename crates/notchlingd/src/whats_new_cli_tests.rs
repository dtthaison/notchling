use notchling_engine::whatsnew::{self, Group, Kind, Release};
use serde_json::Value;

use crate::contract;
use crate::whats_new_cli::{parse, render, run_to, Args, USAGE};

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn run_words(list: &[&str]) -> (i32, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run_to(&words(list), &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

fn known() -> String {
    whatsnew::builtin()[0].version.clone()
}

fn release(version: &str) -> Release {
    Release {
        version: version.to_string(),
        date: "2026-12-05".to_string(),
        groups: vec![Group {
            kind: Kind::Added,
            items: vec![format!("Thing in `{version}`.")],
        }],
    }
}

fn two() -> Vec<Release> {
    vec![release("2.4.0"), release("2.3.0")]
}

#[test]
fn no_words_means_this_builds_notes() {
    assert_eq!(
        parse(&words(&[])),
        Ok(Args {
            version: None,
            all: false,
            json: false
        })
    );
}

#[test]
fn a_version_all_and_json_are_read() {
    let args = parse(&words(&["2.4.0", "--json"])).unwrap();
    assert_eq!(args.version.as_deref(), Some("2.4.0"));
    assert!(args.json && !args.all);
    let args = parse(&words(&["v2.4.0"])).unwrap();
    assert_eq!(args.version.as_deref(), Some("v2.4.0"));
    let args = parse(&words(&["--all", "--json"])).unwrap();
    assert!(args.all && args.json && args.version.is_none());
}

#[test]
fn bad_flags_extra_words_and_all_with_a_version_get_the_usage() {
    for bad in [
        vec!["--nope"],
        vec!["-x"],
        vec!["2.4.0", "2.3.0"],
        vec!["--all", "2.4.0"],
        vec!["--help"],
        vec!["-h"],
    ] {
        let e = parse(&words(&bad)).unwrap_err();
        assert!(e.contains(USAGE), "{bad:?}: {e}");
    }
}

#[test]
fn text_for_a_named_version_is_its_block() {
    let args = parse(&words(&["v2.3.0"])).unwrap();
    let text = render(&args, &two(), "2.4.0").unwrap();
    assert_eq!(text, whatsnew::text(&release("2.3.0")));
    assert!(text.starts_with("Notchling 2.3.0 (2026-12-05)\n\nNew\n- Thing in 2.3.0.\n"));
}

#[test]
fn text_without_a_version_is_the_current_builds_block() {
    let text = render(&parse(&words(&[])).unwrap(), &two(), "2.3.0").unwrap();
    assert!(text.starts_with("Notchling 2.3.0 ("));
}

#[test]
fn all_text_is_every_block_separated_by_a_blank_line() {
    let args = parse(&words(&["--all"])).unwrap();
    let text = render(&args, &two(), "2.4.0").unwrap();
    assert_eq!(
        text,
        format!(
            "{}\n{}",
            whatsnew::text(&release("2.4.0")),
            whatsnew::text(&release("2.3.0"))
        )
    );
}

#[test]
fn json_for_one_release_adds_the_current_version() {
    let args = parse(&words(&["2.3.0", "--json"])).unwrap();
    let value: Value = serde_json::from_str(&render(&args, &two(), "2.4.0").unwrap()).unwrap();
    assert_eq!(value["version"], "2.3.0");
    assert_eq!(value["current"], "2.4.0");
    assert_eq!(value["groups"][0]["kind"], "added");
    assert_eq!(value["groups"][0]["items"][0], "Thing in 2.3.0.");
}

#[test]
fn json_all_lists_every_release_newest_first() {
    let args = parse(&words(&["--all", "--json"])).unwrap();
    let value: Value = serde_json::from_str(&render(&args, &two(), "2.4.0").unwrap()).unwrap();
    assert_eq!(value["current"], "2.4.0");
    let versions: Vec<&str> = value["releases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["version"].as_str().unwrap())
        .collect();
    assert_eq!(versions, ["2.4.0", "2.3.0"]);
}

#[test]
fn an_unknown_version_fails_with_exit_1_and_a_clear_message() {
    let args = parse(&words(&["9.9.9"])).unwrap();
    let failure = render(&args, &two(), "2.4.0").unwrap_err();
    assert_eq!(failure.exit, contract::FAILED);
    assert!(failure.message.contains("9.9.9"));
    assert!(failure.message.contains("--all"));
}

#[test]
fn no_notes_at_all_fails() {
    let failure = render(&parse(&words(&[])).unwrap(), &[], "2.4.0").unwrap_err();
    assert_eq!(failure.exit, contract::FAILED);
}

#[test]
fn run_prints_the_built_in_notes_of_a_known_version() {
    let version = known();
    let (code, out, err) = run_words(&[&version]);
    assert_eq!(code, 0, "{err}");
    assert!(out.starts_with(&format!("Notchling {version} (")), "{out}");
    assert!(!out.contains('`'));
    assert!(err.is_empty());
}

#[test]
fn run_prints_json_for_a_known_version() {
    let version = known();
    let (code, out, _) = run_words(&[&format!("v{version}"), "--json"]);
    assert_eq!(code, 0);
    let value: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value["version"], version.as_str());
    assert_eq!(value["current"], env!("CARGO_PKG_VERSION"));
    assert!(value["groups"].as_array().is_some_and(|g| !g.is_empty()));
}

#[test]
fn run_all_json_lists_the_whole_changelog() {
    let (code, out, _) = run_words(&["--all", "--json"]);
    assert_eq!(code, 0);
    let value: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        value["releases"].as_array().unwrap().len(),
        whatsnew::builtin().len()
    );
}

#[test]
fn run_with_no_words_shows_a_release() {
    let (code, out, _) = run_words(&[]);
    assert_eq!(code, 0);
    assert!(out.starts_with("Notchling "));
}

#[test]
fn run_with_an_unknown_version_fails_with_exit_1() {
    let (code, out, err) = run_words(&["0.0.1"]);
    assert_eq!(code, 1);
    assert!(out.is_empty());
    assert!(err.contains("0.0.1"), "{err}");
}

#[test]
fn run_with_an_unknown_version_and_json_prints_a_json_failure() {
    let (code, out, err) = run_words(&["0.0.1", "--json"]);
    assert_eq!(code, 1);
    assert!(err.is_empty());
    let value: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value["error"]["exit"], 1);
    assert_eq!(value["error"]["code"], "failed");
    assert!(value["error"]["message"]
        .as_str()
        .unwrap()
        .contains("0.0.1"));
}

#[test]
fn run_with_a_bad_flag_exits_2() {
    let (code, out, err) = run_words(&["--nope"]);
    assert_eq!(code, 2);
    assert!(out.is_empty());
    assert!(err.contains(USAGE), "{err}");
    let (code, out, _) = run_words(&["--nope", "--json"]);
    assert_eq!(code, 2);
    let value: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value["error"]["code"], "usage");
}
