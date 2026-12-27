use super::*;
use crate::mcp::vault::{Used, Vault};
use crate::output::{Format, Printer};
use crate::permission::{Mode, Permissions};
use crate::run::Event;
use crate::sandbox_permissions::Access;
use crate::tools::Class;
use notchling_engine::vault::VaultEntry;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

struct FakeCards {
    open: Result<(), String>,
    reply: Result<Reply, String>,
    opened: Mutex<Vec<Card>>,
    waited: Mutex<Vec<(String, Duration)>>,
    withdrawn: Mutex<Vec<String>>,
}

impl FakeCards {
    fn new(reply: Result<Reply, String>) -> Arc<FakeCards> {
        Arc::new(FakeCards {
            open: Ok(()),
            reply,
            opened: Mutex::new(Vec::new()),
            waited: Mutex::new(Vec::new()),
            withdrawn: Mutex::new(Vec::new()),
        })
    }

    fn down() -> Arc<FakeCards> {
        Arc::new(FakeCards {
            open: Err("Notchling isn't running".into()),
            reply: Ok(Reply::Allow),
            opened: Mutex::new(Vec::new()),
            waited: Mutex::new(Vec::new()),
            withdrawn: Mutex::new(Vec::new()),
        })
    }

    fn withdrawn(&self) -> Vec<String> {
        self.withdrawn.lock().unwrap().clone()
    }

    fn opened(&self) -> Vec<Card> {
        self.opened.lock().unwrap().clone()
    }

    fn waited(&self) -> Vec<(String, Duration)> {
        self.waited.lock().unwrap().clone()
    }
}

impl Cards for FakeCards {
    fn open(&self, card: &Card) -> Result<String, String> {
        self.open.clone()?;
        let mut opened = self.opened.lock().unwrap();
        opened.push(card.clone());
        Ok(format!("card-{}", opened.len()))
    }

    fn wait(&self, id: &str, limit: Duration, _cancel: &AtomicBool) -> Result<Reply, String> {
        self.waited.lock().unwrap().push((id.to_string(), limit));
        self.reply.clone()
    }

    fn withdraw(&self, id: &str) {
        self.withdrawn.lock().unwrap().push(id.to_string());
    }
}

struct CardVault(Arc<FakeCards>);

impl Vault for CardVault {
    fn entries(&self, _names: &[String]) -> Result<Vec<VaultEntry>, String> {
        Err("no vault here".into())
    }

    fn values(
        &self,
        _names: &[String],
        _command: &str,
        _folder: &Path,
        _limit: Duration,
        _cancel: &AtomicBool,
    ) -> Result<Used, String> {
        Err("no vault here".into())
    }

    fn cards(&self) -> Option<Arc<dyn Cards>> {
        Some(self.0.clone())
    }
}

type Log = Vec<(String, String, Option<String>)>;

fn on_cards(mode: Mode, cards: Arc<FakeCards>) -> Permissions {
    Permissions::headless(mode).with_cards(CardAsk {
        cards,
        limit: Duration::from_secs(30),
        cancel: Arc::new(AtomicBool::new(false)),
    })
}

fn bash(permissions: &mut Permissions, command: &str, masker: &Masker) -> (Verdict, Log) {
    let input = json!({"command": command});
    let request = Request {
        class: Class::Shell,
        tool: "Bash",
        detail: command,
        grant: format!("Bash:{command}"),
    };
    let mut log = Vec::new();
    let verdict = permissions.decide_access(
        &request,
        &Access::Shell { sandboxed: true },
        &input,
        masker,
        &mut |state: &str, by: &str, reason: Option<&str>| {
            log.push((
                state.to_string(),
                by.to_string(),
                reason.map(str::to_string),
            ))
        },
    );
    (verdict, log)
}

fn args(extra: &[&str]) -> crate::cli::Args {
    let mut all = vec!["-p".to_string(), "hello".to_string()];
    all.extend(extra.iter().map(|s| s.to_string()));
    crate::cli::parse(&all).unwrap()
}

