use super::*;
use notchling_engine::checks::config::load_from;
use notchling_engine::checks::files::Probe;
use notchling_engine::delivery::from_checks::{self, Inputs};

const FOLDER: &str = "/work/app";

fn loaded(ci: &str) -> Loaded {
    let text = format!(
        r#"{{"version":1,"sets":{{"fast":{{"steps":[{{"id":"t","run":["cargo","test"]}}]}},"full":{{"extends":"fast","steps":[{{"id":"c","run":["cargo","clippy"]}}]}}}},"ci":{ci}}}"#
    );
    load_from(Some(text.into_bytes()), &|_| Probe::Missing)
}

fn hash_of(loaded: &Loaded, set: &str) -> String {
    loaded
        .sets
        .iter()
        .find_map(|s| match s {
            Ok((resolved, hash)) if resolved.name == set => Some(hash.clone()),
            _ => None,
        })
        .unwrap()
}

fn approve(loaded: &Loaded, sets: &[&str]) -> Vec<Approval> {
    sets.iter()
        .map(|set| Approval {
            project: FOLDER.to_string(),
            set: set.to_string(),
            hash: hash_of(loaded, set),
            by: "maintainer".to_string(),
            at: "2026-12-17".to_string(),
            from: None,
        })
        .collect()
}

const CI: &str =
    r#"{"pr":{"fast":["guard"]},"train":{"full":["rust-test"]},"repro":{"fast":"repro"}}"#;

fn resolved_for(loaded: &Loaded, approvals: &[Approval]) -> Resolved {
    from_checks::resolve(&Inputs {
        folder: Some(FOLDER),
        missing: None,
        checks: Some(loaded),
        approvals,
    })
}

fn row<'a>(reply: &'a Value, role: &str) -> &'a Value {
    reply["roles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["role"] == role)
        .unwrap()
}

#[test]
fn lists_each_role_with_its_set_state_and_use() {
    let loaded = loaded(CI);
    let approvals = approve(&loaded, &["fast"]);
    let resolved = resolved_for(&loaded, &approvals);
    let found = Ok(FOLDER.to_string());
    let delivery = Delivery {
        repo: "owner/app",
        found: &found,
        resolved: &resolved,
    };
    let reply = reply(FOLDER, &loaded, &approvals, Some(&delivery));
    assert_eq!(reply["repo"], "owner/app");
    let pr = row(&reply, "pr");
    assert_eq!(pr["set"], "fast");
    assert_eq!(pr["names"], json!(["guard"]));
    assert_eq!(pr["state"], "approved");
    assert_eq!(pr["delivery"], true);
    assert!(pr.get("why").is_none());
    let train = row(&reply, "train");
    assert_eq!(train["state"], "not_approved");
    assert_eq!(train["delivery"], false);
    assert_eq!(train["why"], "not_approved");
    let repro = row(&reply, "repro");
    assert_eq!(repro["names"], json!(["repro"]));
    assert_eq!(repro["delivery"], false);
    assert_eq!(repro["why"], "not_read");
}

#[test]
fn another_checkout_is_not_used_by_delivery() {
    let loaded = loaded(CI);
    let approvals = approve(&loaded, &["fast", "full"]);
    let resolved = resolved_for(&loaded, &approvals);
    let found = Ok("/other/app".to_string());
    let delivery = Delivery {
        repo: "owner/app",
        found: &found,
        resolved: &resolved,
    };
    let reply = reply(FOLDER, &loaded, &approvals, Some(&delivery));
    assert_eq!(row(&reply, "pr")["delivery"], false);
    assert_eq!(row(&reply, "pr")["why"], "another_folder");
    let missing = Err(Why::OtherPath);
    let delivery = Delivery {
        repo: "owner/app",
        found: &missing,
        resolved: &resolved,
    };
    let reply = super::reply(FOLDER, &loaded, &approvals, Some(&delivery));
    assert_eq!(row(&reply, "train")["why"], "other_path");
}

