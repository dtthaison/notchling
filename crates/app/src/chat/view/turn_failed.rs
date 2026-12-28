use gpui::{div, prelude::*, px, App, Div};
use notchling_engine::sessions::AgentGroup;
use notchling_engine::transcript::model::{Conversation, ItemKind};
use notchling_kit::metric::SIDE_PADDING;
use notchling_kit::Appearance;
use notchling_locale as t;

use super::conversation::notice_line;
use super::ChatView;
use crate::chat::rows::notice_icon;

const WARNING: &str = "exclamationmark.triangle";
const MASKED: &str = "***";
const CUT: char = '\u{2026}';

fn already_said(conversation: &Conversation, why: &str) -> bool {
    conversation
        .items
        .iter()
        .rev()
        .take_while(|item| !matches!(item.kind, ItemKind::User { .. }))
        .any(|item| match &item.kind {
            ItemKind::Notice { text, symbol } => symbol == WARNING && says(text, why),
            _ => false,
        })
}

fn says(line: &str, why: &str) -> bool {
    let mut rest = line;
    let why = why.trim();
    if line.trim() == why {
        return true;
    }
    let why = why.strip_suffix(CUT).unwrap_or(why);
    let parts = why.split(MASKED).filter(|part| !part.trim().is_empty());
    let mut compared = false;
    for part in parts {
        let Some(at) = rest.find(part) else {
            return false;
        };
        rest = &rest[at + part.len()..];
        compared = true;
    }
    compared
}

impl ChatView {
    pub(super) fn turn_failed_note(&self) -> Option<String> {
        let id = self.selected.as_deref()?;
        let why = self.tools.live.turn_failure(id, &self.tools.failed_rows)?;
        let working = self.tools.live.is_working(id)
            || self
                .selected_session()
                .is_some_and(|s| s.agent.group == AgentGroup::Working);
        let shown = self.tools.error.as_deref();
        let said = shown.is_some_and(|e| says(e, why)) || already_said(&self.conversation, why);
        (!working && !said).then(|| t::chat::turn_failed(why))
    }

    pub(super) fn turn_failed_row(&self, a: Appearance, cx: &App) -> Option<Div> {
        let note = self.turn_failed_note()?;
        let line = notice_line(&note, notice_icon(WARNING), a, cx);
        Some(div().mx(px(SIDE_PADDING)).pb(px(6.0)).child(line))
    }
}
