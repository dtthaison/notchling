use serde::Serialize;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    Download,
    Install,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Phase {
    Idle,
    Available {
        version: String,
    },
    Downloading {
        version: String,
    },
    Ready {
        version: String,
        path: PathBuf,
    },
    Installing {
        from: String,
        to: String,
    },
    Failed {
        version: String,
        stage: Stage,
        why: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    UpToDate,
    Found { version: String },
    DownloadStarted,
    Downloaded { version: String, path: PathBuf },
    DownloadFailed { why: String },
    InstallStarted { from: String },
    InstallFailed { why: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Button {
    Hidden,
    Progress { version: String },
    Update { version: String },
}

fn downloading(version: &str) -> Phase {
    Phase::Downloading {
        version: version.to_string(),
    }
}

fn failed(version: &str, stage: Stage, why: String) -> Phase {
    Phase::Failed {
        version: version.to_string(),
        stage,
        why,
    }
}

fn progress(version: &str) -> Button {
    Button::Progress {
        version: version.to_string(),
    }
}

impl Phase {
    pub fn version(&self) -> Option<&str> {
        match self {
            Phase::Idle => None,
            Phase::Available { version }
            | Phase::Downloading { version }
            | Phase::Ready { version, .. }
            | Phase::Failed { version, .. } => Some(version),
            Phase::Installing { to, .. } => Some(to),
        }
    }

    pub fn step(&self, event: Event) -> Phase {
        let busy = matches!(self, Phase::Downloading { .. } | Phase::Installing { .. });
        match event {
            Event::UpToDate if busy => self.clone(),
            Event::UpToDate => Phase::Idle,
            Event::Found { .. } if busy => self.clone(),
            Event::Found { version } => self.found(version),
            Event::DownloadStarted => self.started(),
            Event::Downloaded { version, path } => self.downloaded(version, path),
            Event::DownloadFailed { why } => self.download_failed(why),
            Event::InstallStarted { from } => self.install_started(from),
            Event::InstallFailed { why } => self.install_failed(why),
        }
    }

    fn found(&self, version: String) -> Phase {
        match self {
            Phase::Ready { version: have, .. } if *have == version => self.clone(),
            _ => Phase::Available { version },
        }
    }

    fn started(&self) -> Phase {
        let may = match self {
            Phase::Available { .. } => true,
            Phase::Failed { stage, .. } => *stage == Stage::Download,
            _ => false,
        };
        match (may, self.version()) {
            (true, Some(version)) => downloading(version),
            _ => self.clone(),
        }
    }

    fn downloaded(&self, version: String, path: PathBuf) -> Phase {
        match self {
            Phase::Downloading { version: want } if *want == version => {
                Phase::Ready { version, path }
            }
            _ => self.clone(),
        }
    }

    fn download_failed(&self, why: String) -> Phase {
        match self {
            Phase::Downloading { version } => failed(version, Stage::Download, why),
            _ => self.clone(),
        }
    }

    fn install_started(&self, from: String) -> Phase {
        match self {
            Phase::Ready { version, .. } => Phase::Installing {
                from,
                to: version.clone(),
            },
            _ => self.clone(),
        }
    }

    fn install_failed(&self, why: String) -> Phase {
        match self {
            Phase::Installing { to, .. } => failed(to, Stage::Install, why),
            _ => self.clone(),
        }
    }

    pub fn wants_download(&self, automatic: bool) -> Option<&str> {
        match self {
            Phase::Available { version } if automatic => Some(version),
            _ => None,
        }
    }

    pub fn button(&self) -> Button {
        match self {
            Phase::Downloading { version } => progress(version),
            Phase::Installing { to, .. } => progress(to),
            Phase::Ready { version, .. } => Button::Update {
                version: version.clone(),
            },
            _ => Button::Hidden,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gate {
    Go,
    WaitForHeld(usize),
}

pub fn button_of(status: &serde_json::Value) -> Button {
    let phase = &status["phase"];
    let version = phase["version"].as_str().or(phase["to"].as_str());
    let retry = failure_of(status).is_some();
    match (phase["state"].as_str(), version) {
        (Some("ready"), Some(v)) => Button::Update {
            version: v.to_string(),
        },
        (Some("failed"), Some(v)) if retry => Button::Update {
            version: v.to_string(),
        },
        (Some("downloading" | "installing"), Some(v)) => progress(v),
        _ => Button::Hidden,
    }
}

pub fn failure_of(status: &serde_json::Value) -> Option<String> {
    let phase = &status["phase"];
    let failed = phase["state"] == "failed" && phase["stage"] == "install";
    let why = phase["why"].as_str().filter(|w| !w.is_empty())?;
    failed.then(|| why.to_string())
}

pub fn install_gate(held_messages: usize) -> Gate {
    match held_messages {
        0 => Gate::Go,
        n => Gate::WaitForHeld(n),
    }
}
