use super::super::super::first_turn::START_WAIT;
use super::*;
use crate::chat::outbox::Status;
use notchling_engine::contract::Tool as Provider;
use notchling_engine::sessions::{AgentGroup, NodeRef};
use notchling_engine::transcript::model::{ChatItem, Conversation, ItemKind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const MINUTES: i64 = 150_000;

fn case_of(tool: Provider) -> &'static Case {
    CASES
        .iter()
        .find(|case| case.name == tool.name())
        .unwrap_or_else(|| panic!("{} has no case in CASES", tool.name()))
}

fn turn_event(tool: Provider, id: &str, starts: bool) -> Option<(&'static str, Value)> {
    let session = id.split_once(':').map_or(id, |(_, session)| session);
    match tool {
        Provider::Codex => {
            let state = if starts { "started" } else { "ended" };
            let data = json!({"id": id, "session": session, "state": state});
            Some(("codex.turn", data))
        }
        Provider::Antigravity => {
            let change = if starts { "turn_started" } else { "turn_ended" };
            let data = json!({"id": id, "session": session, "row": null, "change": change});
            Some(("session.changed", data))
        }
        Provider::Claude | Provider::Notchling => None,
    }
}

struct Walk {
    tool: Provider,
    case: &'static Case,
    chat: Entity<ChatView>,
    window: VisualTestContext,
    like: Option<Session>,
    wrong: Vec<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Turn {
    None,
    Runs,
    Over,
}

impl Walk {
    fn new(cx: &mut TestAppContext, tool: Provider) -> Walk {
        let case = case_of(tool);
        let (chat, window, _) = open(cx, case.real);
        Walk {
            tool,
            case,
            chat,
            window,
            like: None,
            wrong: Vec::new(),
        }
    }

    fn edit<R>(&mut self, act: impl FnOnce(&mut ChatView, &mut gpui::Context<ChatView>) -> R) -> R {
        let chat = self.chat.clone();
        self.window.update(|_, cx| chat.update(cx, act))
    }

    fn row(&self, id: &str, group: AgentGroup) -> Session {
        let mut row = self.like.clone().expect("the row the chat began with");
        row.agent.id = id.to_owned();
        row.agent.group = group;
        row
    }

    fn later(&mut self, by: i64) {
        if let Some(like) = &mut self.like {
            like.agent.since_ms -= by;
        }
        self.edit(|view, _| {
            for row in view.new_drafts.iter_mut().chain(&mut view.sessions) {
                row.agent.since_ms -= by;
            }
            for sent in view.tools.outgoing.values_mut().flatten() {
                sent.sent_at -= by;
                sent.delivered_at = sent.delivered_at.map(|at| at - by);
            }
            for agent in &mut view.pending_agents {
                let target = agent.pending.target.clone();
                agent.pending = crate::chat::sidebar::PendingSession::for_target(target, 0);
            }
            for turn in view.tools.first.values_mut() {
                turn.since_ms -= by;
            }
        });
    }

    fn list(&mut self, rows: &[&Session], conversation: Conversation) {
        let mut agents: Vec<_> = rows.iter().map(|row| row.agent.clone()).collect();
        let kind = rows.first().map(|row| row.tool);
        let shown = conversation.clone();
        self.edit(|view, cx| {
            view.source.view().tools.overlay(&mut agents);
            let asked = view.selected.clone();
            let mut loader = crate::chat::loader::Loader::new(view.root.clone());
            let mut loaded = loader.load(None, crate::chat::view::now_ms());
            loaded
                .sessions
                .extend(agents.into_iter().map(|agent| Session {
                    agent,
                    tool: kind.unwrap(),
                    transcript: None,
                }));
            loaded.selected = asked.clone();
            loaded.conversation = Arc::new(conversation);
            loaded.change = None;
            view.apply(asked, loader, loaded, cx);
        });
        self.edit(|view, _| {
            if !view
                .selected
                .as_deref()
                .is_some_and(crate::tools::requests::is_draft)
            {
                view.loading &= shown.items.is_empty();
                view.conversation = Arc::new(shown);
            }
        });
    }

    fn count(&mut self, id: &str) -> usize {
        rows_named(&self.chat, &mut self.window, id)
    }

