use super::*;
use std::time::{Duration, SystemTime};

fn plant(rig: &Rig, folder: &str, id: &str, cwd: &str, text: &str, age_s: u64) {
    let dir = rig.home.join(".claude/projects").join(folder);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{id}.jsonl"));
    std::fs::write(
        &path,
        format!(
            "{{\"type\":\"user\",\"cwd\":\"{cwd}\",\"message\":{{\"role\":\"user\",\"content\":\"{text}\"}}}}\n"
        ),
    )
    .unwrap();
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs_f64(NOW - age_s as f64))
        .unwrap();
}

fn history(rig: &Rig, args: Value) -> Value {
    read(rig, ops::SESSIONS_HISTORY, args)
}

fn ids(reply: &Value) -> Vec<String> {
    reply["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap().to_string())
        .collect()
}

#[cfg(unix)]
#[test]
fn when_the_organizations_cannot_be_read_nothing_is_listed_as_personal() {
    let rig = rigged("history-closed");
    let _bound = bind_identity(Some(who(true, "s1", Some(PERSONAL_ID))));
    assert_eq!(ids(&history(&rig, json!({}))), ["gone-far", "theirs"]);
    let doc = notchling_engine::organizations::DOC;
    notchling_engine::store::put_doc(&rig.data, doc, "not json").unwrap();
    let refused = rig
        .ops
        .call(&caller(), ops::SESSIONS_HISTORY, &json!({}))
        .unwrap_err();
    assert_eq!(
        refused.data.unwrap()["reason"],
        json!("organizations_unreadable")
    );
    assert!(rig.ops.placed().is_err());
}

fn rigged(tag: &str) -> Rig {
    let rig = rig(tag);
    let (work, other) = (
        format!("{}/x", rig.work_dir),
        format!("{}/y", rig.other_dir),
    );
    plant(&rig, "-w-a", "mine-new", &work, "Fix the sidebar", 100);
    plant(
        &rig,
        "-w-a",
        "mine-old",
        &work,
        "Write the notes for c.doe@work-corp.com",
        5_000,
    );
    plant(&rig, "-w-a", "mine-stale", &work, "Too old", 20 * 86_400);
    plant(&rig, "-w-b", "theirs", &other, "FAR-SECRET-TITLE", 200);
    plant(&rig, "-w-a", "live-one", &work, "Already a live row", 300);
    *rig.ops.sessions.lock().unwrap() = json!([
        {"id": "s1", "cwd": work, "label": "Idle", "transcriptPath": "/p/live-one.jsonl"},
        {"id": "gone-1", "cwd": work, "label": "Exited", "name": "Ended job", "sinceMs": NOW as i64 * 1000 - 60_000},
        {"id": "gone-far", "cwd": other, "label": "Exited", "name": "FAR-ENDED", "sinceMs": NOW as i64 * 1000 - 70_000},
    ]);
    rig
}

#[cfg(unix)]
#[test]
fn history_without_a_verified_session_is_empty_with_the_reason() {
    let rig = rigged("hist-none");
    for identity in [None, Some(who(false, "s1", Some(&rig.work)))] {
        let _bound = bind_identity(identity);
        let reply = history(&rig, json!({}));
        assert_eq!(reply["reason"], json!("no_session"));
        assert_eq!(reply["sessions"], json!([]));
        assert!(!reply.to_string().contains("FAR-"));
    }
}

#[cfg(unix)]
#[test]
fn history_lists_the_ended_rows_then_this_organizations_last_14_days_masked() {
    let rig = rigged("hist-mine");
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let reply = history(&rig, json!({}));
    assert_eq!(ids(&reply), ["gone-1", "mine-new", "mine-old"]);
    assert_eq!(reply["sessions"][0]["kind"], json!("ended"));
    assert_eq!(reply["sessions"][0]["title"], json!("Ended job"));
    assert_eq!(reply["sessions"][1]["kind"], json!("past"));
    assert_eq!(reply["sessions"][1]["title"], json!("Fix the sidebar"));
    assert_eq!(
        reply["sessions"][2]["title"],
        json!("Write the notes for c***@w***.com")
    );
    assert_eq!(reply["masked"], json!(true));
    assert_eq!(reply["window_days"], json!(14));
    assert_eq!(reply["organization"], json!(rig.work));
    assert_eq!(reply["next"], Value::Null);
    let text = reply.to_string();
    for planted in ["FAR-", "work-corp.com", "mine-stale", "Too old"] {
        assert!(!text.contains(planted), "leaked {planted}");
    }
}

#[cfg(unix)]
#[test]
fn history_pages_by_cursor_and_refuses_a_bad_one() {
    let rig = rigged("hist-page");
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let first = history(&rig, json!({"limit": 2}));
    assert_eq!(ids(&first), ["gone-1", "mine-new"]);
    let cursor = first["next"].as_str().expect("a next cursor");
    let second = history(&rig, json!({"limit": 2, "before": cursor}));
    assert_eq!(ids(&second), ["mine-old"]);
    assert_eq!(second["next"], Value::Null);
    for args in [
        json!({"limit": 0}),
        json!({"limit": 101}),
        json!({"limit": "x"}),
        json!({"before": "nonsense"}),
        json!({"before": 5}),
    ] {
        assert!(rig
            .ops
            .call(&caller(), ops::SESSIONS_HISTORY, &args)
            .is_err());
    }
}

#[cfg(unix)]
#[test]
fn history_lists_codex_sessions_of_this_organization_only() {
    let rig = rigged("hist-codex");
    let root = rig.data.parent().unwrap();
    let day = root.join("codex/sessions/2026/11/07");
    std::fs::create_dir_all(&day).unwrap();
    let (work, other) = (
        format!("{}/x", rig.work_dir),
        format!("{}/y", rig.other_dir),
    );
    for (id, cwd, age) in [("cx-mine", &work, 150), ("cx-theirs", &other, 160)] {
        let path = day.join(format!("rollout-2026-11-07T08-00-00-{id}.jsonl"));
        std::fs::write(
            &path,
            format!(
                "{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"{id}\",\"cwd\":\"{cwd}\"}}}}\n{{\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"Codex {id}\"}}]}}}}\n"
            ),
        )
        .unwrap();
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs_f64(NOW - f64::from(age)))
            .unwrap();
    }
    rig.ops
        .attach_every(Arc::new(crate::every_session::EverySession::new(
            &crate::layout::Layout {
                claude_dir: rig.home.join(".claude"),
                data_dir: rig.data.clone(),
                socket: root.join("socket"),
                socket_given: false,
                fixture: true,
            },
        )));
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let reply = history(&rig, json!({}));
    assert_eq!(
        ids(&reply),
        ["gone-1", "mine-new", "codex:cx-mine", "mine-old"]
    );
    assert!(!reply.to_string().contains("cx-theirs"));
}

