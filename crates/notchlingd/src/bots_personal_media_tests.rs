use super::*;

fn mine(dir: &std::path::Path) -> Arc<PersonalOps> {
    let (spawn, _) = held();
    let ops = installed(dir, spawn);
    ops.bind_who(Arc::new(|_| Some(PERSONAL_ID.to_string())));
    ops
}

fn give(ops: &PersonalOps, dir: &std::path::Path, name: &str, bytes: &[u8]) -> Value {
    let path = dir.join("drop").join(name);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    std::fs::write(&path, bytes).expect("write");
    ops.call(
        &app(),
        ops::BOTS_MEDIA_PUT,
        &json!({"bot": "assistant", "path": path.display().to_string(), "caption": "From me"}),
    )
    .expect("put")["item"]
        .clone()
}

#[test]
fn a_message_carries_its_media_ids_and_the_brain_sees_markers_not_paths() {
    let r = root();
    let ops = mine(&r.0);
    let item = give(&ops, &r.0, "plan.txt", b"the plan");
    let id = item["id"].as_str().expect("id").to_string();
    let refused = ops
        .call(
            &app(),
            ops::BOTS_SAY,
            &json!({"bot": "assistant", "text": "look", "media": ["nope"]}),
        )
        .expect_err("unknown");
    assert_eq!(reason(&refused), Some("media_not_found"));
    let said = ops
        .call(
            &app(),
            ops::BOTS_SAY,
            &json!({"bot": "assistant", "text": "look at this", "media": [id]}),
        )
        .expect("say");
    assert_eq!(said["turn"]["media"], json!([id]));
    let listed = ops
        .call(&app(), ops::BOTS_TURNS, &json!({"bot": "assistant"}))
        .expect("turns");
    let last = listed["turns"]
        .as_array()
        .and_then(|t| t.last())
        .expect("turn");
    assert_eq!(last["media"], json!([id]));
    assert_eq!(last["text"], "look at this");
    let home = notchling_engine::bots::personal::load(&ops.store, &r.0, PERSONAL_ID, "assistant")
        .expect("load")
        .0;
    let conv = ops.conversation(&home).expect("conversation");
    let sent = conv
        .lock()
        .expect("lock")
        .turns()
        .last()
        .expect("turn")
        .sent
        .clone();
    assert!(
        sent.ends_with(&notchling_engine::bots::personal::media::marker(
            "assistant",
            &id
        ))
    );
    assert!(!sent.contains("drop"));
}

#[test]
fn an_agents_remove_asks_on_a_card_and_the_owner_removes_at_once() {
    let r = root();
    let cards = personal_cards("media-remove");
    let ops = mine(&r.0);
    ops.bind_consent(cards.consent.clone());
    let first = give(&ops, &r.0, "a.txt", b"first file");
    let second = give(&ops, &r.0, "b.txt", b"second file");
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_MEDIA_REMOVE,
            &json!({"bot": "assistant", "id": first["id"]}),
        )
        .expect("card");
    assert_eq!(opened["applied"], false);
    let listed = ops
        .call(&app(), ops::BOTS_MEDIA_LIST, &json!({"bot": "assistant"}))
        .expect("list");
    assert_eq!(listed["items"].as_array().map(Vec::len), Some(2));
    let applied = allow(&ops, &cards.consent, &opened["card"]).expect("applied");
    assert_eq!(applied["applied"], true);
    let gone = ops
        .call(
            &app(),
            ops::BOTS_MEDIA_REMOVE,
            &json!({"bot": "assistant", "id": second["id"]}),
        )
        .expect("owner remove");
    assert_eq!(gone["applied"], true);
    let listed = ops
        .call(&app(), ops::BOTS_MEDIA_LIST, &json!({"bot": "assistant"}))
        .expect("list");
    assert_eq!(listed["items"], json!([]));
    let gens = ops
        .call(&agent(), ops::BOTS_GENERATORS, &json!({"bot": "assistant"}))
        .expect("generators");
    assert_eq!(gens["caps"][0]["kind"], "image");
    assert_eq!(gens["caps"][0]["cap"], 20);
    assert_eq!(gens["caps"][0]["used"], 0);
}

