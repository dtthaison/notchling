use super::paused::Paused;
use super::renew::RenewState;
use super::report::UsageReport;
use super::usage::AccountUsage;
use crate::transcript::errors::{limit_hit_in_file, LimitHit};
use crate::transcript::locate::successor;
use notchling_events::{Emit, NoEmit};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountInfo {
    pub id: String,
    pub email: String,
    pub needs_login: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaneInfo {
    pub name: String,
    pub path: String,
    pub account_id: String,
    pub email: String,
    pub temporary: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LimitWhy {
    pub window: Option<notchling_events::kinds::choices::LimitWindow>,
    pub used_pct: Option<f64>,
}

pub trait ClaudeSource: Send + Sync {
    fn events(&self) -> &dyn Emit {
        &NoEmit
    }

    fn sync_usage(&self);
    fn sync_usage_now(&self) {
        self.sync_usage();
    }
    fn recheck_logins(&self) {}
    fn accounts(&self) -> Vec<AccountInfo>;
    fn active_id(&self) -> Option<String>;
    fn usage(&self, id: &str) -> Option<AccountUsage>;
    fn usage_error(&self, _id: &str) -> Option<String> {
        None
    }
    fn renewal(&self, _id: &str) -> Option<RenewState> {
        None
    }
    fn paused(&self, _id: &str) -> Option<Paused> {
        None
    }
    fn sign_in_failed(&self, _id: &str) {}
    fn login_worked(&self, _id: &str) {}
    fn lanes(&self) -> Vec<LaneInfo>;
    fn switch_to(&self, id: &str) -> Result<(), String>;
    fn switch_for_limit(&self, id: &str, _why: &LimitWhy) -> Result<(), String> {
        self.switch_to(id)
    }
    fn switch_lane(&self, lane: &str, to: &str) -> Result<(), String>;
    fn acting(&self) -> bool {
        true
    }
    fn sync_lane_login(&self, _id: &str) -> Result<bool, String> {
        Ok(false)
    }
    fn open_temporary_lane(&self, _id: &str) -> Result<LaneInfo, String> {
        Err("This source can't open a lane.".to_string())
    }
    fn close_temporary_lane(&self, _name: &str) -> Result<bool, String> {
        Ok(false)
    }
    fn mark_temporary_lane(&self, _name: &str, _account: &str) -> Result<bool, String> {
        Ok(false)
    }
    fn main_login_busy(&self) -> bool {
        false
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderAccountInfo {
    pub id: String,
    pub email: String,
    pub needs_login: bool,
    pub switchable: bool,
}

pub trait ProviderSource: Send + Sync {
    fn sync_usage(&self);
    fn sync_usage_now(&self) {
        self.sync_usage();
    }
    fn follow_up(&self) {}
    fn can_refresh_inactive(&self) -> bool {
        false
    }
    fn refresh_check(&self, _id: &str) -> Result<(), &'static str> {
        Err("unsupported")
    }
    fn refresh_inactive(&self, _id: &str) -> Result<(), &'static str> {
        Err("unsupported")
    }
    fn accounts(&self) -> Vec<ProviderAccountInfo>;
    fn active_id(&self) -> Option<String>;
    fn usage_report(&self, id: &str) -> Option<UsageReport>;
    fn quota_reached(&self, _id: &str) -> bool {
        false
    }
    fn switch_to(&self, id: &str) -> Result<(), String>;
    fn switch_checked(&self, id: &str) -> Result<(), SwitchRefusal> {
        self.switch_to(id).map_err(|message| SwitchRefusal {
            message,
            busy: false,
        })
    }
    fn switch_for_limit(&self, id: &str, _why: &LimitWhy) -> Result<(), SwitchRefusal> {
        self.switch_checked(id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwitchRefusal {
    pub message: String,
    pub busy: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StoppedJob {
    pub job_id: String,
    pub config_dir: Option<String>,
    pub hit: LimitHit,
}

pub trait StoppedJobs: Send + Sync {
    fn stopped(&self) -> Vec<StoppedJob>;
    fn nudge(&self, job_id: &str, text: &str) -> bool;
}

pub fn stopped_in(agents: &[crate::sessions::Agent]) -> Vec<StoppedJob> {
    use crate::sessions::{AgentGroup, AgentTarget};
    agents
        .iter()
        .filter(|a| a.group != AgentGroup::Working)
        .filter_map(|agent| {
            let AgentTarget::Job(job) = &agent.target else {
                return None;
            };
            let path = agent.transcript_path.as_deref()?;
            let path = successor(path, &agent.name).unwrap_or_else(|| path.to_string());
            Some(StoppedJob {
                job_id: job.clone(),
                config_dir: agent.config_dir.clone(),
                hit: limit_hit_in_file(&path)?,
            })
        })
        .collect()
}