#[test]
fn a_folder_without_a_repository_is_never_used() {
    let loaded = loaded(CI);
    let approvals = approve(&loaded, &["fast", "full"]);
    let reply = reply(FOLDER, &loaded, &approvals, None);
    assert!(reply.get("repo").is_none());
    assert_eq!(row(&reply, "pr")["delivery"], false);
    assert_eq!(row(&reply, "pr")["why"], "no_repo");
    assert_eq!(row(&reply, "pr")["state"], "approved");
}

#[test]
fn a_bad_ci_block_shows_its_problem_and_no_rows() {
    let loaded = loaded(r#"{"pr":{"gone":["guard"]}}"#);
    assert!(loaded.error.is_none());
    let reply = reply(FOLDER, &loaded, &[], None);
    assert!(reply["ciError"]
        .as_str()
        .is_some_and(|p| p.contains("gone")));
    assert_eq!(reply["roles"], json!([]));
    assert!(text(&reply).contains("the ci part is broken"));
}

#[test]
fn a_changed_set_says_changed() {
    let loaded = loaded(CI);
    let mut approvals = approve(&loaded, &["fast"]);
    approvals[0].hash = "old".to_string();
    let reply = reply(FOLDER, &loaded, &approvals, None);
    assert_eq!(row(&reply, "pr")["state"], "changed");
}

#[test]
fn approvals_match_windows_spellings_of_the_folder() {
    let loaded = loaded(CI);
    let mut approvals = approve(&loaded, &["fast"]);
    approvals[0].project = r"\\?\C:\Work\App\".to_string();
    let reply = reply(r"C:\Work\App", &loaded, &approvals, None);
    assert_eq!(row(&reply, "pr")["state"], "approved");
}

#[test]
fn text_names_each_row() {
    let loaded = loaded(CI);
    let approvals = approve(&loaded, &["fast"]);
    let resolved = resolved_for(&loaded, &approvals);
    let found = Ok(FOLDER.to_string());
    let delivery = Delivery {
        repo: "owner/app",
        found: &found,
        resolved: &resolved,
    };
    let shown = text(&reply(FOLDER, &loaded, &approvals, Some(&delivery)));
    assert!(
        shown.contains("pull request  fast  guard  approved  (Delivery uses it)"),
        "{shown}"
    );
    assert!(
        shown.contains(
            "train  full  rust-test  not_approved  (Delivery doesn't use it: not_approved)"
        ),
        "{shown}"
    );
    assert!(shown.contains("bug repro  fast  repro"), "{shown}");
}

#[test]
fn the_command_line_takes_a_path_flag_and_json() {
    let cwd = std::path::Path::new("/work/here");
    let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let parsed = crate::checks_cli::parse(&args(&["ci"]), cwd).unwrap();
    assert_eq!(parsed.op, notchling_local_api::ops::CHECKS_CI);
    assert_eq!(parsed.path.as_deref(), Some(cwd));
    let parsed =
        crate::checks_cli::parse(&args(&["ci", "--path", "/work/app", "--json"]), cwd).unwrap();
    assert_eq!(
        parsed.path.as_deref(),
        Some(std::path::Path::new("/work/app"))
    );
    assert!(parsed.json);
    let parsed = crate::checks_cli::parse(&args(&["ci", "--path", "app"]), cwd).unwrap();
    assert_eq!(
        parsed.path.as_deref(),
        Some(std::path::Path::new("/work/here/app"))
    );
    assert!(crate::checks_cli::parse(&args(&["ci", "--set", "fast"]), cwd).is_err());
    assert!(crate::checks_cli::parse(&args(&["ci", "--path"]), cwd).is_err());
    assert!(crate::checks_cli::parse(&args(&["config", "--path", "/x"]), cwd).is_err());
}

#[test]
fn text_says_when_nothing_is_named() {
    let loaded = loaded("{}");
    let shown = text(&reply(FOLDER, &loaded, &[], None));
    assert!(shown.contains("no CI checks named"), "{shown}");
}
