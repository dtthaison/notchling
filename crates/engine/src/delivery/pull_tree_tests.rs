use super::*;
use std::sync::Mutex;

const PARENT: &str = "1111111111111111111111111111111111111111";
const TREE: &str = "2222222222222222222222222222222222222222";
const BLOB: &str = "3333333333333333333333333333333333333333";
const COMMIT: &str = "4444444444444444444444444444444444444444";

#[derive(Default)]
struct Fake {
    parent_missing: bool,
    ref_taken: bool,
    pull_status: Option<u16>,
    existing: Option<Value>,
    matching: bool,
    calls: Mutex<Vec<(String, String, Option<Value>)>>,
}

impl Fake {
    fn calls(&self) -> Vec<(String, String, Option<Value>)> {
        self.calls.lock().unwrap().clone()
    }

    fn methods(&self) -> Vec<String> {
        self.calls()
            .into_iter()
            .map(|(m, p, _)| format!("{m} {p}"))
            .collect()
    }
}

impl Rest for Fake {
    fn request(
        &self,
        method: &'static str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, Error> {
        self.calls
            .lock()
            .unwrap()
            .push((method.to_string(), path.to_string(), body.cloned()));
        let tail = path.trim_start_matches("/repos/o/r");
        match (method, tail) {
            ("GET", "") => Ok(json!({"default_branch": "main"})),
            ("GET", t) if t.starts_with("/git/commits/") => {
                if t.ends_with(BLOB) {
                    return Ok(json!({"tree":{"sha":BLOB},"parents":[{"sha":PARENT}]}));
                }
                if self.parent_missing {
                    Err(Error::NotFound)
                } else {
                    Ok(json!({"sha": PARENT, "tree": {"sha": TREE}, "parents": [{"sha": PARENT}]}))
                }
            }
            ("POST", "/git/blobs") => Ok(json!({"sha": BLOB})),
            ("POST", "/git/trees") => Ok(json!({"sha": TREE})),
            ("POST", "/git/commits") => Ok(json!({"sha": COMMIT})),
            ("POST", "/git/refs") if self.ref_taken => Err(Error::Status(422)),
            ("POST", "/git/refs") => Ok(json!({})),
            ("GET", t) if t.starts_with("/pulls?") => {
                Ok(json!(self.existing.iter().collect::<Vec<_>>()))
            }
            ("GET", t) if t.starts_with("/git/ref/heads/") => {
                Ok(json!({"object": {"sha": if self.matching { COMMIT } else { BLOB }}}))
            }
            ("PATCH", _) => Ok(json!({})),
            ("POST", "/pulls") if self.pull_status.is_some() => {
                Err(Error::Status(self.pull_status.unwrap()))
            }
            ("POST", "/pulls") => Ok(json!({"number": 41})),
            ("DELETE", _) => Ok(json!({})),
            _ => Err(Error::Status(500)),
        }
    }
}

fn repo() -> Repo {
    Repo::parse("o/r").unwrap()
}

fn files() -> Vec<TreeFile> {
    vec![
        TreeFile {
            path: "deny.toml".into(),
            mode: "100644".into(),
            bytes: Some(b"[bans]\n".to_vec()),
        },
        TreeFile {
            path: "old/lint.cfg".into(),
            mode: "100644".into(),
            bytes: None,
        },
    ]
}

fn pull(files: &[TreeFile]) -> TreePull<'_> {
    TreePull {
        branch: "agent/checks-rust-cargo-deny",
        parent: PARENT,
        title: "Checks: rust.cargo-deny",
        body: "Fills dependency policy.",
        files,
    }
}

#[test]
fn a_tree_pull_writes_blobs_a_tree_a_commit_on_the_parent_a_branch_and_the_pull() {
    let fake = Fake::default();
    let files = files();
    let opened = open_tree(&fake, &repo(), &pull(&files)).unwrap();
    assert_eq!(opened.number, 41);
    assert_eq!(opened.base, "main");
    assert_eq!(opened.branch, "agent/checks-rust-cargo-deny");
    assert_eq!(opened.url, "https://github.com/o/r/pull/41");
    let calls = fake.calls();
    let body = |m: &str, p: &str| {
        calls
            .iter()
            .find(|(cm, cp, _)| cm == m && cp.ends_with(p))
            .and_then(|(_, _, b)| b.clone())
            .unwrap()
    };
    let blob = body("POST", "/git/blobs");
    assert_eq!(blob["encoding"], "base64");
    assert_eq!(blob["content"], STANDARD.encode(b"[bans]\n"));
    let tree = body("POST", "/git/trees");
    assert_eq!(tree["base_tree"], TREE);
    assert_eq!(tree["tree"][0]["sha"], BLOB);
    assert_eq!(tree["tree"][1]["path"], "old/lint.cfg");
    assert!(tree["tree"][1]["sha"].is_null());
    let commit = body("POST", "/git/commits");
    assert_eq!(commit["parents"], json!([PARENT]));
    assert_eq!(commit["tree"], TREE);
    let made = body("POST", "/git/refs");
    assert_eq!(made["ref"], "refs/heads/agent/checks-rust-cargo-deny");
    assert_eq!(made["sha"], COMMIT);
    let opened = body("POST", "/pulls");
    assert_eq!(opened["head"], "agent/checks-rust-cargo-deny");
    assert_eq!(opened["base"], "main");
    assert_eq!(
        fake.calls()
            .iter()
            .filter(|c| c.1.ends_with("/git/blobs"))
            .count(),
        1
    );
}