#[test]
fn a_headless_ask_opens_one_card_and_waits() {
    let cards = FakeCards::new(Ok(Reply::Allow));
    let mut permissions = on_cards(Mode::Ask, cards.clone());
    permissions.set_folder(PathBuf::from("/work/project"));
    let (verdict, log) = bash(&mut permissions, "cargo build", &Masker::none());
    assert_eq!(verdict, Verdict::Run);
    let opened = cards.opened();
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0].tool, "Bash");
    assert_eq!(opened[0].summary, "cargo build");
    assert_eq!(opened[0].folder, "/work/project");
    assert_eq!(
        cards.waited(),
        [("card-1".to_string(), Duration::from_secs(30))]
    );
    assert_eq!(
        log,
        [
            (
                "waiting".to_string(),
                BY_CARD.to_string(),
                Some("card-1".to_string())
            ),
            ("allow".to_string(), BY_CARD.to_string(), None),
        ]
    );
}

#[test]
fn allow_runs_that_one_call_and_saves_no_rule() {
    let cards = FakeCards::new(Ok(Reply::Allow));
    let mut permissions = on_cards(Mode::Edits, cards.clone());
    for _ in 0..2 {
        let (verdict, _) = bash(&mut permissions, "make", &Masker::none());
        assert_eq!(verdict, Verdict::Run);
    }
    assert_eq!(cards.opened().len(), 2);
    let keys: Vec<_> = cards.opened().iter().map(|c| c.key.clone()).collect();
    assert_ne!(keys[0], keys[1]);
}

#[test]
fn deny_on_the_card_refuses_the_call() {
    let cards = FakeCards::new(Ok(Reply::Deny));
    let mut permissions = on_cards(Mode::Ask, cards.clone());
    let (verdict, log) = bash(&mut permissions, "make", &Masker::none());
    let Verdict::Refused(reason) = verdict else {
        panic!("expected a refusal");
    };
    assert!(reason.contains("denied"), "{reason}");
    let last = log.last().unwrap();
    assert_eq!((last.0.as_str(), last.1.as_str()), ("deny", BY_CARD));
}

#[test]
fn no_answer_in_time_refuses_the_call() {
    let cards = FakeCards::new(Ok(Reply::Timeout));
    let mut permissions = on_cards(Mode::Ask, cards.clone());
    let (verdict, log) = bash(&mut permissions, "make", &Masker::none());
    assert!(matches!(verdict, Verdict::Refused(ref r) if r.contains("30 seconds")));
    assert_eq!(cards.opened().len(), 1);
    assert_eq!(log.last().unwrap().1, BY_CARD);
}

#[test]
fn a_card_that_cannot_be_read_refuses() {
    let cards = FakeCards::new(Err("connection lost".into()));
    let mut permissions = on_cards(Mode::Ask, cards);
    let (verdict, _) = bash(&mut permissions, "make", &Masker::none());
    assert!(matches!(verdict, Verdict::Refused(_)));
}

#[test]
fn no_daemon_refuses_and_never_waits() {
    let cards = FakeCards::down();
    let mut permissions = on_cards(Mode::Ask, cards.clone());
    let (verdict, log) = bash(&mut permissions, "make", &Masker::none());
    let Verdict::Refused(reason) = verdict else {
        panic!("expected a refusal");
    };
    assert!(reason.contains("Notchling isn't running"), "{reason}");
    assert!(cards.waited().is_empty());
    assert_eq!(log.len(), 1);
    assert_eq!((log[0].0.as_str(), log[0].1.as_str()), ("deny", BY_CARD));
}

#[test]
fn without_cards_a_headless_ask_is_refused_at_once() {
    let mut permissions = Permissions::headless(Mode::Ask);
    let (verdict, log) = bash(&mut permissions, "make", &Masker::none());
    assert!(matches!(verdict, Verdict::Refused(_)));
    assert_eq!(log.last().unwrap().1, "mode");
}

