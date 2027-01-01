use notchling_engine::settings::{spec, Kind};
use notchling_locale::{self as t, lookup};
use serde_json::Value;

use super::agents::{Page, Tool};
use super::settings::{chrome_row, kebab, limit_section, tool_sections_with, Field, Row, Section};

pub const GENERAL_PAGES: [Page; 8] = [
    Page::General,
    Page::Search,
    Page::Permissions,
    Page::Delegation,
    Page::KeepAwake,
    Page::Notch,
    Page::Notch,
    Page::Chat,
];

pub fn paged(
    general: Vec<Section>,
    read: &dyn Fn(&str) -> Option<Value>,
    endpoints: &[crate::accounts::agent::Endpoint],
) -> Vec<(Page, Section)> {
    let mut all: Vec<(Page, Section)> = GENERAL_PAGES.into_iter().zip(general).collect();
    all.push((Page::Limits, limit_section(read)));
    for tool in Tool::ALL {
        for section in tool_sections_with(tool, read, endpoints) {
            all.push((Page::Agent(tool), section));
        }
    }
    all
}

pub fn index(
    general: Vec<Section>,
    read: &dyn Fn(&str) -> Option<Value>,
    endpoints: &[crate::accounts::agent::Endpoint],
) -> Vec<(Page, Section)> {
    let mut all = paged(general, read, endpoints);
    all.extend(extras(read));
    all
}

pub fn extras(read: &dyn Fn(&str) -> Option<Value>) -> Vec<(Page, Section)> {
    let mut all = Vec::new();
    all.push((
        Page::Agent(Tool::ClaudeCode),
        Section {
            title: t::settings::chrome_title(),
            rows: vec![chrome_row(read)],
            footer: None,
        },
    ));
    all.push((Page::Autonomy, autonomy_section()));
    all.push((Page::Checks, checks_section()));
    let costs = costs_rows(read);
    if !costs.is_empty() {
        all.push((
            Page::Costs,
            Section {
                title: t::settings::page_costs(),
                rows: costs,
                footer: None,
            },
        ));
    }
    all
}

pub const CHECKS_ROWS: [&str; 5] = [
    "checksScorecard",
    "checksSets",
    "checksApproval",
    "checksLastRun",
    "checksLessons",
];

fn read_only_rows(keys: &[&'static str], titles: &[&'static str]) -> Vec<Row> {
    keys.iter()
        .zip(titles)
        .map(|(key, title)| Row {
            key,
            title,
            field: Field::ReadOnly {
                value: String::new(),
                note: None,
            },
        })
        .collect()
}

pub fn checks_section() -> Section {
    let titles = [
        t::settings::checks_scorecard(),
        t::settings::checks_sets(),
        t::settings::checks_approval(),
        t::settings::checks_last_run(),
        t::settings::checks_lessons_title(),
    ];
    Section {
        title: t::settings::page_checks(),
        rows: read_only_rows(&CHECKS_ROWS, &titles),
        footer: None,
    }
}

pub const AUTONOMY_ROWS: [&str; 10] = [
    "autonomyAsk",
    "autonomyTiered",
    "autonomyFull",
    "autonomyAlwaysWait",
    "githubIssues",
    "githubComment",
    "githubPush",
    "githubPr",
    "githubMerge",
    "githubRelease",
];

pub fn autonomy_section() -> Section {
    let titles = [
        t::settings::autonomy_ask(),
        t::settings::autonomy_tiered(),
        t::settings::autonomy_full(),
        t::settings::autonomy_always_wait(),
        t::github::permissions_issues_title(),
        t::github::permissions_comment_title(),
        t::github::permissions_push_title(),
        t::github::permissions_pr_title(),
        t::github::permissions_merge_title(),
        t::github::permissions_release_title(),
    ];
    Section {
        title: t::settings::page_autonomy(),
        rows: read_only_rows(&AUTONOMY_ROWS, &titles),
        footer: None,
    }
}

