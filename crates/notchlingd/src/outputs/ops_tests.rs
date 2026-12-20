use super::*;
use crate::bots_bind::Binding;
use crate::bots_loop::Sweep;
use crate::bots_ops::tests::{reason, rig, Rig};
use crate::consent_testkit::{agent_caller, app_caller};
use crate::limits_ops_tests::TempDir;
use notchling_engine::bots::outputs::{id_of, Extra, NewOutput, Trust};
use notchling_local_api::ErrorCode;
use std::sync::atomic::Ordering;

struct Out {
    r: Rig,
    ops: Arc<OutputsOps>,
    data: TempDir,
    work: TempDir,
}

fn out(tag: &str, on: bool) -> Out {
    out_with(
        tag,
        on,
        Arc::new(notchling_engine::bots::outputs_media::Sips),
    )
}

fn out_with(tag: &str, on: bool, thumbs: Arc<dyn Thumbnailer>) -> Out {
    let r = rig(tag, on);
    let data = TempDir::new(&format!("{tag}-data"));
    let work = TempDir::new(&format!("{tag}-work"));
    let ops = OutputsOps::with_thumbnailer(
        r.ops.clone(),
        Arc::new(OutputStore::new(data.root())),
        thumbs,
    );
    r.c.who.lock().unwrap().folder = Some(work.root().to_string_lossy().into_owned());
    Out { r, ops, data, work }
}

fn parent_binding() -> Binding {
    Binding {
        session: "parent".to_string(),
        tool: "claude".to_string(),
        pid: None,
        started: None,
    }
}

impl Out {
    fn agent(&self, op: &str, args: Value) -> Result<Value, ApiError> {
        self.ops.call(&agent_caller(), op, &args)
    }

    fn app(&self, op: &str, args: Value) -> Result<Value, ApiError> {
        self.ops.call(&app_caller(), op, &args)
    }

