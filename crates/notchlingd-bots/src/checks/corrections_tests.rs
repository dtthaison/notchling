use super::*;
use crate::acting_ops_tests::FakeRoom;
use crate::bots_first_asks::tests::Waiting;
use crate::checks_asks::ChecksAsks;
use crate::cited::Cited;
use crate::consent_ops::ConsentOps;
use crate::consent_testkit::{agent_caller, app_caller, consent_as, verified};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use notchling_engine::consent::CHECKS_APPROVE;
use notchling_engine::sessions::{AgentGroup, AgentTarget};
use notchling_events::MemorySink;
use notchling_local_api::{ops, AgentIdentity, OpSpec};
use notchling_work::checks::corrections::{candidates, print_of, Candidate, Named, DAILY_CAP};
use notchling_work::checks::ledger::{Example, Hit, Ledger};
use std::sync::Mutex;

struct Rig {
    consent: Arc<ConsentOps>,
    checks: Arc<ChecksOps>,
    asks: Arc<ChecksAsks>,
    project: PathBuf,
    data: PathBuf,
    _tmp: TempDir,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.consent.close();
    }
}

fn rig(tag: &str) -> Rig {
    let r = bare_rig(tag);
    r.set_reader();
    r
}

fn bare_rig(tag: &str) -> Rig {
    let tmp = TempDir::new(&format!("checks-corrections-{tag}"));
    let project = tmp.path("project");
    std::fs::create_dir_all(&project).ok();
    let project = std::fs::canonicalize(&project).unwrap_or(project);
    let data = tmp.path("data");
    std::fs::create_dir_all(&data).ok();
    let room = Arc::new(FakeRoom::default());
    let inbox = InboxOps::new(tmp.path("inbox"), room.clone());
    let who = AgentIdentity {
        folder: Some(project.display().to_string()),
        ..verified("s-test")
    };
    let consent = consent_as(
        room,
        inbox,
        Arc::new(MemorySink::new()),
        Arc::new(crate::acting_ops::now_ms),
        who,
    );
    let checks = ChecksOps::with_data(Arc::new(|| 1_800_000_000_000), Some(&data), None);
    let asks = ChecksAsks::new(consent.clone(), checks.clone());
    Rig {
        consent,
        checks,
        asks,
        project,
        data,
        _tmp: tmp,
    }
}

