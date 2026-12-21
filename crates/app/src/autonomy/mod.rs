pub mod merge;
#[cfg(target_os = "macos")]
pub mod merge_view;
pub mod model;
pub mod permissions;
#[cfg(target_os = "macos")]
pub mod permissions_view;
#[cfg(target_os = "macos")]
pub mod renders;
#[cfg(target_os = "macos")]
pub mod view;
pub mod wire;

#[cfg(test)]
mod merge_tests;
#[cfg(test)]
mod model_tests;
#[cfg(test)]
mod permissions_tests;
