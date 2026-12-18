use gpui::{div, prelude::*, px, Div, FontWeight, HighlightStyle, SharedString, StyledText};
use notchling_engine::search::{age_text, SessionTool};
use notchling_kit::metric::{RADIUS_MD, RADIUS_SM};
use notchling_kit::ui::{hsla, icon, label, tool_icon, KitStyled, ToolMark};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};

use super::marks;
use super::model::{layout, middle_elide, Section};
use super::wire::{Page, SessionRow};
use crate::chat::format::short_path;

const PATH_CHARS: usize = 72;
const MARK_SIZE: f32 = 16.0;
const SIDE_WIDTH: f32 = 150.0;

pub(super) fn hairline(a: Appearance) -> Div {
    div()
        .h(px(1.0))
        .w_full()
        .flex_shrink_0()
        .fill(Ink::Hairline, a)
}

fn icon_box(selected: bool, a: Appearance) -> Div {
    div()
        .size(px(28.0))
        .flex_shrink_0()
        .rounded(px(RADIUS_SM))
        .flex()
        .items_center()
        .justify_center()
        .fill(
            if selected {
                Ink::AccentWash
            } else {
                Ink::Raised
            },
            a,
        )
}

fn glyph(which: Icon, selected: bool, a: Appearance) -> Div {
    icon_box(selected, a).child(icon(
        which,
        TypeRole::Body.spec().size,
        if selected {
            Ink::AccentText
        } else {
            Ink::TextMuted
        },
        a,
    ))
}

fn tool_mark(tool: SessionTool, selected: bool, a: Appearance) -> Div {
    let mark = match tool {
        SessionTool::Claude => ToolMark::Claude,
        SessionTool::Codex => ToolMark::Codex,
        SessionTool::Antigravity => ToolMark::Antigravity,
        SessionTool::Notchling => ToolMark::Notchling,
    };
    icon_box(selected, a).child(tool_icon(mark, MARK_SIZE, a))
}

pub(super) fn section_header(section: Section, count: usize, a: Appearance) -> Div {
    div()
        .h(px(layout::HEADER))
        .flex_shrink_0()
        .px(px(10.0))
        .pb(px(4.0))
        .flex()
        .items_end()
        .gap(px(6.0))
        .child(label(section.title(), TypeRole::Section, Ink::TextFaint, a))
        .child(label(&count.to_string(), TypeRole::Meta, Ink::TextFaint, a))
}

fn row_frame(height: f32, selected: bool, a: Appearance) -> Div {
    div()
        .h(px(height))
        .w_full()
        .flex_shrink_0()
        .px(px(10.0))
        .flex()
        .items_center()
        .gap(px(10.0))
        .rounded(px(RADIUS_MD))
        .when(selected, |r| r.fill(Ink::Selection, a))
}

fn related_tag(related: bool, a: Appearance) -> Option<gpui::AnyElement> {
    related.then(|| {
        label(
            notchling_locale::search::related(),
            TypeRole::Meta,
            Ink::TextFaint,
            a,
        )
        .into_any_element()
    })
}

fn marked(text: &str, ranges: Vec<std::ops::Range<usize>>, a: Appearance) -> StyledText {
    let mark = HighlightStyle {
        font_weight: Some(FontWeight::BOLD),
        color: Some(hsla(Ink::AccentText.color(a))),
        ..Default::default()
    };
    StyledText::new(SharedString::from(text.to_owned()))
        .with_highlights(ranges.into_iter().map(move |range| (range, mark)))
}

fn title(text: &str, query: &str, related: bool, a: Appearance) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .kit_type(TypeRole::Body)
                .font_weight(FontWeight::MEDIUM)
                .ink(Ink::Text, a)
                .elide()
                .child(marked(text, marks::words(text, query), a)),
        )
        .children(related_tag(related, a))
}

fn detail(text: &str, a: Appearance) -> Div {
    div()
        .kit_type(TypeRole::Meta)
        .ink(Ink::TextMuted, a)
        .elide()
        .child(SharedString::from(text.to_owned()))
}

fn texts(top: Div, bottom: Div) -> Div {
    div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(px(1.0))
        .child(top)
        .child(bottom)
}

fn side(top: Option<String>, age: String, a: Appearance) -> Div {
    div()
        .flex_shrink_0()
        .max_w(px(SIDE_WIDTH))
        .flex()
        .flex_col()
        .items_end()
        .gap(px(1.0))
        .children(
            top.filter(|t| !t.is_empty())
                .map(|t| label(&t, TypeRole::Meta, Ink::TextMuted, a).elide()),
        )
        .child(label(&age, TypeRole::Meta, Ink::TextFaint, a))
}

pub(super) fn page_row(
    page: &Page,
    selected: bool,
    now_secs: f64,
    query: &str,
    a: Appearance,
) -> Div {
    let subtitle: Vec<&str> = [page.project.as_str(), page.account.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    row_frame(layout::PAGE_ROW, selected, a)
        .child(glyph(Icon::Page, selected, a))
        .child(texts(
            title(&page.title, query, page.related, a),
            detail(&subtitle.join(" · "), a),
        ))
        .child(side(None, age_text(page.updated_secs, now_secs), a))
}

pub(super) fn secret_row(
    entry: &notchling_engine::vault::VaultEntry,
    selected: bool,
    query: &str,
    a: Appearance,
) -> Div {
    let note = entry.note.lines().next().unwrap_or("").trim();
    let more: Vec<&str> = [entry.url.as_deref().unwrap_or(""), note]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    row_frame(layout::PAGE_ROW, selected, a)
        .child(glyph(Icon::Key, selected, a))
        .child(texts(
            title(&entry.name, query, false, a),
            detail(&more.join(" · "), a),
        ))
}

fn session_detail(session: &SessionRow, home: &std::path::Path, a: Appearance) -> Div {
    match &session.snippet {
        Some(snippet) => div()
            .kit_type(TypeRole::Meta)
            .ink(Ink::TextMuted, a)
            .elide()
            .child(marked(
                snippet,
                marks::clean(snippet, &session.highlights),
                a,
            )),
        None => detail(
            &middle_elide(&short_path(&session.folder, home), PATH_CHARS),
            a,
        ),
    }
}

pub(super) fn session_row(
    session: &SessionRow,
    selected: bool,
    now_secs: f64,
    home: &std::path::Path,
    query: &str,
    a: Appearance,
) -> Div {
    let place = std::path::Path::new(&session.folder)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_owned();
    row_frame(layout::SESSION_ROW, selected, a)
        .child(tool_mark(session.tool, selected, a))
        .child(texts(
            title(&session.title, query, session.related, a),
            session_detail(session, home, a),
        ))
        .child(side(
            Some(place),
            age_text(session.updated_secs, now_secs),
            a,
        ))
}