#[test]
fn the_owner_gives_a_file_an_agent_lists_it_and_cannot_read_a_private_one() {
    let r = root();
    let ops = mine(&r.0);
    let item = give(&ops, &r.0, "notes.txt", b"hello media");
    assert_eq!(item["origin"], "owner");
    assert_eq!(item["private"], true);
    assert_eq!(item["aiGenerated"], false);
    let id = item["id"].as_str().expect("id").to_string();
    let listed = ops
        .call(&agent(), ops::BOTS_MEDIA_LIST, &json!({"bot": "assistant"}))
        .expect("list");
    assert_eq!(listed["items"][0]["id"], id.as_str());
    assert_eq!(listed["usedBytes"], 11);
    let refused = ops
        .call(
            &agent(),
            ops::BOTS_MEDIA_READ,
            &json!({"bot": "assistant", "id": id, "length": 4}),
        )
        .expect_err("private");
    assert_eq!(reason(&refused), Some("media_private"));
    let part = ops
        .call(
            &app(),
            ops::BOTS_MEDIA_READ,
            &json!({"bot": "assistant", "id": id, "offset": 6, "length": 100}),
        )
        .expect("read");
    let data =
        notchling_engine::bots::personal::media::from_base64(part["data"].as_str().expect("data"))
            .expect("b64");
    assert_eq!(data, b"media");
    assert_eq!(part["eof"], true);
    assert_eq!(part["total"], 11);
}

#[test]
fn an_agent_cannot_put_a_file_and_a_program_is_refused() {
    let r = root();
    let ops = mine(&r.0);
    let path = r.0.join("x.png");
    std::fs::write(&path, b"#!/bin/sh\necho hi\n").expect("write");
    let args = json!({"bot": "assistant", "path": path.display().to_string()});
    assert_eq!(
        super::media_ops::spec(ops::BOTS_MEDIA_PUT),
        Some(OpSpec::APP)
    );
    let err = ops
        .call(&app(), ops::BOTS_MEDIA_PUT, &args)
        .expect_err("refused");
    assert_eq!(reason(&err), Some("media_refused"));
}

#[test]
fn an_agents_pin_asks_on_a_card_and_private_media_stays_with_the_owner() {
    let r = root();
    let cards = personal_cards("media-pin");
    let ops = mine(&r.0);
    ops.bind_consent(cards.consent.clone());
    let item = give(&ops, &r.0, "brief.md", b"# Brief\n\nhello");
    let id = item["id"].as_str().expect("id").to_string();
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_MEDIA_PIN,
            &json!({"bot": "assistant", "id": id, "pinned": true}),
        )
        .expect("card");
    assert_eq!(opened["applied"], false);
    let listed = ops
        .call(&app(), ops::BOTS_MEDIA_LIST, &json!({"bot": "assistant"}))
        .expect("list");
    assert_eq!(listed["items"][0]["pinned"], false);
    allow(&ops, &cards.consent, &opened["card"]).expect("applied");
    let listed = ops
        .call(&app(), ops::BOTS_MEDIA_LIST, &json!({"bot": "assistant"}))
        .expect("list");
    assert_eq!(listed["items"][0]["pinned"], true);
    let unpinned = ops
        .call(
            &app(),
            ops::BOTS_MEDIA_PIN,
            &json!({"bot": "assistant", "id": id, "pinned": false}),
        )
        .expect("owner unpin");
    assert_eq!(unpinned["item"]["pinned"], false);
    for (op, args) in [
        (ops::BOTS_MEDIA_THUMB, json!({"bot": "assistant", "id": id})),
        (
            ops::BOTS_PAGE_MAKE,
            json!({"bot": "assistant", "title": "T", "body": "x", "media": [id]}),
        ),
    ] {
        let refused = ops.call(&agent(), op, &args).expect_err("private");
        assert_eq!(reason(&refused), Some("media_private"), "{op}");
    }
}

