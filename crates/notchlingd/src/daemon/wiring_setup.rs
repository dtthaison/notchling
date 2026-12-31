use crate::accounts_login::Logins;
use crate::accounts_login_desk::LiveDesk;
use crate::accounts_ops::AccountsOps;
use crate::acting_ops::{ActingOps, Room};
use crate::bridge_backend::APPROVAL_WAIT;
use crate::bridge_ops::BridgeSetup;
use crate::control_ops::login::ActingSessions;
use crate::daemon::BridgeListen;
use crate::identity::Identifier;
use crate::inbox_ops::InboxOps;
use crate::late_emit::Events;
use crate::layout::Layout;
use crate::limits_sources::ClaudeLimits;
use crate::outbox_ops::OutboxOps;
use crate::shells_ops::{Progress, ShellsOps};
use crate::shells_watch::{candidates_in, ShellsWatch};
use notchling_engine::control::session::home_of;
use notchling_engine::control::{Command, Launcher};
use notchling_engine::outbox::OutboxStore;
use serde_json::Value;
use std::ffi::OsStr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(test)]
#[path = "wiring_setup_tests.rs"]
mod tests;

pub(crate) const BRIDGE_PORTS_ENV: &str = "NOTCHLING_BRIDGE_PORTS";
const MEMORY_RETRY: Duration = Duration::from_millis(100);
const OPEN_FOR: Duration = Duration::from_secs(15);

pub(crate) fn bridge_listen(
    value: Option<&OsStr>,
    dev_build: bool,
    fixture: bool,
    ports: (u16, u16),
) -> BridgeListen {
    if dev_build && fixture && value == Some(OsStr::new("any")) {
        return BridgeListen {
            lan: 0,
            tunnel: 0,
            loopback_only: true,
        };
    }
    ports.into()
}

pub(crate) fn bridge_setup(layout: &Layout, listen: BridgeListen) -> BridgeSetup {
    let beside = |dir: &std::path::Path| dir.parent().unwrap_or(dir).join("AgentConsole");
    let data_dir = beside(&layout.data_dir);
    let images_dir = match (layout.fixture, notchling_platform::paths::cache_dir()) {
        (false, Some(cache)) => beside(&cache).join("phone-images"),
        _ => data_dir.join("phone-images"),
    };
    BridgeSetup {
        data_dir,
        home: PathBuf::from(home_of(&layout.roots())),
        images_dir,
        projects_dir: layout.claude_dir.join("projects"),
        lan_port: listen.lan,
        tunnel_port: listen.tunnel,
        loopback_only: listen.loopback_only,
        approval_wait: APPROVAL_WAIT,
    }
}

fn unsaved_store() -> OutboxStore {
    loop {
        match OutboxStore::in_memory() {
            Ok(store) => return store,
            Err(_) => std::thread::sleep(MEMORY_RETRY),
        }
    }
}

pub(crate) fn outbox_ops(
    layout: &Layout,
    sessions: &Arc<Mutex<Value>>,
    acting: &Arc<ActingOps>,
    room: &Arc<dyn Room>,
    events: &Events,
) -> OutboxOps {
    let (store, saving) = match OutboxStore::open(&layout.data_dir) {
        Ok(store) => (store, true),
        Err(_) => (unsaved_store(), false),
    };
    let ops = OutboxOps::new(
        Arc::new(store),
        sessions.clone(),
        layout.roots(),
        acting.acting_switch(),
        room.clone(),
        Some(events.clone()),
    );
    if saving {
        ops
    } else {
        ops.without_store()
    }
}

pub(crate) fn shells_ops(
    layout: &Layout,
    identity: Arc<Identifier>,
    progress: Progress,
    open_shells: Arc<notchling_engine::transcript::conversation::OpenShellsReader>,
) -> Arc<ShellsOps> {
    Arc::new(
        ShellsOps::new(layout.roots())
            .with_progress(progress)
            .with_open_shells(open_shells)
            .with_owner(Arc::new(move |caller, session| {
                caller.pid.and_then(|pid| identity.owner_pid(pid, session))
            })),
    )
}

