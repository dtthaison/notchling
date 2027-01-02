use gpui::Context;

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
        cx.spawn(async move |this, cx| {
            let read = cx.background_executor().spawn(async move {
                let whole = whole(&root, &agent, now_ms());
                (agent.id, whole)
            });
            let (id, whole) = read.await;
            this.update(cx, |view, cx| {
                let rows_shown = matches!(
                    view.model.state,
                    NotchState::List | NotchState::Peek(_) | NotchState::Detail(_)
                );
                let asked = view.opening.take_if(|opening| *opening == id);
                if asked.is_none() || !rows_shown {
                    return;
                }
                view.model.open_whole(&id, whole);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
#[path = "opening_tests.rs"]
mod tests;
