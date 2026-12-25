use std::collections::HashSet;

use notchling_engine::sessions::history::{self, History, Page, Query};

use super::*;
use crate::chat::sidebar_completed::{hidden_ids, without_hidden, Request};

impl ChatView {
    pub(super) fn toggle_completed(&mut self, cx: &mut Context<Self>) {
        self.completed_open = !self.completed_open;
        if self.completed_open {
            let request = self.past.open_request();
            self.fetch_past(request, cx);
        }
        self.gate.changed();
        cx.notify();
    }

    pub(super) fn preview_completed(&mut self, short: bool, cx: &mut Context<Self>) {
        self.completed_open = true;
        let skip = self.past_skip();
        let limit = if short { 4 } else { history::PAGE };
        let page = past_page(&self.past.history, &self.root, &skip, None, limit);
        let request = self.past.begin(None, limit, true);
        self.past_loaded(&request, page, cx);
        self.past.refreshed_ms = i64::MAX;
    }

    pub(super) fn load_more_past(&mut self, cx: &mut Context<Self>) {
        if let Some(request) = self.past.more_request() {
            self.fetch_past(request, cx);
        }
    }

    pub(super) fn refresh_past(&mut self, cx: &mut Context<Self>) {
        if !self.completed_open {
            return;
        }
        if let Some(request) = self.past.watch_request(now_ms()) {
            self.fetch_past(request, cx);
        }
    }

    pub(super) fn push_past(&mut self) {
        let hidden = hidden_ids(&self.sessions, &self.past);
        for session in without_hidden(self.past.sessions(), &hidden) {
            if !self.sessions.iter().any(|s| s.agent.id == session.agent.id) {
                self.sessions.push(session);
            }
        }
    }

    fn past_skip(&self) -> HashSet<String> {
        let mut skip = hidden_ids(&self.sessions, &self.past);
        let delegated = self.delegated.iter().chain(&self.pruned);
        skip.extend(delegated.filter(|id| !self.used.contains_key(*id)).cloned());
        skip
    }

    fn fetch_past(&mut self, request: Request, cx: &mut Context<Self>) {
        let history = self.past.history.clone();
        let root = self.root.clone();
        let skip = self.past_skip();
        cx.spawn(async move |this, cx| {
            let ask = request.clone();
            let page =
                cx.background_executor()
                    .spawn(async move {
                        past_page(&history, &root, &skip, ask.after.as_deref(), ask.limit)
                    })
                    .await;
            this.update(cx, |view, cx| view.past_loaded(&request, page, cx))
                .ok();
        })
        .detach();
    }

    fn past_loaded(&mut self, request: &Request, page: Page, cx: &mut Context<Self>) {
        if !self.past.accepts(request) {
            return;
        }
        if request.replace {
            let past = &self.past;
            self.sessions.retain(|s| !past.holds(s));
            let keep = self.selected.clone();
            self.past.replace(
                page.items.clone(),
                page.next.clone(),
                now_ms(),
                keep.as_deref(),
            );
        } else {
            self.past.add(page.items.clone(), page.next.clone());
        }
        self.push_past();
        if self.completed_open {
            let hidden = hidden_ids(&self.sessions, &self.past);
            if let Some(more) = self.past.refill(&page.items, &hidden, page.next.as_deref()) {
                self.fetch_past(more, cx);
            }
        }
        self.gate.changed();
        cx.notify();
    }
}

fn past_page(
    history: &History,
    root: &crate::chat::data::DataRoot,
    skip: &HashSet<String>,
    after: Option<&str>,
    limit: usize,
) -> Page {
    let sources = root.history_sources();
    let mut page = history.page(&Query {
        sources: &sources,
        ended: Vec::new(),
        skip,
        since_ms: None,
        keep: &|_, _| true,
        after,
        limit,
    });
    crate::chat::rename::titles(&root.data_dir, &mut page.items);
    page
}

#[cfg(test)]
#[path = "completed_tests.rs"]
mod tests;
