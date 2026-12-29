use super::*;
use crate::contract::conformance::{check, Checked};
use crate::contract::{baseline, Capability, Kind, Registry, Removal};
use serde_json::json;
use std::cell::RefCell;

struct Host<'a> {
    ran: RefCell<Vec<String>>,
    answer: &'a dyn Fn(usize, &str) -> Result<Value, StartError>,
}

impl<'a> Host<'a> {
    fn new(answer: &'a dyn Fn(usize, &str) -> Result<Value, StartError>) -> Host<'a> {
        Host {
            ran: RefCell::new(Vec::new()),
            answer,
        }
    }
}

impl StartHost for Host<'_> {
    fn run(&self, op: &str, _args: &Value) -> Result<Value, StartError> {
        let nth = self.ran.borrow().len();
        self.ran.borrow_mut().push(op.to_string());
        (self.answer)(nth, op)
    }
}

fn no() -> StartError {
    StartError::Host(json!({"message": "no"}))
}

fn asked(message: Option<&str>) -> Start {
    Start {
        folder: "/work/a".to_string(),
        message: message.map(str::to_string),
        ..Start::default()
    }
}

#[test]
fn an_agent_can_open_every_tool_that_can_start_a_session() {
    let registry = Registry::standard();
    let gaps = baseline::entries(baseline::GAPS).unwrap();
    let root = std::env::temp_dir();
    for tool in Tool::PROVIDERS {
        if registry.support(tool, Capability::SessionNew).kind() != Kind::Native {
            continue;
        }
        let agent = registry.support(tool, Capability::SessionNewAgent).kind();
        assert_eq!(agent, Kind::Native, "{}", tool.name());
        let entry = format!("{} {}", tool.name(), Capability::SessionNewAgent.id());
        assert!(!gaps.contains(&entry), "{entry} is back in gaps.json");
        assert!(registry.is_wired(tool, Capability::SessionNewAgent));
        assert_eq!(
            check(&registry, tool, Capability::SessionNewAgent, &root),
            Checked::Passed
        );
    }
}

#[test]
fn every_tool_says_whether_it_asks_and_whether_it_has_the_network() {
    let start = asked(Some("hi"));
    for tool in Tool::PROVIDERS {
        let alone = of(tool).asks(&start) == Asks::Never;
        assert_eq!(alone, tool == Tool::Codex, "{}", tool.name());
        let usual = match tool {
            Tool::Notchling => Network::WhenAllowed,
            _ => Network::Open,
        };
        let off = match tool {
            Tool::Codex => Network::Closed,
            _ => usual,
        };
        for (said, network) in [
            (json!({"checked": true}), usual),
            (json!({"checked": true, "network": true}), usual),
            (json!({"checked": true, "network": false}), off),
        ] {
            let answer = |_: usize, _: &str| Ok(said.clone());
            let ready = of(tool).check(&start, &Host::new(&answer)).unwrap();
            assert_eq!(ready.network, network, "{} {said}", tool.name());
        }
    }
}

#[test]
fn the_mode_of_a_notchling_agent_says_who_decides_and_what_its_network_does() {
    let answer = |_: usize, _: &str| Ok(json!({}));
    let starter = of(Tool::Notchling);
    for (mode, asks, network) in [
        ("plan", Asks::BeforeActing, Network::ReadsWhenAllowed),
        ("ask", Asks::BeforeActing, Network::WhenAllowed),
        ("edits", Asks::BeforeActing, Network::WhenAllowed),
        ("auto", Asks::ReviewerDecides, Network::WhenAllowed),
    ] {
        let mut start = asked(Some("hi"));
        start.mode = Some(mode.to_string());
        assert_eq!(starter.asks(&start), asks, "{mode}");
        let ready = starter.check(&start, &Host::new(&answer)).unwrap();
        assert_eq!(ready.network, network, "{mode}");
    }
}