    fn check(&mut self, step: &str, id: &str, open: bool, turn: Turn) {
        let count = self.count(id);
        let place = self.edit(|view, _| {
            let mut wrong = Vec::new();
            let mut need = |what: &str, ok: bool| {
                if !ok {
                    wrong.push(what.to_owned());
                }
            };
            need("one row", count == 1);
            let section = section_of(view, id);
            match turn {
                Turn::Runs => need("Working in the Sidebar", section == Some(working_title())),
                Turn::Over => need(
                    "in the Sidebar and not Working",
                    section.is_some_and(|title| title != working_title()),
                ),
                Turn::None => need("in the Sidebar", section.is_some()),
            }
            if open {
                need("the chat open", view.selected.as_deref() == Some(id));
                let line = view.activity_line();
                match turn {
                    Turn::Runs => {
                        need(
                            "the message",
                            first_message_shows_once(view) && !view.loading,
                        );
                        let text = line.as_ref().map(|line| line.text.as_str());
                        need("Thinking", text == Some("Thinking…"));
                        need("its time", line.is_some_and(|line| line.stats.is_some()));
                        need("Stop", view.selected_can_stop());
                    }
                    Turn::None | Turn::Over => {
                        need("no working line", line.is_none());
                        need("no Stop", !view.selected_can_stop());
                    }
                }
            }
            wrong
        });
        let name = self.case.name;
        self.wrong.extend(
            place
                .into_iter()
                .map(|what| format!("{name} | {step} | missing: {what}")),
        );
    }

    fn tell_turn(&mut self, starts: bool) {
        if let Some((name, data)) = turn_event(self.tool, self.case.real, starts) {
            tell(&self.chat, &mut self.window, name, data);
        }
    }

