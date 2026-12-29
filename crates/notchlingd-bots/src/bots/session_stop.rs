use crate::bots_ports::SessionStop;
use notchling_engine::control::{Command, Launcher};
use notchling_work::bots::plan_fence::session_name_ok;
use notchling_work::bots::RunSession;
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const STOP_TIMEOUT: Duration = Duration::from_secs(60);
const STATE_LIMIT: u64 = 256 * 1024;

pub struct JobSessionStop {
    launcher: Arc<dyn Launcher>,
    claude_dir: PathBuf,
}

impl JobSessionStop {
    pub fn new(launcher: Arc<dyn Launcher>, claude_dir: PathBuf) -> JobSessionStop {
        JobSessionStop {
            launcher,
            claude_dir,
        }
    }

    fn job_of(&self, session: &str) -> Option<String> {
        let entries = std::fs::read_dir(self.claude_dir.join("jobs")).ok()?;
        entries.flatten().find_map(|entry| {
            let job = entry.file_name().to_string_lossy().into_owned();
            let state = read_small(&entry.path().join("state.json"))?;
            let value: Value = notchling_engine::sessions::jobs::parse_object(&state)?;
            (value.get("sessionId")?.as_str()? == session).then_some(job)
        })
    }
}

fn read_small(path: &Path) -> Option<Vec<u8>> {
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(STATE_LIMIT).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

impl SessionStop for JobSessionStop {
    fn stop(&self, session: &RunSession) {
        if session.tool != "claude" || !session_name_ok(&session.session) {
            return;
        }
        let Some(job) = self.job_of(&session.session) else {
            return;
        };
        let command = Command::new(&["claude", "stop", &job]).for_config_dir(None);
        let by = crate::control_stops::StopBy::Bot { name: None };
        let _ =
            crate::control_stops::with_stopper(by, || self.launcher.run(&command, STOP_TIMEOUT));
    }
}
