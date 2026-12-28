use gpui::TestAppContext;
use notchling_engine::outbox::{BUSY, CHANGED, DELIVERED, STARTED_REASON};
use notchling_kit::text_edit::TextEdit;
use notchling_local_api::{ApiError, ClientError, ErrorCode};
use notchling_locale as t;
use serde_json::{json, Value};

use super::edit_words::{draft, edit, half_typed, hold_the_list, rename, seed};
use super::*;
use crate::acting::{failure_message, ops};

const STARTED: &str = "It has already started.";
const SENT: &str = "queued words first";
const EARLIER: &str = "abc";
const OTHERS: &str = "bbb";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Asked {
    Save,
    Hold,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Answer {
    Accepted,
    Changed,
    Gone,
    Started,
    Busy,
    Silent,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Since {
    Nothing,
    More,
    Removed,
    Replaced,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Then {
    Stays,
    Cancels,
    EditsSameChat,
    EditsOtherChat,
    CancelsAndEditsOtherChat,
}

#[derive(Clone, Copy, Debug)]
struct Cell {
    asked: Asked,
    answer: Answer,
    since: Since,
    then: Then,
    open: bool,
    renamed: bool,
}

#[derive(Debug, PartialEq)]
struct Found {
    first_box: String,
    beside: String,
    other_box: String,
    editing: Option<&'static str>,
    held: String,
    over_other: Option<String>,
    over_first: Option<String>,
    sending: bool,
    sent: Vec<String>,
    again: Option<Again>,
}

#[derive(Debug, PartialEq)]
struct Again {
    sent: Vec<String>,
    left: String,
    open: bool,
}

fn saves(chat: &Chat) -> Vec<String> {
    let calls = chat.calls.lock().unwrap();
    calls
        .iter()
        .filter(|(op, _)| op == ops::OUTBOX_EDIT)
        .map(|(_, args)| {
            let args: Value = serde_json::from_str(args).unwrap();
            args["text"].as_str().unwrap_or_default().to_owned()
        })
        .collect()
}

fn save_again(chat: &mut Chat, at: usize) -> Again {
    chat.refusals.lock().unwrap().clear();
    chat.silent.lock().unwrap().clear();
    chat.calls.lock().unwrap().clear();
    chat.go(at);
    chat.act(|view, cx| {
        view.tools
            .editor
            .update(cx, |editor, cx| editor.set_edit(TextEdit::new("again"), cx))
    });
    chat.act(|view, cx| view.send_text(cx));
    chat.window.run_until_parked();
    Again {
        sent: saves(chat),
        left: draft(chat, at),
        open: chat.act(|view, _| view.tools.editing.is_some()),
    }
}

fn joined(first: &str, then: &str) -> String {
    match (first.is_empty(), then.is_empty()) {
        (true, _) => then.to_owned(),
        (_, true) => first.to_owned(),
        _ => format!("{first}\n\n{then}"),
    }
}

impl Cell {
    fn cancels(&self) -> bool {
        matches!(self.then, Then::Cancels | Then::CancelsAndEditsOtherChat)
    }

    fn replaced(&self) -> bool {
        self.asked == Asked::Hold && matches!(self.then, Then::EditsSameChat | Then::EditsOtherChat)
    }

    fn note(&self) -> Option<String> {
        let edit_is_open = !self.cancels();
        match self.answer {
            Answer::Accepted => None,
            Answer::Changed if edit_is_open => Some(t::chat::outbox_changed_both().to_owned()),
            Answer::Changed => Some(CHANGED.to_owned()),
            Answer::Gone => Some(t::chat::outbox_already_sent().to_owned()),
            Answer::Started => Some(STARTED.to_owned()),
            Answer::Busy => Some(BUSY.to_owned()),
            Answer::Silent => Some(failure_message(ClientError::Timeout)),
        }
    }

    fn typed(&self) -> String {
        match self.since {
            Since::Nothing => SENT.to_owned(),
            Since::More => format!("{SENT} then"),
            Since::Removed => String::new(),
            Since::Replaced => "next".to_owned(),
        }
    }

    fn plain(&self) -> String {
        match self.since {
            Since::Nothing => EARLIER.to_owned(),
            Since::More => format!("{EARLIER} then"),
            Since::Removed => String::new(),
            Since::Replaced => "next".to_owned(),
        }
    }

    fn left(&self) -> String {
        match self.since {
            Since::Removed => EARLIER.to_owned(),
            _ => joined(&self.typed(), EARLIER),
        }
    }

    fn live(&self) -> Found {
        let gone = matches!(self.answer, Answer::Gone | Answer::Started);
        let kept = match self.since {
            Since::Removed | Since::Replaced if self.asked == Asked::Save => {
                joined(SENT, &self.typed())
            }
            _ => self.typed(),
        };
        let (first_box, open) = match (self.asked, self.answer) {
            (Asked::Save, Answer::Accepted) => match self.since {
                Since::More => (joined("then", EARLIER), false),
                Since::Replaced => (joined("next", EARLIER), false),
                _ => (EARLIER.to_owned(), false),
            },
            (Asked::Save, Answer::Changed) => (joined(&kept, "their words"), true),
            (Asked::Save, _) if gone => (joined(&kept, EARLIER), false),
            (Asked::Hold, _) if gone => (self.left(), false),
            _ => (kept, true),
        };
        Found {
            first_box,
            beside: String::new(),
            other_box: OTHERS.to_owned(),
            editing: open.then_some("q0"),
            held: if open {
                EARLIER.to_owned()
            } else {
                String::new()
            },
            over_other: None,
            over_first: self.note(),
            sending: false,
            sent: Vec::new(),
            again: None,
        }
    }

    fn expected(&self) -> Found {
        let mut found = self.answered();
        found.sent = match self.asked {
            Asked::Save => vec![SENT.to_owned()],
            Asked::Hold => Vec::new(),
        };
        found.again = found.editing.map(|_| Again {
            sent: vec!["again".to_owned()],
            left: found.held.clone(),
            open: false,
        });
        found
    }

    fn answered(&self) -> Found {
        if !self.cancels() && !self.replaced() {
            return self.live();
        }
        let silent = self.asked == Asked::Save && self.answer == Answer::Silent;
        let refused = self.asked == Asked::Save && self.answer != Answer::Accepted && !silent;
        let first_box = match (self.then, self.cancels()) {
            (Then::EditsSameChat, false) => "second words".to_owned(),
            (_, false) => self.left(),
            (_, true) if refused => joined(SENT, &self.plain()),
            (_, true) => self.plain(),
        };
        let (editing, held, other_box) = match self.then {
            Then::EditsSameChat => (Some("q2"), self.left(), OTHERS),
            Then::EditsOtherChat | Then::CancelsAndEditsOtherChat => {
                (Some("q1"), OTHERS.to_owned(), "other words")
            }
            _ => (None, String::new(), OTHERS),
        };
        Found {
            first_box,
            beside: if silent { SENT } else { "" }.to_owned(),
            other_box: other_box.to_owned(),
            editing,
            held,
            over_other: None,
            over_first: refused.then(|| self.note()).flatten(),
            sending: false,
            sent: Vec::new(),
            again: None,
        }
    }

    fn run(&self, cx: &mut TestAppContext) -> Found {
        let mut chat = open(cx);
        chat.act(|view, cx| {
            view.tools.drafts.clear();
            view.share_drafts(cx);
        });
        let rows = |first: &'static str| {
            [
                ("q0", 0, first),
                ("q1", 1, "other words"),
                ("q2", 0, "second words"),
            ]
        };
        seed(&mut chat, &rows("queued words"));
        chat.go(1);
        half_typed(&mut chat, OTHERS);
        chat.go(0);
        half_typed(&mut chat, EARLIER);
        edit(&mut chat, 0);
        chat.window.run_until_parked();
        chat.type_more(" first");
        chat.window.run_until_parked();
        *chat.only.lock().unwrap() = Some("\"q0\"");
        if self.renamed {
            hold_the_list(&mut chat);
        }
        chat.act(|view, cx| match self.asked {
            Asked::Save => view.send_text(cx),
            Asked::Hold => {
                view.tools.hold_sent_ms = 0;
                view.outbox_clock(cx);
            }
        });
        if self.cancels() {
            chat.act(|view, cx| view.cancel_edit(cx));
        }
        match self.since {
            Since::Nothing => {}
            Since::More => chat.type_more(" then"),
            Since::Removed | Since::Replaced => {
                let text = if self.since == Since::Removed {
                    ""
                } else {
                    "next"
                };
                chat.act(|view, cx| {
                    view.tools
                        .editor
                        .update(cx, |editor, cx| editor.set_edit(TextEdit::new(text), cx))
                });
            }
        }
        match self.then {
            Then::Stays | Then::Cancels => {}
            Then::EditsSameChat => edit(&mut chat, 2),
            Then::EditsOtherChat | Then::CancelsAndEditsOtherChat => {
                chat.go(1);
                edit(&mut chat, 1);
            }
        }
        chat.go(usize::from(!self.open));
        self.refuse(&mut chat);
        if self.renamed {
            rename(&mut chat);
        }
        if self.answer == Answer::Changed {
            seed(&mut chat, &rows("their words"));
        }
        chat.window.run_until_parked();
        let shown = chat.error();
        let (over_other, over_first) = if self.open {
            (None, shown)
        } else {
            chat.go(0);
            (shown, chat.error())
        };
        chat.go(0);
        assert_eq!(chat.box_text(), draft(&mut chat, 0), "{self:?}");
        let (editing, held, sending) = chat.act(|view, _| match &view.tools.editing {
            Some(edit) => (
                Some(edit.outbox_id.clone()),
                edit.before.clone(),
                edit.is_saving(),
            ),
            None => (None, String::new(), false),
        });
        let mut found = Found {
            first_box: draft(&mut chat, 0),
            beside: chat.act(|view, _| view.unsure_here().unwrap_or_default().to_owned()),
            other_box: draft(&mut chat, 1),
            editing: editing.map(|id| match id.as_str() {
                "q0" => "q0",
                "q1" => "q1",
                _ => "q2",
            }),
            held,
            over_other,
            over_first,
            sending,
            sent: saves(&chat),
            again: None,
        };
        found.again = found
            .editing
            .map(|id| save_again(&mut chat, usize::from(id == "q1")));
        found
    }

    fn refuse(&self, chat: &mut Chat) {
        let op = match self.asked {
            Asked::Save => ops::OUTBOX_EDIT,
            Asked::Hold => ops::OUTBOX_HOLD,
        };
        let message = match self.answer {
            Answer::Accepted => return,
            Answer::Silent => return chat.silent.lock().unwrap().push(op),
            Answer::Changed => CHANGED,
            Answer::Gone => DELIVERED,
            Answer::Started => STARTED,
            Answer::Busy => BUSY,
        };
        let mut error = ApiError::new(ErrorCode::Failed, message);
        if self.answer == Answer::Started {
            error = error.with_data(json!({ "reason": STARTED_REASON }));
        }
        chat.refusals.lock().unwrap().push((op, error));
    }
}

fn cells(asked: Asked) -> Vec<Cell> {
    let answers: &[Answer] = match asked {
        Asked::Save => &[
            Answer::Accepted,
            Answer::Changed,
            Answer::Gone,
            Answer::Started,
            Answer::Busy,
            Answer::Silent,
        ],
        Asked::Hold => &[
            Answer::Accepted,
            Answer::Gone,
            Answer::Started,
            Answer::Busy,
            Answer::Silent,
        ],
    };
    let mut out = Vec::new();
    for &answer in answers {
        for since in [Since::Nothing, Since::More, Since::Removed, Since::Replaced] {
            for then in [
                Then::Stays,
                Then::Cancels,
                Then::EditsSameChat,
                Then::EditsOtherChat,
                Then::CancelsAndEditsOtherChat,
            ] {
                for open in [true, false] {
                    for renamed in [false, true] {
                        out.push(Cell {
                            asked,
                            answer,
                            since,
                            then,
                            open,
                            renamed,
                        });
                    }
                }
            }
        }
    }
    out
}

fn check(cx: &mut TestAppContext, asked: Asked) {
    let cells = cells(asked);
    let wrong: Vec<String> = cells
        .iter()
        .filter_map(|cell| {
            let (found, expected) = (cell.run(cx), cell.expected());
            (found != expected)
                .then(|| format!("{cell:?}\n  found    {found:?}\n  expected {expected:?}"))
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "{} of {} cells:\n{}",
        wrong.len(),
        cells.len(),
        wrong.join("\n")
    );
}

#[gpui::test]
fn every_word_stays_in_one_place_whatever_a_save_comes_back_with(cx: &mut TestAppContext) {
    check(cx, Asked::Save);
}

#[gpui::test]
fn every_word_stays_in_one_place_whatever_a_hold_comes_back_with(cx: &mut TestAppContext) {
    check(cx, Asked::Hold);
}
