use notchling_engine::catalog::{Catalog, Tool as CatalogTool};
use notchling_engine::sessions::continue_on::{Mode, Refusal, Tool};
use notchling_locale as t;
use serde_json::json;

use super::session_continue::{
    accounts_of, limit_offered, models_of, tool_of, wire_word, Account, Card, Model, Stage, MAIN,
    TOOLS,
};
use crate::accounts::store::Snapshot;
use crate::accounts::wire::Lane;
use crate::acting::{ops, Request};
use crate::chat::data::Tool as RowTool;

fn accounts() -> Vec<Account> {
    vec![
        Account {
            label: "Main login".into(),
            value: MAIN.into(),
        },
        Account {
            label: "work@example.com".into(),
            value: "work".into(),
        },
    ]
}

fn models() -> Vec<Model> {
    vec![
        Model {
            id: "claude-opus-5".into(),
            name: "Opus".into(),
        },
        Model {
            id: "claude-sonnet-5".into(),
            name: "Sonnet".into(),
        },
    ]
}

fn card(from: Tool) -> Card {
    Card::open("s1", "Fix the Bug", from, accounts(), models())
}

fn request(card: &Card) -> Request {
    card.request()
}

#[test]
fn an_empty_choice_is_not_ready_and_says_nothing_rude() {
    let card = card(Tool::Claude);
    assert!(!card.ready());
    assert_eq!(card.mode(), Err(Refusal::NothingChosen));
    assert_eq!(card.refusal(), None);
    assert_eq!(card.hint(), None);
}

#[test]
fn a_claude_session_on_another_account_resumes() {
    let mut card = card(Tool::Claude);
    card.pick_account(Some(1));
    assert!(card.ready());
    assert_eq!(card.mode(), Ok(Mode::Resume));
    assert_eq!(card.hint(), Some(t::chat::continue_same_hint()));
    let sent = request(&card);
    assert_eq!(sent.op, ops::SESSION_CONTINUE);
    assert_eq!(sent.args, json!({"id": "s1", "account": "work"}));
}

#[test]
fn a_model_and_the_main_login_go_in_the_request() {
    let mut card = card(Tool::Claude);
    card.pick_account(Some(0));
    card.pick_model(Some(1));
    assert_eq!(
        request(&card).args,
        json!({"id": "s1", "account": "main", "model": "claude-sonnet-5"})
    );
    card.pick_account(None);
    card.pick_model(None);
    assert!(!card.ready());
}

#[test]
fn a_codex_session_hands_off_to_claude_code_only() {
    let mut card = card(Tool::Codex);
    card.pick_account(Some(1));
    assert!(!card.ready());
    assert_eq!(card.refusal(), Some(Refusal::NotBuilt.message()));
    assert_eq!(
        card.tool_refusal(Tool::Codex),
        Some(t::chat::continue_tool_not_yet_tip())
    );
    assert_eq!(card.tool_refusal(Tool::Claude), None);
    card.pick_tool(Some(Tool::Claude));
    assert_eq!(card.mode(), Ok(Mode::Handoff(Tool::Claude)));
    assert_eq!(card.hint(), Some(t::chat::continue_other_hint()));
    assert_eq!(
        request(&card).args,
        json!({"id": "s1", "account": "work", "tool": "claude"})
    );
}

#[test]
fn tools_the_op_answers_not_yet_for_cannot_be_picked() {
    let mut card = card(Tool::Claude);
    assert_eq!(card.tool_refusal(Tool::Claude), None);
    assert!(card.tool_refusal(Tool::Codex).is_some());
    assert!(card.tool_refusal(Tool::Antigravity).is_some());
    card.pick_tool(Some(Tool::Codex));
    assert_eq!(card.tool, None);
    card.pick_tool(Some(Tool::Antigravity));
    assert_eq!(card.tool, None);
    card.pick_tool(Some(Tool::Claude));
    assert_eq!(card.tool, Some(Tool::Claude));
    card.pick_tool(None);
    assert_eq!(card.tool, None);
}

