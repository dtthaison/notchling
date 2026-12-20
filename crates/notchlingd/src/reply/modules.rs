#[path = "attempts.rs"]
pub(crate) mod reply_attempts;
#[cfg(test)]
#[path = "clear_tests.rs"]
pub(crate) mod reply_clear_tests;
#[path = "outbox.rs"]
pub(crate) mod reply_outbox;
#[path = "screen.rs"]
pub(crate) mod reply_screen;
#[cfg(test)]
#[path = "screen_tests.rs"]
pub(crate) mod reply_screen_tests;
#[cfg(test)]
#[path = "screens_kept_tests.rs"]
pub(crate) mod reply_screens_kept_tests;
