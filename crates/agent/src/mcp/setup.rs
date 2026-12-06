use super::approvals::Approvals;
use super::approve;
use super::config;
use super::host::{Host, Options};
use super::launch::base_env;
use super::vault::Vault;
use crate::permission::Prompter;
use crate::rules::Rules;
use crate::secrets::Env;
use notchling_engine::providers::http_stream::HttpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

pub(crate) struct Setup<'a> {
    pub home: &'a Path,
    pub cwd: &'a Path,
    pub trusted: bool,
    pub add_dirs: &'a [PathBuf],
    pub http: Arc<dyn HttpStream>,
    pub cancel: Arc<AtomicBool>,
    pub env: &'a dyn Env,
    pub flag: Option<&'a Path>,
    pub rules: &'a Rules,
    pub prompter: Option<&'a dyn Prompter>,
    pub secret_program: Option<PathBuf>,
    pub vault: Option<Arc<dyn Vault>>,
}

pub(crate) fn open(setup: Setup) -> (Option<Arc<Host>>, Vec<String>) {
    let loaded = config::load(setup.home, setup.trusted.then_some(setup.cwd), setup.flag);
    let mut notes = loaded.warnings;
    if loaded.servers.is_empty() {
        return (None, notes);
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let outcome = approve::run(
        loaded.servers,
        &Approvals::at(setup.home),
        setup.rules,
        setup.prompter,
        now,
    );
    notes.extend(outcome.notes);
    if outcome.servers.is_empty() {
        return (None, notes);
    }
    let program = setup
        .secret_program
        .or_else(|| std::env::current_exe().ok())
        .unwrap_or_else(|| PathBuf::from("notchling"));
    let mut roots = vec![setup.cwd.to_path_buf()];
    roots.extend(setup.add_dirs.iter().cloned());
    let host = Host::open(
        outcome.servers,
        Options {
            home: setup.home.to_path_buf(),
            cwd: setup.cwd.to_path_buf(),
            roots,
            http: setup.http,
            secret_program: program,
            base_env: base_env(&|k| setup.env.get(k)),
            cancel: setup.cancel,
            vault: setup.vault,
        },
    );
    notes.extend(host.take_notes());
    (Some(host), notes)
}