#[test]
fn every_tool_has_a_title_and_a_wire_word() {
    for tool in TOOLS {
        assert!(!super::session_continue::tool_title(tool).is_empty());
    }
    assert_eq!(wire_word(Tool::Claude), "claude");
    assert_eq!(wire_word(Tool::Codex), "codex");
    assert_eq!(wire_word(Tool::Antigravity), "agy");
    assert_eq!(tool_of(RowTool::Claude), Some(Tool::Claude));
    assert_eq!(tool_of(RowTool::Codex), Some(Tool::Codex));
    assert_eq!(tool_of(RowTool::Antigravity), Some(Tool::Antigravity));
    assert_eq!(tool_of(RowTool::Notchling), None);
}

#[test]
fn a_model_is_dropped_when_the_tool_has_no_list() {
    let mut card = card(Tool::Codex);
    card.pick_model(Some(0));
    assert!(!card.models_listed());
    assert_eq!(card.model_id(), None);
    card.pick_tool(Some(Tool::Claude));
    assert!(card.models_listed());
    assert_eq!(card.model_id(), Some("claude-opus-5"));
}

#[test]
fn picks_out_of_range_are_ignored() {
    let mut card = card(Tool::Claude);
    card.pick_account(Some(9));
    card.pick_model(Some(9));
    assert_eq!((card.account, card.model), (None, None));
}

#[test]
fn sending_then_done_or_failed() {
    let mut card = card(Tool::Claude);
    assert!(!card.begin());
    card.pick_account(Some(1));
    assert!(card.begin());
    assert_eq!(card.stage, Stage::Sending);
    assert_eq!(card.status().as_deref(), Some(t::chat::continue_working()));
    assert!(!card.begin());
    card.pick_account(Some(0));
    assert_eq!(card.account, Some(1));
    card.finished(Ok(json!({"action": "continue"})));
    assert!(card.done());
    assert_eq!(
        card.status().as_deref(),
        Some(t::chat::continue_done("Fix the Bug").as_str())
    );
    card.finished(Err("late".into()));
    assert!(card.done());

    let mut card = self::card(Tool::Claude);
    card.pick_account(Some(1));
    card.begin();
    card.finished(Err("No lane or account has that name.".into()));
    assert!(card.problem());
    assert_eq!(
        card.status().as_deref(),
        Some("No lane or account has that name.")
    );
    assert!(card.ready());
    card.pick_account(Some(0));
    assert_eq!(card.account, Some(0));
}

#[test]
fn accounts_are_the_main_login_and_the_lanes() {
    let snapshot = Snapshot {
        lanes: vec![
            Lane {
                name: "work".into(),
                path: "/lanes/work".into(),
                account_id: Some("a1".into()),
                email: Some("work@example.com".into()),
            },
            Lane {
                name: "spare".into(),
                path: "/lanes/spare".into(),
                account_id: None,
                email: None,
            },
        ],
        ..Snapshot::default()
    };
    assert_eq!(
        accounts_of(&snapshot),
        vec![
            Account {
                label: t::chat::continue_main_login().into(),
                value: MAIN.into()
            },
            Account {
                label: "work@example.com".into(),
                value: "work".into()
            },
            Account {
                label: "spare".into(),
                value: "spare".into()
            },
        ]
    );
}

#[test]
fn models_come_from_the_catalog() {
    let catalog = Catalog::built_in().models(CatalogTool::Claude, &[]);
    let listed = models_of(&catalog);
    assert_eq!(listed.len(), catalog.len());
    assert!(listed
        .iter()
        .all(|m| !m.id.is_empty() && !m.name.is_empty()));
}

#[cfg(target_os = "macos")]
#[test]
fn the_go_button_needs_acting_and_a_choice() {
    use crate::acting::Control;
    use crate::sheets::continue_view::go_control;
    let on = Control {
        enabled: true,
        tooltip: None,
    };
    let off = Control {
        enabled: false,
        tooltip: Some("acting is off"),
    };
    let mut card = card(Tool::Claude);
    assert!(!go_control(&card, on).enabled);
    card.pick_account(Some(1));
    assert!(go_control(&card, on).enabled);
    assert_eq!(go_control(&card, off), off);
}

#[test]
fn the_limit_offer_waits_for_a_full_ring() {
    assert!(!limit_offered(0.99));
    assert!(limit_offered(1.0));
}
