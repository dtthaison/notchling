use super::setup_parts_review_tests::{FakeBuilder, Gate};
use super::setup_undo_meanwhile_tests::pass_all;
use super::setup_undo_tests::{bench, bench_by, has, parts_of, Bench, HOOKED};
use notchling_local_api::ops;
use notchling_work::checks::last_runs::LastRun;
use notchling_work::checks::write_under::aside_name;
use serde_json::{json, Value};
use std::sync::mpsc::channel;
use std::time::Duration;

fn failing(tag: &str) -> Bench {
    bench_by(tag, FakeBuilder::new(0, Gate::open()), false, false)
}

impl Bench {
    fn hook_is(&self, text: &str) {
        let claude = self.r.home.join(".claude");
        std::fs::create_dir_all(&claude).unwrap();
        std::fs::write(claude.join("settings.json"), text).unwrap();
    }

    fn card(&self) -> String {
        let reply = self.r.request(json!({"parts": ["checks"]}));
        let reply = reply.expect("request");
        reply["request"]["id"].as_str().unwrap().to_string()
    }

    fn names_hook(&self, id: &str) -> bool {
        let row = self.r.consent.get_row(id).unwrap();
        row.change["apply"]["args"]["hook"] == json!(true)
    }

    fn sets_of(&self, id: &str) -> Vec<(String, String)> {
        let row = self.r.consent.get_row(id).unwrap();
        let sets = row.change["apply"]["args"]["sets"].as_array().cloned();
        let text = |value: &Value| value.as_str().unwrap().to_string();
        let sets = sets.unwrap_or_default().into_iter();
        sets.map(|set| (text(&set["set"]), text(&set["hash"])))
            .collect()
    }

    fn ran(&self, set: &str, hash: &str, verdict: &str) {
        let run = LastRun {
            at: self.r.checks.now_iso(),
            hash: hash.to_string(),
            verdict: verdict.to_string(),
            ms: 5,
            sandboxed: true,
            steps: Vec::new(),
        };
        assert_eq!(self.r.checks.sets.keep_run(&self.r.path(), set, run), None);
    }

    fn part(&self, id: &str) -> Value {
        let done = self.r.allow_parts(id, json!(["checks"]));
        let reply = done.unwrap_or_else(|e| e.data.unwrap_or_default());
        reply["parts"][0].clone()
    }

    fn offers(&self) -> Vec<String> {
        let folders = std::slice::from_ref(&self.r.project);
        self.r.asks.offer_tick(folders)
    }

    fn offer_names_hook(&self) -> bool {
        let list = self.r.asks.offers_list(&json!({})).expect("offers");
        list["offers"][0]["missing"]["hook"] == json!(true)
    }

    fn status(&self) -> Value {
        let status = self.r.checks.gate_status(&self.path());
        status.expect("a status")["projects"][0].clone()
    }

    fn waits(&self) -> bool {
        self.r.checks.pending_sets(&self.r.path()).is_some()
    }

    fn passes(&self) -> bool {
        pass_all(&self.r.checks, &self.r.path())
    }
}

#[test]
fn a_card_that_never_named_the_hook_leaves_the_gate_alone_when_it_is_gone() {
    for (tag, passes) in [("unnamed-pass", true), ("unnamed-fail", false)] {
        let b = match passes {
            true => bench(tag),
            false => failing(tag),
        };
        b.hook_is(HOOKED);
        let id = b.card();
        assert!(!b.names_hook(&id));
        b.hook_is("{}");

        let part = b.part(&id);
        assert_eq!(part["state"], "failed", "{part}");
        assert_eq!(part["reason"], "stale", "{part}");
        assert!(!b.gate().on, "{tag}: the gate turned on");
        assert!(!b.waits(), "{tag}: the gate waits");
        assert!(!b.hooked(), "{tag}: nobody was shown the hook");

        assert_eq!(b.offers().len(), 1, "{tag}: no new offer");
        assert!(b.offer_names_hook(), "{tag}");
    }
}

#[test]
fn the_next_card_names_the_hook_and_turns_the_gate_on() {
    let b = bench("unnamed-again");
    b.hook_is(HOOKED);
    let id = b.card();
    b.hook_is("{}");
    assert_eq!(b.part(&id)["reason"], "stale");

    let id = b.card();
    assert!(b.names_hook(&id));
    let part = b.part(&id);
    assert_eq!(part["state"], "done", "{part}");
    assert!(b.gate().on && b.hooked());
}

#[test]
fn the_card_after_a_stale_one_still_waits_for_checks_that_failed() {
    for (tag, verdict, same, waits) in [
        ("stale-failed", "fail", true, true),
        ("stale-passed", "pass", true, false),
        ("stale-edited", "fail", false, false),
    ] {
        let b = failing(tag);
        b.hook_is(HOOKED);
        let id = b.card();
        let sets = b.sets_of(&id);
        b.hook_is("{}");
        assert_eq!(b.part(&id)["reason"], "stale");
        for (set, hash) in &sets {
            b.ran(set, if same { hash } else { "edited since" }, verdict);
        }

        let id = b.card();
        assert!(b.names_hook(&id));
        assert!(b.sets_of(&id).is_empty(), "{tag}: approved already");
        let part = b.part(&id);
        if !waits {
            assert_eq!(part["state"], "done", "{tag}: {part}");
            assert!(b.gate().on && b.hooked() && !b.waits(), "{tag}");
            continue;
        }
        assert_eq!(part["state"], "pending", "{tag}: {part}");
        assert!(!b.gate().on && !b.hooked() && b.waits(), "{tag}");
        assert!(b.passes(), "{tag}: the checks pass now");
        assert!(b.gate().on && b.hooked() && !b.waits(), "{tag}");
    }
}

