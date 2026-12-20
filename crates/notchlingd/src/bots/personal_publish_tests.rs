use super::*;
use std::sync::mpsc;
use std::time::Duration;

const DEADLINE: Duration = Duration::from_secs(60);

fn within<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(DEADLINE)
        .expect("finished before the deadline")
}

fn mine(dir: &std::path::Path) -> Arc<PersonalOps> {
    let (spawn, _) = held();
    let ops = installed(dir, spawn);
    ops.bind_who(Arc::new(|_| Some(PERSONAL_ID.to_string())));
    ops
}

fn page(ops: &PersonalOps) -> Value {
    ops.call(
        &app(),
        ops::BOTS_PAGE_MAKE,
        &json!({"bot": "assistant", "title": "Weekly Brief", "body": "Rain on Tuesday, sun after."}),
    )
    .expect("page")["page"]
        .clone()
}

fn folder(dir: &std::path::Path) -> String {
    let out = dir.join("published");
    std::fs::create_dir_all(&out).expect("folder");
    out.canonicalize()
        .expect("real folder")
        .display()
        .to_string()
}

fn html_of(dir: &std::path::Path, id: &str) -> Option<std::path::PathBuf> {
    let want = format!("{id}.html");
    for entry in std::fs::read_dir(dir).ok()?.filter_map(|e| e.ok()) {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = html_of(&path, id) {
                return Some(found);
            }
        } else if path.file_name().is_some_and(|n| n == want.as_str()) {
            return Some(path);
        }
    }
    None
}

fn card_id(opened: &Value) -> String {
    opened["card"]["request"]["id"]
        .as_str()
        .expect("card id")
        .to_string()
}

#[test]
fn a_publish_without_an_applying_card_is_refused() {
    let r = root();
    let cards = personal_cards("publish-refused");
    let ops = mine(&r.0);
    ops.bind_consent(cards.consent.clone());
    let made = page(&ops);
    let to = folder(&r.0);
    let args = json!({"bot": "assistant", "organization": PERSONAL_ID, "id": made["id"],
        "sha256": made["sha256"], "to": to});
    let none = ops
        .call(&app(), ops::BOTS_PAGE_PUBLISH, &args)
        .expect_err("no card");
    assert_eq!(reason(&none), Some("needs_consent"));
    let mut wrong = args.clone();
    wrong["consentId"] = json!("nope");
    let e = ops
        .call(&app(), ops::BOTS_PAGE_PUBLISH, &wrong)
        .expect_err("wrong card");
    assert_eq!(reason(&e), Some("needs_consent"));
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_PAGE_PUBLISH_REQUEST,
            &json!({"bot": "assistant", "id": made["id"], "to": to}),
        )
        .expect("card");
    let mut waiting = args.clone();
    waiting["consentId"] = json!(card_id(&opened));
    let e = ops
        .call(&app(), ops::BOTS_PAGE_PUBLISH, &waiting)
        .expect_err("card not applying");
    assert_eq!(reason(&e), Some("needs_consent"));
    let mut forged = args.clone();
    forged["cardId"] = json!(card_id(&opened));
    let e = ops
        .call(&app(), ops::BOTS_PAGE_PUBLISH, &forged)
        .expect_err("card not applying");
    assert_eq!(reason(&e), Some("needs_consent"));
    let inner = ops.clone();
    let e = ops
        .apply(
            &crate::consent_testkit::app_caller(),
            ops::BOTS_PAGE_PUBLISH,
            &wrong,
            &move |a| inner.call(&app(), ops::BOTS_PAGE_PUBLISH, a),
        )
        .expect_err("wrong card");
    assert_eq!(reason(&e), Some("needs_consent"));
    let e = ops
        .call(&agent(), ops::BOTS_PAGE_PUBLISH, &waiting)
        .expect_err("agent");
    assert_eq!(reason(&e), Some("app_only"));
    assert_eq!(std::fs::read_dir(&to).expect("dir").count(), 0);
}

