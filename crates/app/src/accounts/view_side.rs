use gpui::{div, prelude::*, px, AnyElement, Context, Div, SharedString, Stateful};
use notchling_kit::ui::{hsla, scrollable, sidebar_item};
use notchling_kit::{Appearance, Ink};
use notchling_locale as t;

use super::browse::{self, Filter};
use super::model::{title_of, Tab};
use super::view::AccountsView;
use super::view_list::Shown;

impl AccountsView {
    pub(super) fn sidebar_body(
        &self,
        b: &Shown,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let counts = browse::counts(&b.entries, &b.providers, b.endpoints);
        let mut body = div()
            .id("accounts-sidebar")
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .p(px(8.0))
            .flex()
            .flex_col()
            .gap(px(2.0));
        body = body.child(self.filter_item(
            "all",
            Filter::All,
            t::accounts::filter_all(),
            counts.all,
            a,
            cx,
        ));
        for (id, count) in &counts.providers {
            body = body.child(self.filter_item(
                id,
                Filter::Provider(id.clone()),
                title_of(id),
                *count,
                a,
                cx,
            ));
        }
        body = body.child(div().h(px(10.0)));
        let quick = [
            (
                "in-use",
                Filter::InUse,
                t::accounts::filter_in_use(),
                counts.in_use,
            ),
            (
                "near-limit",
                Filter::NearLimit,
                t::accounts::filter_near_limit(),
                counts.near_limit,
            ),
            (
                "signed-out",
                Filter::SignedOut,
                t::accounts::filter_signed_out(),
                counts.signed_out,
            ),
        ];
        for (id, filter, title, count) in quick {
            body = body.child(self.filter_item(id, filter, title, count, a, cx));
        }
        let cost = sidebar_item(
            "accounts-filter-token-cost",
            t::accounts::filter_token_cost(),
            b.cost_accounts,
            self.tab == Tab::TokenCost,
            a,
        )
        .on_click(cx.listener(|this, _, _, cx| this.show_cost(cx)));
        div()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .child(scrollable(body))
            .child(
                div()
                    .flex_shrink_0()
                    .p(px(8.0))
                    .border_t(px(1.0))
                    .border_color(hsla(Ink::Hairline.color(a)))
                    .child(cost),
            )
            .into_any_element()
    }

    fn filter_item(
        &self,
        id: &str,
        filter: Filter,
        title: &str,
        count: usize,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let selected = self.tab == Tab::Accounts && self.filter == filter;
        sidebar_item(
            SharedString::from(format!("accounts-filter-{id}")),
            title,
            count,
            selected,
            a,
        )
        .on_click(cx.listener(move |this, _, _, cx| this.set_filter(filter.clone(), cx)))
    }
}
