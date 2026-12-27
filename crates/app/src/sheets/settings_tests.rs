use super::*;
use std::collections::HashMap;

#[test]
fn a_choice_that_could_not_be_saved_is_said_under_the_switches() {
    let footer = |memory| {
        let daemon = Daemon {
            memory,
            ..Daemon::detached()
        };
        sections(&|_| None, &daemon).remove(2).footer
    };
    assert_eq!(footer(Memory::Kept), Some(t::settings::footer_daemon()));
    assert_eq!(
        footer(Memory::NotKept),
        Some(t::settings::switches_unsaved())
    );
    assert_eq!(
        footer(Memory::OffMayReturn),
        Some(t::settings::switches_off_may_return())
    );
}

fn with(acting: Acting) -> Daemon {
    Daemon {
        acting,
        ..Daemon::detached()
    }
}

fn rows_of(read: &dyn Fn(&str) -> Option<Value>, acting: Acting) -> Vec<Row> {
    every_section(read, &with(acting))
        .into_iter()
        .flat_map(|s| s.rows)
        .collect()
}

fn row(rows: &[Row], key: &str) -> Row {
    rows.iter()
        .find(|r| r.key == key)
        .cloned()
        .unwrap_or_else(|| panic!("{key}"))
}

#[test]
fn the_delegation_section_has_one_switch_per_tool_on_until_turned_off() {
    let section = delegation_section(&|_| None);
    assert_eq!(section.title, "Delegation");
    assert!(section.footer.is_some());
    let titles: Vec<&str> = section.rows.iter().take(4).map(|r| r.title).collect();
    assert_eq!(
        titles,
        [
            "Delegate to Codex",
            "Delegate to Antigravity",
            "Delegate to Claude",
            "Delegate to Notchling Agent"
        ]
    );
    for (row, key) in section.rows.iter().zip([
        "delegateCodex",
        "delegateAgy",
        "delegateClaude",
        "delegateAgent",
    ]) {
        assert_eq!(row.key, key);
        assert_eq!(
            row.field,
            Field::Toggle {
                on: true,
                inverted: false
            }
        );
        assert_eq!(change(row, ""), Some((key, json!(false))));
    }
    let saved = |key: &str| (key == "delegateAgy").then_some(json!(false));
    let rows = delegation_section(&saved).rows;
    assert_eq!(
        rows[0].field,
        Field::Toggle {
            on: true,
            inverted: false
        }
    );
    assert_eq!(
        rows[1].field,
        Field::Toggle {
            on: false,
            inverted: false
        }
    );
    assert_eq!(change(&rows[1], ""), Some(("delegateAgy", json!(true))));
}

#[test]
fn the_agent_skills_toggle_defaults_on_and_can_be_turned_off() {
    let row = agent_share_skills_row(&|_| None);
    assert_eq!(row.title, "Let Notchling Agent use Claude Code's skills");
    assert_eq!(
        change(&row, ""),
        Some(("agentShareClaudeSkills", json!(false)))
    );
    let saved = agent_share_skills_row(&|_| Some(json!(false)));
    assert_eq!(
        change(&saved, ""),
        Some(("agentShareClaudeSkills", json!(true)))
    );
}

#[test]
fn the_startup_update_toggle_defaults_on_and_can_be_turned_off() {
    let row = skills_auto_update_row(&|_| None);
    assert_eq!(row.title, "Keep Notchling's skills up to date");
    assert_eq!(change(&row, ""), Some(("skillsAutoUpdate", json!(false))));
    let saved = skills_auto_update_row(&|_| Some(json!(false)));
    assert_eq!(change(&saved, ""), Some(("skillsAutoUpdate", json!(true))));
}