    fn away_and_back(&mut self, step: &str, id: &str, rows: &[&Session], talk: Conversation) {
        self.edit(|view, cx| {
            let other = view
                .sessions
                .iter()
                .map(|s| s.agent.id.clone())
                .find(|other| other != id)
                .expect("another session");
            view.select(&other, cx);
        });
        self.later(MINUTES / 10);
        for _ in 0..3 {
            self.list(rows, Conversation::default());
        }
        self.check(
            &format!("{step}: another session open"),
            id,
            false,
            Turn::Runs,
        );
        self.edit(|view, cx| view.select(id, cx));
        if talk.items.is_empty() {
            self.check(&format!("{step}: opened again"), id, true, Turn::Runs);
        }
        self.list(rows, talk);
        self.check(&format!("{step}: back"), id, true, Turn::Runs);
    }
}

fn first_message_shows_once(view: &ChatView) -> bool {
    let tail = view.tail_rows_for(&view.conversation);
    let waiting = tail
        .iter()
        .filter(|row| matches!(row, super::super::Row::User { text, .. } if text == FIRST))
        .count();
    let landed = view
        .conversation
        .items
        .iter()
        .filter(|item| matches!(&item.kind, ItemKind::User { text, .. } if text == FIRST))
        .count();
    waiting + landed == 1
}

fn talk(over: bool) -> Conversation {
    let user = ItemKind::User {
        text: FIRST.to_owned(),
        images: 0,
        merged: false,
        pastes: Vec::new(),
    };
    let end = ItemKind::TurnEnd {
        seconds: 1.0,
        model: None,
    };
    let kinds = std::iter::once(user).chain(over.then_some(end));
    Conversation {
        items: kinds
            .enumerate()
            .map(|(at, kind)| ChatItem {
                id: at.to_string(),
                kind,
                date: None,
            })
            .collect(),
        turn_start: Some(crate::chat::view::now_ms() as f64 / 1000.0),
        ..Conversation::default()
    }
}

fn walk(cx: &mut TestAppContext, tool: Provider) -> Vec<String> {
    let mut w = Walk::new(cx, tool);
    let case = w.case;
    let draft = start(&w.chat, &mut w.window, case);
    w.window.run_until_parked();
    w.like = Some(real_row(&w.chat, &mut w.window, &draft, &draft));
    w.check("empty chat", &draft, true, Turn::None);

    submit(&w.chat, &mut w.window, FIRST);
    w.check("sent, no answer yet", &draft, true, Turn::Runs);
    w.window.run_until_parked();
    w.check("sent and answered", &draft, true, Turn::Runs);
    w.tell_turn(true);
    let job = (case.pending != case.real).then(|| w.row(case.pending, AgentGroup::Completed));
    let known: Vec<&Session> = job.iter().collect();
    for _ in 0..3 {
        w.list(&known, Conversation::default());
    }
    w.check("not in the list yet", &draft, true, Turn::Runs);
    w.later(MINUTES / 10);
    for _ in 0..3 {
        w.list(&known, Conversation::default());
    }
    w.check("not in the list for a while", &draft, true, Turn::Runs);
    w.away_and_back("not in the list", &draft, &known, Conversation::default());

    let mut idle = w.row(case.real, AgentGroup::Completed);
    idle.agent.label = "Idle".to_owned();
    w.list(&[&idle], Conversation::default());
    w.check("listed as idle", case.real, true, Turn::Runs);
    let gone = w.count(&draft);
    if gone != 0 {
        w.wrong
            .push(format!("{} | listed as idle | two rows", case.name));
    }
    w.list(&[&idle], Conversation::default());
    w.check("listed, transcript not read", case.real, true, Turn::Runs);

    let busy = w.row(case.real, AgentGroup::Working);
    w.list(&[&busy], talk(false));
    w.check("the turn runs", case.real, true, Turn::Runs);
    w.later(MINUTES);
    w.list(&[&busy], talk(false));
    w.check("the turn runs for minutes", case.real, true, Turn::Runs);
    w.away_and_back("the turn runs", case.real, &[&busy], talk(false));

    w.tell_turn(false);
    let done = w.row(case.real, AgentGroup::Completed);
    w.list(&[&done], talk(true));
    w.check("the turn ended", case.real, true, Turn::Over);
    w.wrong
}

#[gpui::test]
fn a_new_session_stays_in_place_for_every_tool_of_the_contract(cx: &mut TestAppContext) {
    let mut wrong = Vec::new();
    for tool in Provider::PROVIDERS {
        wrong.extend(walk(cx, tool));
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[gpui::test]
fn the_antigravity_box_stays_open_while_its_turn_runs(cx: &mut TestAppContext) {
    let mut w = Walk::new(cx, Provider::Antigravity);
    let real = w.case.real;
    let draft = start(&w.chat, &mut w.window, w.case);
    w.window.run_until_parked();
    w.like = Some(real_row(&w.chat, &mut w.window, &draft, &draft));
    submit(&w.chat, &mut w.window, FIRST);
    w.window.run_until_parked();
    w.tell_turn(true);
    let busy = w.row(real, AgentGroup::Working);
    w.list(&[&busy], talk(false));
    let (open, live, control) = w.edit(|view, cx| {
        (
            view.selected.clone(),
            view.tools.live.is_working(real),
            view.composer_control(cx),
        )
    });
    assert_eq!((open.as_deref(), live), (Some(real), true), "the turn runs");
    assert!(control.enabled, "{:?}", control.tooltip);
    let in_the_app = w.edit(|view, cx| {
        view.tools.agy_app = true;
        view.composer_control(cx)
    });
    assert_eq!(
        (in_the_app.enabled, in_the_app.tooltip),
        (false, Some(IN_THE_APP))
    );
    w.tell_turn(false);
    let idle = w.row(real, AgentGroup::Completed);
    w.list(&[&idle], talk(false));
    let (working, control) = w.edit(|view, cx| {
        view.tools.agy_app = true;
        (view.tools.live.is_working(real), view.composer_control(cx))
    });
    assert!(!working, "the turn is over");
    assert_eq!(
        (control.enabled, control.tooltip),
        (false, Some(IN_THE_APP))
    );
}

const IN_THE_APP: &str = "This conversation is in the Antigravity app. Choose \"Antigravity app (full)\" in Settings > Agents to reply.";

struct Refusing(Fake);

impl Transport for Refusing {
    fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
        if op.ends_with(".send") {
            return Err(ClientError::Protocol("no luck".to_owned()));
        }
        self.0.call(op, args)
    }
}

#[gpui::test]
fn a_first_message_that_fails_keeps_the_chat_its_text_and_the_error(cx: &mut TestAppContext) {
    for tool in Provider::PROVIDERS {
        let mut w = Walk::new(cx, tool);
        let case = w.case;
        let refusing = Refusing(Fake(Calls::default(), case.real.to_owned(), None));
        let actions = Arc::new(Actions::over(Box::new(refusing)));
        actions.refresh();
        w.window
            .update(|_, cx| cx.set_global(AppActions(actions.clone())));
        let draft = start(&w.chat, &mut w.window, case);
        send(&w.chat, &mut w.window, FIRST);
        for _ in 0..3 {
            w.list(&[], Conversation::default());
        }
        w.check("the send failed", &draft, true, Turn::None);
        let name = case.name;
        w.edit(|view, cx| {
            assert_eq!(view.tools.editor.read(cx).text(), FIRST, "{name}");
            assert!(view.tools.error.is_some(), "{name}");
            assert!(!first_message_shows(view), "{name}");
        });
        assert!(w.wrong.is_empty(), "{:#?}", w.wrong);
    }
}

#[gpui::test]
fn a_stop_before_the_session_has_a_name_reaches_it_once_it_has(cx: &mut TestAppContext) {
    for tool in [Provider::Codex, Provider::Antigravity] {
        let case = case_of(tool);
        let (chat, mut window, calls) = open(cx, case.real);
        let draft = start(&chat, &mut window, case);
        submit(&chat, &mut window, FIRST);
        window.update(|_, cx| chat.update(cx, |view, cx| view.stop(cx)));
        assert!(!reached(&calls, case.stop, &draft), "{}", case.name);
        window.run_until_parked();
        assert!(reached(&calls, case.stop, case.real), "{}", case.name);
    }
}

#[gpui::test]
fn a_session_the_list_calls_working_shows_its_line_and_stop_after_a_restart(
    cx: &mut TestAppContext,
) {
    for tool in Provider::PROVIDERS {
        let mut w = Walk::new(cx, tool);
        let draft = start(&w.chat, &mut w.window, w.case);
        w.like = Some(real_row(&w.chat, &mut w.window, &draft, &draft));
        let busy = w.row(w.case.real, AgentGroup::Working);
        let (chat, window, _) = open(cx, w.case.real);
        (w.chat, w.window) = (chat, window);
        w.list(&[&busy], Conversation::default());
        let real = w.case.real;
        w.edit(|view, cx| view.select(real, cx));
        w.list(&[&busy], talk(false));
        w.check("after a restart", real, true, Turn::Runs);
        assert!(w.wrong.is_empty(), "{:#?}", w.wrong);
    }
}

struct Elsewhere(Fake);

impl Transport for Elsewhere {
    fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
        if op == "codex.stop" {
            return Ok(json!({"stopped": false}));
        }
        self.0.call(op, args)
    }
}

#[gpui::test]
fn a_stop_that_cannot_reach_a_codex_run_elsewhere_says_so(cx: &mut TestAppContext) {
    for told in [false, true] {
        let mut w = Walk::new(cx, Provider::Codex);
        let real = w.case.real;
        let draft = start(&w.chat, &mut w.window, w.case);
        w.like = Some(real_row(&w.chat, &mut w.window, &draft, &draft));
        let busy = w.row(real, AgentGroup::Working);
        let (chat, window, _) = open(cx, real);
        (w.chat, w.window) = (chat, window);
        let fake = Fake(Calls::default(), real.to_owned(), None);
        let actions = Arc::new(Actions::over(Box::new(Elsewhere(fake))));
        actions.refresh();
        w.window.update(|_, cx| cx.set_global(AppActions(actions)));
        w.list(&[&busy], Conversation::default());
        w.edit(|view, cx| view.select(real, cx));
        if told {
            w.tell_turn(false);
        }
        w.edit(|view, cx| view.stop(cx));
        w.window.run_until_parked();
        let error = w.edit(|view, _| view.tools.error.clone());
        let words = notchling_locale::chat::codex_open_elsewhere();
        assert_eq!(error.as_deref(), (!told).then_some(words));
    }
}

#[gpui::test]
fn a_turn_that_runs_elsewhere_keeps_its_line_and_offers_no_stop(cx: &mut TestAppContext) {
    for tool in [Provider::Codex, Provider::Antigravity, Provider::Notchling] {
        let mut w = Walk::new(cx, tool);
        let real = w.case.real;
        let draft = start(&w.chat, &mut w.window, w.case);
        w.like = Some(real_row(&w.chat, &mut w.window, &draft, &draft));
        let busy = w.row(real, AgentGroup::Working);
        let (chat, window, _) = open(cx, real);
        (w.chat, w.window) = (chat, window);
        let others = |elsewhere: bool| {
            let mut row = serde_json::to_value(&busy.agent).unwrap();
            if elsewhere {
                row["elsewhere"] = json!(true);
            }
            json!({"rows": [row], "delegated": []})
        };
        let offers = |w: &mut Walk| {
            w.list(&[&busy], talk(false));
            w.edit(|view, _| {
                assert!(view.activity_line().is_some(), "{real}");
                assert_eq!(view.stalled_prompt(), None, "{real}");
                let session = view.selected_session().unwrap();
                let state = view.session_action_state(session);
                (view.selected_can_stop(), state.elsewhere)
            })
        };
        w.list(&[&busy], Conversation::default());
        w.edit(|view, cx| view.select(real, cx));
        for (elsewhere, shown) in [(false, (true, false)), (true, (false, true))] {
            tell(&w.chat, &mut w.window, "sessions.others", others(elsewhere));
            assert_eq!(offers(&mut w), shown, "{real}");
        }
        if turn_event(tool, real, true).is_some() {
            w.tell_turn(true);
            assert_eq!(offers(&mut w), (true, false), "{real}: its turn is ours");
        }
    }
}

const DAEMON: u32 = 41;

struct Slow(Fake, Option<u32>);

impl Transport for Slow {
    fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
        let answer = self.0.call(op, args.clone())?;
        if op.ends_with(".send") && args.get("id").is_none() {
            let mut reply = json!({"state": "starting", "draft": args["draft"]});
            if let Some(pid) = self.1 {
                reply["start"] = args["start"].clone();
                reply["pid"] = json!(pid);
            }
            return Ok(reply);
        }
        Ok(answer)
    }
}

