use std::collections::BTreeMap;

use notchling_locale as t;
use serde_json::Value;

use super::model::{Dot, Load};
use crate::actions::SendFailure;
use crate::chat::message_meta::date_text;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    Off,
    Offered,
    Unknown,
    On,
}

impl State {
    pub fn parse(text: &str) -> State {
        match text {
            "off" => State::Off,
            "offered" => State::Offered,
            "on" => State::On,
            _ => State::Unknown,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            State::Off => t::settings::checks_lessons_off(),
            State::Offered => t::settings::checks_lessons_offered(),
            State::Unknown => t::settings::checks_lessons_unknown(),
            State::On => t::settings::checks_lessons_on(),
        }
    }

    pub fn dot(self) -> Dot {
        match self {
            State::On => Dot::Good,
            State::Offered => Dot::Partial,
            State::Off | State::Unknown => Dot::Muted,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LessonRow {
    pub id: String,
    pub title: String,
    pub why: String,
    pub state: State,
    pub notes: Vec<String>,
    pub at_work: Option<&'static str>,
    pub expected: Option<Value>,
    pub keeps_work: Option<&'static str>,
}

impl LessonRow {
    pub fn can_turn_off(&self) -> bool {
        matches!(self.state, State::Offered | State::Unknown)
    }

    pub fn can_turn_on(&self) -> bool {
        self.state == State::Off
    }

    pub fn can_set_up(&self) -> bool {
        self.state == State::Offered && self.at_work.is_none()
    }

    fn words(&self) -> String {
        let words: Vec<&str> = [self.state.word()]
            .into_iter()
            .chain(self.at_work)
            .collect();
        words.join(", ")
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Today {
    pub now: f64,
    pub offset: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub text: String,
    pub stale: bool,
}

impl From<&str> for Refusal {
    fn from(text: &str) -> Refusal {
        Refusal {
            text: text.to_owned(),
            stale: false,
        }
    }
}

impl From<SendFailure> for Refusal {
    fn from(failure: SendFailure) -> Refusal {
        let reason = failure
            .data
            .as_ref()
            .and_then(|data| data["reason"].as_str());
        Refusal {
            stale: reason == Some("stale"),
            text: failure.message,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub lesson: String,
    pub text: String,
    pub failed: bool,
    moved: bool,
}

impl Note {
    fn failed(lesson: &str, text: String) -> Note {
        Note {
            lesson: lesson.to_owned(),
            text,
            failed: true,
            moved: false,
        }
    }

    fn of(lesson: &str, refusal: &Refusal) -> Note {
        Note {
            moved: refusal.stale,
            ..Note::failed(lesson, refusal.text.clone())
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lessons {
    pub project: Option<String>,
    pub rows: Vec<LessonRow>,
    pub unread: Option<String>,
    pub load: Load,
    pub busy: bool,
    pub note: Option<Note>,
    pub on_shown: bool,
    stale: bool,
    round: u64,
    left: BTreeMap<String, Note>,
}

fn text(value: &Value, key: &str) -> Option<String> {
    let text = value.get(key).and_then(Value::as_str)?.trim();
    Some(text.to_owned()).filter(|text| !text.is_empty())
}

pub fn outcome(reply: Result<Value, Refusal>) -> Result<Value, Refusal> {
    let refusal = match reply {
        Ok(reply) => match reply.get("error") {
            None | Some(Value::Null) => return Ok(reply),
            Some(Value::String(why)) => why.as_str().into(),
            Some(other) => other.to_string().as_str().into(),
        },
        Err(refusal) => refusal,
    };
    Err(match refusal.text.trim().is_empty() {
        true => Refusal {
            text: t::settings::checks_lessons_failed().to_owned(),
            ..refusal
        },
        false => refusal,
    })
}

fn notes(row: &Value, state: State, cut: bool, today: Today) -> Vec<String> {
    let mut out = Vec::new();
    match state {
        State::Off => {
            out.extend(text(row, "reason").map(|why| match row["byAgent"] == true {
                true => t::settings::checks_lessons_by_agent(&why),
                false => t::settings::checks_lessons_off_because(&why),
            }));
            out.extend(row["offMs"].as_i64().filter(|at| *at > 0).map(|at| {
                let day = date_text(today.now, at as f64 / 1000.0, today.offset);
                t::settings::checks_lessons_since(&day)
            }));
        }
        State::Unknown => match text(row, "unread") {
            Some(file) => out.push(t::settings::checks_lessons_elsewhere(&file)),
            None if cut => out.push(t::settings::checks_cut().to_owned()),
            None => {}
        },
        State::Offered | State::On => {}
    }
    if let Some(why) = text(&row["was"], "reason").filter(|_| state != State::On) {
        out.push(match row["was"]["byAgent"] == true {
            true => t::settings::checks_lessons_was_off_by_agent(&why),
            false => t::settings::checks_lessons_was_off(&why),
        });
    }
    let kept = text(row, "keptBranch").filter(|_| state != State::On);
    out.extend(kept.map(|branch| t::settings::checks_lessons_kept(&branch)));
    out
}

fn row_of(row: &Value, cut: bool, today: Today) -> Option<LessonRow> {
    let id = text(row, "id")?;
    let state = State::parse(row["state"].as_str().unwrap_or_default());
    let job = row["job"].as_str();
    Some(LessonRow {
        title: text(row, "title").unwrap_or_else(|| id.clone()),
        why: text(row, "why").unwrap_or_default(),
        notes: notes(row, state, cut, today),
        at_work: match job {
            Some("running") => Some(t::settings::checks_upgrades_running()),
            Some("waiting") => Some(t::settings::checks_upgrades_waiting()),
            Some("filled") => Some(t::settings::checks_upgrades_filled()),
            _ => None,
        },
        expected: row.get("expected").filter(|now| !now.is_null()).cloned(),
        keeps_work: match (job, row["carried"] == true) {
            (Some("filled"), _) if !row["pull"].is_null() => None,
            (Some("filled"), true) => Some(t::settings::checks_lessons_sheet_carried()),
            (Some("filled"), false) => Some(t::settings::checks_lessons_sheet_ready()),
            _ => None,
        },
        id,
        state,
    })
}

impl Lessons {
    pub fn wants(&self, project: &str) -> bool {
        self.project.as_deref() != Some(project) || self.stale
    }

    pub fn is_for(&self, project: &str) -> bool {
        self.project.as_deref() == Some(project)
    }

    pub fn is_latest(&self, round: u64) -> bool {
        self.round == round
    }

    pub fn age(&mut self) {
        self.stale = true;
    }

    pub fn begin(&mut self, project: &str) -> u64 {
        if !self.is_for(project) {
            let mut left = std::mem::take(&mut self.left);
            let unsaid = self.note.take().filter(|note| note.moved);
            left.extend(self.project.take().zip(unsaid));
            *self = Lessons {
                project: Some(project.to_owned()),
                note: left.remove(project),
                round: self.round,
                left,
                ..Lessons::default()
            };
        }
        self.stale = false;
        self.round += 1;
        if self.rows.is_empty() {
            self.load = Load::Loading;
        }
        self.round
    }

    pub fn loaded(&mut self, project: &str, reply: Result<Value, Refusal>, today: Today) -> bool {
        if !self.is_for(project) {
            return false;
        }
        match outcome(reply) {
            Ok(reply) => {
                let cut = reply["filesCut"] == true;
                let rows = reply["lessons"].as_array().into_iter().flatten();
                self.rows = rows.filter_map(|row| row_of(row, cut, today)).collect();
                self.rows.sort_by_key(|row| row.state);
                self.unread = text(&reply, "unread");
                self.load = Load::Ready;
            }
            Err(refusal) => self.load = Load::Failed(refusal.text),
        }
        self.say_what_changed()
    }

    fn say_what_changed(&mut self) -> bool {
        let Some(mut note) = self.note.take_if(|note| note.moved) else {
            return false;
        };
        note.moved = false;
        if let Load::Failed(why) = &self.load {
            note.text = t::settings::checks_lessons_read_failed(why);
        } else if let Some(row) = self.row(&note.lesson) {
            note.text = t::settings::checks_lessons_changed_now(&row.words());
        }
        self.note = Some(note);
        true
    }

    pub fn row(&self, lesson: &str) -> Option<&LessonRow> {
        self.rows.iter().find(|row| row.id == lesson)
    }

    pub fn first(&self) -> &[LessonRow] {
        &self.rows[..self.rows.len() - self.on().len()]
    }

    pub fn on(&self) -> &[LessonRow] {
        let at = self.rows.partition_point(|row| row.state != State::On);
        &self.rows[at..]
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.load == Load::Ready
    }

    pub fn note_for(&self, lesson: &str) -> Option<&Note> {
        let note = self.note.as_ref()?;
        Some(note).filter(|note| note.lesson == lesson && !note.moved)
    }

    pub fn begin_change(&mut self) -> Option<String> {
        if self.busy {
            return None;
        }
        let project = self.project.clone()?;
        self.busy = true;
        self.note = None;
        Some(project)
    }

    pub fn changed(
        &mut self,
        project: &str,
        lesson: &str,
        reply: Result<Value, Refusal>,
        on_row: bool,
    ) -> Result<(), Refusal> {
        let reply = outcome(reply);
        if !self.is_for(project) {
            if let Err(refusal) = &reply {
                let note = Note::of(lesson, refusal);
                self.left.insert(project.to_owned(), note);
            }
            return Ok(());
        }
        self.busy = false;
        self.stale = true;
        let refusal = match reply {
            Ok(_) => return Ok(()),
            Err(refusal) => refusal,
        };
        if on_row || refusal.stale {
            self.note = Some(Note::of(lesson, &refusal));
        }
        Err(refusal)
    }

    pub fn set_up(&mut self, project: &str, lesson: &str, reply: Result<Value, Refusal>) {
        let note = match outcome(reply) {
            Ok(reply) => Note {
                failed: false,
                ..Note::failed(
                    lesson,
                    match reply["setUp"] == true {
                        true => t::settings::checks_lessons_nothing().to_owned(),
                        false => t::settings::checks_setup_opened().to_owned(),
                    },
                )
            },
            Err(refusal) => Note::failed(lesson, t::settings::checks_setup_failed(&refusal.text)),
        };
        if !self.is_for(project) {
            if note.failed {
                self.left.insert(project.to_owned(), note);
            }
            return;
        }
        self.busy = false;
        self.stale = true;
        self.note = Some(note);
    }
}
