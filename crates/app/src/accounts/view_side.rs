use std::rc::Rc;

use gpui::{div, prelude::*, px, AnyElement, Context, Div, SharedString, Stateful};
use notchling_kit::metric::SIDE_PADDING;
use notchling_kit::ui::{hsla, scrollable, sidebar_item};
use notchling_kit::{Appearance, Ink};
use notchling_locale as t;

use super::browse::{self, Filter};
use super::model::{title_of, Tab};
use super::view::AccountsView;
use super::view_list::Shown;
use super::view_rows::{segmented, Handler};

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
        let github = sidebar_item(
            "accounts-filter-github",
            t::github::app_heading(),
            0,
            self.tab == Tab::GitHub,
            a,
        )
        .on_click(cx.listener(|this, _, _, cx| this.show_github(None, cx)));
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
                    .child(cost)
                    .child(github),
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

    pub(super) fn filter_strip(&self, b: &Shown, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut options = vec![("all".to_owned(), t::accounts::filter_all().to_owned())];
        for id in &b.providers {
            options.push((format!("p:{id}"), title_of(id).to_owned()));
        }
        for (key, title) in [
            ("in-use", t::accounts::filter_in_use()),
            ("near-limit", t::accounts::filter_near_limit()),
            ("signed-out", t::accounts::filter_signed_out()),
            ("token-cost", t::accounts::filter_token_cost()),
        ] {
            options.push((key.to_owned(), title.to_owned()));
        }
        let picked = if self.tab == Tab::TokenCost {
            "token-cost".to_owned()
        } else {
            match &self.filter {
                Filter::All => "all".to_owned(),
                Filter::Provider(id) => format!("p:{id}"),
                Filter::InUse => "in-use".to_owned(),
                Filter::NearLimit => "near-limit".to_owned(),
                Filter::SignedOut => "signed-out".to_owned(),
            }
        };
        let pick: Handler<Self, String> = Rc::new(|this, key, cx| {
            let filter = match key.as_str() {
                "token-cost" => return this.show_cost(cx),
                "in-use" => Filter::InUse,
                "near-limit" => Filter::NearLimit,
                "signed-out" => Filter::SignedOut,
                other => match other.strip_prefix("p:") {
                    Some(id) => Filter::Provider(id.to_owned()),
                    None => Filter::All,
                },
            };
            this.set_filter(filter, cx);
        });
        div()
            .flex_shrink_0()
            .px(px(SIDE_PADDING))
            .pt(px(8.0))
            .child(segmented("accounts-filter-strip", &options, &picked, a, cx, pick).flex_wrap())
    }
}
