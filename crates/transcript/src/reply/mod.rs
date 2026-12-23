pub mod exec;
mod exec_entry;
pub mod fake;
pub mod keys;
pub mod live;
pub mod plan;
pub mod popall;
pub mod question;
pub mod read;
pub mod shell;

#[cfg(test)]
mod exec_box_tests;
#[cfg(test)]
mod exec_dialog_tests;
#[cfg(test)]
mod exec_hint_tests;
#[cfg(test)]
mod exec_leftover_tests;
#[cfg(test)]
mod exec_own_text_tests;
#[cfg(test)]
mod exec_permission_tests;
#[cfg(test)]
mod exec_prompt_tests;
#[cfg(test)]
mod exec_send_tests;
#[cfg(test)]
mod exec_tests;
#[cfg(test)]
mod exec_wake_tests;
#[cfg(test)]
mod pin_tests;
#[cfg(test)]
mod plan_clean_tests;
#[cfg(test)]
mod read_dialog_tests;
