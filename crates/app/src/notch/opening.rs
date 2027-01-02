use std::sync::Arc;

use gpui::Context;
use notchling_engine::sessions::Agent;
use notchling_engine::transcript::snapshot::Snapshot;

use super::layout::NotchState;
use super::source::{now_ms, whole};
use super::view::NotchView;

impl NotchView {
    pub(super) fn open_row(&mut self, id: &str, cx: &mut Context<Self>) {
        self.opening = None;
        let brief = self.model.snapshot(id).is_some_and(|s| s.brief);
        let agent = self.model.agent(id).filter(|_| brief).cloned();
        let Some((root, agent)) = self.root.clone().zip(agent) else {
            self.model.open(id);
            cx.notify();
            return;
        };
        self.opening = Some(agent.id.clone());
        self.model.wait_for_read();
        cx.spawn(async move |this, cx| {
            let read = cx.background_executor().spawn(async move {
                let whole = whole(&root, &agent, now_ms());
                (agent, whole)
            });
            let (agent, whole) = read.await;
            this.update(cx, |view, cx| view.show_whole(agent, whole, cx))
                .ok();
        })
        .detach();
    }

    fn show_whole(&mut self, agent: Agent, whole: Option<Arc<Snapshot>>, cx: &mut Context<Self>) {
        let rows_shown = matches!(
            self.model.state,
            NotchState::List | NotchState::Peek(_) | NotchState::Detail(_)
        );
        let asked = self.opening.take_if(|opening| *opening == agent.id);
        if asked.is_none() || !rows_shown {
            return;
        }
        self.model.open_whole(agent, whole, now_ms());
        cx.notify();
    }
}

#[cfg(test)]
#[path = "opening_tests.rs"]
mod tests;
