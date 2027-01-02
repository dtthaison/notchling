pub mod lessons;
pub mod model;
pub mod renders;
pub mod rules;
pub mod sets;
pub mod undo;
#[cfg(target_os = "macos")]
pub mod view;
pub mod wire;

#[cfg(test)]
mod lessons_tests;
#[cfg(all(test, target_os = "macos"))]
mod lessons_view_tests;
#[cfg(test)]
mod model_tests;
#[cfg(test)]
mod rules_tests;
#[cfg(test)]
mod sets_tests;
#[cfg(test)]
mod undo_tests;