#[test]
fn the_card_hides_secrets() {
    let secret = "sk-live-abcdefgh12345678";
    let cards = FakeCards::new(Ok(Reply::Deny));
    let mut permissions = on_cards(Mode::Ask, cards.clone());
    let command = format!("curl -H 'Authorization: Bearer {secret}' https://x.example");
    let _ = bash(&mut permissions, &command, &Masker::of(&[secret]));
    let opened = cards.opened();
    assert_eq!(opened.len(), 1);
    assert!(!opened[0].summary.contains(secret), "{}", opened[0].summary);
}

#[test]
fn a_long_call_is_cut_but_keeps_its_warnings() {
    let cards = FakeCards::new(Ok(Reply::Deny));
    let mut permissions = on_cards(Mode::Ask, cards.clone());
    let command = format!("echo {}", "a".repeat(400));
    let detail = format!("{command}\n(3 more lines) [without sandbox]");
    let _ = bash(&mut permissions, &detail, &Masker::none());
    let summary = &cards.opened()[0].summary;
    assert!(summary.contains("… (+105 chars not shown)"), "{summary}");
    assert!(
        summary.ends_with("(3 more lines) [without sandbox]"),
        "{summary}"
    );
}

#[test]
fn the_outside_folder_warning_survives_the_cut() {
    let detail = format!(
        "{} [outside the session folder: /Users/me/.ssh/config] [without sandbox]",
        "x".repeat(500)
    );
    let shown = summary(&detail);
    assert!(shown.contains("(+200 chars not shown)"), "{shown}");
    assert!(
        shown.ends_with("[outside the session folder: /Users/me/.ssh/config] [without sandbox]"),
        "{shown}"
    );
    assert_eq!(summary("ls [without sandbox]"), "ls [without sandbox]");
    let networked = format!("{}\n(3 more lines) [with the network]", "x".repeat(500));
    let shown = summary(&networked);
    assert!(
        shown.ends_with("(3 more lines) [with the network]"),
        "{shown}"
    );
    assert_eq!(summary("ls"), "ls");
}

fn made_up_token(kind: &str) -> String {
    let body = "QWJDZEVmR2hJaktsTW5PcFFyU3RVdld4WXpf".repeat(8);
    format!("{kind}1234567_eyJGYWtlIjoiMSJ9.eyJNYWRlVXAi_{body}.U2lnbmF0dXJl-RmFrZQ_c2hvcnQ")
}

fn nothing_left(kind: &str, token: &str, out: &str) {
    for at in kind.len()..token.len() - 5 {
        let piece = &token[at..at + 6];
        assert!(!out.contains(piece), "{piece} survived in {out}");
    }
}

#[test]
fn a_github_token_of_the_new_shape_is_hidden_to_its_end() {
    for kind in ["ghs_", "ghp_", "gho_", "ghu_", "ghr_", "github_pat_"] {
        let token = made_up_token(kind);
        for text in [
            format!("echo {token}"),
            format!("echo '{token}', then"),
            format!("git clone https://x:{token}@host/o/r.git"),
            format!("git clone https://{token}@host/o/r.git"),
            format!("open https://host/{token}/x"),
        ] {
            let out = redact(&text);
            nothing_left(kind, &token, &out);
            assert!(out.contains(HIDDEN), "{out}");
        }
        assert_eq!(redact(&format!("saw {token}.")), format!("saw {HIDDEN}."));
    }
    let plain = "grep ghs_installation_token_format src";
    assert_eq!(redact(plain), plain);
}

