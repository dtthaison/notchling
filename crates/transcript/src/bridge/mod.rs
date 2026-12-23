pub mod foreign;
pub mod images;
pub mod model;
pub mod net;
pub mod wire;

pub use wire::BridgeFailure;

pub const DEVICES_FILE: &str = "devices.json";

pub fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod foreign_tests;
#[cfg(test)]
mod images_tests;
