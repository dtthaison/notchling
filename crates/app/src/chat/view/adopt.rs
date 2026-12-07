use std::collections::HashMap;

use gpui::Context;

use super::tools::ChatTools;
use super::ChatView;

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
        shift(&mut self.picks, draft, real);
        shift(&mut self.outgoing, draft, real);
        shift(&mut self.queued, draft, real);
        self.starting.remove(draft);
        shift(&mut self.model_hints, draft, real);
        shift(&mut self.effort_hints, draft, real);
        shift_row(&mut self.stopping, draft, real);
        shift_row(&mut self.retrying, draft, real);
        shift_row(&mut self.bring_back, draft, real);
        if let Some(editing) = self.editing.as_mut() {
            if editing.chat_row == draft {
                editing.chat_row = real.to_owned();
            }
        }
        self.adopted.insert(draft.to_owned(), real.to_owned());
    }
}

impl ChatView {
    pub(super) fn rekey_draft(&mut self, draft: &str, real: &str, cx: &mut Context<Self>) {
        let keys = [
            (draft.to_owned(), real.to_owned()),
            (
                crate::chat::drops::attachments_key(draft),
                crate::chat::drops::attachments_key(real),
            ),
        ];
        for (from, to) in keys {
            if let Some(text) = self.tools.drafts.remove(&from) {
                self.save_draft(&from, "", cx);
                self.put_draft(&to, text, cx);
            }
        }
        self.tools.rekey(draft, real);
    }

    pub(super) fn effective_id(&self, id: &str) -> String {
        self.pending_row(id)
            .unwrap_or_else(|| self.tools.resolved(id))
    }
}
