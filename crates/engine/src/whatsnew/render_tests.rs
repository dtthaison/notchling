use super::*;
use crate::whatsnew::{Group, Kind};
use serde_json::json;

fn sample() -> Release {
    Release {
        version: "2.4.0".to_string(),
        date: "2026-12-05".to_string(),
        groups: vec![
            Group {
                kind: Kind::Added,
                items: vec![
                    "Run `notchling agent mcp list|add` now.".to_string(),
                    "A **bold** [link](https://x.y).".to_string(),
                ],
            },
            Group {
                kind: Kind::Fixed,
                items: vec!["A fix.".to_string()],
            },
            Group {
                kind: Kind::Other(String::new()),
                items: vec!["Loose.".to_string()],
            },
            Group {
                kind: Kind::Other("Notes".to_string()),
                items: vec!["Custom.".to_string()],
            },
        ],
    }
}

#[test]
fn json_has_the_agent_shape() {
    let value = json(&sample());
    assert_eq!(
        value,
        json!({
            "version": "2.4.0",
            "date": "2026-12-05",
            "groups": [
                {
                    "kind": "added",
                    "title": "New",
                    "items": [
                        "Run notchling agent mcp list|add now.",
                        "A bold link."
                    ]
                },
                {"kind": "fixed", "title": "Fixed", "items": ["A fix."]},
                {"kind": "other", "title": "More", "items": ["Loose."]},
                {"kind": "other", "title": "Notes", "items": ["Custom."]}
            ]
        })
    );
}

#[test]
fn text_has_a_heading_then_titled_bullets() {
    let expected = "Notchling 2.4.0 (2026-12-05)

New
- Run notchling agent mcp list|add now.
- A bold link.

Fixed
- A fix.

More
- Loose.

Notes
- Custom.
";
    assert_eq!(text(&sample()), expected);
}

#[test]
fn text_without_a_date_has_no_parentheses() {
    let mut release = sample();
    release.date.clear();
    assert!(text(&release).starts_with("Notchling 2.4.0\n\nNew\n"));
}

#[test]
fn the_built_in_top_release_renders() {
    let all = crate::whatsnew::builtin();
    let release = &all[0];
    let out = text(release);
    assert!(out.starts_with(&format!("Notchling {} (", release.version)));
    assert!(!out.contains('`'));
    let value = json(release);
    assert_eq!(value["version"], json!(release.version));
    assert!(value["groups"].as_array().is_some_and(|g| !g.is_empty()));
}
