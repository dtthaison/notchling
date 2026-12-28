use std::collections::HashMap;

use gpui::Context;
use notchling_engine::outbox::State;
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
            unheard: self.unheard.clone(),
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
        self.tools.edit_round += 1;
        let mut editing = Editing {
            chat_row: agent.id.clone(),
            outbox_id: kept.outbox_id,
            session: kept.session,
            before: self.tools.draft(&agent.id).to_owned(),
            was: kept.was,
            round: self.tools.edit_round,
            sending: false,
            unheard: kept.unheard,
        };
        let queued = self
            .source
            .outbox_rows(agent)
            .into_iter()
            .find(|row| row.id == editing.outbox_id);
        if let Some(row) = &queued {
            match editing.unheard.as_deref() {
                Some(sent) if row.text == sent => editing.was = row.text.clone(),
                Some(_) if row.state != State::Sending => editing.unheard = None,
                _ => {}
            }
        }
        let saved = queued.is_some_and(|row| row.text.trim() == kept.text.trim());
        if editing.own(&kept.text) && !saved {
            self.tools.editing = Some(editing.clone());
            self.tools.gate.unmark(&agent.id);
            self.hold_open(editing, cx);
            self.put_draft(&agent.id, kept.text, cx);
        } else {
            self.hold_row(&editing.outbox_id, &editing.session, false, cx);
            self.put_draft(&agent.id, editing.before, cx);
        }
        cx.notify();
    }

    pub(super) fn keep_edit(&mut self, cx: &mut Context<Self>) {
        let Some(row) = self.tools.editing.as_ref().map(|e| e.chat_row.clone()) else {
            return;
        };
        let shown = self.tools.draft(&row).to_owned();
        self.save_draft(&row, &shown, cx);
        self.share_drafts(cx);
    }
}