fn starting_slowly(cx: &mut TestAppContext, pid: Option<u32>) -> (Walk, String, Calls) {
    let mut w = Walk::new(cx, Provider::Codex);
    let calls = Calls::default();
    let slow = Slow(Fake(calls.clone(), w.case.real.to_owned(), None), pid);
    let actions = Arc::new(Actions::over(Box::new(slow)));
    actions.refresh();
    w.window.update(|_, cx| cx.set_global(AppActions(actions)));
    let draft = start(&w.chat, &mut w.window, w.case);
    w.like = Some(real_row(&w.chat, &mut w.window, &draft, &draft));
    submit(&w.chat, &mut w.window, FIRST);
    (w, draft, calls)
}

fn wait_out(view: &mut ChatView, draft: &str) {
    let starting = view.tools.starting.get_mut(draft).unwrap();
    starting.since = starting.since.checked_sub(START_WAIT).unwrap();
}

fn never_starts(w: &mut Walk, draft: &str) {
    let data = json!({"id": null, "state": "not_started", "draft": draft, "error": "no luck"});
    tell(&w.chat, &mut w.window, "codex.turn", data);
    w.list(&[], Conversation::default());
}

#[gpui::test]
fn a_slow_start_that_fails_puts_the_message_back_and_takes_its_bubble_away(
    cx: &mut TestAppContext,
) {
    let (mut w, draft, calls) = starting_slowly(cx, None);
    w.window.run_until_parked();
    w.edit(|view, _| assert!(first_message_shows_once(view)));
    never_starts(&mut w, &draft);
    w.check("the start failed", &draft, true, Turn::None);
    w.edit(|view, cx| {
        assert_eq!(view.tools.editor.read(cx).text(), FIRST);
        assert_eq!(view.tools.error.as_deref(), Some("no luck"));
        assert!(!first_message_shows(view));
    });
    send(&w.chat, &mut w.window, FIRST);
    w.list(&[], Conversation::default());
    w.check("sent again", &draft, true, Turn::Runs);
    assert_eq!(sent_ids(&calls).len(), 2);
    assert!(w.wrong.is_empty(), "{:#?}", w.wrong);
}

