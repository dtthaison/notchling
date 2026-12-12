use super::browse_view::button;
use gpui::{div, prelude::*, px, Context, Div};
use notchling_kit::metric::SPACE;
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::Appearance;
use notchling_locale as t;

use super::view::MachinesView;
use crate::actions::Transport;
use crate::cluster::add_by::{sender_over, Target};
use crate::cluster::add_by_view::{drive, frame, status_body};
use crate::sheets::header::close_button;

const OVERLAY_HEIGHT: f32 = 600.0;

impl MachinesView {
    pub(super) fn add_to_cluster(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.fixed || self.add_to.run.is_some() {
            return;
        }
        let request = self.add_to.begin(Target::Machine(name.to_owned()));
        self.add_to_drive(request, cx);
    }

    fn add_to_again(&mut self, cx: &mut Context<Self>) {
        if let Some(request) = self.add_to.again() {
            self.add_to_drive(request, cx);
        }
    }

    fn add_to_drive(&mut self, request: crate::cluster::wire::Request, cx: &mut Context<Self>) {
        let daemon: Option<std::sync::Arc<dyn Transport>> = self.model.parts.daemon.clone();
        let epoch = self.add_to.epoch;
        drive(
            cx,
            sender_over(daemon),
            request,
            epoch,
            |view: &mut Self| &mut view.add_to,
        );
        cx.notify();
    }

    pub(super) fn add_to_open(&self) -> bool {
        self.add_to.run.is_some()
    }

    pub(super) fn add_to_overlay(&self, a: Appearance, cx: &mut Context<Self>) -> Option<Div> {
        let run = self.add_to.run.as_ref()?;
        let card = run.card();
        let close = close_button("add-to-close", a, cx, |this: &mut Self, _, cx| {
            this.add_to.close();
            cx.notify();
        })
        .debug_selector(|| "add-to-close".into());
        let mut body = status_body(&card, a);
        if card.retry {
            body = body.child(
                div().pt(px(SPACE[1])).flex().justify_end().child(
                    button(
                        "add-to-again",
                        t::cluster::add_by_again(),
                        ButtonKind::Secondary,
                        PartState::Rest,
                        a,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.add_to_again(cx))),
                ),
            );
        }
        Some(frame(&card.title, close, body, OVERLAY_HEIGHT, a))
    }
}
