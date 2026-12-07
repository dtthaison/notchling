use gpui::{div, prelude::*, px, Context, Div};
use notchling_kit::metric::OPTION_BADGE;
use notchling_kit::TypeRole;

use super::answering::{status_height, GAP, HEADER};
use super::cards::{line, A};
use super::requests::HookRequest;
use super::view::NotchView;
use crate::chat::prompt_flow::Sending;
use crate::tools::acp_permission::{AcpPermission, PREVIEW_LINES};
use crate::tools::requests::permission_answer;
use crate::tools::view::agy_card;

fn option_height() -> f32 {
    let text = line(TypeRole::Heading) + 2.0 + line(TypeRole::Meta);
    text.max(OPTION_BADGE) + 20.0
}

pub fn agy_permission_height(agy: &AcpPermission, status: Option<&str>) -> f32 {
    let lines = agy.preview(PREVIEW_LINES).len() as f32;
    let preview = lines * (line(TypeRole::Mono) + 1.0) + 16.0;
    HEADER
        + GAP
        + line(TypeRole::Heading)
        + GAP
        + preview
        + GAP
        + (option_height() + GAP) * agy.options.len() as f32
        + status_height(status)
}

impl NotchView {
    pub(super) fn agy_permission_card(
        &self,
        request: &HookRequest,
        agy: &AcpPermission,
        agent: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Div {
        let gate = self.gate();
        let (session, held) = (request.session_id.clone(), agy.clone());
        let prompt = request.id.clone();
        let card = agy_card(agy, agent, gate, A, cx, move |this, option, cx| {
            let request = permission_answer(&held, &session, Some(option));
            this.send_for(Some(prompt.clone()), request, Sending::Answer, cx);
        });
        div()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .child(card)
            .children(self.card_status(gate))
    }
}