#[gpui::test]
fn a_stop_for_a_start_that_failed_never_reaches_the_next_one(cx: &mut TestAppContext) {
    let (mut w, draft, calls) = starting_slowly(cx, None);
    w.edit(|view, cx| view.stop(cx));
    w.window.run_until_parked();
    never_starts(&mut w, &draft);
    let name = |w: &mut Walk| {
        let real = w.case.real;
        let data = json!({"id": real, "state": "named", "draft": draft});
        tell(&w.chat, &mut w.window, "codex.turn", data);
        w.list(&[], Conversation::default());
        w.window.run_until_parked();
    };
    send(&w.chat, &mut w.window, FIRST);
    name(&mut w);
    assert!(!reached(&calls, w.case.stop, w.case.real));
    w.edit(|view, _| {
        assert!(!view.stopping());
        assert!(!view.pending_agents.is_empty(), "the next start was named");
    });
}

#[gpui::test]
fn a_stop_for_a_first_message_that_was_refused_never_reaches_the_next_one(cx: &mut TestAppContext) {
    for tool in [Provider::Codex, Provider::Antigravity] {
        let mut w = Walk::new(cx, tool);
        let real = w.case.real;
        let calls = Calls::default();
        let refusing = Refusing(Fake(Calls::default(), real.to_owned(), None));
        let actions = Arc::new(Actions::over(Box::new(refusing)));
        actions.refresh();
        w.window.update(|_, cx| cx.set_global(AppActions(actions)));
        let draft = start(&w.chat, &mut w.window, w.case);
        submit(&w.chat, &mut w.window, FIRST);
        w.edit(|view, cx| view.stop(cx));
        w.window.run_until_parked();
        w.edit(|view, _| assert!(!view.tools.stop_named.contains(&draft), "{real}"));
        let fake = Fake(calls.clone(), real.to_owned(), None);
        let actions = Arc::new(Actions::over(Box::new(fake)));
        actions.refresh();
        w.window.update(|_, cx| cx.set_global(AppActions(actions)));
        send(&w.chat, &mut w.window, FIRST);
        assert_eq!(sent_ids(&calls).len(), 1, "{real}");
        assert!(!reached(&calls, w.case.stop, real), "{real}");
    }
}