#[test]
fn a_thumbnail_is_made_only_by_our_own_child_program() {
    let r = root();
    let bin = r.0.join("bin");
    std::fs::create_dir_all(&bin).expect("bin");
    let exe = bin.join("Notchling");
    assert_eq!(super::media_ops::thumb_child(None), None);
    assert_eq!(super::media_ops::thumb_child(Some(&exe)), None);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/bin/sh", bin.join("notchling")).expect("link");
        assert_eq!(super::media_ops::thumb_child(Some(&exe)), None);
        std::fs::remove_file(bin.join("notchling")).expect("unlink");
    }
    std::fs::write(bin.join("notchling"), b"x").expect("write");
    assert_eq!(
        super::media_ops::thumb_child(Some(&exe)),
        Some(bin.join("notchling"))
    );
}

#[test]
fn a_local_page_that_holds_its_media() {
    let r = root();
    let ops = mine(&r.0);
    let item = give(&ops, &r.0, "brief.md", b"# Brief\n\nhello");
    let id = item["id"].as_str().expect("id").to_string();
    let page = ops
        .call(
            &app(),
            ops::BOTS_PAGE_MAKE,
            &json!({"bot": "assistant", "title": "Morning", "body": "- one", "media": [id]}),
        )
        .expect("page");
    let path = page["path"].as_str().expect("path");
    let html = std::fs::read_to_string(path).expect("html");
    assert!(html.contains("<li>one</li>"));
    let pages = ops
        .call(&agent(), ops::BOTS_PAGES, &json!({"bot": "assistant"}))
        .expect("pages");
    assert_eq!(pages["pages"][0]["title"], "Morning");
}

#[test]
fn the_phone_reads_media_through_the_bridge_in_parts() {
    let r = root();
    let ops = mine(&r.0);
    let item = give(&ops, &r.0, "notes.txt", b"0123456789");
    let id = item["id"].as_str().expect("id").to_string();
    let listed = crate::bridge_bots::call(Some(&ops), "media.list", &json!({"bot": "assistant"}))
        .expect("list");
    assert_eq!(listed["items"][0]["id"], id.as_str());
    assert!(listed["items"][0].get("caption").is_none());
    assert!(listed["items"][0].get("width").is_none());
    let mut got = Vec::new();
    let mut offset = 0;
    loop {
        let part = crate::bridge_bots::call(
            Some(&ops),
            "media.get",
            &json!({"bot": "assistant", "mediaId": id, "offset": offset, "length": 4}),
        )
        .expect("get");
        assert_eq!(part["mediaId"], id.as_str());
        let data = notchling_engine::bots::personal::media::from_base64(
            part["data"].as_str().expect("data"),
        )
        .expect("b64");
        offset += data.len();
        got.extend(data);
        if part["eof"] == true {
            assert_eq!(part["sha256"], item["sha256"]);
            break;
        }
    }
    assert_eq!(got, b"0123456789");
}

#[test]
fn puts_from_many_threads_at_once_all_land_in_the_rows() {
    let r = root();
    let ops = mine(&r.0);
    let dir = r.0.clone();
    let handles: Vec<_> = (0..8)
        .map(|n| {
            let ops = ops.clone();
            let dir = dir.clone();
            std::thread::spawn(move || {
                give(
                    &ops,
                    &dir,
                    &format!("f{n}.txt"),
                    format!("file number {n}").as_bytes(),
                )
            })
        })
        .collect();
    for h in handles {
        h.join().expect("thread");
    }
    let listed = ops
        .call(&app(), ops::BOTS_MEDIA_LIST, &json!({"bot": "assistant"}))
        .expect("list");
    assert_eq!(listed["items"].as_array().map(Vec::len), Some(8));
    assert_eq!(
        super::media_ops::with_media_lock(|| super::media_ops::with_media_lock(|| 7)),
        7
    );
}

