use super::*;

const GOOD: &str = r#"{
  "version": 1,
  "sets": {
    "fast": {
      "budgetSeconds": 60,
      "steps": [
        { "id": "fmt", "run": ["cargo", "fmt", "--check"], "layer": "L2-static" },
        { "id": "lint", "run": ["./tools/lint.sh", "--all"], "layer": "L2-static", "timeoutSeconds": 30 }
      ]
    },
    "full": {
      "extends": "fast",
      "budgetSeconds": 900,
      "steps": [ { "id": "all", "run": ["cargo", "test"], "layer": "L3-tests" } ]
    }
  },
  "env": { "pass": ["PATH", "HOME"] },
  "network": false,
  "colour": "blue"
}"#;

pub(super) fn temp(name: &str) -> std::path::PathBuf {
    let dir = crate::test_tmp::sweep_at_exit(
        std::env::temp_dir().join(format!("nl-checks-cfg-{name}-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).ok();
    dir
}

struct Temp(std::path::PathBuf);

impl Temp {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

fn no_scripts(_: &str) -> Option<Vec<u8>> {
    None
}

#[test]
fn parses_sets_and_reports_unknown_keys() {
    let file = parse(GOOD).unwrap();
    assert_eq!(file.sets.len(), 2);
    assert_eq!(file.unknown, vec!["colour".to_string()]);
    assert_eq!(file.env_pass, vec!["PATH", "HOME"]);
    assert!(!file.network);
}

#[test]
fn extends_puts_the_base_steps_first() {
    let file = parse(GOOD).unwrap();
    let full = resolve(&file, "full", &no_scripts).unwrap();
    let ids: Vec<&str> = full.steps.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, vec!["fmt", "lint", "all"]);
    assert_eq!(full.budget_seconds, 900);
}

#[test]
fn a_shell_string_is_refused() {
    let text = r#"{"version":1,"sets":{"fast":{"steps":[{"id":"a","run":"cargo test"}]}}}"#;
    assert!(parse(text).unwrap_err().contains("never a shell string"));
}

#[test]
fn sh_dash_c_is_refused() {
    for run in [
        r#"["sh","-c","make && make test"]"#,
        r#"["/bin/bash","-lc","x"]"#,
        r#"["env","zsh","-c","x"]"#,
    ] {
        let text =
            format!(r#"{{"version":1,"sets":{{"fast":{{"steps":[{{"id":"a","run":{run}}}]}}}}}}"#);
        assert!(parse(&text).unwrap_err().contains("shell"), "{run}");
    }
}

#[test]
fn bad_argv_is_refused() {
    for run in [r#"[]"#, r#"[""]"#, r#"["cargo", 1]"#] {
        let text =
            format!(r#"{{"version":1,"sets":{{"fast":{{"steps":[{{"id":"a","run":{run}}}]}}}}}}"#);
        assert!(parse(&text).is_err(), "{run}");
    }
}

#[test]
fn cycles_chains_and_unknown_sets_are_errors() {
    let unknown = r#"{"version":1,"sets":{"a":{"extends":"zzz"}}}"#;
    assert!(parse(unknown).unwrap_err().contains("unknown set"));
    let itself = r#"{"version":1,"sets":{"a":{"extends":"a"}}}"#;
    assert!(parse(itself).unwrap_err().contains("itself"));
    let cycle = r#"{"version":1,"sets":{"a":{"extends":"b"},"b":{"extends":"a"}}}"#;
    assert!(parse(cycle).unwrap_err().contains("one level"));
    let chain = r#"{"version":1,"sets":{"a":{},"b":{"extends":"a"},"c":{"extends":"b"}}}"#;
    assert!(parse(chain).unwrap_err().contains("one level"));
}

#[test]
fn version_must_be_one() {
    assert!(parse(r#"{"version":2,"sets":{}}"#).is_err());
    assert!(parse(r#"{"sets":{}}"#).is_err());
}

#[test]
fn writes_outside_home_or_project_are_refused() {
    for bad in [r#"["/etc"]"#, r#"["~/../x"]"#, r#"["a/../../b"]"#] {
        let text = format!(r#"{{"version":1,"sets":{{}},"writes":{bad}}}"#);
        assert!(parse(&text).is_err(), "{bad}");
    }
    let ok = r#"{"version":1,"sets":{},"writes":["~/.cargo/registry","target"]}"#;
    assert_eq!(parse(ok).unwrap().writes.len(), 2);
}

#[test]
fn duplicate_step_ids_after_extends_are_errors() {
    let text = r#"{"version":1,"sets":{"a":{"steps":[{"id":"x","run":["true"]}]},"b":{"extends":"a","steps":[{"id":"x","run":["false"]}]}}}"#;
    let file = parse(text).unwrap();
    assert!(resolve(&file, "b", &no_scripts).is_err());
}

#[test]
fn the_hash_is_stable_and_changes_on_every_argv_env_or_script_byte() {
    let file = parse(GOOD).unwrap();
    let script = |p: &str| (p == "tools/lint.sh").then(|| b"echo ok".to_vec());
    let base = hash(&resolve(&file, "fast", &script).unwrap());
    assert_eq!(base, hash(&resolve(&file, "fast", &script).unwrap()));
    assert_eq!(base.len(), 64);

    let argv = GOOD.replace("\"--check\"", "\"--chek\"");
    let changed = hash(&resolve(&parse(&argv).unwrap(), "fast", &script).unwrap());
    assert_ne!(base, changed);

    let env = GOOD.replace("\"HOME\"", "\"HOMF\"");
    let changed = hash(&resolve(&parse(&env).unwrap(), "fast", &script).unwrap());
    assert_ne!(base, changed);

    let net = GOOD.replace("\"network\": false", "\"network\": true");
    let changed = hash(&resolve(&parse(&net).unwrap(), "fast", &script).unwrap());
    assert_ne!(base, changed);

    let other = |p: &str| (p == "tools/lint.sh").then(|| b"echo oj".to_vec());
    let changed = hash(&resolve(&file, "fast", &other).unwrap());
    assert_ne!(base, changed);
}

#[test]
fn the_hash_ignores_unknown_keys_and_whitespace() {
    let file = parse(GOOD).unwrap();
    let plain = GOOD
        .replace(",\n  \"colour\": \"blue\"", "")
        .replace("  ", " ");
    let other = parse(&plain).unwrap();
    assert_eq!(
        hash(&resolve(&file, "full", &no_scripts).unwrap()),
        hash(&resolve(&other, "full", &no_scripts).unwrap())
    );
}

#[test]
fn script_args_name_relative_paths_only() {
    let run: Vec<String> = [
        "python3",
        "./tools/a.py",
        "--x=y/z",
        "/usr/bin/b",
        "lib/c.sh",
        "-I",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(script_args(&run), vec!["tools/a.py", "lib/c.sh"]);
}

#[test]
fn load_reads_the_project_file_and_its_scripts() {
    let dir = Temp(temp("load"));
    std::fs::create_dir_all(dir.path().join(".notchling")).unwrap();
    std::fs::create_dir_all(dir.path().join("tools")).unwrap();
    std::fs::write(dir.path().join(CONFIG_PATH), GOOD).unwrap();
    std::fs::write(dir.path().join("tools/lint.sh"), "echo ok").unwrap();
    let loaded = load(dir.path());
    assert!(loaded.error.is_none());
    let fast = loaded
        .sets
        .iter()
        .find_map(|s| s.as_ref().ok().filter(|(s, _)| s.name == "fast"))
        .unwrap();
    assert!(fast.0.scripts.contains_key("tools/lint.sh"));
    std::fs::write(dir.path().join("tools/lint.sh"), "echo changed").unwrap();
    let again = load(dir.path());
    let fast2 = again
        .sets
        .iter()
        .find_map(|s| s.as_ref().ok().filter(|(s, _)| s.name == "fast"))
        .unwrap();
    assert_ne!(fast.1, fast2.1);
}

#[test]
fn load_without_a_file_has_no_sets() {
    let dir = Temp(temp("empty"));
    let loaded = load(dir.path());
    assert!(loaded.file.is_none() && loaded.error.is_none() && loaded.sets.is_empty());
}