#[gpui::test]
fn a_start_nobody_will_answer_for_gives_the_message_back(cx: &mut TestAppContext) {
    for restarted in [true, false] {
        let (mut w, draft, calls) = starting_slowly(cx, Some(DAEMON));
        w.window.run_until_parked();
        send(&w.chat, &mut w.window, SECOND);
        w.list(&[], Conversation::default());
        w.edit(|view, cx| {
            assert!(view.tools.starting.contains_key(&draft));
            assert_eq!(view.tools.editor.read(cx).text(), SECOND, "held");
            match restarted {
                true => {
                    view.source.seed_loss();
                    view.source.seed_daemon(DAEMON + 1);
                }
                false => wait_out(view, &draft),
            }
        });
        w.list(&[], Conversation::default());
        w.window.run_until_parked();
        w.edit(|view, cx| {
            let text = view.tools.editor.read(cx).text().to_owned();
            assert_eq!(text, format!("{FIRST}\n\n{SECOND}"));
            let lost = notchling_locale::chat::start_lost();
            assert_eq!(view.tools.error.as_deref(), Some(lost));
            assert!(!first_message_shows(view));
        });
        w.edit(|view, _| view.source.seed_agents(Vec::new()));
        w.list(&[], Conversation::default());
        w.check("nobody knows", &draft, true, Turn::None);
        assert_eq!(sent_ids(&calls).len(), 1, "nothing goes out by itself");
        let text = w.edit(|view, cx| view.tools.editor.read(cx).text().to_owned());
        send(&w.chat, &mut w.window, &text);
        assert_eq!(sent_ids(&calls).len(), 2, "the draft is free again");
        assert!(w.wrong.is_empty(), "{:#?}", w.wrong);
    }
}

#[test]
fn only_a_new_daemon_or_the_limit_ends_a_start() {
    let told = Starting::new(FIRST, &json!({"start": "s1", "pid": DAEMON}));
    let older = Starting::new(FIRST, &json!({"state": "starting"}));
    let second = Duration::from_secs(1);
    for (starting, daemon, after, lost) in [
        (&told, None, true, false),
        (&told, Some(DAEMON), true, false),
        (&told, Some(DAEMON - 1), false, false),
        (&told, Some(DAEMON + 1), true, true),
        (&older, Some(DAEMON + 1), true, false),
    ] {
        let since = starting.since;
        let connected = match after {
            true => since + second,
            false => since.checked_sub(second).unwrap(),
        };
        let daemon = daemon.map(|pid| (pid, connected));
        let now = since + second * 2;
        assert_eq!(starting.is_lost(daemon, now), lost, "{daemon:?} {after}");
        assert!(starting.is_lost(daemon, since + START_WAIT));
    }
}

fn start_ids(calls: &Calls) -> Vec<String> {
    let calls = calls.lock().unwrap();
    let sends = calls.iter().filter(|(op, _)| op == "codex.send");
    sends
        .filter_map(|(_, args)| args["start"].as_str().map(str::to_owned))
        .collect()
}

fn tell_start(w: &mut Walk, draft: &str, start: &str, named: bool) {
    let mut data = json!({"id": null, "state": "not_started", "error": "no luck"});
    if named {
        data = json!({"id": w.case.real, "state": "named"});
    }
    data["draft"] = json!(draft);
    data["start"] = json!(start);
    tell(&w.chat, &mut w.window, "codex.turn", data);
    w.list(&[], Conversation::default());
    w.window.run_until_parked();
}

#[gpui::test]
fn a_reconnect_to_the_same_daemon_keeps_the_start_and_its_stop(cx: &mut TestAppContext) {
    let (mut w, draft, calls) = starting_slowly(cx, Some(DAEMON));
    w.window.run_until_parked();
    w.edit(|view, cx| view.stop(cx));
    w.edit(|view, _| view.source.seed_loss());
    w.list(&[], Conversation::default());
    w.edit(|view, _| view.source.seed_daemon(DAEMON));
    w.list(&[], Conversation::default());
    w.window.run_until_parked();
    w.edit(|view, _| {
        assert!(view.tools.starting.contains_key(&draft));
        assert!(view.tools.stop_named.contains(&draft));
        assert_eq!(view.tools.error, None);
        assert!(first_message_shows_once(view));
    });
    tell_start(&mut w, &draft, &start_ids(&calls)[0], true);
    assert!(reached(&calls, w.case.stop, w.case.real), "stopped at once");
    assert_eq!(sent_ids(&calls).len(), 1);
}