#[test]
fn an_agents_page_remove_asks_on_a_card_and_lets_go_of_its_media() {
    let r = root();
    let cards = personal_cards("page-remove");
    let ops = mine(&r.0);
    ops.bind_consent(cards.consent.clone());
    let made = ops
        .call(
            &app(),
            ops::BOTS_PAGE_MAKE,
            &json!({"bot": "assistant", "title": "Brief", "body": "x"}),
        )
        .expect("page");
    let id = made["page"]["id"].as_str().expect("id").to_string();
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_PAGE_REMOVE,
            &json!({"bot": "assistant", "id": id}),
        )
        .expect("card");
    assert_eq!(opened["applied"], false);
    allow(&ops, &cards.consent, &opened["card"]).expect("applied");
    let pages = ops
        .call(&app(), ops::BOTS_PAGES, &json!({"bot": "assistant"}))
        .expect("pages");
    assert_eq!(pages["pages"], json!([]));
    let missing = ops
        .call(
            &app(),
            ops::BOTS_PAGE_REMOVE,
            &json!({"bot": "assistant", "id": id}),
        )
        .expect_err("gone");
    assert_eq!(reason(&missing), Some("page_not_found"));
}

#[cfg(unix)]
#[test]
fn the_thumbnail_child_runs_under_cpu_and_memory_limits() {
    let out = super::media_ops::limited(&mut std::process::Command::new("/bin/sh"))
        .args(["-c", "ulimit -t; ulimit -d"])
        .output()
        .expect("sh");
    let text = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], super::media_ops::CHILD_CPU_SECONDS.to_string());
    if cfg!(target_os = "linux") {
        assert_eq!(
            lines[1],
            (super::media_ops::CHILD_MEMORY_BYTES / 1024).to_string()
        );
    }
}

#[test]
fn the_phone_bridge_reads_as_the_app_and_sees_private_media() {
    assert_eq!(crate::bridge_backend::bridge_caller().tier, Tier::App);
    let r = root();
    let ops = mine(&r.0);
    let item = give(&ops, &r.0, "secret.txt", b"owner only");
    assert_eq!(item["private"], true);
    let part = crate::bridge_bots::call(
        Some(&ops),
        "media.get",
        &json!({"bot": "assistant", "mediaId": item["id"], "offset": 0, "length": 64}),
    )
    .expect("phone reads private media");
    assert_eq!(part["eof"], true);
}

#[test]
fn the_bots_loop_sweeps_old_media_and_keeps_what_is_pinned() {
    use notchling_engine::bots::personal::media::{DAY_MS, KEEP_DAYS};
    let r = root();
    let ops = mine(&r.0);
    let old = give(&ops, &r.0, "old.txt", b"old file");
    let kept = give(&ops, &r.0, "kept.txt", b"kept file");
    ops.call(
        &app(),
        ops::BOTS_MEDIA_PIN,
        &json!({"bot": "assistant", "id": kept["id"], "pinned": true}),
    )
    .expect("pin");
    let later = crate::acting_ops::now_ms() + (KEEP_DAYS + 1) * DAY_MS;
    let (spawn, _) = held();
    let off = ops_on(&r.0, false, spawn);
    assert!(off.media_sweep(later).is_empty());
    let wire = include_str!("bots_personal_wire.rs");
    assert!(wire.contains("bots.add_sweep(Arc::new(crate::bots_personal_ops::MediaSweep("));
    let gone = ops.media_sweep(later);
    assert_eq!(gone, vec![old["id"].as_str().expect("id").to_string()]);
    let listed = ops
        .call(&app(), ops::BOTS_MEDIA_LIST, &json!({"bot": "assistant"}))
        .expect("list");
    assert_eq!(listed["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(listed["items"][0]["id"], kept["id"]);
}
