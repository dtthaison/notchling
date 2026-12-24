use notchling_locale as t;
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Disagreement {
    pub project: String,
    pub pull: u64,
    pub would_merge: bool,
    pub because: Vec<String>,
    pub end: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergeRead {
    pub on: bool,
    pub can_turn_on: bool,
    pub missing: Vec<String>,
    pub days: u64,
    pub min_days: u64,
    pub compared: bool,
    pub seen: u64,
    pub would_merge: u64,
    pub would_not: u64,
    pub merged: u64,
    pub closed: u64,
    pub open: u64,
    pub agree: u64,
    pub disagree: u64,
    pub disagreements: Vec<Disagreement>,
    pub full: Option<Box<MergeRead>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergeState {
    pub read: Option<MergeRead>,
    pub busy: bool,
    pub note: Option<String>,
    pub error: Option<String>,
}

fn number(value: &Value, pointer: &str) -> u64 {
    value.pointer(pointer).and_then(Value::as_u64).unwrap_or(0)
}

fn strings(value: &Value, pointer: &str) -> Vec<String> {
    value
        .pointer(pointer)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

pub fn parse(reply: &Value) -> Option<MergeRead> {
    let on = reply.get("on")?.as_bool()?;
    let missing = reply
        .get("missing")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| row.get("text").and_then(Value::as_str))
        .map(str::to_string)
        .collect();
    let mut read = MergeRead {
        on,
        can_turn_on: reply.get("canTurnOn").and_then(Value::as_bool) == Some(true),
        missing,
        ..level(reply.pointer("/shadow"))
    };
    read.full = reply.pointer("/shadow/full").map(|full| {
        Box::new(MergeRead {
            days: read.days,
            min_days: read.min_days,
            ..level(Some(full))
        })
    });
    Some(read)
}

fn level(shadow: Option<&Value>) -> MergeRead {
    let none = Value::Null;
    let shadow = shadow.unwrap_or(&none);
    let disagreements = shadow
        .pointer("/disagreements")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|row| Disagreement {
            project: row
                .get("project")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            pull: number(row, "/pull"),
            would_merge: row.get("wouldMerge").and_then(Value::as_bool) == Some(true),
            because: strings(row, "/because"),
            end: row
                .get("end")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        })
        .collect();
    MergeRead {
        days: number(shadow, "/days"),
        min_days: number(shadow, "/minDays"),
        compared: shadow.pointer("/compared").and_then(Value::as_bool) == Some(true),
        seen: number(shadow, "/counts/seen"),
        would_merge: number(shadow, "/counts/wouldMerge"),
        would_not: number(shadow, "/counts/wouldNot"),
        merged: number(shadow, "/counts/merged"),
        closed: number(shadow, "/counts/closed"),
        open: number(shadow, "/counts/open"),
        agree: number(shadow, "/counts/agree"),
        disagree: number(shadow, "/counts/disagree"),
        disagreements,
        ..MergeRead::default()
    }
}

pub fn state_line(read: &MergeRead) -> &'static str {
    if read.on {
        t::settings::autonomy_merge_on()
    } else {
        t::settings::autonomy_merge_off()
    }
}

pub fn numbers_line(read: &MergeRead) -> String {
    t::settings::autonomy_shadow_numbers(
        &read.days.to_string(),
        &read.seen.to_string(),
        &read.would_merge.to_string(),
        &read.would_not.to_string(),
    )
}

pub fn maintainer_line(read: &MergeRead) -> String {
    t::settings::autonomy_shadow_maintainer(
        &read.merged.to_string(),
        &read.closed.to_string(),
        &read.open.to_string(),
        &read.agree.to_string(),
        &read.disagree.to_string(),
    )
}

pub fn length_line(read: &MergeRead) -> String {
    let min = read.min_days.to_string();
    if read.compared {
        t::settings::autonomy_shadow_long(&min)
    } else {
        t::settings::autonomy_shadow_short(&min)
    }
}

pub fn disagreement_line(row: &Disagreement) -> String {
    let would = if row.would_merge {
        t::settings::autonomy_shadow_would_merge().to_string()
    } else {
        t::settings::autonomy_shadow_would_not(&row.because.join(", "))
    };
    t::settings::autonomy_shadow_row(&row.project, &row.pull.to_string(), &would, &row.end)
}

impl MergeState {
    pub fn can_ask(&self) -> bool {
        !self.busy
            && self
                .read
                .as_ref()
                .is_some_and(|read| !read.on && read.can_turn_on)
    }

    pub fn can_turn_off(&self) -> bool {
        !self.busy && self.read.as_ref().is_some_and(|read| read.on)
    }

    pub fn begin_ask(&mut self) -> bool {
        if !self.can_ask() {
            return false;
        }
        self.busy = true;
        self.note = None;
        self.error = None;
        true
    }

    pub fn begin_off(&mut self) -> bool {
        if !self.can_turn_off() {
            return false;
        }
        self.busy = true;
        self.note = None;
        self.error = None;
        true
    }

    pub fn loaded(&mut self, reply: Result<Value, String>) {
        match reply {
            Ok(reply) => match parse(&reply) {
                Some(read) => {
                    self.read = Some(read);
                    self.error = None;
                }
                None => self.error = Some(t::settings::autonomy_not_read().to_string()),
            },
            Err(why) => self.error = Some(why),
        }
    }

    pub fn asked(&mut self, reply: Result<Value, String>) {
        self.busy = false;
        match reply {
            Ok(_) => self.note = Some(t::settings::autonomy_merge_asked().to_string()),
            Err(why) => self.error = Some(why),
        }
    }

    pub fn turned_off(&mut self, reply: Result<Value, String>) {
        self.busy = false;
        if let Err(why) = reply {
            self.error = Some(why);
        }
    }
}
