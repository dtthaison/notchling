use super::*;
use crate::endpoints::Saved;
use crate::mcp::vault::Used;
use crate::secrets::MapEnv;
use notchling_engine::providers::http_stream::ScriptedStream;
use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

struct Entries;

impl Vault for Entries {
    fn entries(&self, names: &[String]) -> Result<Vec<VaultEntry>, String> {
        let entry = |name: &str, var: &str, url: Option<&str>| VaultEntry {
            ask: None,
            allow_rev: None,
            allow_until: None,
            live_rev: None,
            live_until: None,
            expires: None,
            how_to: None,
            kind: Kind::Token,
            name: name.to_string(),
            note: String::new(),
            organization: None,
            rev: 1,
            secret_var: var.to_string(),
            updated: String::new(),
            url: url.map(str::to_string),
            user_var: String::new(),
        };
        let all = [
            entry("Agent-Main", "", None),
            entry("agent-review", "REVIEW_KEY", None),
            entry("hosted", "HOSTED_KEY", Some("https://models.example/v1")),
            entry("no-address", "", None),
            entry("plain-http", "", Some("http://127.0.0.1:1/v1")),
        ];
        Ok(all
            .into_iter()
            .filter(|e| names.iter().any(|n| same(n, &e.name)))
            .collect())
    }

    fn values(
        &self,
        _: &[String],
        _: &str,
        _: &Path,
        _: Duration,
        _: &AtomicBool,
    ) -> Result<Used, String> {
        panic!("no value is asked for while the keys are only listed")
    }
}

struct Setup {
    dir: tempfile::TempDir,
    env: BTreeMap<String, String>,
}

impl Setup {
    fn new() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let mut registry = Registry::default();
        for (name, entry) in [
            ("main", Some("agent-main")),
            ("review", Some("agent-review")),
            ("gone", Some("agent-gone")),
            ("open", None),
        ] {
            let mut row = Saved::new(name, "custom", "http://127.0.0.1:1/v1");
            row.entry = entry.map(str::to_string);
            registry.endpoints.push(row);
        }
        registry.save(&dir.path().join(FILE)).unwrap();
        Setup {
            dir,
            env: BTreeMap::new(),
        }
    }

    fn needs(&self, args: &str) -> Option<Needs> {
        let deps = Deps {
            env: Box::new(MapEnv(self.env.clone())),
            http: Arc::new(ScriptedStream::new()),
            cancel: Arc::new(AtomicBool::new(false)),
            default_home: self.dir.path().join("agent"),
            retry: None,
            terminal: None,
            interactive: false,
            vault: Some(Arc::new(Entries)),
        };
        let args: Vec<String> = args.split(' ').map(str::to_string).collect();
        let socket = self.dir.path().join("s.sock");
        needs(&args, &deps, Some((self.dir.path(), &socket)))
    }

    fn entries(&self, args: &str) -> Vec<String> {
        let found = self.needs(args).map(|n| n.keys).unwrap_or_default();
        found.into_iter().map(|key| key.entry).collect()
    }
}

#[test]
fn a_saved_endpoint_needs_the_key_its_vault_entry_holds() {
    let found = Setup::new()
        .needs("-p hi --endpoint main --model m --timeout 90")
        .unwrap();
    let key = KeyAt {
        entry: "Agent-Main".into(),
        var: "AGENT_MAIN_TOKEN".into(),
        url: None,
    };
    assert_eq!(found.keys, vec![key]);
    assert_eq!(found.endpoint, "main");
    assert_eq!((found.terminal, found.timeout), (false, Some(90)));
}

#[test]
fn a_probe_and_a_terminal_session_need_it_too() {
    let setup = Setup::new();
    let probe = setup.needs("probe --endpoint main --model m").unwrap();
    assert_eq!((probe.terminal, probe.timeout), (false, None));
    let session = setup.needs("--endpoint main --model m").unwrap();
    assert!(session.terminal);
}

#[test]
fn a_vault_entry_with_an_address_is_an_endpoint_of_its_own() {
    let mut setup = Setup::new();
    let found = setup.needs("-p hi --endpoint hosted --model m").unwrap();
    assert_eq!(found.keys[0].var, "HOSTED_KEY");
    assert_eq!(
        found.keys[0].url.as_deref(),
        Some("https://models.example/v1")
    );
    setup.env.insert("HOSTED_TOKEN".into(), "given".into());
    assert!(setup.needs("-p hi --endpoint hosted --model m").is_none());
}

