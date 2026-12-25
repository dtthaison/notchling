use super::compact::SUMMARY_HEAD;
use super::{Event, Session};
use crate::auto_review::{spent_text, SATURATED, SPENT_NOTE};
use crate::permission::Mode;
use crate::provider::{Message, Role};
use crate::shell_confined::Place;
use crate::transcript::Line;
use std::borrow::Cow;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

const GOAL_MAX: usize = 2000;
const TURN_MAX: usize = 600;
const RECENT_MAX: usize = 4000;
const RECENT_MESSAGES: usize = 6;
const CONTEXT_LINES: usize = 2;
const SATURATED_KIND: &str = "auto";

fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

fn tail(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    let at = text.char_indices().nth(count - max).map_or(0, |(i, _)| i);
    format!("…{}", &text[at..])
}

fn said<'a>(message: &'a Message, context: &str) -> Cow<'a, str> {
    let content = message.content.trim();
    match content
        .strip_prefix(context)
        .filter(|_| !context.is_empty())
    {
        Some(rest) => {
            let head: Vec<&str> = context.lines().take(CONTEXT_LINES).collect();
            Cow::Owned(format!("{}{rest}", head.join("\n")))
        }
        None => Cow::Borrowed(content),
    }
}

pub(crate) fn review_context(messages: &[Message], context: &str) -> (String, String) {
    let users = messages.iter().filter(|m| matches!(m.role, Role::User));
    let goal = users
        .clone()
        .find(|m| !m.content.starts_with(SUMMARY_HEAD))
        .or_else(|| users.clone().next())
        .map(|m| cut(&said(m, context), GOAL_MAX))
        .unwrap_or_default();
    let start = messages.len().saturating_sub(RECENT_MESSAGES);
    let mut recent = String::new();
    for message in messages[start..]
        .iter()
        .filter(|m| !matches!(m.role, Role::System))
    {
        let who = match message.role {
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool result",
            Role::System => "system",
        };
        let mut text = cut(&said(message, context), TURN_MAX);
        for call in &message.tool_calls {
            text.push_str(&format!(
                "\n[calls {} {}]",
                call.name,
                cut(&call.raw_arguments, TURN_MAX)
            ));
        }
        recent.push_str(&format!("{who}: {text}\n"));
    }
    (goal, tail(&recent, RECENT_MAX))
}

impl Session<'_> {
    pub(super) fn prepare_review(&mut self, cancel: &Arc<AtomicBool>) {
        if self.permissions.mode() != Mode::Auto {
            return;
        }
        let (offline, spill) = (self.sandbox.offline(), self.spill_dir());
        let place = Place::of(&self.cwd, &self.sandbox);
        self.permissions.set_sandbox_reach(offline, spill, place);
        self.permissions.set_stop(Arc::clone(cancel));
        let (goal, recent) = review_context(&self.history.messages(), &self.config.context);
        self.permissions
            .set_review_context(self.masker.mask(&goal), self.masker.mask(&recent));
    }

    pub(super) fn note_spent(&mut self, before: (u32, u64)) {
        let (calls, tokens) = self.permissions.reviewer_spent();
        if (calls, tokens) == before {
            return;
        }
        self.log(Line::Note {
            kind: SPENT_NOTE.into(),
            text: spent_text(calls, tokens),
        });
    }

    pub(super) fn tell_saturated(&mut self, on: &mut dyn FnMut(Event)) {
        if !self.permissions.saturated_news() {
            return;
        }
        self.log(Line::Note {
            kind: SATURATED_KIND.into(),
            text: SATURATED.into(),
        });
        on(Event::Note {
            kind: SATURATED_KIND,
            text: SATURATED,
        });
    }
}

#[cfg(test)]
#[path = "auto_tests.rs"]
mod tests;
