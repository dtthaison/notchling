use gpui::{App, AppContext, Context, Div, Entity};

use super::SettingsView;
use crate::checks::view::{lessons_view, ChecksView};
use crate::sheets::agents::Page;

impl SettingsView {
    pub fn with_checks(mut self, view: Entity<ChecksView>) -> SettingsView {
        self.checks = Some(view);
        self
    }

    pub(super) fn show_checks(&mut self, cx: &mut Context<Self>) {
        match &self.checks {
            Some(view) => view.update(cx, |view, cx| view.refresh(cx)),
            None => {
                let actions = self.acts.actions.clone();
                self.checks = Some(cx.new(|cx| ChecksView::live(actions, cx)));
            }
        }
    }

    pub(super) fn checks_page(&self) -> Option<Entity<ChecksView>> {
        self.checks.clone().filter(|_| self.page == Page::Checks)
    }

    pub(super) fn checks_overlay(&self, cx: &App) -> Option<Div> {
        lessons_view::overlay(&self.checks_page()?, cx)
    }
}