#[test]
fn a_github_token_of_the_new_shape_is_hidden_wherever_it_starts() {
    for before in [r"\n", r"\t", r"\u0022", "x", "7", "_"] {
        for kind in ["ghs_", "ghp_", "gho_", "ghu_", "ghr_"] {
            let token = made_up_token(kind);
            assert_eq!(
                redact(&format!(r#"echo "saw{before}{token}\n end""#)),
                format!(r#"echo "saw{before}{HIDDEN}\n end""#)
            );
        }
    }
}

#[test]
fn file_names_that_start_like_a_github_token_stay() {
    for plain in [
        "unzip ghr_v0.16.2_darwin_amd64.zip",
        "cat docs/ghp_migration/2026-notes.md",
        "cat docs/github_pat_notes.V2-2026-12-27.md",
        "cat laughs_monkeyJungle-and-more-ordinary-words",
    ] {
        assert_eq!(redact(plain), plain);
    }
}

#[test]
fn secrets_the_masker_never_saw_are_hidden_by_their_shape() {
    let cases = [
        (
            "curl -H 'Authorization: Bearer abcdef1234567890xyz' x",
            "abcdef1234567890xyz",
        ),
        ("OPENAI_API_KEY=plainvalue99 run", "plainvalue99"),
        ("export GITHUB_TOKEN=\"quoted secret\"", "quoted secret"),
        ("git clone https://me:hunter2pass@host/x", "hunter2pass"),
        ("echo sk-proj-AbCdEf123456", "sk-proj-AbCdEf123456"),
        ("echo ghp_0123456789abcdefABCD", "ghp_0123456789abcdefABCD"),
        ("echo AKIAABCDEFGHIJKLMNOP", "AKIAABCDEFGHIJKLMNOP"),
        (
            "curl 'https://x.example/?access_token=tok123456&b=1'",
            "tok123456",
        ),
        ("curl -H 'x-api-key: k1k2k3k4k5'", "k1k2k3k4k5"),
        ("mysql --password=s3cr3t", "s3cr3t"),
        ("mysql --password hunter2xyz db", "hunter2xyz"),
        ("mysql -u root -pS3cretPw db", "S3cretPw"),
        ("curl -u admin:hunter2xyz https://x", "hunter2xyz"),
        ("tool --token 'tok en value'", "tok en value"),
    ];
    for (command, secret) in cases {
        let cards = FakeCards::new(Ok(Reply::Deny));
        let mut permissions = on_cards(Mode::Ask, cards.clone());
        let _ = bash(&mut permissions, command, &Masker::none());
        let shown = &cards.opened()[0].summary;
        assert!(!shown.contains(secret), "{command} -> {shown}");
        assert!(shown.contains(HIDDEN), "{command} -> {shown}");
    }
    assert_eq!(redact("cargo build --release"), "cargo build --release");
}

#[test]
fn the_folder_and_reason_are_masked_and_flattened() {
    let secret = "folder-secret-123456";
    let cards = FakeCards::new(Ok(Reply::Deny));
    let mut permissions = on_cards(Mode::Ask, cards.clone());
    permissions.set_folder(PathBuf::from(format!("/work/{secret}/a\nWhy: forged")));
    let _ = bash(&mut permissions, "make", &Masker::of(&[secret]));
    let folder = &cards.opened()[0].folder;
    assert!(!folder.contains(secret), "{folder}");
    assert!(!folder.contains('\n'), "{folder}");
    let card = card_for(
        &Request {
            class: Class::Mcp,
            tool: "mcp__x__do\nFolder: /safe",
            detail: "line one\nWhy: forged",
            grant: String::new(),
        },
        &Masker::none(),
        Some(Why::Reviewer("ok\nFolder: /fake")),
        "/work",
        Duration::from_secs(1),
    );
    assert!(!card.tool.contains('\n'));
    assert!(!card.summary.contains('\n'));
    assert!(!card.reason.as_deref().unwrap_or("").contains('\n'));
    assert!(card.from_reviewer);
    let fact = card_for(
        &Request {
            class: Class::Shell,
            tool: "Bash",
            detail: "git push",
            grant: String::new(),
        },
        &Masker::none(),
        Some(Why::Fact("Pushes are kept for you.")),
        "/work",
        Duration::from_secs(1),
    );
    assert!(!fact.from_reviewer);
}

#[test]
fn what_already_ran_is_said_after_any_reason() {
    let told = crate::words::already_ran();
    let request = Request {
        class: Class::Shell,
        tool: "Bash",
        detail: "make",
        grant: String::new(),
    };
    let long = "why ".repeat(200);
    for (why, starts) in [(None, told), (Some(Why::Reviewer(&long)), "why why")] {
        let limit = Duration::from_secs(1);
        let mut card = card_for(&request, &Masker::none(), why, "/work", limit);
        card.add(told);
        let reason = card.reason.unwrap();
        assert!(reason.starts_with(starts), "{reason}");
        assert!(reason.ends_with(told), "{reason}");
        assert!(reason.chars().count() <= REASON_MAX, "{reason}");
    }
}

#[test]
fn a_card_left_without_an_answer_is_withdrawn() {
    for reply in [Ok(Reply::Timeout), Err("the run was stopped".to_string())] {
        let cards = FakeCards::new(reply);
        let mut permissions = on_cards(Mode::Ask, cards.clone());
        let (verdict, _) = bash(&mut permissions, "make", &Masker::none());
        assert!(matches!(verdict, Verdict::Refused(_)));
        assert_eq!(cards.withdrawn(), ["card-1".to_string()]);
    }
    for reply in [Reply::Allow, Reply::Deny] {
        let cards = FakeCards::new(Ok(reply));
        let mut permissions = on_cards(Mode::Ask, cards.clone());
        let _ = bash(&mut permissions, "make", &Masker::none());
        assert!(cards.withdrawn().is_empty());
    }
    let cards = FakeCards::down();
    let mut permissions = on_cards(Mode::Ask, cards.clone());
    let _ = bash(&mut permissions, "make", &Masker::none());
    assert!(cards.withdrawn().is_empty());
}

#[test]
fn fail_on_deny_makes_no_card() {
    let cards = FakeCards::new(Ok(Reply::Allow));
    let vault: Arc<dyn Vault> = Arc::new(CardVault(cards));
    let cancel = Arc::new(AtomicBool::new(false));
    let plain = args(&[]);
    let refusing = args(&["--fail-on-deny"]);
    assert!(crate::cli_run::card_ask(&plain, Some(&vault), &cancel).is_some());
    assert!(crate::cli_run::card_ask(&refusing, Some(&vault), &cancel).is_none());
    assert!(crate::cli_run::card_ask(&plain, None, &cancel).is_none());
}

#[test]
fn the_card_waits_as_long_as_ask_timeout_says() {
    let cards = FakeCards::new(Ok(Reply::Allow));
    let vault: Arc<dyn Vault> = Arc::new(CardVault(cards));
    let cancel = Arc::new(AtomicBool::new(false));
    let plain = args(&[]);
    assert_eq!(plain.ask_timeout, TIMEOUT_DEFAULT);
    let short = args(&["--ask-timeout", "45"]);
    let card = crate::cli_run::card_ask(&short, Some(&vault), &cancel).unwrap();
    assert_eq!(card.limit, Duration::from_secs(45));
    assert_eq!(args(&["--ask-timeout", "999999"]).ask_timeout, TIMEOUT_MAX);
    assert!(crate::cli::parse(&["--ask-timeout".to_string(), "0".to_string()]).is_err());
    assert!(parse_timeout("soon").is_err());
}

#[test]
fn stream_json_carries_the_card_id() {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    {
        let mut printer = Printer::new(Format::StreamJson, &mut out, &mut err);
        printer.event(&Event::Note {
            kind: CARD_NOTE,
            text: "q-42",
        });
    }
    let line: serde_json::Value =
        serde_json::from_slice(out.split(|b| *b == b'\n').next().unwrap()).unwrap();
    assert_eq!(line["type"], "note");
    assert_eq!(line["kind"], CARD_NOTE);
    assert_eq!(line["card"], "q-42");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    {
        let mut printer = Printer::new(Format::Text, &mut out, &mut err);
        printer.event(&Event::Note {
            kind: CARD_NOTE,
            text: "q-42",
        });
    }
    let said = String::from_utf8(err).unwrap();
    assert!(said.contains("q-42"), "{said}");
    assert!(out.is_empty());
}
