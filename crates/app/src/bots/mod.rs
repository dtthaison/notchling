pub mod action_cards;
pub mod assistant;
pub mod assistant_page;
pub mod assistant_secrets;
pub mod browse;
pub mod build;
pub mod issue_pick;
pub mod items;
pub mod model;
pub mod renders;
pub mod renders_assistant;
pub mod renders_build;
pub mod renders_work;
pub mod repo_form;
pub mod reviews;
pub mod room;
mod schedule;
pub mod verdicts;
pub mod wire;

#[cfg(target_os = "macos")]
mod assistant_actions_tab;
#[cfg(target_os = "macos")]
mod assistant_tabs;

#[cfg(target_os = "macos")]
mod assistant_secrets_view;

#[cfg(target_os = "macos")]
pub mod assistant_view;

#[cfg(target_os = "macos")]
mod items_view;

#[cfg(target_os = "macos")]
mod room_actions;

#[cfg(target_os = "macos")]
mod room_build_view;

#[cfg(target_os = "macos")]
mod room_view;

#[cfg(target_os = "macos")]
pub mod view;

#[cfg(test)]
mod action_cards_tests;
#[cfg(test)]
mod assistant_tests;

#[cfg(test)]
mod assistant_page_tests;

#[cfg(test)]
mod assistant_secrets_tests;

#[cfg(all(test, target_os = "macos"))]
mod assistant_view_tests;

#[cfg(test)]
mod issue_pick_tests;

#[cfg(test)]
mod model_tests;

#[cfg(test)]
mod renders_build_tests;

#[cfg(test)]
mod repo_form_tests;

#[cfg(all(test, target_os = "macos"))]
mod scroll_tests;

#[cfg(all(test, target_os = "macos"))]
mod view_tests;

#[cfg(test)]
mod reviews_tests;

#[cfg(test)]
mod schedule_tests;

#[cfg(test)]
mod verdicts_tests;

#[cfg(test)]
mod words_tests;

#[cfg(test)]
mod browse_tests;

#[cfg(target_os = "macos")]
mod project_view;

#[cfg(target_os = "macos")]
mod view_side;
