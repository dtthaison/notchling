use std::collections::HashSet;

use serde_json::{json, Value};

use super::consent_card::ConsentCard;
use super::consent_family::{applied_note, kept_ids, toggled};
use super::family_fixtures::{env, family};

fn setup_parts_view() -> Value {
    let long_title =
        "Find unused code and dead dependencies across every workspace package in shop-web";
    family(
        "checks_setup",
        json!({
            "action": "setup_parts",
            "project": "shop-web",
            "apply": {"op": "checks.setup.apply", "args": {"path": "shop-web"}}
        }),
        json!([{"line": "consent-checks-setup-jobs-note", "args": {}}]),
        json!([
            {
                "id": "checks",
                "kind": "checks",
                "title": "Check before done",
                "why": "Each time an agent finishes, run npm run lint, npm run typecheck. Network off.",
                "size": Value::Null,
                "ticked": true,
                "hash": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            },
            {
                "id": "job:ts.knip",
                "kind": "job",
                "job": "ts.knip",
                "title": long_title,
                "why": "It misleads agents.",
                "size": "S",
                "ticked": true,
                "rev": 1,
                "hash": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
            },
            {
                "id": "job:ts.strict",
                "kind": "job",
                "job": "ts.strict",
                "title": "Turn on strict TypeScript checks",
                "why": "Catches type bugs before tests run.",
                "size": "M",
                "ticked": false,
                "rev": 1,
                "hash": "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"
            }
        ]),
    )
}

#[test]
fn setup_card_respects_default_ticks_and_toggles_unticked_jobs() {
    let view = setup_parts_view();
    let card = ConsentCard::build(&view, &env()).expect("setup card");
    let apply = card.family_apply.as_ref().expect("family apply");
    assert_eq!(apply.op, "checks.setup.apply");
    let kept: Vec<bool> = card.parts.iter().map(|p| p.kept).collect();
    assert_eq!(kept, vec![true, true, false]);
    assert_eq!(kept_ids(&card.parts), json!(["checks", "job:ts.knip"]));

    let mut flipped = HashSet::new();
    toggled(&mut flipped, "job:ts.strict");
    let mut e = env();
    e.unticked = flipped;
    let card2 = ConsentCard::build(&view, &e).expect("toggled card");
    assert_eq!(
        kept_ids(&card2.parts),
        json!(["checks", "job:ts.knip", "job:ts.strict"])
    );
}

#[test]
fn setup_card_reports_skipped_and_failed_parts_by_title() {
    let card = ConsentCard::build(&setup_parts_view(), &env()).expect("setup card");
    let reply = json!({
        "parts": [
            {"id": "checks", "state": "pending", "reason": "pending_gate", "failedStep": "lint"},
            {"id": "job:ts.knip", "state": "skipped", "reason": "already_taken"},
            {"id": "job:ts.strict", "state": "failed", "error": "boom\u{0007}"}
        ]
    });
    let note = applied_note(&reply, &card.parts).expect("note");
    assert!(
        note.contains(
            "Check before done: pending (lint failed; the gate stays off until it passes)"
        ),
        "{note}"
    );
    assert!(note.contains("Find unused code"), "{note}");
    assert!(
        note.contains(": skipped (already running, waiting or done)"),
        "{note}"
    );
    assert!(
        note.contains("Turn on strict TypeScript checks: failed (boom)"),
        "{note}"
    );
    assert!(!note.contains('\u{0007}'), "{note:?}");
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn setup_card_with_long_title_fits_narrowest_inbox_width(cx: &mut gpui::TestAppContext) {
    use super::family_fixtures::NOW;
    use super::feed::InboxFeed;
    use super::model::InboxModel;
    use super::triage::Section;
    use super::view::InboxPanelView;
    use super::WIDTH;
    use std::sync::Arc;

    use gpui::{div, prelude::*, px, size, AnyView, Context, Render, Window};

    struct Host(AnyView);
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.0.clone())
        }
    }

    let mut view = setup_parts_view();
    view["createdMs"] = json!(NOW - 60_000);
    view["expiresMs"] = json!(NOW + 13 * 60_000);
    let mut model = InboxModel::default();
    model.load(&json!({"items": [{
        "id": "consent:c20:1", "kind": "consent", "title": "Set up shop-web?", "detail": "",
        "source": {}, "created_ms": NOW - 60_000, "closed_ms": null, "expires_ms": null,
        "actions": [
            {"id": "deny", "label": "Deny", "primary": false},
            {"id": "open", "label": "Open on Mac", "primary": true}
        ],
        "state": "open", "answer": null, "answered_by": null, "seen": false,
        "open": {"consent": "c20"}
    }]}));
    model.load_consents(&json!({"requests": [view]}));
    model.set_now(NOW);

    let feed = Arc::new(InboxFeed::fixed(model));
    let (_, cx) = cx.add_window_view(move |_, cx| {
        let panel = cx.new(|_| InboxPanelView::fixed(feed, NOW, Section::Waiting));
        Host(panel.into())
    });
    cx.simulate_resize(size(px(WIDTH), px(760.0)));
    cx.update(|window, cx| {
        window.draw(cx).clear();
    });
    let bounds = cx
        .debug_bounds("consent-part-c20-job:ts.knip")
        .expect("job part laid out");
    assert!(
        bounds.right() <= px(WIDTH) + px(0.5),
        "part reached {:?} past {WIDTH}",
        bounds.right()
    );
    assert!(bounds.left() >= px(0.0));
    assert!(
        bounds.size.height > px(36.0),
        "long title did not wrap: {:?}",
        bounds.size.height
    );
}

