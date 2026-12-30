pub use notchling_engine::tools::codex::list::{
    days_from_civil, rollouts, rollouts_skipping, session,
};

use notchling_engine::accounts::codex::store::lane_away::{
    away_rollouts, lane_root, rows_with_away,
};
use notchling_engine::sessions::Agent;
use notchling_engine::tools::codex::copies::home_of;
use std::path::{Path, PathBuf};

pub struct Lanes<'a> {
    pub data_dir: &'a Path,
    pub codex_dir: &'a Path,
}

impl Lanes<'_> {
    fn accounts_dir(&self) -> PathBuf {
        self.data_dir.join("daemon").join("accounts")
    }

    pub fn shared(&self) -> PathBuf {
        self.codex_dir.join("sessions")
    }

    pub fn with_away(&self, listed: Vec<Agent>) -> Vec<Agent> {
        let away = away_rollouts(self.data_dir, &self.accounts_dir(), &self.shared());
        rows_with_away(&away, listed, session)
    }

    pub fn left(&self, file: &Path) -> bool {
        file.starts_with(lane_root(&self.accounts_dir())) && !file.is_file()
    }

    pub fn file_now(&self, file: PathBuf) -> PathBuf {
        let home = self.left(&file).then(|| home_of(&self.shared(), &file));
        home.flatten().unwrap_or(file)
    }
}