#[test]
fn a_request_opens_a_card_with_the_preview_the_folder_and_who_can_see_it() {
    let r = root();
    let cards = personal_cards("publish-card");
    let ops = mine(&r.0);
    ops.bind_consent(cards.consent.clone());
    let made = page(&ops);
    let to = folder(&r.0);
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_PAGE_PUBLISH_REQUEST,
            &json!({"bot": "assistant", "id": made["id"], "to": to}),
        )
        .expect("card");
    assert_eq!(opened["applied"], false);
    assert_eq!(opened["to"], to.as_str());
    assert_eq!(opened["kind"], "local_folder");
    let row = cards.consent.get_row(&card_id(&opened)).expect("row");
    let facts = row
        .facts
        .as_array()
        .expect("facts")
        .iter()
        .filter_map(|fact| fact["args"]["text"].as_str())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(facts.contains("Weekly Brief"), "{facts}");
    assert!(facts.contains("Rain on Tuesday, sun after."), "{facts}");
    assert!(facts.contains(&to), "{facts}");
    let who = notchling_locale::bots::assistant_page_publish_who_local();
    let at = |needle: &str| {
        facts
            .find(needle)
            .unwrap_or_else(|| panic!("{needle} in {facts}"))
    };
    assert!(at(&to) < at(who), "{facts}");
    assert!(at(who) < at("Weekly Brief"), "{facts}");
    assert!(at("Weekly Brief") < at("Rain on Tuesday"), "{facts}");
    assert!(!facts.contains("replaces the earlier copy"), "{facts}");
    let unsaved = ops
        .call(
            &agent(),
            ops::BOTS_PAGE_PUBLISH_REQUEST,
            &json!({"bot": "assistant", "id": made["id"]}),
        )
        .expect_err("no folder yet");
    assert_eq!(reason(&unsaved), Some("publish_no_target"));
    let relative = ops
        .call(
            &agent(),
            ops::BOTS_PAGE_PUBLISH_REQUEST,
            &json!({"bot": "assistant", "id": made["id"], "to": "published"}),
        )
        .expect_err("relative folder");
    assert_eq!(reason(&relative), Some("publish_bad_folder"));
}

#[test]
fn a_yes_writes_the_file_marks_the_page_and_keeps_the_folder_for_next_time() {
    let r = root();
    let cards = personal_cards("publish-apply");
    let ops = mine(&r.0);
    ops.bind_consent(cards.consent.clone());
    let made = page(&ops);
    let to = folder(&r.0);
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_PAGE_PUBLISH_REQUEST,
            &json!({"bot": "assistant", "id": made["id"], "to": to}),
        )
        .expect("card");
    let (o, c, card) = (ops.clone(), cards.consent.clone(), opened["card"].clone());
    let applied = within(move || allow(&o, &c, &card)).expect("applied");
    assert_eq!(applied["applied"], true);
    let link = applied["link"].as_str().expect("link").to_string();
    assert!(link.starts_with("file://"), "{link}");
    let files: Vec<_> = std::fs::read_dir(&to)
        .expect("dir")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .collect();
    assert_eq!(files.len(), 1);
    assert!(std::fs::read_to_string(&files[0])
        .expect("html")
        .contains("Rain on Tuesday"));
    let pages = ops
        .call(&app(), ops::BOTS_PAGES, &json!({"bot": "assistant"}))
        .expect("pages");
    assert_eq!(pages["pages"][0]["published"], link.as_str());
    let again = ops
        .call(
            &agent(),
            ops::BOTS_PAGE_PUBLISH_REQUEST,
            &json!({"bot": "assistant", "id": made["id"]}),
        )
        .expect("saved folder");
    assert_eq!(again["applied"], false);
    assert_eq!(again["to"], to.as_str());
    let facts = cards
        .consent
        .get_row(&card_id(&again))
        .expect("row")
        .facts
        .to_string();
    assert!(facts.contains("replaces the earlier copy"), "{facts}");
}

#[test]
fn a_page_swapped_after_the_card_is_refused_and_nothing_is_written() {
    let r = root();
    let cards = personal_cards("publish-swap");
    let ops = mine(&r.0);
    ops.bind_consent(cards.consent.clone());
    let made = page(&ops);
    let to = folder(&r.0);
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_PAGE_PUBLISH_REQUEST,
            &json!({"bot": "assistant", "id": made["id"], "to": to}),
        )
        .expect("card");
    let id = made["id"].as_str().expect("id");
    let html = html_of(&r.0, id).expect("page file");
    std::fs::write(&html, "<body>Something else</body>").expect("swap");
    let (o, c, card) = (ops.clone(), cards.consent.clone(), opened["card"].clone());
    let e = within(move || allow(&o, &c, &card)).expect_err("swapped page");
    assert_eq!(reason(&e), Some("page_changed"));
    assert_eq!(std::fs::read_dir(&to).expect("dir").count(), 0);
    let pages = ops
        .call(&app(), ops::BOTS_PAGES, &json!({"bot": "assistant"}))
        .expect("pages");
    assert!(pages["pages"][0]["published"].is_null());
}