#[test]
fn an_undo_card_shows_every_line_of_its_plan_and_applies_exactly_that() {
    let args = json!({"path": "work/app", "setup": "c1", "plan": "aaaa"});
    let of = |line: &str| {
        let change = json!({"action": "setup_undo", "project": "work/app", "setup": "c1",
            "apply": {"op": "checks.setup.undo.apply", "args": args}});
        let facts = json!([
            {"line": "consent-checks-undo", "args": {"project": "work/app"}},
            {"line": "consent-checks-undo-line", "args": {"line": line}},
        ]);
        let view = family("checks_approve", change, facts, Value::Null);
        ConsentCard::build(&view, &env())
    };
    let card = of("Goes back: remove the hook").expect("a card");
    let said = notchling_locale::consent::checks_undo("work/app");
    let text = format!("{card:?}");
    assert!(text.contains(&said), "{text}");
    assert!(text.contains("Goes back: remove the hook"), "{text}");
    assert!(card.allow.enabled() && card.blocked.is_none());
    let apply = card.family_apply.expect("an Allow");
    assert_eq!(
        (apply.op.as_str(), &apply.args),
        ("checks.setup.undo.apply", &args)
    );
    for unseen in ["long ".repeat(200), "Goes back: \u{200B}branch".to_owned()] {
        let card = of(&unseen).expect("a card");
        assert!(!card.allow.enabled(), "{unseen:?}");
        assert_eq!(
            card.blocked.as_deref(),
            Some(notchling_locale::consent::bots_unreadable())
        );
    }
}

#[test]
fn a_lesson_card_says_what_changes_and_applies_exactly_that() {
    let args = json!({"path": "work/app", "lesson": "rust.rustfmt", "on": false,
        "reason": "by hand", "byAgent": true, "expected": {"state": "offered", "rev": 1}});
    let of_work = |line: &str, work: &str| {
        let change = json!({"action": "lesson_set", "project": "work/app",
            "apply": {"op": "checks.lessons.set", "args": args}});
        let facts = json!([
            {"line": line, "args": {"project": "work/app", "lesson": "Format (Rust)"}},
            {"line": work, "args": {}},
            {"line": "consent-checks-lesson-why", "args": {"why": "One format."}},
        ]);
        let view = family("checks_approve", change, facts, Value::Null);
        ConsentCard::build(&view, &env()).expect("a card")
    };
    let of = |line: &str| of_work(line, "consent-checks-lesson-ready");
    let carried = of_work("consent-checks-lesson-off", "consent-checks-lesson-carried");
    let said = notchling_locale::consent::checks_lesson_carried();
    assert!(format!("{carried:?}").contains(said), "{carried:?}");
    let card = of("consent-checks-lesson-off");
    let said = notchling_locale::consent::checks_lesson_off("Format (Rust)", "work/app");
    let why = notchling_locale::consent::checks_lesson_why("One format.");
    let text = format!("{card:?}");
    assert!(text.contains(&said) && text.contains(&why), "{text}");
    let ready = notchling_locale::consent::checks_lesson_ready();
    assert!(text.contains(ready), "{text}");
    let apply = card.family_apply.expect("an Allow");
    assert_eq!(
        (apply.op.as_str(), &apply.args),
        ("checks.lessons.set", &args)
    );
    let on = format!("{:?}", of("consent-checks-lesson-on"));
    let said = notchling_locale::consent::checks_lesson_on("Format (Rust)", "work/app");
    assert!(on.contains(&said), "{on}");
}
