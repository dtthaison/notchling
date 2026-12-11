use notchling_local_api::ops;
use notchling_locale as t;

use super::bot::{bot_row, menu, Bot, NEW_CHAT};
use super::ChatTool;

#[test]
fn a_bot_row_names_its_bot_and_the_reply_box_says_bots_say() {
    let row = bot_row("bot:personal/assistant/3");
    assert_eq!(row.bot, "assistant");
    assert_eq!(row.organization, "personal");
    assert_eq!(
        Bot.stop("bot:personal/assistant/3").op,
        ops::BOTS_PERSONAL_STOP
    );
    assert_eq!(Bot.placeholder(), t::chat::message_bot_placeholder());
}

#[test]
fn the_reply_box_menu_starts_a_new_chat() {
    let m = menu();
    assert_eq!(m.rows.len(), 1);
    assert_eq!(m.rows[0].value, NEW_CHAT);
    assert_eq!(m.rows[0].title, t::chat::bot_new_chat());
}
