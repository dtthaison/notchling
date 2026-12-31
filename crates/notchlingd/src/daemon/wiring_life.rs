use super::{groups, Ops, Wired};
use crate::daemon::FirstScan;
use crate::git_ops::{listed_folders, live_folders};
use crate::layout::Layout;
use crate::log_bus::wall_ms;
use crate::log_ops::LogOps;
use notchling_engine::activity::EventsDb;
use notchling_events::{Emit, Salt};
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::Duration;

impl Wired {
    pub fn set_events(&self, bus: Arc<dyn Emit>, salt: Salt) {
        self.events.set(bus);
        let _ = self.salt.set(salt);
    }

    pub fn set_log(&self, db: Arc<Mutex<EventsDb>>, ops: Arc<LogOps>) {
        self.history.set(db.clone());
        let _ = self.log.set((db, ops));
    }

    pub fn ops(
        &self,
        layout: &Layout,
        sessions: Arc<Mutex<Value>>,
        first_scan: Arc<FirstScan>,
        first_wait: Duration,
    ) -> Ops {
        #[cfg(test)]
        let _turn = crate::slots_turn_tests::slots_turn();
        let folders = listed_folders(
            live_folders(
                sessions.clone(),
                self.agy.titles(),
                layout.codex_dir().join("sessions"),
                layout.fixture,
            ),
            self.every.clone(),
        );
        let pages = crate::daemon_wiring_search::pages(self, layout);
        let listed = sessions.clone();
        self.versions.checks().set_self_test(Arc::new(move || {
            listed
                .lock()
                .map(|v| v.is_array() || v.is_object() || v.is_null())
                .unwrap_or(false)
        }));
        let (identity, names) = crate::identity::for_daemon(
            layout,
            &sessions,
            &self.salt,
            &self.launches,
            &self.names,
            &self.events,
        );
        let reads = crate::daemon_wiring_setup::reads(self, layout, &sessions);
        let ops = Ops::with_acting(sessions.clone(), self.acting.clone())
            .with_identity(identity.clone(), names)
            .with_bridge(self.bridge.clone())
            .with_codex(self.codex.clone())
            .with_agy(self.agy.clone())
            .with_every(self.every.clone())
            .with_pages(pages)
            .with_switch_asks(self.switch_asks.clone())
            .with_first_scan(first_scan, first_wait);
        groups::wire(
            ops,
            &groups::Parts {
                wired: self,
                layout,
                sessions: &sessions,
                identity: &identity,
                reads: &reads,
                folders: &folders,
            },
        )
    }

    pub fn start(&self) {
        self.limits.spawn_loop();
        self.inbox.spawn_loop();
        self.versions.start();
        self.awake.spawn_loop();
        self.wake.spawn_loop();
        self.codex_children.start();
        self.codex.keep_histories();
        self.postmen.begin();
        self.outbox_notice.spawn_loop();
        self.shells_watch.spawn_loop();
        self.ask.spawn_loop();
        self.consent.start();
        self.embed.get().inspect(|embed| embed.start());
        if let Some(repro) = self.repro.get().cloned() {
            let _ = std::thread::Builder::new()
                .name("notchling-repro-sweep".into())
                .spawn(move || repro.sweep());
        }
        self.bots.get().inspect(|bots| bots.spawn_loop());
        self.every.keep(
            self.acting.room.clone(),
            Arc::new(crate::acting_ops::now_ms),
        );
    }

    pub fn close(&self) {
        self.checks_builder.get().inspect(|builder| builder.stop());
        self.turns.stopping(wall_ms());
        self.every.close();
        if let Some(names) = self.names.get() {
            names.close();
        }
        self.bots.get().inspect(|bots| bots.close());
        self.ask.close();
        self.consent.close();
        self.outbox_notice.close();
        self.shells_watch.close();
        self.postmen.stop();
        self.wake.close();
        self.codex_children.close();
        self.awake.close();
        self.acting.close();
        self.codex.close();
        self.agy.close();
        self.hosts.close();
        self.providers.close();
        self.vault.close();
        self.bridge.close();
        self.limits.close();
        self.settings.close();
        self.cluster.close();
        self.inbox.close();
        self.versions.close();
        self.embed.get().inspect(|embed| embed.close());
    }
}
