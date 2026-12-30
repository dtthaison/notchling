use std::collections::HashMap;

use gpui::Context;

use super::tools::ChatTools;
use super::ChatView;
use crate::chat::drafts::unsure_key;

impl ChatTools {
    pub fn resolved(&self, id: &str) -> String {
        self.adopted
            .get(id)
            .cloned()
            .unwrap_or_else(|| id.to_owned())
    }

    pub fn rekey(&mut self, draft: &str, real: &str) {
        fn shift<V>(map: &mut HashMap<String, V>, draft: &str, real: &str) {
            if let Some(value) = map.remove(draft) {
                map.insert(real.to_owned(), value);
            }
        }
        fn shift_row<V>(slot: &mut Option<(String, V)>, draft: &str, real: &str) {
            if let Some((row, _)) = slot {
                if row == draft {
                    *row = real.to_owned();
                }
            }
        }
        fn merge<V>(map: &mut HashMap<String, Vec<V>>, draft: &str, real: &str) {
            if let Some(mut moved) = map.remove(draft) {
                moved.extend(map.remove(real).unwrap_or_default());
                map.insert(real.to_owned(), moved);
            }
        }
        shift(&mut self.picks, draft, real);
        self.draft_accounts.remove(draft);
        merge(&mut self.outgoing, draft, real);
        merge(&mut self.queued, draft, real);
        self.starting.remove(draft);
        shift(&mut self.first, draft, real);
        shift(&mut self.model_hints, draft, real);
        shift(&mut self.effort_hints, draft, real);
        shift_row(&mut self.stopping, draft, real);
        shift_row(&mut self.retrying, draft, real);
        shift_row(&mut self.bring_back, draft, real);
        shift(&mut self.edit_notes, draft, real);
        shift(&mut self.kept, draft, real);
        if let Some(editing) = self.editing.as_mut() {
            if editing.chat_row == draft {
                editing.chat_row = real.to_owned();
            }
        }
        self.gate.rekey(draft, real);
        self.adopted.insert(draft.to_owned(), real.to_owned());
    }

    pub(super) fn forget(&mut self, id: &str) {
        self.picks.remove(id);
        self.draft_accounts.remove(id);
        self.outgoing.remove(id);
        self.queued.remove(id);
        self.starting.remove(id);
        self.first.remove(id);
        self.stop_named.remove(id);
        self.edit_notes.remove(id);
        self.kept.remove(id);
        self.gate.unmark(id);
        self.model_hints.remove(id);
        self.effort_hints.remove(id);
        if self.stopping.as_ref().is_some_and(|(row, _)| row == id) {
            self.stopping = None;
        }
        if self.retrying.as_ref().is_some_and(|(row, _)| row == id) {
            self.retrying = None;
        }
        if self.bring_back.as_ref().is_some_and(|(row, _)| row == id) {
            self.bring_back = None;
        }
        if self.editing.as_ref().is_some_and(|e| e.chat_row == id) {
            self.editing = None;
        }
    }
}

impl ChatView {
    pub(super) fn rekey_draft(&mut self, draft: &str, real: &str, cx: &mut Context<Self>) {
        if let Some(menu) = self.row_menu.as_mut().filter(|m| m.row_id == draft) {
            menu.row_id = real.to_owned();
        }
        let keys = [
            (draft.to_owned(), real.to_owned()),
            (
                crate::chat::drops::attachments_key(draft),
                crate::chat::drops::attachments_key(real),
            ),
            (unsure_key(draft), unsure_key(real)),
        ];
        for (from, to) in keys {
            if let Some(text) = self.tools.drafts.remove(&from) {
                self.save_draft(&from, "", cx);
                self.put_draft(&to, text, cx);
            }
        }
        self.tools.rekey(draft, real);
        self.slash_cache.remove(draft);
        if self.tools.holds_edit(real) {
            self.save_draft(draft, "", cx);
            let text = self.tools.draft(real).to_owned();
            self.save_draft(real, &text, cx);
            self.share_drafts(cx);
        }
    }

    pub(super) fn holds_text(&self, draft: &str) -> bool {
        let files = crate::chat::drops::attachments_key(draft);
        [draft.to_owned(), files, unsure_key(draft)]
            .iter()
            .filter_map(|key| self.tools.drafts.get(key))
            .any(|text| !text.trim().is_empty())
    }

    pub(super) fn forget_draft(&mut self, draft: &str, cx: &mut Context<Self>) {
        let held = self.effective_id(draft);
        for id in [draft.to_owned(), held] {
            let edited = self.tools.holds_edit(&id);
            self.tools.forget(&id);
            if edited {
                self.save_draft(&id, "", cx);
            }
            let files = crate::chat::drops::attachments_key(&id);
            for key in [id.clone(), files, unsure_key(&id)] {
                if self.tools.drafts.remove(&key).is_some() {
                    self.save_draft(&key, "", cx);
                }
            }
        }
        self.share_drafts(cx);
    }

    pub(super) fn effective_id(&self, id: &str) -> String {
        self.pending_action_id(id)
            .unwrap_or_else(|| self.tools.resolved(id))
    }
}