#[gpui::test]
fn a_mac_that_slept_while_a_session_starts_still_waits_for_it(cx: &mut TestAppContext) {
    let (mut w, draft, calls) = starting_slowly(cx, Some(DAEMON));
    w.window.run_until_parked();
    w.later(START_WAIT.as_millis() as i64 * 2);
    w.list(&[], Conversation::default());
    w.edit(|view, _| {
        assert!(view.tools.starting.contains_key(&draft));
        assert!(view.selected_can_stop(), "Stop stays while it starts");
        assert_eq!(view.tools.error, None);
    });
    assert_eq!(sent_ids(&calls).len(), 1);
}

#[gpui::test]
fn the_late_end_of_an_earlier_start_is_never_taken_for_the_next_one(cx: &mut TestAppContext) {
    for named in [true, false] {
        let (mut w, draft, calls) = starting_slowly(cx, Some(DAEMON));
        w.window.run_until_parked();
        w.edit(|view, _| wait_out(view, &draft));
        w.list(&[], Conversation::default());
        w.window.run_until_parked();
        send(&w.chat, &mut w.window, FIRST);
        let starts = start_ids(&calls);
        assert_eq!(starts.len(), 2);
        assert_ne!(starts[0], starts[1]);
        tell_start(&mut w, &draft, &starts[0], named);
        w.edit(|view, _| {
            assert!(view.tools.starting.contains_key(&draft), "{named}");
            assert!(view.pending_agents.is_empty(), "{named}");
            assert_eq!(view.tools.error, None);
        });
        tell_start(&mut w, &draft, &starts[1], true);
        w.edit(|view, _| {
            assert!(!view.tools.starting.contains_key(&draft));
            assert_eq!(view.pending_agents[0].row, w.case.real);
        });
    }
}

struct Removes(Fake, Arc<AtomicBool>);

impl Transport for Removes {
    fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
        let answer = self.0.call(op, args)?;
        match op == "outbox.remove" && self.1.load(Ordering::SeqCst) {
            true => Err(ClientError::Closed),
            false => Ok(answer),
        }
    }
}

struct Stopped {
    w: Walk,
    row: Session,
    calls: Calls,
    actions: Arc<Actions>,
    link_down: Arc<AtomicBool>,
}

impl Stopped {
    fn new(cx: &mut TestAppContext, node: Option<&str>) -> Stopped {
        let mut w = Walk::new(cx, Provider::Antigravity);
        let draft = start(&w.chat, &mut w.window, w.case);
        w.like = Some(real_row(&w.chat, &mut w.window, &draft, &draft));
        let id = match node {
            Some(node) => format!("{node}/{}", w.case.real),
            None => w.case.real.to_owned(),
        };
        let mut row = w.row(&id, AgentGroup::Completed);
        row.agent.node = node.map(|node| NodeRef {
            id: node.to_owned(),
            name: "mini".to_owned(),
            online: true,
        });
        let (chat, window, calls) = open(cx, w.case.real);
        (w.chat, w.window) = (chat, window);
        let link_down = Arc::new(AtomicBool::new(false));
        let fake = Fake(calls.clone(), id, None);
        let actions = Arc::new(Actions::over(Box::new(Removes(fake, link_down.clone()))));
        actions.refresh();
        w.window
            .update(|_, cx| cx.set_global(AppActions(actions.clone())));
        Stopped {
            w,
            row,
            calls,
            actions,
            link_down,
        }
    }

    fn link(&self, up: bool) {
        self.link_down.store(!up, Ordering::SeqCst);
        self.actions.refresh();
    }

    fn select(&mut self) {
        let id = self.row.agent.id.clone();
        self.list();
        self.w.edit(|view, cx| view.select(&id, cx));
        self.list();
    }

    fn list(&mut self) {
        let row = self.row.clone();
        self.w.list(&[&row], talk(true));
        self.w.window.run_until_parked();
    }

    fn typed(&mut self, text: &str) {
        let id = self.row.agent.id.clone();
        let text = text.to_owned();
        self.w.edit(|view, cx| view.put_draft(&id, text, cx));
    }

    fn take_back(&mut self, id: &str, text: &str, via: &str, at: i64) {
        let row = json!({"id": id, "session": self.row.agent.id, "tool": "antigravity",
                         "kind": "prompt", "text": text, "state": "unsure",
                         "why": "taken_back", "position": 1, "queuedMs": at,
                         "updatedMs": at, "asideMs": at, "via": via});
        let data = json!({"row": row});
        tell(&self.w.chat, &mut self.w.window, "outbox.changed", data);
    }