#[test]
fn every_tool_says_what_removing_a_session_leaves() {
    let registry = Registry::standard();
    let left = |tool: Tool| registry.of(tool).removal();
    assert_eq!(left(Tool::Claude), Removal::KeepsConversation);
    assert_eq!(left(Tool::Codex), Removal::ForGood);
    assert_eq!(left(Tool::Antigravity), Removal::KeepsConversation);
    assert_eq!(left(Tool::Notchling), Removal::ToTrash);
}

#[test]
fn a_tool_that_starts_with_its_first_turn_needs_a_message() {
    for tool in Tool::PROVIDERS {
        let needs = matches!(of(tool).takes(Part::Message), Takes::Needs(_));
        let mut start = asked(None);
        start.model = Some("model-1".to_string());
        assert_eq!(misfit(of(tool), &start).is_some(), needs, "{}", tool.name());
        start.message = Some("hi".to_string());
        assert_eq!(misfit(of(tool), &start), None, "{}", tool.name());
    }
    assert!(misfit(of(Tool::Codex), &asked(None))
        .unwrap()
        .contains("first message"));
    assert!(misfit(of(Tool::Antigravity), &asked(None))
        .unwrap()
        .contains("first message"));
}

#[test]
fn a_folder_is_trusted_only_after_a_refusal_and_only_when_the_card_said_so() {
    let refused_once = |nth: usize, _: &str| match nth {
        0 => Err(no()),
        _ => Ok(json!({"jobId": "6ce4c19c"})),
    };
    let mut start = asked(None);
    let host = Host::new(&refused_once);
    assert_eq!(of(Tool::Claude).start(&start, &host), Err(no()));
    assert_eq!(*host.ran.borrow(), ["session.new"]);
    start.trusts = true;
    let host = Host::new(&refused_once);
    let started = of(Tool::Claude).start(&start, &host).unwrap();
    assert_eq!(started.session.as_deref(), Some("6ce4c19c"));
    assert_eq!(
        *host.ran.borrow(),
        ["session.new", "folder.trust", "session.new"]
    );
}

#[test]
fn a_refused_effort_stops_the_new_session_before_its_message() {
    let answer = |_: usize, op: &str| match op {
        "agent.set_option" => Err(no()),
        _ => Ok(json!({"session": "notchling:5a1b0001"})),
    };
    let host = Host::new(&answer);
    let start = Start {
        effort: Some("high".to_string()),
        ..asked(Some("hi"))
    };
    assert_eq!(of(Tool::Notchling).start(&start, &host), Err(no()));
    assert_eq!(
        *host.ran.borrow(),
        ["session.new", "agent.set_option", "session.stop"]
    );
}

#[test]
fn a_session_in_a_terminal_takes_no_message_from_here() {
    let host = Host::new(&|_, _| Ok(json!({"started": true})));
    let starter = of(Tool::Notchling);
    let mut start = Start {
        terminal: true,
        ..asked(Some("hi"))
    };
    assert!(matches!(
        starter.check(&start, &host),
        Err(StartError::Usage(_))
    ));
    start.message = None;
    assert!(starter.check(&start, &host).is_ok());
    let started = starter.start(&start, &host).unwrap();
    assert_eq!(started.session, None);
    assert_eq!(*host.ran.borrow(), ["session.new"]);
}

#[test]
fn an_answer_without_an_id_is_not_a_session() {
    let host = Host::new(&|_, _| Ok(json!({"state": "starting", "id": null, "session": ""})));
    for tool in Tool::PROVIDERS {
        let start = asked(Some("hi"));
        assert_eq!(
            of(tool).start(&start, &host),
            Err(StartError::NoSession),
            "{}",
            tool.name()
        );
    }
}

#[test]
fn a_start_is_read_from_the_change_the_card_showed() {
    let change = json!({"folder": "/work/a", "message": "hi", "model": "m", "effort": "low",
        "mode": "plan", "endpoint": "gpu", "terminal": true, "account": "acct-0123456789abcdef",
        "trusts": true});
    let start = Start::of(&change);
    assert!(Part::ALL.into_iter().all(|part| start.has(part)));
    assert!(start.trusts);
    let bare = Start::of(&json!({"folder": "/work/a", "message": null}));
    assert!(!Part::ALL.into_iter().any(|part| bare.has(part)));
}
