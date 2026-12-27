pub mod agents;
pub mod dirs;
pub mod keep_finished;
pub mod keys;
pub mod log_value;
pub mod migrate;
pub mod pages;
pub mod shortcut;
pub mod store;

pub use agents::{switch, Access, SwitchSpec, SWITCHES, SWITCH_WHY};
pub use dirs::{data_dir, settings_file, DirEnv, Os};
pub use keep_finished::{KeepFinished, DAY_MS, KEEP_FINISHED_KEY};
pub use keys::{spec, Fallback, KeySpec, Kind, KEYS};
pub use log_value::{log_value, LoggedSetting};
pub use migrate::{import, migrate, DefaultsExport, Migrated, Report};
pub use pages::page_of;
pub use store::{Settings, SettingsError};
