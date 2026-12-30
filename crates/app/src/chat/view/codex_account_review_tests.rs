use notchling_local_api::topics;

use super::*;
use crate::accounts::menu::Entry;
use crate::switches::Switches;

const MAIN: &str = "acct-1111111111111111";
const SPARE: &str = "acct-2222222222222222";
const OTHER: &str = "acct-3333333333333333";

struct Daemon(Value);

impl Transport for Daemon {
    fn call(&self, op: &str, _args: Value) -> Result<Value, ClientError> {
        Ok(match op {
            "lanes.list" => self.0.clone(),
            "providers.list" => json!({"accounts_on": true, "providers": [{
                "id": "codex", "title": "Codex", "capabilities": [], "available": true,
                "state": {"active_id": "raw-1", "accounts": [
                    {"id": "raw-1", "email": "main@example.com", "plan": "Plus"},
                    {"id": "raw-2", "email": "spare@example.com", "plan": "Pro"},
                    {"id": "raw-3", "email": "other@example.com", "plan": "Plus"},
                ]},
            }]}),
            _ => json!({}),
        })
    }
}

fn lane(id: &str, opaque: &str, organization: &str, used: f64) -> Value {
    json!({
        "id": id,
        "opaqueId": opaque,
        "label": "x***@e***.com",
        "organization": organization,
        "signedIn": true,
        "limits": report(20.0, used),
    })
}

fn told(sessions: Value) -> Snapshot {
    let store = Accounts::over(Box::new(Daemon(json!({
        "lanes": [],
        "codexLanesSupported": true,
        "codexAccounts": [
            lane("raw-1", MAIN, "personal", 20.0),
            lane("raw-2", SPARE, "personal", 55.0),
            lane("raw-3", OTHER, "globex", 70.0),
        ],
        "codexSessions": sessions,
    }))));
    store.refresh(&Switches::all_on());
    store.snapshot()
}

fn pinned(id: &str, organization: &str) -> Value {
    json!({"account": {"id": id, "label": "p***@e***.com"}, "organization": organization})
}

fn shown(view: &ChatView) -> String {
    let session = view.selected_session().unwrap();
    tool::adapter(session).account(view, session).unwrap().text
}

fn ticked(view: &ChatView) -> String {
    let menu = view.menu().unwrap();
    let index = menu
        .entries
        .iter()
        .find_map(|entry| match entry {
            Entry::Target {
                index,
                current: true,
            } => Some(*index),
            _ => None,
        })
        .unwrap();
    menu.targets[index].title.clone()
}

fn plan(view: &ChatView) -> Option<String> {
    let session = view.selected_session().unwrap();
    tool::adapter(session).limits(view, session).unwrap().plan
}

fn codex_session(id: &str) -> Session {
    session(id, Tool::Codex, AgentGroup::Completed)
}

fn row(id: &str, account: Option<&str>, revision: u64) -> Value {
    let mut row = serde_json::to_value(codex_session(id).agent).unwrap();
    if let Some(account) = account {
        row["account"] = json!({"id": account, "label": "p***@e***.com"});
    }
    row["accountRevision"] = json!(revision);
    row
}

fn list(view: &mut ChatView, rows: Vec<Value>) {
    view.source
        .take_event(topics::SESSIONS_OTHERS, json!({"rows": rows}));
    view.take_live();
}

fn changed(view: &mut ChatView, row: Value) {
    view.source.take_event(
        topics::SESSION_CHANGED,
        json!({"id": row["id"], "row": row}),
    );
    view.take_live();
}

#[gpui::test]
fn a_session_outside_the_daemons_list_shows_and_moves_its_recorded_account(
    cx: &mut TestAppContext,
) {
    let snap = told(json!({"codex:old": pinned(SPARE, "personal")}));
    let (chat, mut window, _) = open(cx, snap, |_, _| {
        Ok(json!({
            "id": "codex:old",
            "session": "old",
            "account": {"id": MAIN, "label": "m***@e***.com"},
            "followingActive": false,
            "accountRevision": 5
        }))
    });
    pick(&chat, &mut window, codex_session("codex:old"));
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            assert_eq!(shown(view), "spare@example.com");
            assert_eq!(ticked(view), "spare@example.com");
            assert_eq!(plan(view).as_deref(), Some("Pro"));
            assert_eq!(
                row_account(view, "codex:old"),
                Some(("spare@example.com".into(), true))
            );
            let target = view.menu().unwrap().targets[1].clone();
            view.move_to(target, cx);
        });
    });
    settle(&mut window);
    window.update(|_, cx| {
        chat.update(cx, |view, _| {
            assert_eq!(shown(view), "main@example.com");
            assert_eq!(ticked(view), "main@example.com");
            assert_eq!(plan(view).as_deref(), Some("Plus"));
        });
    });
}

