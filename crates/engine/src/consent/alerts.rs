use super::kinds::{
    ACCOUNT, AGENT_MCP, APP_UPDATE, AUTONOMY, BOT_CHANGE, CHECKS_APPROVE, CHECKS_SETUP, CLAUDE_MCP,
    CLUSTER, COST_PROFILE, DELIVERY_TRAIN, DISK_CLEAN, DISPATCH, ENDPOINT, FILE_EDIT, GITHUB_APP,
    INSTALL, JOB, JOB_STOP, MACHINE, MODEL, OUTBOX, OUTPUT_CHANGE, PLAN, SECRET_REQUEST, SESSION,
    SESSION_STOP, SETTING, SWITCH, UPDATE, WORK_APPROVE, WORK_PRIORITY, WORK_REJECT, WORK_RETRY,
    WORK_STEER,
};
use super::model::Consent;
use crate::inbox::AlertAction::{self, Allow, Cancel, Change, Deny, Open, OpenForm};

const BANNER_SWITCHES: [&str; 3] = ["accounts", "install", "machines"];

pub fn alert_actions(row: &Consent) -> Vec<AlertAction> {
    if !row.verified {
        return vec![Deny, Open];
    }
    match row.kind.as_str() {
        SETTING | SESSION_STOP | JOB_STOP => vec![Allow, Deny, Change],
        SWITCH if BANNER_SWITCHES.contains(&row.target.as_str()) => vec![Allow, Deny, Change],
        SWITCH | SESSION | DISPATCH | JOB | MODEL | UPDATE | ACCOUNT | MACHINE | INSTALL
        | COST_PROFILE | CLUSTER | BOT_CHANGE | WORK_APPROVE | WORK_REJECT | WORK_RETRY
        | WORK_PRIORITY | WORK_STEER | PLAN | OUTPUT_CHANGE | ENDPOINT | AGENT_MCP
        | DELIVERY_TRAIN | CLAUDE_MCP | CHECKS_APPROVE | CHECKS_SETUP | GITHUB_APP | OUTBOX
        | APP_UPDATE | AUTONOMY | DISK_CLEAN => {
            vec![Deny, Open, Change]
        }
        SECRET_REQUEST => vec![OpenForm, Cancel, Change],
        FILE_EDIT => vec![Open, Cancel],
        _ => Vec::new(),
    }
}