fn reason(error: &ApiError) -> String {
    error
        .data
        .as_ref()
        .and_then(|data| data.get("reason"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

impl Rig {
    fn path(&self) -> String {
        self.project.display().to_string()
    }

    fn set_reader(&self) {
        let picker: Arc<dyn Picker> = Arc::new(ReadPool);
        let _ = self
            .checks
            .mistakes
            .launcher
            .as_ref()
            .unwrap()
            .picker
            .set(picker);
    }

    fn status(&self) -> Value {
        self.asks
            .call(
                &agent_caller(),
                ops::CHECKS_CORRECTIONS,
                &json!({"path": self.path()}),
            )
            .expect("status")["corrections"][0]
            .clone()
    }

    fn request(&self, on: bool) -> Result<Value, ApiError> {
        self.asks.call(
            &agent_caller(),
            ops::CHECKS_CORRECTIONS_REQUEST_SET,
            &json!({"path": self.path(), "on": on, "reason": "the same fix keeps coming back"}),
        )
    }

    fn apply(&self, id: &str) -> Result<Value, ApiError> {
        let row = self.consent.get_row(id).unwrap();
        let mut args = row.change["apply"]["args"].clone();
        args["consentId"] = json!(id);
        let asks = self.asks.clone();
        Cited::apply(
            &*self.asks,
            &app_caller(),
            ops::CHECKS_CORRECTIONS_SET,
            &args,
            &move |given| asks.call(&app_caller(), ops::CHECKS_CORRECTIONS_SET, given),
        )
    }
}

#[test]
fn the_ops_have_their_tiers() {
    let r = rig("tiers");
    assert_eq!(
        r.asks.spec(ops::CHECKS_CORRECTIONS),
        Some(OpSpec::AGENT_READ)
    );
    assert_eq!(
        r.asks.spec(ops::CHECKS_CORRECTIONS_REQUEST_SET),
        Some(OpSpec::AGENT_ACTS)
    );
    assert_eq!(r.asks.spec(ops::CHECKS_CORRECTIONS_SET), Some(OpSpec::APP));
    let cited: &dyn Cited = &*r.asks;
    assert!(cited.claims(ops::CHECKS_CORRECTIONS_SET, &json!({"consentId": "c1"})));
    assert!(!cited.claims(ops::CHECKS_CORRECTIONS_SET, &json!({"on": true})));
}

#[test]
fn corrections_are_off_until_the_user_says_yes_on_a_card() {
    let r = rig("card");
    assert_eq!(r.status()["on"], false);
    assert_eq!(r.status()["cap"], DAILY_CAP);
    let reply = r.request(true).expect("ask");
    assert_eq!(reply["state"], "waiting", "{reply}");
    assert_eq!(r.status()["on"], false);
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.kind, CHECKS_APPROVE);
    assert_eq!(row.change["action"], "corrections_set");
    assert_eq!(row.change["apply"]["op"], ops::CHECKS_CORRECTIONS_SET);
    assert_eq!(
        row.change["apply"]["args"],
        json!({"path": r.path(), "on": true, "reader": READ_KEY})
    );
    assert_eq!(row.facts[0]["line"], "consent-checks-corrections-on");
    assert_eq!(row.facts[0]["args"]["cap"], DAILY_CAP.to_string());
    let done = r.apply(&id).expect("apply");
    assert_eq!(done["project"]["on"], true);
    assert_eq!(r.status()["on"], true);
    let again = r.request(true).expect_err("on already");
    assert_eq!(reason(&again), "no_change");
}

#[test]
fn a_dry_run_opens_no_card() {
    let r = rig("dry");
    let reply = r
        .asks
        .call(
            &agent_caller(),
            ops::CHECKS_CORRECTIONS_REQUEST_SET,
            &json!({"path": r.path(), "on": true, "reason": "r", "dryRun": true}),
        )
        .expect("dry");
    assert_eq!(reply["dryRun"], true);
    assert_eq!(reply["would"], "ask");
    assert_eq!(r.status()["on"], false);
}

#[test]
fn off_applies_at_once() {
    let r = rig("off");
    assert_eq!(
        reason(&r.request(false).expect_err("off already")),
        "no_change"
    );
    r.checks
        .corrections_set(&json!({"path": r.path(), "on": true}))
        .unwrap();
    let reply = r.request(false).expect("off");
    assert_eq!(reply["free"], true);
    assert_eq!(reply["state"], "applied");
    assert_eq!(r.status()["on"], false);
}

#[test]
fn the_request_needs_on_as_a_bool() {
    let r = rig("usage");
    let err = r
        .asks
        .call(
            &agent_caller(),
            ops::CHECKS_CORRECTIONS_REQUEST_SET,
            &json!({"path": r.path(), "on": "yes"}),
        )
        .expect_err("usage");
    assert!(err.message.contains("on"));
}

#[test]
fn an_agent_lists_corrections_only_for_its_own_project() {
    let r = rig("list-scope");
    let ledger = Ledger::new(&r.data);
    let print = print_of("commands go in fenced code blocks").unwrap();
    let hit = |source| Hit {
        at_ms: 1_800_000_000_000,
        session: "s1".to_string(),
        source,
        example: Example::default(),
    };
    let elsewhere = r.data.display().to_string();
    for project in [r.path(), elsewhere.clone()] {
        ledger
            .record_quiet(&project, &print, hit(Source::Correction))
            .unwrap();
    }
    let review = notchling_work::checks::ledger::guard_rule("LINT-X");
    ledger
        .record_quiet(&elsewhere, &review, hit(Source::Guard))
        .unwrap();
    r.checks
        .corrections_store()
        .unwrap()
        .update(&r.path(), |s| {
            s.names.insert(
                print.key.clone(),
                Named {
                    label: "Commands go in fenced code blocks".to_string(),
                    at_ms: 1,
                },
            );
        })
        .unwrap();
    let mine = r
        .checks
        .call(&agent_caller(), ops::CHECKS_MISTAKES_LIST, &json!({}))
        .expect("list");
    let rows = mine["mistakes"].as_array().unwrap();
    let corrections: Vec<&Value> = rows
        .iter()
        .filter(|row| row["fingerprint"] == json!(print.key))
        .collect();
    assert_eq!(corrections.len(), 1);
    assert_eq!(corrections[0]["project"], json!(r.path()));
    assert_eq!(corrections[0]["label"], "Commands go in fenced code blocks");
    assert!(rows
        .iter()
        .any(|row| row["fingerprint"] == json!(review.key)));
    let all = r
        .checks
        .call(&app_caller(), ops::CHECKS_MISTAKES_LIST, &json!({}))
        .expect("list");
    let other: Vec<&Value> = all["mistakes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["fingerprint"] == json!(print.key))
        .collect();
    assert_eq!(other.len(), 2);
    assert!(other
        .iter()
        .any(|row| row["project"] == json!(elsewhere) && row["label"] == json!(unnamed())));
}

#[test]
fn an_agent_proposes_and_records_corrections_only_for_its_own_project() {
    let r = rig("act-scope");
    let elsewhere = r.data.display().to_string();
    let print = print_of("commands go in fenced code blocks").unwrap();
    Ledger::new(&r.data)
        .record_quiet(
            &elsewhere,
            &print,
            Hit {
                at_ms: 1_800_000_000_000,
                session: "s1".to_string(),
                source: Source::Correction,
                example: Example::default(),
            },
        )
        .unwrap();
    let propose = json!({"path": elsewhere, "fingerprint": print.key});
    let err = r
        .checks
        .call(&agent_caller(), ops::CHECKS_MISTAKES_PROPOSE, &propose)
        .expect_err("another project's correction");
    assert_eq!(reason(&err), "not_own_project");
    let record = |path: &str| json!({"path": path, "tool": "correction", "code": "fenced"});
    let err = r
        .checks
        .call(
            &agent_caller(),
            ops::CHECKS_MISTAKES_RECORD,
            &record(&elsewhere),
        )
        .expect_err("another project's correction");
    assert_eq!(reason(&err), "not_own_project");
    let mine = r
        .checks
        .call(
            &agent_caller(),
            ops::CHECKS_MISTAKES_RECORD,
            &record(&r.path()),
        )
        .expect("own project");
    assert_eq!(mine["mistake"]["fingerprint"], "correction:fenced");
    let lint = json!({"path": elsewhere, "tool": "clippy", "code": "needless_return"});
    r.checks
        .call(&agent_caller(), ops::CHECKS_MISTAKES_RECORD, &lint)
        .expect("other mistakes are not scoped");
    r.checks
        .call(&app_caller(), ops::CHECKS_MISTAKES_PROPOSE, &propose)
        .map(|_| ())
        .or_else(|e| match reason(&e).as_str() {
            "not_own_project" => Err(e),
            _ => Ok(()),
        })
        .expect("the app is not scoped");
}

#[test]
fn the_list_filters_on_a_source() {
    let r = rig("source");
    let ledger = Ledger::new(&r.data);
    let print = print_of("commands go in fenced code blocks").unwrap();
    let hit = |source| Hit {
        at_ms: 1_800_000_000_000,
        session: "s1".to_string(),
        source,
        example: Example::default(),
    };
    ledger
        .record_quiet(&r.path(), &print, hit(Source::Correction))
        .unwrap();
    let review = notchling_work::checks::ledger::guard_rule("LINT-X");
    ledger
        .record_quiet(&r.path(), &review, hit(Source::Guard))
        .unwrap();
    let all = r.checks.mistakes_list(&json!({})).unwrap();
    assert_eq!(all["mistakes"].as_array().unwrap().len(), 2);
    let only = r
        .checks
        .mistakes_list(&json!({"source": "correction"}))
        .unwrap();
    let rows = only["mistakes"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["fingerprint"], json!(print.key));
    assert!(r.checks.mistakes_list(&json!({"source": "chat"})).is_err());
}

#[derive(Default)]
struct FakeRunner {
    args: Mutex<Vec<Vec<String>>>,
    prompt: Mutex<Option<String>>,
    mode: Mutex<Option<u32>>,
    out: String,
    code: i32,
}

impl DelegateRunner for FakeRunner {
    fn run(&self, args: &[String]) -> (i32, String, String) {
        let file = args
            .iter()
            .position(|a| a == "--prompt-file")
            .and_then(|i| args.get(i + 1))
            .cloned()
            .unwrap_or_default();
        *self.mode.lock().unwrap() = std::fs::metadata(&file).ok().and_then(|m| file_mode(&m));
        *self.prompt.lock().unwrap() = std::fs::read_to_string(file).ok();
        self.args.lock().unwrap().push(args.to_vec());
        (self.code, self.out.clone(), "it broke\n".to_string())
    }
}

#[cfg(unix)]
fn file_mode(meta: &std::fs::Metadata) -> Option<u32> {
    Some(std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o777)
}

#[cfg(not(unix))]
fn file_mode(_meta: &std::fs::Metadata) -> Option<u32> {
    None
}

const READ_KEY: &str = "agy gemini-flash";

struct ReadPool;

impl Picker for ReadPool {
    fn picks(&self, role: &str) -> Vec<crate::checks_mistakes_build::Pick> {
        assert_eq!(role, "read");
        vec![(
            "agy".to_string(),
            "gemini-flash".to_string(),
            "low".to_string(),
        )]
    }

    fn first_ask(&self, _role: &str) -> Vec<String> {
        ["--waiting-since", "1800000000"].map(String::from).to_vec()
    }
}

fn two() -> Vec<Candidate> {
    ["No, fenced blocks.", "Why is it slow?"]
        .iter()
        .enumerate()
        .map(|(i, said)| Candidate {
            id: format!("c{i}"),
            session: "s1".to_string(),
            at_ms: 1,
            said: said.to_string(),
            after: "ok".to_string(),
        })
        .collect()
}

#[test]
fn the_classifier_runs_the_read_role_without_write_and_parses_the_reply() {
    let tmp = TempDir::new("checks-corrections-delegate");
    let reply = json!({"tool": "agy", "ok": true, "reply": "[{\"id\": 1, \"correction\": true, \"label\": \"commands go in fenced code blocks\"}, {\"id\": 2, \"correction\": false, \"label\": null}]"});
    let runner = Arc::new(FakeRunner {
        out: format!("{reply}\n"),
        ..Default::default()
    });
    let classifier = DelegateClassifier::new(runner.clone(), Arc::new(ReadPool), &tmp.path("data"));
    let verdicts = classifier
        .classify(
            "/p",
            READ_KEY,
            &two(),
            &["never commit to main".to_string()],
        )
        .expect("verdicts");
    assert_eq!(verdicts.len(), 2);
    assert!(verdicts[0].correction);
    assert_eq!(
        verdicts[0].label.as_deref(),
        Some("commands go in fenced code blocks")
    );
    assert!(!verdicts[1].correction);
    let args = runner.args.lock().unwrap()[0].clone();
    assert_eq!(args[0], "agy");
    assert!(args.contains(&"--json".to_string()));
    assert!(!args.contains(&"--write".to_string()));
    assert!(args.ends_with(&ReadPool.first_ask("read")));
    let folder = tmp.path("data").join(FOLDER).display().to_string();
    let at = args.iter().position(|a| a == "--folder").unwrap();
    assert_eq!(args[at + 1], folder);
    let prompt = runner.prompt.lock().unwrap().clone().unwrap();
    assert!(prompt.contains("No, fenced blocks."));
    assert!(prompt.contains("- never commit to main"));
    let left: Vec<_> = std::fs::read_dir(tmp.path("data").join(FOLDER))
        .unwrap()
        .collect();
    assert!(left.is_empty(), "the prompt file is removed after the run");
}

#[test]
fn a_failed_delegate_is_an_error() {
    let tmp = TempDir::new("checks-corrections-delegate-fail");
    let reply = json!({"tool": "agy", "ok": false, "error": "out of quota", "reply": ""});
    let runner = Arc::new(FakeRunner {
        out: format!("{reply}\n"),
        code: 1,
        ..Default::default()
    });
    let classifier = DelegateClassifier::new(runner, Arc::new(ReadPool), &tmp.path("data"));
    let err = classifier
        .classify("/p", READ_KEY, &two(), &[])
        .expect_err("failed");
    assert_eq!(err, DELEGATE_FAILED);
    let silent = Arc::new(FakeRunner::default());
    let classifier = DelegateClassifier::new(silent, Arc::new(ReadPool), &tmp.path("data"));
    assert_eq!(
        classifier
            .classify("/p", READ_KEY, &two(), &[])
            .expect_err("silent"),
        NO_ANSWER
    );
    let garbled = json!({"tool": "agy", "ok": true, "reply": "I think message 1 is one"});
    let runner = Arc::new(FakeRunner {
        out: format!("{garbled}\n"),
        ..Default::default()
    });
    let classifier = DelegateClassifier::new(runner, Arc::new(ReadPool), &tmp.path("data"));
    assert_eq!(
        classifier
            .classify("/p", READ_KEY, &two(), &[])
            .expect_err("garbled"),
        REPLY_UNREADABLE
    );
}

#[test]
fn the_prompt_file_is_private_and_old_ones_go_on_start() {
    let tmp = TempDir::new("checks-corrections-private");
    let folder = tmp.path("data").join(FOLDER);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("left-over.md"), "old prompt").unwrap();
    let reply = json!({"tool": "agy", "ok": true, "reply": "[]"});
    let runner = Arc::new(FakeRunner {
        out: format!("{reply}\n"),
        ..Default::default()
    });
    let classifier = DelegateClassifier::new(runner.clone(), Arc::new(ReadPool), &tmp.path("data"));
    assert!(!folder.join("left-over.md").exists());
    classifier
        .classify("/p", READ_KEY, &two(), &[])
        .expect("verdicts");
    if cfg!(unix) {
        assert_eq!(*runner.mode.lock().unwrap(), Some(0o600));
    }
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
}

fn agent(id: &str, cwd: &str, transcript: &Path) -> Agent {
    Agent {
        id: id.to_string(),
        name: id.to_string(),
        project: "repo".to_string(),
        cwd: cwd.to_string(),
        group: AgentGroup::Completed,
        label: "x".to_string(),
        detail: None,
        since_ms: 1,
        target: AgentTarget::Job("ab12cd34".to_string()),
        suggested_reply: None,
        transcript_path: Some(transcript.display().to_string()),
        host: "Background".to_string(),
        headless: false,
        config_dir: None,
        command: None,
        resume_session_id: None,
        at_prompt: false,
        node: None,
        worktree_path: None,
        blocker: None,
    }
}

const CODEX_ROLLOUT: &str = r#"{"timestamp":"2026-11-13T09:02:00.500Z","ordinal":5,"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Run cargo test to check."}]}}
{"timestamp":"2026-11-13T09:02:01.200Z","ordinal":12,"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"No, I told you: commands go in fenced blocks."}]}}
"#;

#[test]
fn a_codex_session_is_read_from_its_transcript() {
    let tmp = TempDir::new("checks-corrections-codex");
    let project = tmp.path("project");
    std::fs::create_dir_all(&project).unwrap();
    let project = project.display().to_string();
    let file = tmp.path("rollout.jsonl");
    std::fs::write(&file, CODEX_ROLLOUT).unwrap();
    let agents = vec![agent("codex:0001", &project, &file)];
    let found = LiveChats { agents: &agents }.sessions(&project);
    assert_eq!(found.len(), 1);
    let picked = candidates(&found[0].0, &found[0].1);
    assert_eq!(picked.len(), 1);
    assert_eq!(
        picked[0].said,
        "No, I told you: commands go in fenced blocks."
    );
    assert_eq!(picked[0].after, "Run cargo test to check.");
    assert!(picked[0].at_ms > 0);
    let user = found[0]
        .1
        .items
        .iter()
        .find(|i| {
            matches!(
                i.kind,
                notchling_engine::transcript::model::ItemKind::User { .. }
            )
        })
        .expect("a user message");
    assert!(user.id.starts_with("rollout/"), "{}", user.id);
    let elsewhere = vec![agent("codex:0002", "/somewhere/else", &file)];
    assert!(LiveChats { agents: &elsewhere }
        .sessions(&project)
        .is_empty());
}

#[test]
fn an_antigravity_session_is_not_scanned_and_the_status_says_so() {
    let r = rig("agy");
    let file = r.data.join("agy.jsonl");
    std::fs::write(&file, CODEX_ROLLOUT).unwrap();
    let agents = vec![agent("antigravity:0001", &r.path(), &file)];
    assert!(LiveChats { agents: &agents }.sessions(&r.path()).is_empty());
    let unread = r.status()["notScanned"].clone();
    assert!(
        unread
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t == "Antigravity"),
        "{unread}"
    );
}

#[test]
fn an_agent_reads_only_the_project_it_runs_in() {
    let r = rig("scope");
    r.checks
        .corrections_set(&json!({"path": r.path(), "on": true}))
        .unwrap();
    let elsewhere = r.data.display().to_string();
    r.checks
        .corrections_set(&json!({"path": elsewhere, "on": true}))
        .unwrap();
    let err = r
        .asks
        .call(
            &agent_caller(),
            ops::CHECKS_CORRECTIONS,
            &json!({"path": elsewhere}),
        )
        .expect_err("another project");
    assert_eq!(reason(&err), "not_own_project");
    let own = r
        .asks
        .call(&agent_caller(), ops::CHECKS_CORRECTIONS, &json!({}))
        .expect("its own project");
    let rows = own["corrections"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["path"], json!(r.path()));
    assert_eq!(r.status()["on"], true);
    let all = r
        .asks
        .call(&app_caller(), ops::CHECKS_CORRECTIONS, &json!({}))
        .expect("the app lists every project");
    assert_eq!(all["corrections"].as_array().unwrap().len(), 2);
}

#[test]
fn an_agent_with_no_folder_reads_nothing() {
    let tmp = TempDir::new("checks-corrections-no-folder");
    let room = Arc::new(FakeRoom::default());
    let inbox = InboxOps::new(tmp.path("inbox"), room.clone());
    let consent = consent_as(
        room,
        inbox,
        Arc::new(MemorySink::new()),
        Arc::new(crate::acting_ops::now_ms),
        verified("s-test"),
    );
    let checks = ChecksOps::with_data(Arc::new(|| 1), Some(&tmp.path("data")), None);
    let asks = ChecksAsks::new(consent.clone(), checks);
    let err = asks
        .call(
            &agent_caller(),
            ops::CHECKS_CORRECTIONS,
            &json!({"path": "/p"}),
        )
        .expect_err("no folder");
    assert_eq!(reason(&err), "not_own_project");
    consent.close();
}

#[test]
fn the_card_and_status_name_the_reader() {
    let r = bare_rig("reader");
    assert_eq!(r.status()["reader"], Value::Null);
    let err = r.request(true).expect_err("no reader");
    assert_eq!(reason(&err), "no_reader");
    let err = r
        .checks
        .corrections_set(&json!({"path": r.path(), "on": true}))
        .expect_err("no reader");
    assert_eq!(reason(&err), "no_reader");
    r.set_reader();
    let reply = r.request(true).expect("ask");
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    let row = r.consent.get_row(&id).unwrap();
    let title = reader_title(&(
        "agy".to_string(),
        "gemini-flash".to_string(),
        "low".to_string(),
    ));
    assert_eq!(title, "Antigravity CLI (gemini-flash)");
    assert_eq!(row.facts[1]["line"], "consent-checks-corrections-reader");
    assert_eq!(row.facts[1]["args"]["reader"], json!(title));
    assert_eq!(row.facts[2]["line"], "consent-checks-corrections-not-read");
    assert!(row.facts[2]["args"]["tools"]
        .as_str()
        .unwrap()
        .contains("Antigravity"));
    assert_eq!(r.status()["reader"], json!(title));
    assert_eq!(
        r.checks.corrections_reader().map(|p| p.0),
        Some("agy".to_string())
    );
}

#[test]
fn a_new_reader_needs_a_new_yes() {
    let r = rig("reader-change");
    let store = r.checks.corrections_store().unwrap();
    store.approve(&r.path(), "codex gpt-old").unwrap();
    let shown = r.status();
    assert_eq!(shown["approvedReader"], "codex gpt-old");
    assert_eq!(shown["readerChanged"], true);
    let runner = Arc::new(FakeRunner::default());
    let classifier = DelegateClassifier::new(runner.clone(), Arc::new(ReadPool), &r.data);
    assert_eq!(
        classifier
            .classify("/p", "codex gpt-old", &two(), &[])
            .expect_err("pinned"),
        READER_CHANGED
    );
    let scanned = r.checks.scan_corrections(&[], &classifier);
    assert_eq!(scanned[0].error.as_deref(), Some(READER_CHANGED));
    assert!(runner.args.lock().unwrap().is_empty());
    let err = r
        .checks
        .corrections_set(&json!({"path": r.path(), "on": true, "reader": "codex gpt-old"}))
        .expect_err("not the reader now");
    assert_eq!(reason(&err), READER_CHANGED);
    let reply = r.request(true).expect("asks again");
    assert_eq!(reply["state"], "waiting", "{reply}");
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    r.apply(&id).expect("apply");
    let shown = r.status();
    assert_eq!(shown["approvedReader"], READ_KEY);
    assert_eq!(shown["readerChanged"], false);
    assert_eq!(reason(&r.request(true).expect_err("same")), "no_change");
}

#[test]
fn a_scan_with_nothing_on_reads_no_session() {
    let r = rig("scan-off");
    let runner = Arc::new(FakeRunner::default());
    let classifier = DelegateClassifier::new(runner.clone(), Arc::new(ReadPool), &r.data);
    assert!(!r.checks.corrections_on_any());
    assert!(r.checks.scan_corrections(&[], &classifier).is_empty());
    assert!(runner.args.lock().unwrap().is_empty());
    r.checks
        .corrections_set(&json!({"path": r.path(), "on": true}))
        .unwrap();
    assert!(r.checks.corrections_on_any());
    let scanned = r.checks.scan_corrections(&[], &classifier);
    assert_eq!(scanned.len(), 1);
    assert_eq!(scanned[0].read, 0);
    assert!(runner.args.lock().unwrap().is_empty());
}

#[test]
fn a_run_that_reads_the_chats_is_no_session_of_the_users() {
    use notchling_engine::sessions::own_runs::is_own_run;
    let tmp = TempDir::new("checks-corrections-own-run");
    let runner = Arc::new(FakeRunner {
        code: 1,
        ..Default::default()
    });
    let data = tmp.path("data");
    let classifier = DelegateClassifier::new(runner.clone(), Arc::new(ReadPool), &data);
    assert!(classifier.classify("/p", READ_KEY, &two(), &[]).is_err());
    let args = runner.args.lock().unwrap()[0].clone();
    let at = args.iter().position(|a| a == "--folder").unwrap();
    std::fs::write(data.join(notchling_engine::store::DB_NAME), "").unwrap();
    assert!(is_own_run(&args[at + 1]), "{}", args[at + 1]);
}

#[test]
fn delegate_args_add_the_account_only_for_claude() {
    let pick = ("claude".to_string(), "haiku".to_string(), String::new());
    let args = delegate_args(&pick, Path::new("/d"), Path::new("/d/p.md"));
    assert_eq!(
        &args[..5],
        ["claude", "--model", "haiku", "--account", "auto"]
    );
    assert!(!args.contains(&"--effort".to_string()));
    let pick = ("codex".to_string(), String::new(), "low".to_string());
    let args = delegate_args(&pick, Path::new("/d"), Path::new("/d/p.md"));
    assert_eq!(&args[..3], ["codex", "--effort", "low"]);
    assert!(!args.contains(&"--account".to_string()));
}

#[test]
fn a_read_that_found_no_room_goes_on_waiting() {
    let tmp = TempDir::new("checks-corrections-waits");
    for (code, kept) in [("no_room", true), ("limit_hit", false)] {
        let reply = json!({"tool": "codex", "ok": false, "code": code, "error": "no", "reply": ""});
        let runner = Arc::new(FakeRunner {
            out: reply.to_string(),
            code: 1,
            ..Default::default()
        });
        let pool = Arc::new(Waiting::default());
        let classifier = DelegateClassifier::new(runner, pool.clone(), &tmp.path("data"));
        let job = on_job("corrections p");
        let read = classifier.classify("p", "codex gpt-6-sol", &two(), &[]);
        drop(job);
        assert_eq!(read.expect_err("failed"), DELEGATE_FAILED);
        assert_eq!(*pool.told.lock().unwrap(), [true]);
        assert_eq!(pool.still("corrections p", ROLE), kept, "{code}");
    }
}
