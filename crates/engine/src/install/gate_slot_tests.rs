use super::hooks::*;
use super::testutil::*;
use serde_json::Value;

const GATE_CMD: &str = "'/opt/notchling/bin/notchling' hook --gate";

fn only_gate(want: Want) -> Wanted {
    Wanted {
        command: CMD.to_string(),
        prompt: Want::Leave,
        pages: Want::Leave,
        fence: Want::Leave,
        guard: Want::Leave,
        gate: want,
    }
}

fn stop_entries(v: &Value) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    for group in v["hooks"]["Stop"].as_array().into_iter().flatten() {
        for h in group["hooks"].as_array().into_iter().flatten() {
            out.push((
                h["command"].as_str().unwrap_or("").to_string(),
                h["timeout"].as_u64().unwrap_or(0),
            ));
        }
    }
    out
}

#[test]
fn install_adds_the_stop_slot_and_says_so() {
    assert!(!gate_slot_present(NO_HOOKS));
    let out = plan_hooks(NO_HOOKS, &only_gate(Want::Install)).unwrap();
    assert!(out.changed);
    assert_eq!(out.changes.len(), 1, "{:?}", out.changes);
    assert!(out.changes[0].starts_with("add Stop"), "{:?}", out.changes);
    assert_eq!(
        stop_entries(&value(&out.text)),
        vec![(GATE_CMD.to_string(), GATE_TIMEOUT)]
    );
    assert!(gate_slot_present(&out.text));
    let again = plan_hooks(&out.text, &only_gate(Want::Install)).unwrap();
    assert!(!again.changed);
}

#[test]
fn the_slot_timeout_covers_the_hook_deadline() {
    const { assert!(GATE_TIMEOUT >= 60 + 15) };
    const { assert!(GATE_TIMEOUT <= 290) };
}

#[test]
fn install_and_remove_keep_the_users_other_hooks() {
    let before = value(USER_HOOKS);
    let added = plan_hooks(USER_HOOKS, &only_gate(Want::Install)).unwrap();
    let after = value(&added.text);
    for (event, groups) in before["hooks"].as_object().into_iter().flatten() {
        for group in groups.as_array().into_iter().flatten() {
            let kept = after["hooks"][event]
                .as_array()
                .is_some_and(|all| all.contains(group));
            assert!(kept, "{event}: {group}");
        }
    }
    let removed = plan_hooks(&added.text, &only_gate(Want::Remove)).unwrap();
    assert!(!gate_slot_present(&removed.text));
    assert_eq!(value(&removed.text)["hooks"], before["hooks"]);
}

#[test]
fn the_slots_mark_follows_its_own_entry_and_nothing_else() {
    let mark = |text: &str| super::gate_slot_mark(text);
    assert_eq!(mark(NO_HOOKS), None);
    let added = plan_hooks(NO_HOOKS, &only_gate(Want::Install)).unwrap();
    let ours = mark(&added.text).expect("a mark");
    let beside = plan_hooks(USER_HOOKS, &only_gate(Want::Install)).unwrap();
    assert_eq!(mark(&beside.text).as_ref(), Some(&ours), "others' hooks");
    let slower = added
        .text
        .replace(&GATE_TIMEOUT.to_string(), &(GATE_TIMEOUT + 1).to_string());
    assert_ne!(slower, added.text);
    assert!(mark(&slower).is_some_and(|edited| edited != ours));
}

#[test]
fn another_tools_stop_hook_is_not_the_gate() {
    let theirs = r#"{"hooks":{"Stop":[{"matcher":"*","hooks":[{"type":"command","command":"/usr/local/bin/other --gate","timeout":10}]}]}}"#;
    assert!(!gate_slot_present(theirs));
    assert!(!gate_slot_present("not json"));
}
