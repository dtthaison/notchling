use notchling_kit::Ink;
use serde_json::json;

use super::assistant::{personal, Personal};
use super::browse::{entries, Group, Selection};
use super::renders::{board, Shown};

#[test]
fn search_matches_personal_names_roles_and_ids_without_losing_setup() {
    let p = personal(&json!({"bots":[
        {"bot":"helper","name":"Mai","role":"Daily brief","organization":"team"}
    ]}));
    let found = entries(None, &p, "mAi   BRIEF team helper");
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].selection,
        Selection::Personal(Some(p.bots[0].key()))
    );
    assert_eq!(
        entries(None, &p, "assistant")[0].selection,
        Selection::Personal(None)
    );
    assert!(entries(None, &p, "unrelated").is_empty());
}

#[test]
fn a_personal_bot_that_is_not_chosen_shows_it_is_working() {
    let p = personal(&json!({"bots":[
        {"bot":"helper","organization":"team","working":true},
        {"bot":"resting","organization":"team","working":true,"paused":true},
        {"bot":"idle","organization":"team"}
    ]}));
    let inks: Vec<Ink> = entries(None, &p, "team").iter().map(|e| e.ink).collect();
    assert_eq!(inks, [Ink::Working, Ink::Needs, Ink::Done]);
}

#[test]
fn project_bot_keys_survive_reordering_and_search_includes_quiet_projects() {
    let mut board = board(Shown::Busy);
    let p = Personal::default();
    let reviewers = entries(Some(&board), &p, "reviewer");
    assert_eq!(reviewers.len(), 3);
    let found = entries(Some(&board), &p, "WEB reviewer");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].group, Group::Quiet);
    assert_eq!(found[0].ink, Ink::TextFaint);
    board.quiet.reverse();
    let (project, bot) = found[0].selection.project(&board).expect("still selected");
    assert_eq!(project.name, "website");
    assert_eq!(bot.bot, "reviewer");
    board.quiet.clear();
    assert!(found[0].selection.project(&board).is_none());
}