#[test]
fn an_empty_store_shows_the_defaults() {
    let rows = rows_of(&|_| None, Acting::Off);
    assert_eq!(
        row(&rows, "showPet").field,
        Field::Toggle {
            on: true,
            inverted: false
        }
    );
    assert_eq!(
        row(&rows, "hideNotch").field,
        Field::Toggle {
            on: true,
            inverted: true
        },
        "hideNotch false shows the notch"
    );
    let Field::Choice { selected, .. } = row(&rows, "notchWidth").field else {
        panic!()
    };
    assert_eq!(selected, "medium");
    assert_eq!(
        row(&rows, "limitSwitchAt").field,
        Field::Stepper {
            value: 95,
            min: 80,
            max: 99,
            step: 1,
            unit: Unit::Percent
        }
    );
    for r in rows.iter().filter(|r| !r.key.is_empty()) {
        assert!(spec(r.key).is_some(), "{}", r.key);
    }
}

#[test]
fn stored_values_win_and_the_stepper_hides_without_switching() {
    let store: HashMap<&str, Value> = [
        ("limitMode", json!("notify")),
        ("codexLimitMode", json!("off")),
        ("showPet", json!(false)),
        ("mode", json!("whileWorking")),
    ]
    .into_iter()
    .collect();
    let read = |k: &str| store.get(k).cloned();
    let rows = rows_of(&read, Acting::On);
    assert!(rows.iter().all(|r| r.key != "limitSwitchAt"));
    assert_eq!(
        row(&rows, "showPet").field,
        Field::Toggle {
            on: false,
            inverted: false
        }
    );
    let Field::Choice { selected, options } = row(&rows, "antigravityLimitMode").field else {
        panic!()
    };
    assert_eq!(selected, "notify");
    assert_eq!(options.len(), 3, "Antigravity switches too");
}

#[test]
fn the_daemons_switches_follow_the_app_wide_sections_with_what_it_said() {
    let daemon = Daemon {
        acting: Acting::On,
        bridge: Some(false),
        accounts: Some(true),
        vault: None,
        install: Some(false),
        machines: Some(true),
        bots: Some(false),
        memory: Memory::Kept,
    };
    let first = sections(&|_| None, &daemon).remove(2);
    assert_eq!(first.title, "Permissions");
    let fields: Vec<Field> = first.rows.iter().map(|r| r.field.clone()).collect();
    assert_eq!(
        fields,
        [
            Field::Daemon {
                area: Area::Acting,
                on: Some(true)
            },
            Field::Daemon {
                area: Area::Bridge,
                on: Some(false)
            },
            Field::Daemon {
                area: Area::Accounts,
                on: Some(true)
            },
            Field::Daemon {
                area: Area::Vault,
                on: None
            },
            Field::Daemon {
                area: Area::Install,
                on: Some(false)
            },
            Field::Daemon {
                area: Area::Machines,
                on: Some(true)
            },
            Field::Daemon {
                area: Area::Bots,
                on: Some(false)
            },
        ]
    );
    assert_eq!(change(&first.rows[0], ""), None, "not a settings key");
    let off = sections(&|_| None, &with(Acting::Off)).remove(2);
    assert_eq!(
        off.rows[0].field,
        Field::Daemon {
            area: Area::Acting,
            on: Some(false)
        }
    );
    let none = sections(&|_| None, &Daemon::detached()).remove(2);
    assert!(none
        .rows
        .iter()
        .all(|r| matches!(r.field, Field::Daemon { on: None, .. })));
}

#[test]
fn the_general_section_offers_appearance_with_system_the_default() {
    let general = sections(&|_| None, &with(Acting::Off)).remove(0);
    assert_eq!(general.title, "General");
    assert_eq!(general.rows.len(), 6);
    let row = &general.rows[0];
    assert_eq!(row.title, "Appearance");
    let Field::Choice { selected, options } = row.field.clone() else {
        panic!("a choice");
    };
    assert_eq!(selected, "system");
    let names: Vec<&str> = options.iter().map(|(_, label)| *label).collect();
    assert_eq!(names, ["System", "Light", "Dark"]);
    assert_eq!(change(row, "dark"), Some(("appearance", json!("dark"))));
    assert_eq!(change(row, "sepia"), None);
}

