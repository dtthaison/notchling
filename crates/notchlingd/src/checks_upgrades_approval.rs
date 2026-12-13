use super::{git_bytes_within, is_sha, pull_card_id, GIT_SECS};
use crate::checks_ops::ChecksOps;
use notchling_engine::checks::config::{self, Loaded, CONFIG_PATH};
use notchling_engine::checks::files::{Probe, MAX_SCRIPT};
use notchling_engine::checks::upgrades::Row;
use notchling_engine::inbox::{Action, ActionId, Item, Kind, State};
use notchling_local_api::{Caller, ClientKind, Tier};
use notchling_locale as t;
use serde_json::json;
use std::path::Path;
use std::sync::Weak;
use std::time::{Duration, Instant};

pub(super) fn git_config(dir: &Path, rev: &str) -> Result<Loaded, String> {
    if !is_sha(rev) {
        return Err(t::inbox::upgrade_pull_target().into());
    }
    let end = Instant::now() + Duration::from_secs(GIT_SECS);
    let git =
        |args: &[&str]| git_bytes_within(dir, args, end.saturating_duration_since(Instant::now()));
    let probe = |path: &str, cap: usize| -> Result<Probe, String> {
        let listing = git(&["--literal-pathspecs", "ls-tree", "-z", rev, "--", path])?;
        if listing.is_empty() {
            return Ok(Probe::Missing);
        }
        if listing.starts_with(b"040000 tree ") {
            return Ok(Probe::Folder);
        }
        if !listing.starts_with(b"100644 blob ") && !listing.starts_with(b"100755 blob ") {
            return Err(t::inbox::upgrade_pull_config().into());
        }
        let bytes = git(&["cat-file", "blob", &format!("{rev}:{path}")])?;
        if bytes.len() > cap {
            return Err(t::inbox::upgrade_pull_config().into());
        }
        Ok(Probe::File(bytes))
    };
    let bytes = match probe(CONFIG_PATH, 256 * 1024)? {
        Probe::File(bytes) => Some(bytes),
        Probe::Missing => None,
        _ => return Err(t::inbox::upgrade_pull_config().into()),
    };
    Ok(config::load_from(bytes, &|path| {
        probe(path, MAX_SCRIPT).unwrap_or_else(Probe::Refused)
    }))
}

pub(super) fn changed(before: &Loaded, after: &Loaded) -> Result<Vec<String>, String> {
    if after.error.is_some() || after.sets.iter().any(Result::is_err) {
        return Err(t::inbox::upgrade_pull_config().into());
    }
    Ok(after
        .sets
        .iter()
        .flatten()
        .filter(|(set, hash)| {
            !before
                .sets
                .iter()
                .flatten()
                .any(|(old, was)| old.name == set.name && was == hash)
        })
        .map(|(set, _)| set.name.clone())
        .collect())
}

impl ChecksOps {
    pub(super) fn ask_changed_sets(&self, row: &Row, loaded: Loaded) {
        if row.changed_sets.is_empty() {
            return;
        }
        let root = Path::new(&row.project);
        let (loaded, scope) = self.nightly.bind_configuration(root, loaded);
        let asks = self.upgrades.asks.get().and_then(Weak::upgrade);
        let caller = Caller {
            tier: Tier::App,
            client: ClientKind::App,
            peer: None,
            pid: Some(std::process::id()),
        };
        for name in &row.changed_sets {
            let args = json!({"set":name,"reason":t::inbox::upgrade_pull_review(&row.job)});
            if let Some(asks) = &asks {
                match asks.request_for(&caller, &args, root, &loaded, scope.as_ref()) {
                    Ok(_) => continue,
                    Err(error)
                        if error
                            .data
                            .as_ref()
                            .is_some_and(|data| data["reason"] == "already_approved") =>
                    {
                        continue
                    }
                    Err(_) => {}
                }
            }
            if let Some(inbox) = self.gate.inbox.get() {
                let now = (self.clock)();
                inbox.raise(
                    Item {
                        id: format!(
                            "{}:review:{}",
                            pull_card_id(&row.project, &row.job),
                            config::sha256_hex(name.as_bytes())
                        ),
                        kind: Kind::Notice,
                        title: t::inbox::upgrade_pull_name(&row.job),
                        detail: t::inbox::upgrade_pull_unshown(name),
                        created_ms: now,
                        expires_ms: Some(now + super::ASK_MS),
                        state: State::Open,
                        actions: vec![Action {
                            id: ActionId::Done,
                            label: t::inbox::decided_done().to_string(),
                            primary: false,
                        }],
                        ..Default::default()
                    },
                    None,
                );
            }
        }
    }

    pub(crate) fn upgrade_landed(&self, row: &Row) {
        if let Some(inbox) = self.gate.inbox.get() {
            let id = pull_card_id(&row.project, &row.job);
            if inbox
                .items()
                .iter()
                .any(|i| i.id == id && i.state == State::Open)
            {
                inbox.withdraw(&id);
            }
        }
        if row.changed_sets.is_empty() {
            return;
        }
        let root = Path::new(&row.project);
        let config = row
            .builder
            .as_ref()
            .and_then(|b| b.head.as_ref())
            .zip(self.upgrades.pulls.get())
            .and_then(|(head, pulls)| pulls.configuration(root, head).ok())
            .unwrap_or_else(|| config::load(root));
        self.ask_changed_sets(row, config);
    }
}
