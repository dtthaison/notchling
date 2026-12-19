use gpui::{AppContext, Context, Entity};

use super::SettingsView;
use crate::autonomy::view::AutonomyView;
use crate::sheets::agents::Page;

impl SettingsView {
    pub(super) fn show_autonomy(&mut self, cx: &mut Context<Self>) {
        match &self.autonomy {
            Some(view) => view.update(cx, |view, cx| view.refresh(cx)),
            None => {
                let actions = self.acts.actions.clone();
                self.autonomy = Some(cx.new(|cx| AutonomyView::live(actions, cx)));
            }
        }
    }

    pub(super) fn autonomy_page(&self) -> Option<Entity<AutonomyView>> {
        self.autonomy
            .clone()
            .filter(|_| self.page == Page::Autonomy)
    }
}