#[test]
fn check_github_every_is_a_general_stepper_from_two_to_sixty_starting_at_five() {
    let general = sections(&|_| None, &with(Acting::Off)).remove(0);
    let row = &general.rows[5];
    assert_eq!(row.key, "githubPollMinutes");
    assert_eq!(row.title, "Check GitHub Every");
    assert!(matches!(
        row.field,
        Field::Stepper {
            value: 5,
            min: 2,
            max: 60,
            step: 1,
            unit: Unit::Minutes
        }
    ));
    assert_eq!(change(row, "+1"), Some(("githubPollMinutes", json!(6))));
    let low = |k: &str| (k == "githubPollMinutes").then_some(json!(2));
    let bottom = sections(&low, &with(Acting::Off)).remove(0).rows.remove(5);
    assert_eq!(change(&bottom, "-1"), Some(("githubPollMinutes", json!(2))));
    let high = |k: &str| (k == "githubPollMinutes").then_some(json!(99));
    let top = sections(&high, &with(Acting::Off)).remove(0).rows.remove(5);
    assert!(matches!(top.field, Field::Stepper { value: 60, .. }));
}

#[test]
fn checking_for_updates_is_a_general_toggle_that_starts_on() {
    let general = sections(&|_| None, &with(Acting::Off)).remove(0);
    let row = &general.rows[1];
    assert_eq!(row.key, "checkForUpdates");
    assert_eq!(row.title, "Check for updates automatically");
    assert!(matches!(
        row.field,
        Field::Toggle {
            on: true,
            inverted: false
        }
    ));
    assert_eq!(change(row, ""), Some(("checkForUpdates", json!(false))));
    let off = sections(
        &|k| (k == "checkForUpdates").then_some(json!(false)),
        &with(Acting::Off),
    )
    .remove(0);
    assert!(matches!(off.rows[1].field, Field::Toggle { on: false, .. }));
}

#[test]
fn show_whats_new_is_a_general_toggle_that_starts_on() {
    let general = sections(&|_| None, &with(Acting::Off)).remove(0);
    let row = &general.rows[3];
    assert_eq!(row.key, "showWhatsNew");
    assert_eq!(row.title, "Show What's New After Updates");
    assert!(matches!(
        row.field,
        Field::Toggle {
            on: true,
            inverted: false
        }
    ));
    assert_eq!(change(row, ""), Some(("showWhatsNew", json!(false))));
}

#[test]
fn show_in_dock_is_a_general_toggle_that_starts_on() {
    let general = sections(&|_| None, &with(Acting::Off)).remove(0);
    let row = &general.rows[4];
    assert_eq!(row.key, "showInDock");
    assert_eq!(row.title, "Show in Dock");
    assert!(matches!(
        row.field,
        Field::Toggle {
            on: true,
            inverted: false
        }
    ));
    assert_eq!(change(row, ""), Some(("showInDock", json!(false))));
    let off = sections(
        &|k| (k == "showInDock").then_some(json!(false)),
        &with(Acting::Off),
    )
    .remove(0);
    assert!(matches!(off.rows[4].field, Field::Toggle { on: false, .. }));
}