#[test]
fn nothing_is_needed_without_a_key_or_when_the_run_ends_with_its_own_message() {
    let setup = Setup::new();
    for args in [
        "-p hi --endpoint open --model m",
        "-p hi --base-url http://127.0.0.1:1/v1 --model m",
        "-p hi --endpoint gone --model m",
        "-p hi --endpoint no-address --model m",
        "-p hi --endpoint nobody --model m",
        "-p hi --endpoint main",
        "-p hi --endpoint main --base-url http://127.0.0.1:1/v1 --model m",
        "-p hi --model m",
        "sessions",
        "home",
    ] {
        assert!(setup.needs(args).is_none(), "{args}");
    }
}

#[cfg(not(windows))]
#[test]
fn auto_mode_brings_the_reviewers_key_once() {
    let setup = Setup::new();
    let auto = "-p hi --model m --mode auto --reviewer-model r";
    assert_eq!(
        setup.entries(&format!(
            "{auto} --endpoint main --reviewer-endpoint review"
        )),
        ["Agent-Main", "agent-review"]
    );
    assert_eq!(
        setup.entries(&format!(
            "{auto} --endpoint open --reviewer-endpoint review"
        )),
        ["agent-review"]
    );
    assert_eq!(
        setup.entries(&format!("{auto} --endpoint main --reviewer-endpoint main")),
        ["Agent-Main"]
    );
    assert_eq!(
        setup.entries(&format!("{auto} --endpoint main --reviewer-endpoint gone")),
        ["Agent-Main"]
    );
    assert_eq!(
        setup.entries("-p hi --model m --mode ask --endpoint main --reviewer-endpoint review"),
        ["Agent-Main"]
    );
}

#[cfg(not(windows))]
#[test]
fn a_terminal_session_is_not_stopped_for_the_reviewers_key() {
    let args =
        "--model m --mode auto --reviewer-model r --endpoint open --reviewer-endpoint review";
    assert!(Setup::new().needs(args).is_none());
}

#[test]
fn a_run_that_ends_with_an_error_anyway_asks_for_no_key() {
    let mut setup = Setup::new();
    let http = "-p hi --endpoint plain-http --model m";
    assert!(setup.needs(http).is_none());
    assert!(setup.needs(&format!("{http} --allow-http")).is_some());
    let missing = setup.dir.path().join("missing");
    let elsewhere = format!("{} -p hi --endpoint main --model m", missing.display());
    assert!(setup.needs(&elsewhere).is_none());
    setup
        .env
        .insert(crate::trust::SESSION_ENV.into(), "s1".into());
    assert!(setup
        .needs("-p hi --endpoint main --model m --trust")
        .is_none());
    assert!(setup.needs("-p hi --endpoint main --model m").is_some());
}

#[test]
fn full_mode_without_the_sandbox_is_known_before_the_vault_is_asked() {
    let setup = Setup::new();
    let modes = ["full", "auto"];
    for mode in &modes[..if cfg!(windows) { 1 } else { 2 }] {
        let run = format!("-p hi --endpoint main --model m --mode {mode}");
        assert!(!setup.needs(&run).unwrap().unsandboxed);
        let open = format!("{run} --no-sandbox");
        assert!(setup.needs(&open).unwrap().unsandboxed);
    }
}

#[cfg(not(windows))]
#[test]
fn the_message_names_the_endpoint_whose_key_is_asked_for() {
    let auto = "-p hi --model m --mode auto --reviewer-model r --reviewer-endpoint review";
    let setup = Setup::new();
    let found = setup.needs(&format!("{auto} --endpoint open")).unwrap();
    assert_eq!((found.endpoint.as_str(), found.spare), ("review", None));
    let found = setup.needs(&format!("{auto} --endpoint main")).unwrap();
    assert_eq!(found.endpoint, "main");
}

#[test]
fn a_spare_key_can_be_left_out() {
    let key = |entry: &str| KeyAt {
        entry: entry.into(),
        var: "V".into(),
        url: None,
    };
    let needs = Needs {
        endpoint: "main".into(),
        keys: vec![key("agent-main"), key("Agent-Review")],
        spare: Some("agent-review".into()),
        terminal: false,
        unsandboxed: false,
        timeout: None,
    };
    let left = needs.without_spare();
    assert_eq!((left.keys, left.spare), (vec![key("agent-main")], None));
}
