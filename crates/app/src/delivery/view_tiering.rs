use gpui::{div, prelude::*, px, Div};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::tiering::{Counts, Tiering};
use notchling_kit::ui::label;

fn counts_line(name: &str, tally: &[u64; 3]) -> String {
    t::settings::delivery_tiering_counts(name, tally[0], tally[1], tally[2])
}

fn ready(found: &Counts, a: Appearance) -> Div {
    let mut block = div()
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(label(
            &t::settings::delivery_tiering_heading(found.count),
            TypeRole::Section,
            Ink::TextFaint,
            a,
        ))
        .child(label(
            &counts_line(t::settings::delivery_tiering_now(), &found.before),
            TypeRole::Label,
            Ink::Text,
            a,
        ))
        .child(label(
            &counts_line(t::settings::delivery_tiering_after(), &found.after),
            TypeRole::Label,
            Ink::Text,
            a,
        ));
    if found.moved.is_empty() {
        block = block.child(label(
            t::settings::delivery_tiering_none(),
            TypeRole::Meta,
            Ink::TextFaint,
            a,
        ));
    }
    for row in &found.moved {
        block = block.child(label(
            &t::settings::delivery_tiering_moved(
                &row.number.to_string(),
                &row.from,
                &row.to,
                &row.title,
            ),
            TypeRole::Label,
            Ink::Text,
            a,
        ));
    }
    if !found.complete {
        block = block.child(label(
            t::settings::delivery_tiering_partial(),
            TypeRole::Meta,
            Ink::TextFaint,
            a,
        ));
    }
    block.child(label(
        t::settings::delivery_tiering_note(),
        TypeRole::Meta,
        Ink::TextFaint,
        a,
    ))
}

pub(super) fn block(found: &Tiering, a: Appearance) -> Div {
    match found {
        Tiering::Checking => div().child(label(
            t::settings::delivery_tiering_checking(),
            TypeRole::Meta,
            Ink::TextFaint,
            a,
        )),
        Tiering::Failed(why) => div().child(label(
            &t::settings::delivery_tiering_failed(why),
            TypeRole::Meta,
            Ink::TextFaint,
            a,
        )),
        Tiering::Ready(found) => ready(found, a),
    }
}
