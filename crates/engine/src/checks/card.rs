pub const PROJECT: usize = 240;
pub const SET: usize = 64;
pub const STEPS: usize = 2000;
pub const FILES: usize = 2400;
pub const LIST: usize = 400;
pub const HASH: usize = 64;
pub const TARGETS: usize = 2400;
pub const JOURNEYS: usize = 24_000;

pub fn fits(text: &str, max: usize) -> bool {
    text.chars().count() <= max
}
