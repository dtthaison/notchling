use notchling_locale as t;
use serde_json::Value;

use super::model::{Dot, Load};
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
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Today {
    pub now: f64,
    pub offset: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub lesson: String,
    pub text: String,
    pub failed: bool,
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
}

fn text(value: &Value, key: &str) -> Option<String> {
    let text = value.get(key).and_then(Value::as_str)?.trim();
    Some(text.to_owned()).filter(|text| !text.is_empty())
}

pub fn outcome(reply: Result<Value, String>) -> Result<Value, String> {
    let why = match reply {
        Ok(reply) => match reply.get("error") {
            None | Some(Value::Null) => return Ok(reply),
            Some(Value::String(why)) => why.clone(),
            Some(other) => other.to_string(),
        },
        Err(why) => why,
    };
    Err(match why.trim().is_empty() {
        true => t::settings::checks_lessons_failed().to_owned(),
        false => why,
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
    out
}

fn row_of(row: &Value, cut: bool, today: Today) -> Option<LessonRow> {
    let id = text(row, "id")?;
    let state = State::parse(row["state"].as_str().unwrap_or_default());
    Some(LessonRow {
        title: text(row, "title").unwrap_or_else(|| id.clone()),
        why: text(row, "why").unwrap_or_default(),
        notes: notes(row, state, cut, today),
        at_work: match row["job"].as_str() {
            Some("running") => Some(t::settings::checks_upgrades_running()),
            Some("waiting") => Some(t::settings::checks_upgrades_waiting()),
            Some("filled") => Some(t::settings::checks_upgrades_filled()),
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

    pub fn age(&mut self) {
        self.stale = true;
    }

    pub fn begin(&mut self, project: &str) {
        if !self.is_for(project) {
            *self = Lessons {
                project: Some(project.to_owned()),
                ..Lessons::default()
            };
        }
        self.stale = false;
        if self.rows.is_empty() {
            self.load = Load::Loading;
        }
    }

    pub fn loaded(&mut self, project: &str, reply: Result<Value, String>, today: Today) {
        if !self.is_for(project) {
            return;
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
            Err(why) => self.load = Load::Failed(why),
        }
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
        self.note.as_ref().filter(|note| note.lesson == lesson)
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
        reply: Result<Value, String>,
        on_row: bool,
    ) -> Result<(), String> {
        let reply = outcome(reply);
        if !self.is_for(project) {
            return Ok(());
        }
        self.busy = false;
        match reply {
            Ok(_) => {
                self.stale = true;
                Ok(())
            }
            Err(why) => {
                if on_row {
                    self.note = Some(Note {
                        lesson: lesson.to_owned(),
                        text: why.clone(),
                        failed: true,
                    });
                }
                Err(why)
            }
        }
    }

    pub fn set_up(&mut self, project: &str, lesson: &str, reply: Result<Value, String>) {
        if !self.is_for(project) {
            return;
        }
        self.busy = false;
        let (text, failed) = match outcome(reply) {
            Ok(reply) if reply["setUp"] == true => {
                (t::settings::checks_lessons_nothing().to_owned(), false)
            }
            Ok(_) => (t::settings::checks_setup_opened().to_owned(), false),
            Err(why) => (t::settings::checks_setup_failed(&why), true),
        };
        self.note = Some(Note {
            lesson: lesson.to_owned(),
            text,
            failed,
        });
    }
}