    fn item(&self, project: &str, key: &str) -> String {
        self.r.install("maintainer", project);
        self.r.propose(project, key)["id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    fn hold(&self, item: &str, run: &str) {
        self.r
            .store
            .acquire(item, run, self.r.clock.load(Ordering::SeqCst), 60_000)
            .unwrap();
        self.r.live.bind(run, parent_binding());
    }

    fn file(&self, name: &str, text: &str) -> String {
        let path = self.work.path(name);
        std::fs::write(&path, text).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn direct(&self, project: &str, item: Option<&str>, kind: &str, text: &str, run: &str) -> i64 {
        let mime = class_of_kind(kind).unwrap().mime();
        let new = NewOutput {
            kind,
            mime,
            run,
            item,
            bot: "planner",
            project,
            trust: Trust::Bot,
            created_ms: 5,
        };
        self.ops
            .outputs
            .save(&self.r.store, &new, &Extra::default(), text.as_bytes())
            .unwrap()
            .n
    }
}

use notchling_engine::bots::outputs_scan::class_of_kind;

#[test]
fn every_op_has_the_tier_the_plan_names() {
    let o = out("o-tiers", true);
    for op in [ops::WORK_OUTPUTS, ops::OUTPUTS_LIST, ops::OUTPUTS_GET] {
        assert_eq!(o.ops.spec(op), Some(OpSpec::AGENT_READ), "{op}");
    }
    for op in [ops::WORK_OUTPUT_ADD, ops::OUTPUTS_PIN, ops::OUTPUTS_REMOVE] {
        assert_eq!(o.ops.spec(op), Some(OpSpec::AGENT_ACTS), "{op}");
    }
    assert_eq!(o.ops.spec("outputs.nothing"), None);
    assert_eq!(o.r.ops.spec(ops::OUTPUTS_LIST), None);
}

#[test]
fn adding_needs_the_lease_holder_and_stores_a_masked_output_of_the_item() {
    let o = out("o-add", true);
    let item = o.item("p", "k");
    let path = o.file("report.md", "found a bug, token=abcdef123456 in the log");
    let args = json!({"id": item, "path": path, "kind": "report"});
    assert_eq!(
        reason(o.agent(ops::WORK_OUTPUT_ADD, args.clone()).unwrap_err()),
        "no_lease"
    );
    assert_eq!(
        reason(o.app(ops::WORK_OUTPUT_ADD, args.clone()).unwrap_err()),
        "no_lease"
    );
    for extra in ["run", "holder", "session"] {
        let mut named = args.clone();
        named[extra] = json!("run-1");
        assert_eq!(
            reason(o.agent(ops::WORK_OUTPUT_ADD, named).unwrap_err()),
            "no_lease"
        );
    }
    o.hold(&item, "run-1");
    let added = o.agent(ops::WORK_OUTPUT_ADD, args.clone()).unwrap();
    assert_eq!(added["fresh"], true);
    let shown = &added["output"];
    assert_eq!(shown["kind"], "report");
    assert_eq!(shown["item"], json!(item));
    assert_eq!(shown["run"], "run-1");
    assert_eq!(shown["project"], "p");
    assert_eq!(shown["trust"], "bot");
    assert_eq!(shown["masked"], 1);
    assert!(shown.get("sha").is_none());
    let id = shown["id"].as_str().unwrap().to_string();
    let read = o.agent(ops::OUTPUTS_GET, json!({"id": id})).unwrap();
    let text = read["text"].as_str().unwrap();
    assert!(text.contains("[masked]") && !text.contains("abcdef123456"));
    let again = o.agent(ops::WORK_OUTPUT_ADD, args).unwrap();
    assert_eq!(again["fresh"], false);
    assert_eq!(again["output"]["id"], json!(id));
    o.r.clock.fetch_add(120_000, Ordering::SeqCst);
    let late = json!({"id": item, "path": o.file("b.md", "x"), "kind": "report"});
    assert_eq!(
        reason(o.agent(ops::WORK_OUTPUT_ADD, late).unwrap_err()),
        "no_lease"
    );
}

#[test]
fn adding_is_behind_the_bots_switch_and_checks_kind_and_shape() {
    let o = out("o-add-switch", true);
    let item = o.item("p", "k");
    o.hold(&item, "run-1");
    let good = o.file("spec.json", r#"{"goal":"x"}"#);
    let spec = |kind: &str, path: &str| json!({"id": item, "path": path, "kind": kind});
    assert_eq!(
        reason(
            o.agent(ops::WORK_OUTPUT_ADD, spec("movie", &good))
                .unwrap_err()
        ),
        "bad_kind"
    );
    let prose = o.file("prose.json", "not json at all");
    assert_eq!(
        reason(
            o.agent(ops::WORK_OUTPUT_ADD, spec("spec", &prose))
                .unwrap_err()
        ),
        "bad_shape"
    );
    let binary = o.work.path("bin.dat");
    std::fs::write(&binary, [0xff, 0xfe, 0x00]).unwrap();
    assert_eq!(
        reason(
            o.agent(ops::WORK_OUTPUT_ADD, spec("log", &binary.to_string_lossy()))
                .unwrap_err()
        ),
        "not_text"
    );
    assert!(o.agent(ops::WORK_OUTPUT_ADD, spec("spec", &good)).is_ok());
    o.r.switch.set(false);
    assert_eq!(
        reason(
            o.agent(ops::WORK_OUTPUT_ADD, spec("spec", &good))
                .unwrap_err()
        ),
        "switch_off"
    );
    assert!(o.agent(ops::OUTPUTS_LIST, json!({})).is_ok());
}

#[cfg(unix)]
#[test]
fn adding_refuses_a_path_outside_the_folder_a_link_and_a_dotdot() {
    let o = out("o-add-paths", true);
    let item = o.item("p", "k");
    o.hold(&item, "run-1");
    let elsewhere = TempDir::new("o-add-elsewhere");
    let secret = elsewhere.path("secret.md");
    std::fs::write(&secret, "outside").unwrap();
    let add = |path: &str| {
        o.agent(
            ops::WORK_OUTPUT_ADD,
            json!({"id": item, "path": path, "kind": "report"}),
        )
    };
    assert_eq!(
        reason(add(&secret.to_string_lossy()).unwrap_err()),
        "bad_path"
    );
    assert_eq!(reason(add("/etc/hosts").unwrap_err()), "bad_path");
    o.file("inside.md", "fine");
    assert_eq!(
        reason(add(&format!("{}/../x.md", o.work.root().display())).unwrap_err()),
        "bad_path"
    );
    assert_eq!(reason(add("../secret.md").unwrap_err()), "bad_path");
    std::os::unix::fs::symlink(&secret, o.work.path("link.md")).unwrap();
    assert_eq!(reason(add("link.md").unwrap_err()), "bad_path");
    std::os::unix::fs::symlink(elsewhere.root(), o.work.path("dir-link")).unwrap();
    assert_eq!(reason(add("dir-link/secret.md").unwrap_err()), "bad_path");
    std::fs::create_dir(o.work.path("sub")).unwrap();
    assert_eq!(reason(add("sub").unwrap_err()), "bad_path");
    assert_eq!(reason(add("nothing.md").unwrap_err()), "no_file");
    assert!(add("inside.md").is_ok());
    std::fs::write(o.work.path("sub/deep.md"), "deep").unwrap();
    assert!(add("sub/deep.md").is_ok());
    o.r.c.who.lock().unwrap().folder = None;
    assert_eq!(reason(add("inside.md").unwrap_err()), "no_folder");
}

#[test]
fn a_run_may_save_forty_outputs_and_no_more() {
    let o = out("o-add-cap", true);
    let item = o.item("p", "k");
    o.hold(&item, "run-1");
    for n in 0..RUN_CAP {
        let path = o.file(&format!("n{n}.md"), &format!("text {n}"));
        o.agent(
            ops::WORK_OUTPUT_ADD,
            json!({"id": item, "path": path, "kind": "report"}),
        )
        .unwrap();
    }
    let path = o.file("more.md", "one more");
    let refused = o
        .agent(
            ops::WORK_OUTPUT_ADD,
            json!({"id": item, "path": path, "kind": "report"}),
        )
        .unwrap_err();
    assert_eq!(reason(refused), "cap");
}

#[cfg(unix)]
#[test]
fn reading_cuts_at_the_limit_saves_a_new_file_and_never_over_one() {
    let o = out("o-get", true);
    let n = o.direct("p", None, "report", &"é".repeat(300_000), "r1");
    let id = id_of(n);
    let full = o.agent(ops::OUTPUTS_GET, json!({"id": id})).unwrap();
    assert_eq!(full["truncated"], true);
    assert!(full["text"].as_str().unwrap().len() <= INLINE_MAX);
    let few = o
        .agent(ops::OUTPUTS_GET, json!({"id": id, "maxBytes": 5}))
        .unwrap();
    assert_eq!(few["text"], "éé");
    assert_eq!(few["truncated"], true);
    let target = o.work.path("saved.md");
    let target_text = target.to_string_lossy().into_owned();
    let saved = o
        .agent(ops::OUTPUTS_GET, json!({"id": id, "save": target_text}))
        .unwrap();
    assert_eq!(saved["saved"]["bytes"], 600_000);
    assert!(saved.get("text").is_none());
    assert_eq!(std::fs::read(&target).unwrap().len(), 600_000);
    let again = o
        .agent(ops::OUTPUTS_GET, json!({"id": id, "save": target_text}))
        .unwrap_err();
    assert_eq!(reason(again), "exists");
    assert_eq!(std::fs::read(&target).unwrap().len(), 600_000);
    let link = o.work.path("link.md");
    std::os::unix::fs::symlink(o.work.path("elsewhere.md"), &link).unwrap();
    let through = o
        .agent(
            ops::OUTPUTS_GET,
            json!({"id": id, "save": link.to_string_lossy()}),
        )
        .unwrap_err();
    assert_eq!(reason(through), "exists");
    assert!(!o.work.path("elsewhere.md").exists());
    for bad_path in ["relative.md", "/nonexistent-folder/x.md"] {
        assert!(o
            .agent(ops::OUTPUTS_GET, json!({"id": id, "save": bad_path}))
            .is_err());
    }
    for bad_id in ["12", "o-x", "o-0", "o-999"] {
        assert_eq!(
            o.agent(ops::OUTPUTS_GET, json!({"id": bad_id}))
                .unwrap_err()
                .code,
            ErrorCode::BadRequest
        );
    }
}

#[test]
fn an_outside_output_goes_only_to_the_app_and_a_run_of_its_own_item() {
    let o = out("o-outside", true);
    let mine = o.item("p", "k1");
    let other = o.item("p", "k2");
    let n = o.direct(
        "p",
        Some(&mine),
        "spec",
        r#"{"goal":"from the issue"}"#,
        "r1",
    );
    o.r.store.set_output_trust(n, Trust::Outside).unwrap();
    let id = id_of(n);
    let denied = o.agent(ops::OUTPUTS_GET, json!({"id": id})).unwrap_err();
    assert_eq!(denied.code, ErrorCode::Forbidden);
    assert_eq!(reason(denied), "outside_data");
    o.hold(&other, "run-2");
    assert_eq!(
        reason(o.agent(ops::OUTPUTS_GET, json!({"id": id})).unwrap_err()),
        "outside_data"
    );
    assert!(o.app(ops::OUTPUTS_GET, json!({"id": id})).is_ok());
    let listed = o.agent(ops::OUTPUTS_LIST, json!({})).unwrap();
    assert_eq!(listed["outputs"][0]["trust"], "outside");
    assert!(listed["outputs"][0].get("text").is_none());
    o.r.store.release(&other, "run-2").unwrap();
    o.hold(&mine, "run-1");
    let own = o.agent(ops::OUTPUTS_GET, json!({"id": id})).unwrap();
    assert!(own["text"].as_str().unwrap().contains("from the issue"));
    o.r.store.set_output_trust(n, Trust::Owner).unwrap();
    o.r.store.release(&mine, "run-1").unwrap();
    o.r.live.end("run-1");
    assert!(o.agent(ops::OUTPUTS_GET, json!({"id": id})).is_ok());
}

#[test]
fn an_agent_sees_only_the_outputs_of_its_organization() {
    let o = out("o-org", true);
    o.r.app(
        ops::BOTS_INSTALL,
        json!({"template": "review-only", "project": "mine", "organization": "org-a"}),
    )
    .unwrap();
    o.r.app(
        ops::BOTS_INSTALL,
        json!({"template": "review-only", "project": "theirs", "organization": "org-b"}),
    )
    .unwrap();
    let mine = o.direct("mine", None, "report", "mine text", "r1");
    let theirs = o.direct("theirs", None, "report", "their text", "r2");
    o.r.c.who.lock().unwrap().organization = Some("org-a".to_string());
    let listed = o.agent(ops::OUTPUTS_LIST, json!({})).unwrap();
    let ids: Vec<String> = listed["outputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids, vec![id_of(mine)]);
    assert_eq!(
        reason(
            o.agent(ops::OUTPUTS_LIST, json!({"project": "theirs"}))
                .unwrap_err()
        ),
        "no_project"
    );
    for op in [ops::OUTPUTS_GET, ops::OUTPUTS_PIN, ops::OUTPUTS_REMOVE] {
        assert_eq!(
            reason(o.agent(op, json!({"id": id_of(theirs)})).unwrap_err()),
            "no_output",
            "{op}"
        );
    }
    assert!(o
        .agent(ops::OUTPUTS_GET, json!({"id": id_of(mine)}))
        .is_ok());
    let all = o.app(ops::OUTPUTS_LIST, json!({})).unwrap();
    assert_eq!(all["outputs"].as_array().unwrap().len(), 2);
    let stray = o.direct("nowhere", None, "report", "no project", "r3");
    assert_eq!(
        reason(
            o.agent(ops::OUTPUTS_GET, json!({"id": id_of(stray)}))
                .unwrap_err()
        ),
        "no_output"
    );
}

#[test]
fn the_list_filters_pages_and_hides_what_was_removed() {
    let o = out("o-list", true);
    o.r.install("maintainer", "p");
    let mut ids = Vec::new();
    for n in 0..5 {
        ids.push(o.direct("p", None, "report", &format!("text {n}"), &format!("r{n}")));
    }
    let spec = o.direct("p", None, "spec", r#"{"a":1}"#, "r9");
    let first = o.agent(ops::OUTPUTS_LIST, json!({"limit": 3})).unwrap();
    assert_eq!(first["outputs"].as_array().unwrap().len(), 3);
    assert_eq!(first["hasMore"], true);
    assert_eq!(first["outputs"][0]["id"], json!(id_of(spec)));
    let next = first["next"].as_str().unwrap().to_string();
    let second = o
        .agent(ops::OUTPUTS_LIST, json!({"limit": 10, "before": next}))
        .unwrap();
    assert_eq!(second["outputs"].as_array().unwrap().len(), 3);
    assert_eq!(second["hasMore"], false);
    assert!(second["next"].is_null());
    let only = o
        .agent(ops::OUTPUTS_LIST, json!({"kinds": ["spec"]}))
        .unwrap();
    assert_eq!(only["outputs"].as_array().unwrap().len(), 1);
    assert_eq!(
        o.agent(ops::OUTPUTS_LIST, json!({"kinds": "spec"}))
            .unwrap_err()
            .code,
        ErrorCode::BadRequest
    );
    assert_eq!(
        o.agent(ops::OUTPUTS_LIST, json!({"before": "junk"}))
            .unwrap_err()
            .code,
        ErrorCode::BadRequest
    );
    o.app(ops::OUTPUTS_REMOVE, json!({"id": id_of(ids[0])}))
        .unwrap();
    let live = o.agent(ops::OUTPUTS_LIST, json!({})).unwrap();
    assert_eq!(live["outputs"].as_array().unwrap().len(), 5);
    let all = o
        .agent(ops::OUTPUTS_LIST, json!({"removed": true}))
        .unwrap();
    assert_eq!(all["outputs"].as_array().unwrap().len(), 6);
    let pinned = o.agent(ops::OUTPUTS_LIST, json!({"pinned": true})).unwrap();
    assert!(pinned["outputs"].as_array().unwrap().is_empty());
}

#[test]
fn work_outputs_lists_one_items_outputs_and_cuts_other_organizations() {
    let o = out("o-work", true);
    let a = o.item("p", "k1");
    let b = o.item("p", "k2");
    o.direct("p", Some(&a), "report", "for a", "r1");
    o.direct("p", Some(&a), "spec", r#"{"a":1}"#, "r2");
    o.direct("p", Some(&b), "report", "for b", "r3");
    let listed = o.agent(ops::WORK_OUTPUTS, json!({"id": a})).unwrap();
    assert_eq!(listed["outputs"].as_array().unwrap().len(), 2);
    let kinds = o
        .agent(ops::WORK_OUTPUTS, json!({"id": a, "kinds": ["spec"]}))
        .unwrap();
    assert_eq!(kinds["outputs"].as_array().unwrap().len(), 1);
    let run = o
        .agent(ops::WORK_OUTPUTS, json!({"id": a, "run": "r1"}))
        .unwrap();
    assert_eq!(run["outputs"].as_array().unwrap().len(), 1);
    assert_eq!(
        reason(
            o.agent(ops::WORK_OUTPUTS, json!({"id": "w-none"}))
                .unwrap_err()
        ),
        "no_item"
    );
    o.r.c.who.lock().unwrap().organization = Some("somebody-else".to_string());
    assert_eq!(
        reason(o.agent(ops::WORK_OUTPUTS, json!({"id": a})).unwrap_err()),
        "no_item"
    );
}

#[test]
fn an_agent_pins_and_only_the_app_unpins() {
    let o = out("o-pin", true);
    o.r.install("maintainer", "p");
    let n = o.direct("p", None, "report", "keep me", "r1");
    let id = id_of(n);
    let pinned = o.agent(ops::OUTPUTS_PIN, json!({"id": id})).unwrap();
    assert_eq!(pinned["output"]["pinned"], true);
    assert_eq!(
        reason(
            o.agent(ops::OUTPUTS_PIN, json!({"id": id, "pinned": false}))
                .unwrap_err()
        ),
        "app_only"
    );
    let off = o
        .app(ops::OUTPUTS_PIN, json!({"id": id, "pinned": false}))
        .unwrap();
    assert_eq!(off["output"]["pinned"], false);
    o.r.switch.set(false);
    assert_eq!(
        reason(o.agent(ops::OUTPUTS_PIN, json!({"id": id})).unwrap_err()),
        "switch_off"
    );
    o.r.switch.set(true);
    o.app(ops::OUTPUTS_REMOVE, json!({"id": id})).unwrap();
    assert_eq!(
        reason(o.agent(ops::OUTPUTS_PIN, json!({"id": id})).unwrap_err()),
        "removed"
    );
}

#[test]
fn removing_by_the_app_keeps_the_row_and_an_agent_never_removes_before_the_card() {
    let o = out("o-remove", true);
    o.r.install("maintainer", "p");
    let sole = o.direct("p", None, "report", "alone", "r1");
    let kept = o.direct("p", None, "report", "other", "r2");
    let blob = o.r.store.output(sole).unwrap().unwrap().sha;
    let asked = o.agent(ops::OUTPUTS_REMOVE, json!({"id": id_of(sole)}));
    let kind_known = notchling_engine::consent::spec(crate::outputs_acts::OUTPUT_CHANGE).is_some();
    assert!(kind_known);
    assert!(asked.is_ok());
    assert!(!o.r.store.output(sole).unwrap().unwrap().removed());
    assert!(o.ops.outputs.read(&blob).is_ok());
    if let Ok(card) = asked {
        assert_eq!(card["request"]["target"], json!(id_of(sole)));
        assert_eq!(card["state"], "waiting");
        let again = o.agent(ops::OUTPUTS_REMOVE, json!({"id": id_of(sole)}));
        assert!(again.is_ok());
        let dry = o
            .agent(
                ops::OUTPUTS_REMOVE,
                json!({"id": id_of(kept), "dryRun": true}),
            )
            .unwrap();
        assert_eq!(dry["dryRun"], true);
        assert!(!o.r.store.output(kept).unwrap().unwrap().removed());
    }
    let done = o
        .app(ops::OUTPUTS_REMOVE, json!({"id": id_of(sole)}))
        .unwrap();
    assert_eq!(done["removed"], true);
    let row = o.r.store.output(sole).unwrap().unwrap();
    assert!(row.removed());
    assert!(o.ops.outputs.read(&blob).is_err());
    assert_eq!(
        reason(
            o.app(ops::OUTPUTS_REMOVE, json!({"id": id_of(sole)}))
                .unwrap_err()
        ),
        "removed"
    );
    assert_eq!(
        reason(
            o.agent(ops::OUTPUTS_GET, json!({"id": id_of(sole)}))
                .unwrap_err()
        ),
        "removed"
    );
    assert!(!o.r.store.output(kept).unwrap().unwrap().removed());
}

#[test]
fn the_card_handler_removes_on_apply_and_refuses_what_changed() {
    let o = out("o-card", true);
    o.r.install("maintainer", "p");
    let n = o.direct("p", None, "report", "card text", "r1");
    let handler = crate::outputs_acts::RemoveCard {
        store: o.r.store.clone(),
        outputs: o.ops.outputs.clone(),
        now: Arc::new(|| 777),
    };
    assert!(handler.live_row("junk").is_err());
    assert!(handler.live_row("o-999").is_err());
    assert_eq!(handler.live_row(&id_of(n)), Ok(n));
    let done = handler.apply_removal(&id_of(n)).unwrap();
    assert_eq!(done, json!({"id": id_of(n), "removed": true}));
    assert_eq!(o.r.store.output(n).unwrap().unwrap().removed_ms, Some(777));
    assert!(handler.apply_removal(&id_of(n)).is_err());
    assert!(handler.live_row(&id_of(n)).is_err());
}

#[test]
fn the_sweep_removes_old_outputs_of_closed_items_and_keeps_the_pinned() {
    let o = out("o-sweep", true);
    o.r.install("maintainer", "p");
    let old = o.direct("p", None, "report", "old", "r1");
    let pinned = o.direct("p", None, "report", "pinned old", "r2");
    o.r.store.set_output_pinned(pinned, true).unwrap();
    let sweep = OutputSweep::new(o.r.store.clone(), o.ops.outputs.clone());
    sweep.sweep(10_000);
    assert!(!o.r.store.output(old).unwrap().unwrap().removed());
    let later = 5 + notchling_engine::bots::outputs_keep::RETENTION_MS + 1;
    sweep.sweep(later);
    assert!(o.r.store.output(old).unwrap().unwrap().removed());
    assert!(!o.r.store.output(pinned).unwrap().unwrap().removed());
    assert!(o.data.root().exists());
}

#[test]
fn an_added_output_keeps_the_file_name_and_the_step_and_the_removal_card_shows_them() {
    let o = out("o-name", true);
    let item = o.item("p", "k");
    o.r.store
        .add_task(&notchling_engine::bots::Task {
            item: item.clone(),
            id: "1".to_string(),
            title: "Check the retry".to_string(),
            status: notchling_engine::bots::TaskStatus::Doing,
            order: 1,
        })
        .unwrap();
    o.hold(&item, "run-1");
    let path = o.file("findings.md", "found a bug");
    let added = o
        .agent(
            ops::WORK_OUTPUT_ADD,
            json!({"id": item, "path": path, "kind": "report"}),
        )
        .unwrap();
    assert_eq!(added["output"]["name"], "findings.md");
    assert_eq!(added["output"]["step"], "Check the retry");
    let id = added["output"]["id"].as_str().unwrap().to_string();
    let listed = o.app(ops::OUTPUTS_LIST, json!({})).unwrap();
    assert_eq!(listed["outputs"][0]["name"], "findings.md");
    let direct = o.direct("p", Some(&item), "report", "text", "run-2");
    let bare = o
        .app(ops::OUTPUTS_GET, json!({"id": id_of(direct)}))
        .unwrap();
    assert_eq!(bare["output"]["name"], Value::Null);
    let asked = o.agent(ops::OUTPUTS_REMOVE, json!({"id": id})).unwrap();
    let change =
        o.r.c
            .consent
            .get_row(asked["request"]["id"].as_str().unwrap())
            .unwrap()
            .change;
    assert_eq!(change["name"], "findings.md");
    assert_eq!(change["step"], "Check the retry");
}

struct FakeSips {
    calls: std::sync::Mutex<Vec<u32>>,
}

impl Thumbnailer for FakeSips {
    fn thumbnail(&self, from: &std::path::Path, to: &std::path::Path, edge: u32) -> bool {
        self.calls.lock().unwrap().push(edge);
        from.is_file() && std::fs::write(to, [0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0]).is_ok()
    }
}

fn png_bytes(w: u32, h: u32) -> Vec<u8> {
    let mut b = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13];
    b.extend_from_slice(b"IHDR");
    b.extend_from_slice(&w.to_be_bytes());
    b.extend_from_slice(&h.to_be_bytes());
    b.extend_from_slice(&[8, 6, 0, 0, 0, 0]);
    b
}

#[test]
fn outputs_media_adding_a_screenshot_stores_it_with_a_preview_and_get_will_not_inline_it() {
    let fake = Arc::new(FakeSips {
        calls: std::sync::Mutex::new(Vec::new()),
    });
    let o = out_with("o-shot", true, fake.clone());
    let item = o.item("p", "k");
    o.hold(&item, "run-1");
    let path = o.work.path("home.png");
    std::fs::write(&path, png_bytes(1170, 2532)).unwrap();
    let args = json!({"id": item, "path": path.to_string_lossy(), "kind": "image"});
    let added = o.agent(ops::WORK_OUTPUT_ADD, args.clone()).unwrap();
    let shown = &added["output"];
    assert_eq!(shown["kind"], "image");
    assert_eq!(shown["mime"], "image/png");
    assert_eq!(shown["width"], 1170);
    assert_eq!(shown["height"], 2532);
    assert_eq!(shown["generated"], false);
    let preview = shown["preview"].as_str().unwrap().to_string();
    assert_eq!(fake.calls.lock().unwrap().len(), 1);
    let id = shown["id"].as_str().unwrap().to_string();
    let read = o.agent(ops::OUTPUTS_GET, json!({"id": id})).unwrap();
    assert_eq!(read["binary"], true);
    assert!(read.get("text").is_none());
    let thumb = o.agent(ops::OUTPUTS_GET, json!({"id": preview})).unwrap();
    assert_eq!(thumb["output"]["generated"], true);
    assert_eq!(thumb["output"]["mime"], "image/jpeg");
    let target = o.work.path("copy.png");
    let saved = o
        .agent(
            ops::OUTPUTS_GET,
            json!({"id": id, "save": target.to_string_lossy()}),
        )
        .unwrap();
    assert_eq!(saved["saved"]["bytes"], png_bytes(1170, 2532).len());
    assert_eq!(std::fs::read(&target).unwrap(), png_bytes(1170, 2532));
    let again = o.agent(ops::WORK_OUTPUT_ADD, args).unwrap();
    assert_eq!(again["fresh"], false);
    assert_eq!(fake.calls.lock().unwrap().len(), 1);
    for n in 0..39 {
        let more = o.work.path(&format!("s{n}.png"));
        std::fs::write(&more, png_bytes(100 + n, 100)).unwrap();
        o.agent(
            ops::WORK_OUTPUT_ADD,
            json!({"id": item, "path": more.to_string_lossy(), "kind": "image"}),
        )
        .unwrap();
    }
    let extra = o.work.path("one-more.png");
    std::fs::write(&extra, png_bytes(7, 7)).unwrap();
    assert_eq!(
        reason(
            o.agent(
                ops::WORK_OUTPUT_ADD,
                json!({"id": item, "path": extra.to_string_lossy(), "kind": "image"}),
            )
            .unwrap_err()
        ),
        "cap"
    );
}

#[test]
fn outputs_media_adding_refuses_a_file_that_is_not_what_its_kind_says() {
    let o = out("o-media-shape", true);
    let item = o.item("p", "k");
    o.hold(&item, "run-1");
    let words = o.file("fake.png", "these are words");
    assert_eq!(
        reason(
            o.agent(
                ops::WORK_OUTPUT_ADD,
                json!({"id": item, "path": words, "kind": "image"}),
            )
            .unwrap_err()
        ),
        "bad_shape"
    );
    let shot = o.work.path("real.png");
    std::fs::write(&shot, png_bytes(10, 10)).unwrap();
    assert_eq!(
        reason(
            o.agent(
                ops::WORK_OUTPUT_ADD,
                json!({"id": item, "path": shot.to_string_lossy(), "kind": "report"}),
            )
            .unwrap_err()
        ),
        "not_text"
    );
    let added = o
        .agent(
            ops::WORK_OUTPUT_ADD,
            json!({"id": item, "path": shot.to_string_lossy(), "kind": "image"}),
        )
        .unwrap();
    assert!(added["output"]["preview"].is_null());
}

#[test]
fn outputs_media_the_sweep_uses_the_shorter_life_of_pictures_and_clips() {
    let o = out("o-media-sweep", true);
    o.r.install("maintainer", "p");
    let shot = o.ops.outputs.save(
        &o.r.store,
        &NewOutput {
            kind: "image",
            mime: "image/png",
            run: "r1",
            item: None,
            bot: "builder",
            project: "p",
            trust: Trust::Bot,
            created_ms: 5,
        },
        &Extra::default(),
        &png_bytes(10, 10),
    );
    let shot = shot.unwrap().n;
    let report = o.direct("p", None, "report", "text", "r2");
    let sweep = OutputSweep::new(o.r.store.clone(), o.ops.outputs.clone());
    sweep.sweep(5 + notchling_engine::bots::outputs_keep::IMAGE_RETENTION_MS + 1);
    assert!(o.r.store.output(shot).unwrap().unwrap().removed());
    assert!(!o.r.store.output(report).unwrap().unwrap().removed());
}