pub(crate) fn shells_watch(
    layout: &Layout,
    inbox: &Arc<InboxOps>,
    acting: &Arc<ActingOps>,
    sessions: &Arc<Mutex<Value>>,
) -> Arc<ShellsWatch> {
    Arc::new(ShellsWatch::new(
        Arc::new(ShellsOps::new(layout.roots())),
        inbox.clone(),
        acting.acting_switch(),
        candidates_in(sessions.clone()),
    ))
}

pub(crate) fn reads(
    wired: &crate::daemon_wiring::Wired,
    layout: &Layout,
    sessions: &Arc<Mutex<Value>>,
) -> Arc<crate::reads_ops::ReadsOps> {
    let reads = Arc::new(crate::reads_ops::ReadsOps::new(
        notchling_engine::organizations::Organizations::new(&layout.data_dir)
            .with_home(&layout.home()),
        &layout.home(),
        sessions.clone(),
        wired.inbox.clone(),
        wired.providers.clone(),
        wired.accounts.store(),
        wired.limits.clone(),
        &layout.data_dir.join("daemon"),
        Arc::new(notchling_engine::transcript::util::now_secs),
    ));
    reads.attach_every(wired.every.clone());
    reads
}

pub(crate) fn directory(
    wired: &crate::daemon_wiring::Wired,
    layout: &Layout,
    sessions: &Arc<Mutex<Value>>,
    reads: Arc<crate::reads_ops::ReadsOps>,
) -> crate::session_live::LiveDirectory {
    crate::session_live::LiveDirectory::new(
        sessions.clone(),
        wired.every.clone(),
        reads,
        layout.roots(),
    )
    .with_catalog(wired.catalog.clone())
    .with_endpoints(layout.data_dir.join(notchling_agent::endpoints::FILE))
    .with_hosts(wired.hosts.clone())
    .with_agent_home(layout.agent_dir())
    .with_codex_home(layout.codex_dir())
    .with_codex(wired.codex.clone())
    .with_acting(wired.acting.clone())
}

pub(crate) fn session_asks(
    wired: &crate::daemon_wiring::Wired,
    layout: &Layout,
    sessions: &Arc<Mutex<Value>>,
    reads: Arc<crate::reads_ops::ReadsOps>,
) -> Arc<crate::session_asks::SessionAsks> {
    wired.outbox.set_consent(&wired.consent);
    let directory = directory(wired, layout, sessions, reads);
    let acting = wired.acting.clone();
    crate::session_asks::SessionAsks::new(
        wired.consent.clone(),
        Arc::new(directory),
        crate::session_live::runner(
            wired.acting.clone(),
            wired.codex.clone(),
            wired.agy.clone(),
            wired.outbox.clone(),
        ),
        Arc::new(crate::session_children::Children::open(
            layout.data_dir.join("daemon").join("session-children.json"),
        )),
        Arc::new(move || acting.is_on()),
    )
}

pub(crate) fn job_asks(
    wired: &crate::daemon_wiring::Wired,
    layout: &Layout,
    sessions: &Arc<Mutex<Value>>,
) -> Arc<crate::job_asks::JobAsks> {
    use notchling_engine::machines::registry::RegistryFiles;
    use notchling_engine::machines::roots::MachineRoots;
    use notchling_engine::organizations::Organizations;
    let registry = RegistryFiles {
        read_only: true,
        ..MachineRoots::in_data(&layout.data_dir).registry()
    };
    let orgs = Organizations::new(&layout.data_dir).with_home(&layout.home());
    let cluster = &wired.cluster;
    if let Some(done) = cluster.dispatch.asks() {
        return done;
    }
    let hands = crate::job_live::LiveHands::new(
        &cluster.dispatch,
        cluster.returns.clone(),
        cluster.shells.clone(),
        sessions.clone(),
        cluster.tails.clone(),
    );
    let on = wired.switches.cluster.clone();
    let asks = crate::job_asks::JobAsks::new(
        wired.consent.clone(),
        Arc::new(crate::job_live::LiveFleet::new(
            cluster.node.clone(),
            registry,
            orgs,
        )),
        Arc::new(hands),
        Arc::new(crate::job_book::JobBook::open(
            layout.data_dir.join("daemon").join("jobs.json"),
        )),
        Arc::new(move || on.is_on()),
    );
    cluster.dispatch.set_asks(asks.clone());
    asks
}

