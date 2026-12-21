use serde::Serialize;

use super::episodes::Episodes;
use super::home::BotHome;
use super::journal::{self, day_of};
use super::routine_tick::{STEP_DROPPED, STEP_ENDED, STEP_REMINDER, STEP_STARTED};

pub const STEP_ACTION_DRAFT: &str = "action draft";
pub const STEP_ACTION_CARD: &str = "action pending";
pub const STEP_ACTION_SENT: &str = "action sent";
pub const STEP_ACTION_TIMED_OUT: &str = "action timed_out";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DayDigest {
    pub bot: String,
    pub day: String,
    pub routines_started: usize,
    pub routines_ended: usize,
    pub routines_dropped: Vec<String>,
    pub reminders_posted: usize,
    pub episodes_written: usize,
    pub drafts_staged: usize,
    pub cards_raised: usize,
    pub actions_sent: usize,
    pub cards_timed_out: usize,
}

impl DayDigest {
    pub fn worth_a_notice(&self) -> bool {
        !self.routines_dropped.is_empty()
            || self.routines_started > self.routines_ended
            || self.routines_ended > 0
            || self.drafts_staged > 0
            || self.cards_timed_out > 0
    }
}

pub fn of_day(home: &BotHome, day: &str) -> DayDigest {
    let mut d = DayDigest {
        bot: home.bot().to_string(),
        day: day.to_string(),
        ..DayDigest::default()
    };
    for step in journal::read_day(home, day) {
        match step.step.as_str() {
            STEP_STARTED => d.routines_started += 1,
            STEP_ENDED => d.routines_ended += 1,
            STEP_DROPPED => d.routines_dropped.push(step.trigger),
            STEP_REMINDER => d.reminders_posted += 1,
            STEP_ACTION_DRAFT => d.drafts_staged += 1,
            STEP_ACTION_CARD => d.cards_raised += 1,
            STEP_ACTION_SENT => d.actions_sent += 1,
            STEP_ACTION_TIMED_OUT => d.cards_timed_out += 1,
            _ => {}
        }
    }
    d.episodes_written = Episodes::new(home)
        .list()
        .iter()
        .filter(|e| day_of(e.ended) == day)
        .count();
    d
}
