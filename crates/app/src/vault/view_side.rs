use gpui::{div, prelude::*, px, AnyElement, Context, Div, SharedString, Stateful};
use notchling_engine::vault::entry::VaultEntry;
use notchling_kit::ui::{label, scrollable, sidebar_item};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::browse::{self, Filter};
use super::view::VaultSheetView;

impl VaultSheetView {
    pub(super) fn sidebar_body(
        &self,
        entries: &[VaultEntry],
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let counts = browse::counts(entries, self.today());
        let quick = [
            ("all", Filter::All, t::vault::filter_all(), counts.all),
            (
                "logins",
                Filter::Logins,
                t::vault::filter_logins(),
                counts.logins,
            ),
            (
                "tokens",
                Filter::Tokens,
                t::vault::filter_tokens(),
                counts.tokens,
            ),
            (
                "renew-soon",
                Filter::RenewSoon,
                t::vault::filter_renew_soon(),
                counts.renew_soon,
            ),
            (
                "asks",
                Filter::AsksEachTime,
                t::vault::filter_asks(),
                counts.asks,
            ),
        ];
        let mut body = div()
            .id("vault-sidebar")
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .p(px(8.0))
            .flex()
            .flex_col()
            .gap(px(2.0));
        for (id, filter, title, count) in quick {
            body = body.child(self.filter_item(id, filter, title, count, a, cx));
        }
        let organizations = browse::organizations(entries);
        if !organizations.is_empty() {
            body = body.child(
                label(
                    t::vault::filter_organizations(),
                    TypeRole::Meta,
                    Ink::TextFaint,
                    a,
                )
                .px(px(10.0))
                .pt(px(12.0))
                .pb(px(4.0)),
            );
            for (id, count) in organizations {
                let title = browse::organization_label(&id);
                body = body.child(self.filter_item(
                    &format!("org-{id}"),
                    Filter::Organization(id),
                    &title,
                    count,
                    a,
                    cx,
                ));
            }
        }
        scrollable(body).into_any_element()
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
        let selected = self.filter == filter;
        sidebar_item(
            SharedString::from(format!("vault-filter-{id}")),
            title,
            count,
            selected,
            a,
        )
        .on_click(cx.listener(move |this, _, _, cx| this.set_filter(filter.clone(), cx)))
    }
}