    fn left(&mut self, id: &str, why: &str) {
        let data = json!({"id": id, "session": self.row.agent.id, "why": why});
        tell(&self.w.chat, &mut self.w.window, "outbox.removed", data);
    }

    fn boxed(&mut self) -> String {
        self.w
            .edit(|view, cx| view.tools.editor.read(cx).text().to_owned())
    }

    fn bubbles(&mut self) -> Vec<Status> {
        self.w.edit(|view, _| {
            let bubbles = view.outbox_bubbles();
            bubbles.into_iter().map(|bubble| bubble.status).collect()
        })
    }

    fn removes(&self) -> Vec<String> {
        let calls = self.calls.lock().unwrap();
        let removes = calls.iter().filter(|(op, _)| op == "outbox.remove");
        removes
            .map(|(_, args)| args["id"].as_str().unwrap_or_default().to_owned())
            .collect()
    }
}

#[gpui::test]
fn a_message_taken_back_by_stop_moves_from_the_outbox_to_the_box(cx: &mut TestAppContext) {
    for via in ["chat", "phone"] {
        let mut s = Stopped::new(cx, None);
        s.take_back("o1", FIRST, via, 1);
        s.take_back("o2", "and this", via, 2);
        s.list();
        assert!(s.removes().is_empty(), "no Chat shows the session yet");
        s.select();
        let both = format!("{FIRST}\n\nand this");
        assert_eq!(s.boxed(), both, "{via}");
        assert_eq!(s.bubbles(), [], "it stands in the box");
        s.left("o1", "removed");
        s.left("o2", "removed");
        s.list();
        assert_eq!(s.boxed(), both, "{via}");
        assert_eq!(s.removes().len(), 2, "asked once each");
    }
}

#[gpui::test]
fn a_taken_back_message_goes_above_what_was_typed_and_only_once(cx: &mut TestAppContext) {
    let mut s = Stopped::new(cx, None);
    s.select();
    s.typed(SECOND);
    s.link(false);
    s.take_back("o1", FIRST, "chat", 1);
    s.list();
    let both = format!("{FIRST}\n\n{SECOND}");
    assert_eq!(s.boxed(), both);
    assert_eq!(s.bubbles(), [Status::NotSent], "it could not leave yet");
    s.typed("sent in another way");
    s.link(true);
    s.list();
    assert_eq!(s.removes(), ["o1", "o1"], "asked again once it can");
    s.left("o1", "removed");
    s.list();
    assert_eq!(s.boxed(), "sent in another way");
    assert_eq!(s.bubbles(), []);
    s.take_back("o1", FIRST, "chat", 9);
    s.list();
    let again = format!("{FIRST}\n\nsent in another way");
    assert_eq!(s.boxed(), again, "sent again and stopped again");
}

#[gpui::test]
fn a_draft_that_already_holds_the_message_is_not_filled_twice(cx: &mut TestAppContext) {
    let mut s = Stopped::new(cx, None);
    s.select();
    let kept = format!("{FIRST}\n\n{SECOND}");
    s.typed(&kept);
    s.take_back("o1", FIRST, "chat", 1);
    s.list();
    assert_eq!(s.boxed(), kept);
    assert_eq!(s.removes(), ["o1"], "Chat ended before it could ask");
}

#[gpui::test]
fn an_agents_taken_back_message_stays_in_the_outbox_as_not_sent(cx: &mut TestAppContext) {
    let mut s = Stopped::new(cx, None);
    s.select();
    s.typed(SECOND);
    s.take_back("o1", FIRST, "agent", 1);
    s.list();
    assert_eq!(s.boxed(), SECOND);
    assert_eq!(s.bubbles(), [Status::NotSent]);
    assert!(s.removes().is_empty());
}

#[gpui::test]
fn only_the_mac_that_runs_the_session_gets_the_message_back(cx: &mut TestAppContext) {
    let mut s = Stopped::new(cx, Some("fedcba9876543210"));
    s.select();
    s.typed(SECOND);
    s.take_back("o1", FIRST, "chat", 1);
    s.list();
    assert_eq!(s.boxed(), SECOND);
    assert_eq!(s.bubbles(), [Status::NotSent]);
    assert!(s.removes().is_empty());
    s.left("o1", "taken_back");
    s.list();
    assert_eq!(s.boxed(), SECOND);
    assert_eq!(s.bubbles(), []);
}