#[test]
fn the_app_wide_sections_come_first_and_chat_is_last() {
    let titles: Vec<&str> = sections(&|_| None, &with(Acting::Off))
        .iter()
        .map(|s| s.title)
        .collect();
    assert_eq!(
        titles,
        [
            "General",
            "Search",
            "Permissions",
            "Delegation",
            "Keep Mac Awake",
            "Notch",
            "Attention",
            "Chat"
        ]
    );
    let rows = rows_of(&|_| None, Acting::Off);
    let history = row(&rows, "chatHistory");
    assert_eq!(history.title, "Conversation history to load");
    let Field::Choice { selected, options } = history.field.clone() else {
        panic!()
    };
    assert_eq!(selected, "4mb", "four megabytes until chosen");
    let values: Vec<&str> = options.iter().map(|(v, _)| *v).collect();
    assert_eq!(values, ["2mb", "4mb", "8mb", "16mb"]);
    assert_eq!(
        change(&history, "16mb"),
        Some(("chatHistory", json!("16mb")))
    );
    assert_eq!(change(&history, "1gb"), None);
    let keep = row(&rows, "keepFinishedSessions");
    assert_eq!(keep.title, "Keep Finished Sessions");
    let Field::Choice { selected, options } = keep.field.clone() else {
        panic!()
    };
    assert_eq!(selected, "1d", "one day until chosen");
    let values: Vec<&str> = options.iter().map(|(v, _)| *v).collect();
    assert_eq!(values, ["1d", "7d", "30d"]);
    assert_eq!(
        change(&keep, "7d"),
        Some(("keepFinishedSessions", json!("7d")))
    );
    assert_eq!(change(&keep, "90d"), None);
}

#[test]
fn the_search_shortcut_shows_control_option_p_until_chosen() {
    let rows = rows_of(&|_| None, Acting::Off);
    let shown = row(&rows, "searchShortcut");
    assert_eq!(shown.title, "Search Shortcut");
    assert_eq!(
        shown.field,
        Field::Shortcut(Slot::Search, Slot::Search.default_setting())
    );
    assert_eq!(change(&shown, "alt+space"), None, "the recorder writes it");
    let store: HashMap<&str, Value> = [("searchShortcut", json!("off"))].into_iter().collect();
    let read = |k: &str| store.get(k).cloned();
    let off = row(&rows_of(&read, Acting::Off), "searchShortcut");
    assert_eq!(
        off.field,
        Field::Shortcut(Slot::Search, shortcut::Setting::Off)
    );
    let store: HashMap<&str, Value> = [("searchShortcut", json!("alt+space"))]
        .into_iter()
        .collect();
    let read = |k: &str| store.get(k).cloned();
    let Field::Shortcut(_, set) = row(&rows_of(&read, Acting::Off), "searchShortcut").field else {
        panic!()
    };
    assert_eq!(set.label(), "⌥Space");
}

#[test]
fn the_inbox_shortcut_sits_under_the_search_one_and_shows_control_option_i() {
    let rows = rows_of(&|_| None, Acting::Off);
    let at = |key: &str| rows.iter().position(|r| r.key == key);
    assert_eq!(at("inboxShortcut"), at("searchShortcut").map(|i| i + 1));
    let shown = row(&rows, "inboxShortcut");
    assert_eq!(shown.title, "Inbox Shortcut");
    assert_eq!(
        shown.field,
        Field::Shortcut(Slot::Inbox, Slot::Inbox.default_setting())
    );
}

#[test]
fn changes_write_the_stored_value() {
    let rows = rows_of(&|_| None, Acting::Off);
    assert_eq!(
        change(&row(&rows, "showPet"), ""),
        Some(("showPet", json!(false)))
    );
    assert_eq!(
        change(&row(&rows, "hideNotch"), ""),
        Some(("hideNotch", json!(true)))
    );
    assert_eq!(
        change(&row(&rows, "notchWidth"), "large"),
        Some(("notchWidth", json!("large")))
    );
    assert_eq!(change(&row(&rows, "notchWidth"), "huge"), None);
    let step = row(&rows, "limitSwitchAt");
    assert_eq!(change(&step, "+1"), Some(("limitSwitchAt", json!(96))));
    assert_eq!(change(&step, "-1"), Some(("limitSwitchAt", json!(94))));
    assert_eq!(change(&step, "x"), None);
    let top = Row {
        field: Field::Stepper {
            value: 99,
            min: 80,
            max: 99,
            step: 1,
            unit: Unit::Percent,
        },
        ..step
    };
    assert_eq!(change(&top, "+1"), Some(("limitSwitchAt", json!(99))));
}