fn attach_every(rig: &Rig) {
    rig.ops
        .attach_every(Arc::new(crate::every_session::EverySession::new(
            &crate::layout::Layout {
                claude_dir: rig.home.join(".claude"),
                data_dir: rig.data.clone(),
                socket: rig.data.join("socket"),
                socket_given: false,
                fixture: true,
            },
        )));
}

fn past_file(path: PathBuf, text: String) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs_f64(NOW - 150.0))
        .unwrap();
}

fn delegated(rig: &Rig, tool: &str, session: &str) {
    use notchling_engine::delegate::options::{Options, Tool as DelegateTool};
    use notchling_engine::delegate::record::{self, Delegation};
    let options = Options {
        tool: DelegateTool::Codex,
        prompt: "Review the diff".into(),
        model: None,
        effort: None,
        folder: rig.work_dir.to_string(),
        out: None,
        write: false,
        commands: Vec::new(),
        map: false,
        session: None,
        timeout: Duration::from_secs(30),
    };
    let mut job = Delegation::new("parent", &options.folder, &options, NOW, 1);
    job.tool = tool.into();
    job.session = Some(session.into());
    record::write(&rig.data.join("delegations"), &job).unwrap();
}

#[cfg(unix)]
#[test]
fn history_leaves_out_delegated_runs_of_codex_and_notchling_agent() {
    let rig = rigged("hist-delegated");
    let cwd = format!("{}/x", rig.work_dir);
    let root = rig.data.parent().unwrap();
    for id in ["cx-mine", "cx-job"] {
        past_file(
            root.join(format!("codex/sessions/2026/11/07/rollout-2026-11-07T08-00-00-{id}.jsonl")),
            format!("{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"{id}\",\"cwd\":\"{cwd}\"}}}}\n{{\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"Hi\"}}]}}}}\n"),
        );
    }
    for id in ["ag-mine", "ag-job"] {
        past_file(
            rig.data.join(format!("agent/sessions/2026/11/07/{id}.jsonl")),
            format!("{{\"v\":1,\"ts\":1,\"t\":\"meta\",\"id\":\"{id}\",\"cwd\":\"{cwd}\",\"model\":\"m\"}}\n{{\"v\":1,\"ts\":2,\"t\":\"user\",\"id\":\"u1\",\"text\":\"Hi\"}}\n"),
        );
    }
    delegated(&rig, "codex", "cx-job");
    delegated(&rig, "agent", "ag-job");
    attach_every(&rig);
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let listed = ids(&history(&rig, json!({})));
    for id in ["codex:cx-mine", "notchling:ag-mine"] {
        assert!(listed.iter().any(|have| have == id), "{id}: {listed:?}");
    }
    for id in ["codex:cx-job", "notchling:ag-job"] {
        assert!(!listed.iter().any(|have| have == id), "{id}: {listed:?}");
    }
}

#[cfg(unix)]
#[test]
fn history_shows_the_saved_name_of_a_renamed_session() {
    let rig = rigged("hist-renamed");
    notchling_engine::sessions::names::NameStore::new(crate::session_asks::names::file(&rig.data))
        .rename("mine-new", "Payment bug")
        .unwrap();
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let reply = history(&rig, json!({}));
    let row = reply["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == "mine-new")
        .expect("listed");
    assert_eq!(row["title"], "Payment bug");
}
