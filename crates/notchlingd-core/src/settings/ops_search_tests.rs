use super::tests::{agent, ask, asked, rig, Rig};
use notchling_engine::inbox::ActionId;
use notchling_engine::settings::{spec, Settings};
use notchling_local_api::{ops, ErrorCode};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

#[test]
fn a_written_search_key_pokes_the_search_and_others_do_not() {
    let rig = rig("search-poke");
    let pokes = Arc::new(AtomicUsize::new(0));
    let counted = pokes.clone();
    rig.ops.bind_search_poke(Arc::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
    }));
    let writer = rig.ops.writer();
    writer
        .write(
            spec("searchIndexRange").unwrap(),
            &json!("14d"),
            "agent",
            None,
        )
        .unwrap();
    writer
        .write(
            spec("searchCategories").unwrap(),
            &json!(["pages"]),
            "agent",
            None,
        )
        .unwrap();
    assert_eq!(pokes.load(Ordering::SeqCst), 2);
    writer
        .write(
            spec("searchCategoryOrder").unwrap(),
            &json!(["pages"]),
            "agent",
            None,
        )
        .unwrap();
    writer
        .write(spec("showPet").unwrap(), &json!(false), "agent", None)
        .unwrap();
    assert_eq!(pokes.load(Ordering::SeqCst), 2);
}

fn stored(rig: &Rig, key: &str) -> Option<Value> {
    Settings::open(&rig.tmp.path("data/settings.json"))
        .unwrap()
        .raw(key)
        .cloned()
}

#[test]
fn a_shortcut_the_other_one_uses_is_refused_and_not_saved() {
    let rig = rig("shortcut-taken");
    for (key, value, why) in [
        (
            "inboxShortcut",
            "Option+Control+P",
            "⌃⌥P already opens Search.",
        ),
        (
            "searchShortcut",
            "ctrl+alt+i",
            "⌃⌥I already opens the Inbox.",
        ),
    ] {
        let error = rig
            .call(
                &agent(),
                ops::SETTINGS_SET,
                json!({"key": key, "value": value}),
            )
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::BadRequest);
        assert_eq!(error.message, why);
        assert_eq!(stored(&rig, key), None, "{key}");
    }
}

#[test]
fn a_clash_made_while_the_card_waits_fails_when_allowed() {
    let rig = rig("shortcut-late");
    rig.app_follows_the_inbox();
    let id = ask(&rig, "inboxShortcut", json!("alt+k"));
    rig.ops
        .writer()
        .write(
            spec("searchShortcut").unwrap(),
            &json!("alt+k"),
            "app",
            None,
        )
        .unwrap();
    rig.inbox
        .decide(&rig.item_id(&id), ActionId::Allow, "mac")
        .unwrap();
    rig.wait_for("failed", || asked(&rig, &id)["state"] == "failed");
    assert_eq!(stored(&rig, "inboxShortcut"), None);
}