pub(crate) fn attach_logins(
    acting: &Arc<ActingOps>,
    accounts: &Arc<AccountsOps>,
    limits: Arc<ClaudeLimits>,
    launcher: Arc<dyn Launcher>,
    room: Arc<dyn Room>,
    layout: &Layout,
) {
    let desk = LiveDesk {
        limits,
        accounts: Arc::downgrade(accounts),
        open: Arc::new(move |url| open_page(launcher.as_ref(), url)),
    };
    let logins = Arc::new(Logins::new(
        Arc::new(desk),
        Arc::new(ActingSessions(Arc::downgrade(acting))),
        room,
        layout.data_dir.join("login-sessions"),
    ));
    accounts.attach_logins(logins.clone());
    let left = Arc::downgrade(&logins);
    acting.acting_switch().watch(Arc::new(move |on| {
        if let Some(logins) = left.upgrade().filter(|_| on) {
            logins.sweep();
        }
    }));
    acting.attach_logins(logins);
}

fn open_page(launcher: &dyn Launcher, url: &str) -> bool {
    cfg!(target_os = "macos")
        && launcher
            .run(&Command::new(&["/usr/bin/open", url]), OPEN_FOR)
            .is_ok_and(|out| out.code == 0)
}

pub(crate) fn account_asks(
    wired: &crate::daemon_wiring::Wired,
    layout: &Layout,
) -> Arc<crate::account_asks::AccountAsks> {
    let held = wired.accounts.store();
    let emptied = held.clone();
    wired.acting.attach_main_holds(
        Arc::new(move |id: &str| held.main_holds(id)),
        Arc::new(move |id: &str| emptied.main_emptied(id)),
    );
    let book = crate::account_asks_live::LiveBook::new(
        &wired.accounts,
        wired.providers.clone(),
        wired.acting.clone(),
        notchling_engine::organizations::Organizations::new(&layout.data_dir)
            .with_home(&layout.home()),
        &layout.data_dir.join("daemon"),
        wired.switches.accounts.clone(),
        &layout.home(),
    )
    .with_codex(wired.codex.clone(), wired.every.clone());
    crate::account_asks::AccountAsks::new(
        wired.consent.clone(),
        Arc::new(book),
        wired.account_follow.clone(),
    )
}

pub(crate) fn cluster_asks(
    wired: &crate::daemon_wiring::Wired,
    layout: &Layout,
) -> Arc<crate::cluster_asks::ClusterAsks> {
    use notchling_engine::machines::registry::RegistryFiles;
    use notchling_engine::machines::roots::MachineRoots;
    use notchling_engine::organizations::Organizations;
    let registry = RegistryFiles {
        read_only: true,
        ..MachineRoots::in_data(&layout.data_dir).registry()
    };
    let orgs = Organizations::new(&layout.data_dir).with_home(&layout.home());
    let on = wired.switches.cluster.clone();
    crate::cluster_asks::ClusterAsks::new(
        wired.consent.clone(),
        Arc::new(crate::cluster_asks_live::LiveAdmin::new(
            wired.cluster.node.clone(),
            registry,
            orgs,
            Arc::new(notchling_engine::machines::process::ProcessRunner),
        )),
        Arc::new(move || on.is_on()),
    )
}

pub(crate) fn set_outbox_listed(
    outbox: &OutboxOps,
    every: &Arc<crate::every_session::EverySession>,
    sessions: &Arc<Mutex<Value>>,
) {
    let weak_every = Arc::downgrade(every);
    let weak_sessions = Arc::downgrade(sessions);
    outbox.set_listed(Arc::new(move || {
        let mut ids = std::collections::HashSet::new();
        if let Some(every) = weak_every.upgrade() {
            for row in every.rows(crate::acting_ops::now_ms()) {
                ids.insert(row.id);
            }
        }
        if let Some(sessions) = weak_sessions.upgrade() {
            if let Some(rows) = sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_array()
            {
                for row in rows {
                    if let Some(id) = row.get("id").and_then(Value::as_str) {
                        ids.insert(id.to_string());
                    }
                }
            }
        }
        ids
    }));
}
