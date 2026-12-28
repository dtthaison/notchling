use std::collections::HashMap;

use gpui::Context;
use notchling_engine::outbox::NO_MESSAGE;
use notchling_engine::sessions::Agent;

use super::outbox_rows::Editing;
use super::tools::ChatTools;
use super::ChatView;
use crate::acting::Acting;
use crate::chat::drafts::{edit_key, KeptEdit};

impl Editing {
    fn kept(&self, text: &str) -> KeptEdit {
        KeptEdit {
            outbox_id: self.outbox_id.clone(),
            session: self.session.clone(),
            was: self.was.clone(),
            text: text.to_owned(),
        }
    }
}

impl ChatTools {
    pub(super) fn entries(&self, id: &str, text: &str) -> Vec<(String, String)> {
        let open = self.editing.as_ref().filter(|open| open.chat_row == id);
        let (draft, edit) = match (open, self.kept.get(id)) {
            (Some(open), _) => (open.before.as_str(), open.kept(text).saved()),
            (None, Some(kept)) => (text, kept.saved()),
            (None, None) => (text, String::new()),
        };
        vec![(id.to_owned(), draft.to_owned()), (edit_key(id), edit)]
    }

    pub(super) fn saved_drafts(&self) -> HashMap<String, String> {
        let mut saved = self.drafts.clone();
        for (row, kept) in &self.kept {
            saved.insert(edit_key(row), kept.saved());
        }
        if let Some(open) = &self.editing {
            for (key, text) in self.entries(&open.chat_row, self.draft(&open.chat_row)) {
                match text.is_empty() {
                    true => saved.remove(&key),
                    false => saved.insert(key, text),
                };
            }
        }
        saved
    }

    pub(super) fn holds_edit(&self, row: &str) -> bool {
        self.kept.contains_key(row) || self.editing.as_ref().is_some_and(|e| e.chat_row == row)
    }
}

impl ChatView {
    pub(super) fn resume_edit(&mut self, agent: &Agent, cx: &mut Context<Self>) {
        if self.tools.editing.is_some()
            || !self.tools.kept.contains_key(&agent.id)
            || self.acting(cx) != Acting::On
            || !self.source.outbox_known()
        {
            return;
        }
        let Some(kept) = self.tools.kept.remove(&agent.id) else {
            return;
        };
        let changed = kept.changed();
        self.tools.edit_round += 1;
        let editing = Editing {
            chat_row: agent.id.clone(),
            outbox_id: kept.outbox_id,
            session: kept.session,
            before: self.tools.draft(&agent.id).to_owned(),
            was: kept.was,
            round: self.tools.edit_round,
            sending: false,
        };
        let queued = self
            .source
            .outbox_rows(agent)
            .into_iter()
            .find(|row| row.id == editing.outbox_id);
        match queued {
            Some(row) if changed && row.text.trim() != kept.text.trim() => {
                self.tools.editing = Some(editing.clone());
                self.tools.gate.unmark(&agent.id);
                self.hold_open(editing, cx);
                self.put_draft(&agent.id, kept.text, cx);
            }
            None if changed => {
                let end = editing.finished(Err(NO_MESSAGE), &kept.text);
                self.put_draft(&agent.id, end.draft.unwrap_or(editing.before), cx);
                self.edit_note(&agent.id, end.note);
            }
            queued => {
                if queued.is_some() {
                    self.hold_row(&editing.outbox_id, &editing.session, false, cx);
                }
                self.put_draft(&agent.id, editing.before, cx);
            }
        }
        cx.notify();
    }
}
