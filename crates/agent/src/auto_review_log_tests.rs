use super::*;
use crate::permission::{Mode, Permissions};
use crate::sandbox_permissions::Access;
use serde_json::json;
use std::sync::Mutex;

type Entry = (String, String, Option<String>, String);

#[derive(Default)]
struct Journal(Mutex<Vec<Entry>>);

impl ReviewLog for Journal {
    fn decided(&self, decided: &Decided) {
        self.0.lock().unwrap().push((
            decided.tool.to_string(),
            decided.state.to_string(),
            decided.model.map(str::to_string),
            decided.reason.to_string(),
        ));
    }
}

struct Fixed(Result<Ruling, String>);

impl Reviewer for Fixed {
    fn review(&self, _review: &Review) -> Result<Ruling, String> {
        self.0.clone()
    }

    fn model(&self) -> Option<String> {
        Some("judge-1".to_string())
    }
}

fn permissions(answer: Result<Ruling, String>, journal: &Arc<Journal>) -> Permissions {
    Permissions::new(Mode::Auto, None)
        .with_reviewer(Arc::new(Fixed(answer)))
        .with_review_log(journal.clone())
}

fn build(permissions: &mut Permissions) -> Verdict {
    let input = json!({"command": "cargo build", "unsandboxed": true});
    let detail = input.to_string();
    let request = Request {
        class: Class::Shell,
        tool: "Bash",
        detail: &detail,
        grant: format!("Bash:{detail}"),
    };
    permissions.decide_access(
        &request,
        &Access::Shell { sandboxed: false },
        &input,
        &Masker::none(),
        &mut |_, _, _| {},
    )
}

#[test]
fn every_reviewer_decision_is_tallied_and_logged_with_its_model() {
    let journal = Arc::new(Journal::default());
    let mut allowing = permissions(Ok(Ruling::Allow("Ordinary build step.".into())), &journal);
    assert!(matches!(build(&mut allowing), Verdict::Run));
    let tally = allowing.review_tally();
    assert_eq!((tally.allowed, tally.asked, tally.denied), (1, 0, 0));
    assert_eq!(allowing.reviewer_model().as_deref(), Some("judge-1"));
    let seen = journal.0.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].0, "Bash");
    assert_eq!(seen[0].1, "allow");
    assert_eq!(seen[0].2.as_deref(), Some("judge-1"));
    assert_eq!(seen[0].3, "Ordinary build step.");
}

#[test]
fn a_refusal_and_a_failed_reviewer_are_tallied_apart() {
    let journal = Arc::new(Journal::default());
    let mut denying = permissions(Ok(Ruling::Deny("Looks risky.".into())), &journal);
    assert!(matches!(build(&mut denying), Verdict::Refused(_)));
    let mut broken = permissions(Err("timed out".into()), &journal);
    build(&mut broken);
    let (a, b) = (denying.review_tally(), broken.review_tally());
    assert_eq!((a.allowed, a.asked, a.denied), (0, 0, 1));
    assert_eq!((b.allowed, b.asked, b.denied), (0, 1, 0));
    let seen = journal.0.lock().unwrap().clone();
    let states: Vec<&str> = seen.iter().map(|e| e.1.as_str()).collect();
    assert_eq!(states, ["deny", "ask"]);
}

#[test]
fn the_wire_args_carry_the_verdict_and_only_the_reason_length() {
    let decided = Decided {
        tool: "Bash",
        state: "deny",
        model: Some("judge-1"),
        unreached: Some("claude-sonnet-5-5"),
        reason: "writes outside the folder",
    };
    let args = review_args("s1", &decided);
    assert_eq!(args["session"], "s1");
    assert_eq!(args["tool"], "Bash");
    assert_eq!(args["verdict"], "deny");
    assert_eq!(args["model"], "judge-1");
    assert_eq!(args["unreached"], "claude-sonnet-5-5");
    assert_eq!(args["reasonChars"], 25);
    assert!(!args.to_string().contains("outside"));
    let bare = review_args(
        "s1",
        &Decided {
            tool: "Bash",
            state: "ask",
            model: None,
            unreached: None,
            reason: "",
        },
    );
    assert!(bare.get("model").is_none());
    assert!(bare.get("unreached").is_none());
}
