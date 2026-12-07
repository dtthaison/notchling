pub mod config;
pub mod connection;
pub mod fake;
pub mod permission;
pub mod pipe;
pub mod process;
pub mod stream;

pub use config::{ConfigOption, ConfigValue};
pub use connection::{Connection, Done, Handler};
pub use permission::{clip, rpc_text, Permission};
pub use process::{Killer, Output, RealSpawner, Spawned, Spawner, ToolProcess, MAX_LINE};
pub use stream::{spawned_over, Source, UntilPeerCloses};

pub const METHOD_NOT_FOUND: i64 = -32601;