#[test]
fn a_parent_github_does_not_have_stops_before_any_write() {
    let fake = Fake {
        parent_missing: true,
        ..Fake::default()
    };
    let files = files();
    let error = open_tree(&fake, &repo(), &pull(&files)).unwrap_err();
    assert_eq!(error.reason(), "base_not_on_github");
    assert!(fake.methods().iter().all(|c| c.starts_with("GET")));
}

#[test]
fn a_failed_pull_never_deletes_the_ref_even_if_the_response_was_lost() {
    for status in [403, 422, 500] {
        let fake = Fake {
            pull_status: Some(status),
            ..Fake::default()
        };
        assert!(open_tree(&fake, &repo(), &pull(&files())).is_err());
        assert!(!fake.methods().iter().any(|m| m.starts_with("DELETE")));
    }
}

#[test]
fn a_taken_branch_is_never_overwritten_or_deleted() {
    for existing in [None, Some(json!({"number": 23}))] {
        let fake = Fake {
            ref_taken: true,
            existing,
            ..Fake::default()
        };
        let err = open_tree(&fake, &repo(), &pull(&files())).unwrap_err();
        assert!(matches!(
            err,
            Failure::Exists(_) | Failure::Github("branch_taken")
        ));
        assert!(!fake
            .methods()
            .iter()
            .any(|m| m.starts_with("PATCH") || m.starts_with("DELETE") || m.ends_with("/pulls")));
    }
}

fn existing_pull() -> Value {
    json!({"number": 23, "head":{"sha": COMMIT,"ref":pull(&[]).branch,"repo":{"full_name":"o/r"}},"base":{"ref":"main"}})
}

#[test]
fn a_retry_recovers_only_the_pull_for_the_same_tree_parent_repo_and_branch() {
    for ref_taken in [true, false] {
        let fake = Fake {
            ref_taken,
            matching: true,
            existing: Some(existing_pull()),
            pull_status: Some(422),
            ..Fake::default()
        };
        assert_eq!(
            open_tree(&fake, &repo(), &pull(&files())).unwrap().number,
            23
        );
        assert!(!fake
            .methods()
            .iter()
            .any(|m| m.starts_with("PATCH") || m.starts_with("DELETE")));
    }
    for (path, value) in [
        ("/head/sha", BLOB),
        ("/head/ref", "different"),
        ("/head/repo/full_name", "fork/r"),
        ("/base/ref", "different"),
    ] {
        let mut other = existing_pull();
        *other.pointer_mut(path).unwrap() = json!(value);
        let fake = Fake {
            ref_taken: true,
            matching: true,
            existing: Some(other),
            ..Fake::default()
        };
        assert!(matches!(
            open_tree(&fake, &repo(), &pull(&files())),
            Err(Failure::Exists(_))
        ));
    }
}

#[test]
fn retrying_the_same_ref_after_a_failed_open_leaves_it_intact() {
    let fake = Fake {
        ref_taken: true,
        matching: true,
        pull_status: Some(500),
        ..Fake::default()
    };
    assert_eq!(
        open_tree(&fake, &repo(), &pull(&files()))
            .unwrap_err()
            .reason(),
        "github_write"
    );
    assert!(!fake
        .methods()
        .iter()
        .any(|m| m.starts_with("PATCH") || m.starts_with("DELETE")));
}

#[test]
fn bad_paths_modes_and_sizes_are_refused_before_any_call() {
    for path in [
        "",
        "/etc/passwd",
        "a/../b",
        ".git/config",
        "a//b",
        "./a",
        "a\\b",
    ] {
        let files = vec![TreeFile {
            path: path.into(),
            mode: "100644".into(),
            bytes: Some(vec![]),
        }];
        let fake = Fake::default();
        assert_eq!(
            open_tree(&fake, &repo(), &pull(&files))
                .unwrap_err()
                .reason(),
            "bad_path",
            "{path}"
        );
        assert!(fake.calls().is_empty());
    }
    let submodule = vec![TreeFile {
        path: "vendor/x".into(),
        mode: "160000".into(),
        bytes: None,
    }];
    assert_eq!(check(&pull(&submodule)).unwrap_err().reason(), "bad_path");
    let big = vec![TreeFile {
        path: "big.bin".into(),
        mode: "100644".into(),
        bytes: Some(vec![0; MAX_BYTES + 1]),
    }];
    assert_eq!(check(&pull(&big)).unwrap_err().reason(), "too_large");
    let many: Vec<TreeFile> = (0..=MAX_FILES)
        .map(|i| TreeFile {
            path: format!("f{i}"),
            mode: "100644".into(),
            bytes: Some(vec![]),
        })
        .collect();
    assert_eq!(check(&pull(&many)).unwrap_err().reason(), "too_large");
    assert_eq!(check(&pull(&[])).unwrap_err(), Failure::Unchanged);
    let files = files();
    let mut bad = pull(&files);
    bad.parent = "HEAD";
    assert_eq!(check(&bad).unwrap_err().reason(), "bad_publish_target");
}
