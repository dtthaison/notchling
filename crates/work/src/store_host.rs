pub use notchling_engine::store::testkit::{migrate, SCHEMA};

#[path = "store_shape.rs"]
mod store_v16_tests;
#[path = "store_v20_tests.rs"]
mod store_v20_tests;
#[path = "store_v21_tests.rs"]
mod store_v21_tests;
