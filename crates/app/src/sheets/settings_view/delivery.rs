use gpui::{AppContext, Context, Entity};

use super::SettingsView;
use crate::delivery::view::DeliveryView;
use crate::sheets::agents::Page;

impl SettingsView {
    pub fn with_delivery(mut self, view: Entity<DeliveryView>) -> SettingsView {
        self.delivery = Some(view);
        self
    }

    pub(super) fn show_delivery(&mut self, cx: &mut Context<Self>) {
        match &self.delivery {
            Some(view) => view.update(cx, |view, cx| view.refresh(cx)),
            None => {
                let actions = self.acts.actions.clone();
                self.delivery = Some(cx.new(|cx| DeliveryView::live(actions, cx)));
            }
        }
    }

    pub(super) fn delivery_page(&self) -> Option<Entity<DeliveryView>> {
        self.delivery
            .clone()
            .filter(|_| self.page == Page::Delivery)
    }
}