#[gpui::test]
fn a_listed_session_that_follows_the_active_account_ignores_the_record(cx: &mut TestAppContext) {
    let snap = told(json!({"codex:s1": pinned(SPARE, "personal")}));
    let (chat, mut window, _) = open(cx, snap, |_, _| Ok(json!({})));
    pick(&chat, &mut window, codex_session("codex:s1"));
    window.update(|_, cx| {
        chat.update(cx, |view, _| {
            list(view, vec![row("codex:s1", None, 3)]);
            assert_eq!(shown(view), "main@example.com");
        });
    });
}

#[gpui::test]
fn follow_the_active_account_is_off_for_a_session_of_another_organization(cx: &mut TestAppContext) {
    let gone = "acct-9999999999999999";
    let snap = told(json!({
        "codex:s1": pinned(OTHER, "globex"),
        "codex:s2": pinned(gone, "globex"),
    }));
    let (chat, mut window, _) = open(cx, snap, |_, _| Ok(json!({})));
    for id in ["codex:s1", "codex:s2"] {
        pick(&chat, &mut window, codex_session(id));
        window.update(|_, cx| {
            chat.update(cx, |view, _| {
                let menu = view.menu().unwrap();
                assert_eq!(
                    menu.disabled[0],
                    Some(t::chat::codex_move_other_organization()),
                    "{id}"
                );
                let listed: Vec<&str> = menu.targets[1..]
                    .iter()
                    .map(|target| target.title.as_str())
                    .collect();
                assert_eq!(listed, ["other@example.com"], "{id}");
                assert_eq!(menu.disabled[1], None, "{id}");
            });
        });
    }
}

#[gpui::test]
fn the_last_known_accounts_stay_until_a_new_list_arrives(cx: &mut TestAppContext) {
    let (chat, mut window, _) = open(cx, snapshot(true, 2), |_, _| Ok(json!({})));
    pick(&chat, &mut window, codex_session("codex:s1"));
    window.update(|_, cx| {
        chat.update(cx, |view, _| {
            view.sessions.push(codex_session("codex:s2"));
            let spare = Some(("spare@example.com".to_owned(), true));
            let main = Some(("main@example.com".to_owned(), false));
            list(view, vec![row("codex:s1", Some(SPARE), 3)]);
            changed(view, row("codex:s2", Some(SPARE), 4));
            for _ in 0..2 {
                view.source.seed_loss();
                view.take_live();
                assert_eq!(view.row_accounts(), [spare.clone(), spare.clone()]);
            }
            list(view, vec![row("codex:s1", None, 5)]);
            assert_eq!(view.row_accounts(), [main.clone(), main.clone()]);
        });
    });
}

#[gpui::test]
fn an_older_list_or_event_does_not_undo_a_newer_account(cx: &mut TestAppContext) {
    let (chat, mut window, _) = open(cx, snapshot(true, 2), |_, args| {
        let account =
            (args["account"] != "active").then(|| json!({"id": SPARE, "label": "s***@e***.com"}));
        Ok(json!({
            "id": "codex:s1",
            "session": "s1",
            "account": account,
            "followingActive": account.is_none(),
            "accountRevision": if account.is_some() { 12 } else { 14 }
        }))
    });
    pick(&chat, &mut window, codex_session("codex:s1"));
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            changed(view, row("codex:s1", Some(SPARE), 10));
            list(view, vec![row("codex:s1", None, 9)]);
            assert_eq!(shown(view), "spare@example.com", "older list");
            list(view, vec![row("codex:s1", None, 11)]);
            assert_eq!(shown(view), "main@example.com", "newer list");
            changed(view, row("codex:s1", Some(SPARE), 10));
            assert_eq!(shown(view), "main@example.com", "older event");
            let target = view.menu().unwrap().targets[2].clone();
            view.move_to(target, cx);
        });
    });
    settle(&mut window);
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            list(view, vec![row("codex:s1", None, 11)]);
            assert_eq!(shown(view), "spare@example.com", "list before the move");
            let target = view.menu().unwrap().targets[0].clone();
            view.move_to(target, cx);
        });
    });
    settle(&mut window);
    window.update(|_, cx| {
        chat.update(cx, |view, _| {
            list(view, vec![row("codex:s1", Some(SPARE), 13)]);
            assert_eq!(shown(view), "main@example.com", "list before the way back");
        });
    });
}
