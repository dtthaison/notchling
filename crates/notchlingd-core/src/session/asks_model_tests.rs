use super::*;
use crate::acting_ops_tests::{app, sessions, setup_in, PROMPT};
use crate::catalog_ops_tests::seeded;
use notchling_engine::control::{FakeLauncher, LaunchOutput, Launcher};
use notchling_engine::sessions::Roots;

fn offers(r: &Rig, tag: &str) -> TempDir {
    let (kept, catalog) = seeded(tag, &[], None);
    *r.dir.catalog.lock().unwrap() = Some(catalog);
    kept
}

fn really_starts(tag: &str, args: &Value) -> Vec<String> {
    let tmp = TempDir::new(tag);
    let roots = Roots {
        main_dir: tmp.path("claude"),
        lanes_file: tmp.path("lanes.json"),
    };
    let fake = Arc::new(FakeLauncher::new());
    fake.push_output(Ok(LaunchOutput::ok("backgrounded · 6ce4c19c (idle)\n")));
    let launcher: Arc<dyn Launcher> = fake.clone();
    let real = setup_in(true, PROMPT, sessions(), roots, Some(launcher));
    let said = real.ops.call(&app(), ops::SESSION_NEW, args);
    assert_eq!(said.unwrap()["jobId"], "6ce4c19c", "{args}");
    fake.commands().remove(0).argv
}

#[test]
fn every_model_name_a_start_takes_is_one_the_session_really_starts_on() {
    for name in ["sonnet", "opus", "haiku", "fable", "claude-opus-5-5[1m]"] {
        let r = rig("model-names");
        let _kept = offers(&r, "asks-model-names");
        let asked = r
            .call(
                ops::SESSION_START,
                json!({"folder": "/work/a", "model": name}),
            )
            .unwrap();
        let card = r.card_of(&asked);
        assert_eq!(r.allow(&card, "mac").state.as_str(), "applied", "{name}");
        let (op, args) = r.calls.lock().unwrap()[0].clone();
        assert_eq!(op, ops::SESSION_NEW);
        let argv = really_starts("asks-model-real", &args);
        assert_eq!(argv, ["claude", "--model", name, "--bg"]);
    }
}

fn refused(r: &Rig, op: &str, args: Value) {
    let e = r.call(op, args.clone()).unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest, "{args}");
    assert_eq!(reason(&e), "bad_value", "{args}");
    assert_eq!(field(&e, "field"), "model", "{args}");
    for offered in ["sonnet", "claude-opus-5-5"] {
        assert!(e.message.contains(offered), "{}", e.message);
    }
    assert_eq!(r.cards(), 0, "no card for a session that can't start");
    assert!(r.ops_run().is_empty());
}

#[test]
fn a_model_nobody_offers_is_refused_before_the_card() {
    let r = rig("model-unknown");
    let _kept = offers(&r, "asks-model-unknown");
    r.dir
        .sessions
        .lock()
        .unwrap()
        .insert("codex:1".to_string(), {
            let mut row = target("codex:1", "/work/a");
            row.tool = "codex";
            row
        });
    for model in ["gpt-6", "claude-opus-9-9"] {
        refused(
            &r,
            ops::SESSION_START,
            json!({"folder": "/work/a", "model": model}),
        );
        refused(
            &r,
            ops::SESSION_START,
            json!({"folder": "/work/a", "model": model, "dryRun": true}),
        );
        refused(
            &r,
            ops::SESSION_CONTINUE,
            json!({"id": "codex:1", "tool": "claude", "model": model}),
        );
    }
    let short = json!({"id": "codex:1", "tool": "claude", "model": "sonnet"});
    r.card_of(&r.call(ops::SESSION_CONTINUE, short).unwrap());
}

#[test]
fn a_start_that_fails_after_the_yes_says_why_in_our_own_words() {
    for (error, code, words) in [
        (
            ApiError::bad_request("flags may only be /work/secret"),
            "bad_request",
            "The request has a problem.",
        ),
        (
            ApiError::new(ErrorCode::Forbidden, "no /work/secret").with_reason("switch_off"),
            "switch_off",
            "It isn't allowed now.",
        ),
        (
            ApiError::new(ErrorCode::Failed, "exit 1 in /work/secret"),
            "failed",
            "It didn't go through.",
        ),
    ] {
        let r = rig("model-fails");
        r.dir.trusted.lock().unwrap().insert("/work/a".to_string());
        *r.during.lock().unwrap() = Some(Box::new(move |op| {
            (op == ops::SESSION_NEW).then(|| error.clone())
        }));
        let asked = r.call(ops::SESSION_START, json!({"folder": "/work/a"}));
        let card = r.card_of(&asked.unwrap());
        let row = r.allow(&card, "mac");
        assert_eq!(row.state.as_str(), "failed");
        let told = row.result.unwrap()["error"].clone();
        assert_eq!(
            (&told["code"], &told["message"]),
            (&json!(code), &json!(words))
        );
    }
}