#[test]
fn a_waiting_gate_without_its_hook_stays_off_and_says_why() {
    let b = failing("waits-unhooked");
    b.hook_is(HOOKED);
    let id = b.card();
    assert_eq!(b.part(&id)["state"], "pending");
    assert_eq!(b.status()["note"], Value::Null);
    assert!(b.offers().is_empty(), "the gate only waits");
    b.hook_is("{}");

    assert!(!b.passes(), "a gate without its hook");
    assert!(!b.gate().on && !b.hooked() && b.waits());
    assert_eq!(b.status()["why"], "hook_missing");
    let note = b.status()["note"].as_str().expect("a note").to_string();
    assert!(note.contains("Stop hook"), "{note}");
    let all = b.r.checks.gate_status(&json!({})).expect("a status");
    assert_eq!(all["projects"][0]["note"], json!(note), "{all}");
    let text = crate::checks_gate_cli::text_for(ops::CHECKS_GATE_STATUS, &all);
    assert!(text.contains(&note), "{text}");

    let offered = b.offers();
    assert_eq!(offered.len(), 1, "no new offer");
    assert!(b.offer_names_hook());
    assert!(!b.passes());
    assert!(b.offers().is_empty(), "the offer came twice");

    b.hook_is(HOOKED);
    assert_eq!(b.status()["note"], Value::Null);
    assert!(b.passes(), "the hook is back");
    assert!(b.gate().on && !b.waits());
}

#[test]
fn the_offer_of_a_gate_kept_off_brings_the_hook_or_drops_the_gate() {
    for (tag, sets_up) in [("kept-off-yes", true), ("kept-off-no", false)] {
        let b = failing(tag);
        b.hook_is(HOOKED);
        let id = b.card();
        assert_eq!(b.part(&id)["state"], "pending");
        b.hook_is("{}");
        assert!(!b.passes());
        assert_eq!(b.offers().len(), 1);
        if sets_up {
            let id = b.card();
            assert!(b.names_hook(&id));
            assert_eq!(b.part(&id)["state"], "done");
            assert!(b.gate().on && b.hooked() && !b.waits());
            continue;
        }
        let done = b.undo().expect("undone");
        assert!(has(&done["wentBack"], "gate on"), "{done}");
        assert!(!b.waits() && !b.hooked());
        assert_eq!(b.status()["note"], Value::Null);
    }
}

#[test]
fn a_waiting_gate_whose_card_named_the_hook_brings_it_in() {
    let b = failing("waits-named");
    b.hook_is("{}");
    let id = b.card();
    assert!(b.names_hook(&id));
    assert_eq!(b.part(&id)["state"], "pending");
    assert!(!b.hooked());
    assert!(b.passes());
    assert!(b.gate().on && b.hooked());
}

#[test]
fn looking_for_gates_to_move_never_waits_for_the_hook() {
    let b = bench("fold-lock");
    b.set_gate(json!({"on": true}));
    let held = b.r.checks.hook_held();
    let (tell, told) = channel();
    let checks = b.r.checks.clone();
    std::thread::spawn(move || {
        checks.fold_allowed();
        let _ = tell.send(());
    });
    let done = told.recv_timeout(Duration::from_secs(5));
    drop(held);
    done.expect("it waited for the hook");
    assert!(b.gate().on);
}

#[test]
fn an_undo_cut_short_is_named_and_finished_by_the_next_one() {
    let b = bench("cut-short");
    b.set_up(&["checks"]);
    let aside = b.file().with_file_name(aside_name("checks.json"));
    std::fs::rename(b.file(), &aside).unwrap();

    let plan = b.plan();
    for name in ["aside", "file"] {
        assert!(has(&plan["goesBack"], name), "{name}: {plan}");
    }
    let name = aside.file_name().unwrap().to_str().unwrap();
    let said = plan["goesBack"].to_string();
    assert!(said.contains(name), "{said}");
    let done = b.undo().expect("undone");
    assert!(has(&done["wentBack"], "file"), "{done}");
    assert!(!b.r.project.join(".notchling").exists());
}

#[test]
fn an_edited_file_an_undo_left_aside_gets_its_name_back() {
    let b = bench("cut-short-edited");
    b.set_up(&["checks"]);
    let aside = b.file().with_file_name(aside_name("checks.json"));
    std::fs::remove_file(b.file()).unwrap();
    std::fs::write(&aside, "the user's own").unwrap();

    let done = b.undo().expect("undone");
    assert!(has(&done["wentBack"], "aside"), "{done}");
    assert_eq!(parts_of(&done["stays"]), ["file changed"], "{done}");
    let text = std::fs::read_to_string(b.file()).unwrap();
    assert_eq!(text, "the user's own");
    assert!(!aside.exists());
}