#[cfg(any(target_os = "macos", test))]
fn costs_rows(read: &dyn Fn(&str) -> Option<Value>) -> Vec<Row> {
    vec![super::settings::skills_auto_update_row(read)]
}

#[cfg(not(any(target_os = "macos", test)))]
fn costs_rows(_: &dyn Fn(&str) -> Option<Value>) -> Vec<Row> {
    Vec::new()
}

pub fn about_key(row: &Row) -> String {
    match &row.field {
        Field::Daemon { area, .. } => {
            format!("settings-about-switch-{}", kebab(&format!("{area:?}")))
        }
        Field::Press(press) => format!("settings-about-press-{}", kebab(&format!("{press:?}"))),
        _ => format!("settings-about-{}", kebab(row.key)),
    }
}

pub fn about(row: &Row) -> Option<&'static str> {
    lookup(&about_key(row)).map(|text| text.get())
}

pub fn matches(page: Page, section: &Section, row: &Row, query: &str) -> bool {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return true;
    }
    let haystack = [
        row.title,
        about(row).unwrap_or(""),
        section.title,
        page.title(),
        row.key,
    ]
    .join(" ")
    .to_lowercase();
    words.iter().all(|w| haystack.contains(w.as_str()))
}

pub fn changed(row: &Row, read: &dyn Fn(&str) -> Option<Value>) -> bool {
    if row.key.is_empty() {
        return false;
    }
    let Some(stored) = read(row.key) else {
        return false;
    };
    reset_value(row.key).is_some_and(|reset| stored != reset)
}

pub fn reset_value(key: &str) -> Option<Value> {
    let spec = spec(key)?;
    match spec.default_value() {
        Some(value) => Some(value),
        None => (spec.kind == Kind::String).then(|| Value::String(String::new())),
    }
}

pub fn target(all: &[(Page, Section)], key: &str) -> Option<Page> {
    Page::from_id(key)
        .or_else(|| page_of(all, key))
        .or_else(|| notchling_engine::settings::page_of(key).and_then(Page::from_id))
}

pub const REVEAL_GAP: f32 = 12.0;

pub fn reveal_offset(offset: f32, view: (f32, f32), row: (f32, f32), max: f32) -> Option<f32> {
    let (top, height) = view;
    let (row_top, row_bottom) = row;
    if row_top >= top && row_bottom <= top + height {
        return None;
    }
    let wanted = offset - (row_top - (top + REVEAL_GAP));
    Some(wanted.clamp(-max.max(0.0), 0.0))
}

pub fn found(
    all: Vec<(Page, Section)>,
    keep: &dyn Fn(Page, &Section, &Row) -> bool,
) -> Vec<(Page, Section)> {
    let mut out: Vec<(Page, Section)> = Vec::new();
    for (page, section) in all {
        let rows: Vec<Row> = section
            .rows
            .iter()
            .filter(|row| keep(page, &section, row))
            .cloned()
            .collect();
        if rows.is_empty() {
            continue;
        }
        match out.iter_mut().find(|(p, _)| *p == page) {
            Some((_, kept)) => kept.rows.extend(rows),
            None => out.push((
                page,
                Section {
                    title: page.title(),
                    rows,
                    footer: None,
                },
            )),
        }
    }
    out
}

pub fn count(all: &[(Page, Section)], page: Page) -> Option<usize> {
    let rows = all
        .iter()
        .filter(|(p, _)| *p == page)
        .map(|(_, s)| s.rows.len())
        .sum::<usize>();
    (rows > 0).then_some(rows)
}

pub fn page_of(all: &[(Page, Section)], key: &str) -> Option<Page> {
    all.iter()
        .find(|(_, s)| s.rows.iter().any(|r| r.key == key))
        .map(|(p, _)| *p)
}

#[cfg(test)]
#[path = "settings_pages_tests.rs"]
mod tests;
